/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://github.com/vricosti/clone-studio-app
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

//! A turn with a delegated agent: a brain that runs its own agent loop
//! (a vendor CLI, see [`crate::cli`]) instead of answering one chat request
//! at a time.
//!
//! Clone Studio gives it the system prompt, the user's words and the
//! session to continue; it calls Clone Studio's tools itself, over MCP, on
//! a private instance of the local server whose every call goes through a
//! [`TurnBridge`] (a [`cs_server::ToolHook`]). The turn keeps the shape of
//! [`crate::Agent::run_turn`]: the same events (text deltas, tool started /
//! finished, status, speaking), the same report, the same rules:
//!
//! - **Consent**: the tools are `cs_server::Tools`, as for every agent:
//!   `request_voice_clone` only files a request; nothing approves it.
//! - **Speak-once**: the text is read sentence by sentence as it streams;
//!   before `speak`, `stop_speaking` or `listen` runs, the bridge says what
//!   was streamed so far and waits for it; once `speak` succeeded, the rest
//!   of the turn is shown and not read.
//! - **Cancellation**: the CLI's process group is killed, a running tool's
//!   future is dropped and `stop_speaking` is called, speech stops.
//! - **No tool outside a turn**: the bridge refuses calls when no turn is
//!   running (a CLI left behind, a stray client with the token).

use async_trait::async_trait;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

use crate::agent::{
    AgentConfig, AgentEvent, AgentState, EventSink, ToolRecord, TurnError, TurnInput, TurnOutcome,
    TurnReport, TurnTimings,
};
use crate::message::{Conversation, Message};
use crate::prompt::{Canned, PromptLanguage, canned};
use crate::provider::{ProviderError, ProviderEvent, ProviderKind, Usage};
use crate::speech::{SentenceSplitter, SpeechHandle, SpeechQueue};
use crate::tools::{ToolRegistry, cut, describe_call};
use cs_server::{ToolHook, ToolOutput, ToolRun};

/// Where the delegated agent reaches Clone Studio's tools.
#[derive(Clone)]
pub struct McpAccess {
    /// e.g. `http://127.0.0.1:50123/mcp`.
    pub url: String,
    /// The private instance's bearer token (environment only).
    pub token: String,
}

impl std::fmt::Debug for McpAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpAccess")
            .field("url", &self.url)
            .field("token", &"<hidden>")
            .finish()
    }
}

pub struct DelegatedRequest<'a> {
    pub system: &'a str,
    pub user_text: &'a str,
    /// The CLI's session to continue; `None` starts one.
    pub resume: Option<&'a str>,
    pub mcp: &'a McpAccess,
    /// The CLI's own web tools are allowed (setting `assistant.web`).
    pub web: bool,
    /// Images given with the words (a paste), for a CLI that takes them.
    pub images: &'a [crate::message::ImagePart],
}

/// Streamed while a delegated turn runs.
#[derive(Debug, Clone, PartialEq)]
pub enum DelegatedEvent {
    Text(String),
    Notice(ProviderEvent),
    /// The CLI's session id (as soon as it is known).
    Session(String),
    /// The CLI started one of its own (web) tools: for the status.
    ServerTool(String),
    /// Web pages its web tools used.
    Sources(crate::web::SourceSet),
}

#[derive(Debug, Clone, PartialEq)]
pub struct DelegatedResponse {
    /// The final answer.
    pub text: String,
    pub session: Option<String>,
    pub usage: Option<Usage>,
    /// `usage` counts the whole session (Codex), not this turn.
    pub usage_cumulative: bool,
}

/// A brain that runs its own agent loop.
#[async_trait]
pub trait DelegatedBrain: Send + Sync {
    fn kind(&self) -> ProviderKind;
    /// The model asked for ('' = the CLI's default).
    fn model(&self) -> &str;
    /// The CLI passes images to its model (Claude Code's stream-json input,
    /// Codex's `-i`).
    fn sees_images(&self) -> bool {
        false
    }
    async fn run(
        &self,
        req: &DelegatedRequest<'_>,
        on_event: &(dyn Fn(DelegatedEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<DelegatedResponse, ProviderError>;
}

/// The CLI session a conversation continues. `Conversation::delegated`.
#[derive(Debug, Clone, PartialEq)]
pub struct DelegatedSession {
    pub kind: ProviderKind,
    pub session: String,
    /// Codex resumes with the base instructions from the start of its thread.
    /// Keep the app prompt (without the conversation recap) used to create it.
    /// Antigravity CLI too: a resumed session answered under the prompt it
    /// was opened with, not the one of the turn's agent file.
    codex_prompt: Option<String>,
    /// Codex: the session's token count after the last turn, to give each
    /// turn its own.
    pub total: Option<Usage>,
}

impl DelegatedSession {
    /// A session saved earlier (a project's), to continue: Codex resumes it
    /// only under `system_prompt`, the app prompt its thread was made with
    /// (another prompt starts a new thread with the recap, as for any
    /// conversation whose prompt changed).
    pub fn resumed(kind: ProviderKind, session: String, system_prompt: &str) -> Self {
        Self {
            kind,
            session,
            codex_prompt: matches!(kind, ProviderKind::CodexCli | ProviderKind::AgyCli)
                .then(|| system_prompt.to_string()),
            total: None,
        }
    }
}

/// Tools during which the assistant must be silent (as in `agent.rs`).
const QUIET_TOOLS: [&str; 3] = ["speak", "stop_speaking", "listen"];

struct ActiveTurn {
    emit: EventSink,
    cancel: CancellationToken,
    speech: Option<(SpeechHandle, bool)>,
    splitter: Arc<Mutex<SentenceSplitter>>,
    spoke_with_tool: Arc<AtomicBool>,
    /// The prompt of the workflow step left waiting: said once, when the
    /// turn ends (a later workflow call replaces it).
    workflow_said: Arc<Mutex<Option<String>>>,
    /// Shown, not read (`display`).
    shown: Arc<crate::display::Shown>,
    records: Mutex<Vec<ToolRecord>>,
    config: AgentConfig,
    /// Time spent in tools that wait for the user (finished ones), and the
    /// start of the one running: the turn's deadline moves by that much.
    waited: Mutex<(Duration, Option<Instant>)>,
}

impl ActiveTurn {
    fn waited(&self) -> (Duration, bool) {
        let w = self.waited.lock().unwrap_or_else(|e| e.into_inner());
        (
            w.0 + w.1.map(|s| s.elapsed()).unwrap_or_default(),
            w.1.is_some(),
        )
    }
}

/// The hook of the private MCP instance: ties each call to the running
/// turn. One per app; turns come and go.
pub struct TurnBridge {
    /// Clone Studio's tools, to stop what `speak` started on cancel.
    tools: ToolRegistry,
    active: Mutex<Option<Arc<ActiveTurn>>>,
    next: AtomicU64,
}

fn error_output(code: &str, msg: &str) -> ToolOutput {
    ToolOutput {
        is_error: true,
        summary: format!("Error ({code}): {msg}"),
        structured: None,
    }
}

impl TurnBridge {
    pub fn new(tools: ToolRegistry) -> Arc<Self> {
        Arc::new(Self {
            tools,
            active: Mutex::new(None),
            next: AtomicU64::new(1),
        })
    }

    fn current(&self) -> Option<Arc<ActiveTurn>> {
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn begin(&self, t: ActiveTurn) {
        *self.active.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(t));
    }

    fn end(&self) -> Vec<ToolRecord> {
        let t = self.active.lock().unwrap_or_else(|e| e.into_inner()).take();
        t.map(|t| std::mem::take(&mut *t.records.lock().unwrap_or_else(|e| e.into_inner())))
            .unwrap_or_default()
    }

    /// Time spent so far in tools that wait for the user, and whether one
    /// runs now.
    fn waited(&self) -> (Duration, bool) {
        self.current().map(|t| t.waited()).unwrap_or_default()
    }

    /// Whether a turn is running (for tests and the host).
    pub fn in_turn(&self) -> bool {
        self.current().is_some()
    }
}

#[async_trait]
impl ToolHook for TurnBridge {
    async fn around(
        &self,
        name: &str,
        args: &serde_json::Map<String, Value>,
        run: ToolRun<'_>,
    ) -> ToolOutput {
        let Some(turn) = self.current() else {
            log::info!("assistant (CLI): a tool call outside a turn was refused");
            return error_output("unavailable", "Clone Studio's assistant is not in a turn.");
        };
        if turn.cancel.is_cancelled() {
            return error_output("cancelled", "the user cancelled the request.");
        }
        let call_id = format!("mcp-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let summary = describe_call(name, &Value::Object(args.clone()));
        (turn.emit)(AgentEvent::ToolStarted {
            call_id: call_id.clone(),
            name: name.to_string(),
            summary: summary.clone(),
        });
        if QUIET_TOOLS.contains(&name)
            && let Some((q, streaming)) = &turn.speech
        {
            // Say what was streamed so far, and wait for it.
            if *streaming && !turn.spoke_with_tool.load(Ordering::SeqCst) {
                let rest = turn
                    .splitter
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .finish();
                if let Some(rest) = rest
                    && let Some(rest) = turn.shown.keep(&rest)
                {
                    q.say(&rest);
                }
            }
            tokio::select! {
                _ = turn.cancel.cancelled() => {}
                _ = q.drain() => {}
            }
        } else if cs_server::LONG_TOOLS.contains(&name)
            && let Some((q, true)) = &turn.speech
            && !turn.spoke_with_tool.load(Ordering::SeqCst)
        {
            // A question before `ui_ask`: said while the answer is awaited,
            // not waited for, so the user may answer over it.
            let rest = turn
                .splitter
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .finish();
            if let Some(rest) = rest {
                q.say(&rest);
            }
        } else if crate::display::DISPLAY_TOOLS.contains(&name)
            && let Some((q, true)) = &turn.speech
            && !turn.spoke_with_tool.load(Ordering::SeqCst)
            && !turn.shown.active()
        {
            // Said before the display: not muted by it.
            let rest = turn
                .splitter
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .finish();
            if let Some(rest) = rest {
                q.say(&rest);
            }
        }
        (turn.emit)(AgentEvent::Status {
            state: AgentState::CallingTool,
            tool: Some(name.to_string()),
        });
        let limit = turn.config.timeout_for(name);
        let long = cs_server::LONG_TOOLS.contains(&name);
        if long {
            turn.waited.lock().unwrap_or_else(|e| e.into_inner()).1 = Some(Instant::now());
        }
        let out = tokio::select! {
            _ = turn.cancel.cancelled() => None,
            r = tokio::time::timeout(limit, run) => Some(r),
        };
        if long {
            let mut w = turn.waited.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(s) = w.1.take() {
                w.0 += s.elapsed();
            }
        }
        let out = match out {
            None => {
                // Stop what this assistant's `speak` may have started.
                let _ = self
                    .tools
                    .call("stop_speaking", serde_json::Map::new())
                    .await;
                error_output("cancelled", "the user cancelled the request.")
            }
            Some(Err(_)) => error_output(
                "timeout",
                &format!("the tool did not finish within {} s.", limit.as_secs()),
            ),
            Some(Ok(o)) => o,
        };
        if name == "speak" && !out.is_error {
            turn.spoke_with_tool.store(true, Ordering::SeqCst);
        }
        turn.shown.on_tool(name, !out.is_error);
        // A workflow's step: the app's own words ask it, once, at the end
        // of the turn (only the step still waiting then); the rest of the
        // turn is shown, not read (as after `speak`).
        if let Some(prompt) = crate::agent::workflow_prompt(name, &out)
            && let Some((q, streaming)) = &turn.speech
        {
            if *streaming && !turn.spoke_with_tool.load(Ordering::SeqCst) {
                let rest = turn
                    .splitter
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .finish();
                if let Some(rest) = rest {
                    q.say(&rest);
                }
            }
            *turn.workflow_said.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(prompt.to_string());
            turn.spoke_with_tool.store(true, Ordering::SeqCst);
        }
        let line = cut(&out.summary, 200);
        (turn.emit)(AgentEvent::ToolFinished {
            call_id: call_id.clone(),
            name: name.to_string(),
            ok: !out.is_error,
            result: line.clone(),
        });
        turn.records
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(ToolRecord {
                call_id,
                name: name.to_string(),
                summary,
                ok: !out.is_error,
                result: line,
            });
        if !turn.cancel.is_cancelled() {
            (turn.emit)(AgentEvent::Status {
                state: AgentState::Thinking,
                tool: None,
            });
        }
        out
    }
}

/// Prefixed to the next request after an answer the user cut, for an agent
/// whose own history has all of it. In English, as the rules are
/// (`prompts/rules/lines.toml`, `turn.*`); what was heard stays as said.
fn cut_note(_lang: PromptLanguage, heard: &str) -> String {
    if heard.trim().is_empty() {
        crate::lang::line("turn.interrupted", &[])
    } else {
        crate::lang::line("turn.interrupted_heard", &[("heard", heard)])
    }
}

/// Longest recap of earlier messages given to a new CLI session.
const RECAP_CHARS: usize = 6000;

/// The system prompt of a new session that follows earlier turns (with
/// another brain, or before the CLI's session was lost): the earlier text,
/// newest kept, so the conversation does not restart from zero.
pub fn with_recap(system: &str, earlier: &[Message], _lang: PromptLanguage) -> String {
    let user = crate::lang::line("turn.recap_user", &[]);
    let mut lines: Vec<String> = Vec::new();
    let mut used = 0;
    for m in earlier.iter().rev() {
        let (who, text) = match m {
            Message::User { text, .. } => (user.as_str(), text),
            Message::Assistant { text, .. } if !text.trim().is_empty() => ("Assistant", text),
            _ => continue,
        };
        let line = format!("{who}: {}", text.trim().replace('\n', " "));
        used += line.len();
        if used > RECAP_CHARS {
            break;
        }
        lines.push(line);
    }
    if lines.is_empty() {
        return system.to_string();
    }
    lines.reverse();
    format!(
        "{system}\n\n{}\n{}",
        crate::lang::line("turn.recap", &[]),
        lines.join("\n")
    )
}

fn minus(total: &Usage, before: Option<&Usage>) -> Usage {
    match before {
        None => *total,
        Some(b) => Usage {
            input_tokens: total.input_tokens.saturating_sub(b.input_tokens),
            output_tokens: total.output_tokens.saturating_sub(b.output_tokens),
            cached_input_tokens: match (total.cached_input_tokens, b.cached_input_tokens) {
                (Some(t), Some(b)) => Some(t.saturating_sub(b)),
                (t, _) => t,
            },
        },
    }
}

/// Runs one user turn with a delegated brain. Never panics on a CLI or
/// tool failure: the report says what happened.
#[allow(clippy::too_many_arguments)]
pub async fn run_delegated_turn(
    brain: &dyn DelegatedBrain,
    bridge: &TurnBridge,
    mcp: &McpAccess,
    config: &AgentConfig,
    conv: &mut Conversation,
    input: TurnInput,
    emit: EventSink,
    cancel: &CancellationToken,
) -> TurnReport {
    let started = Instant::now();
    let earlier_len = conv.messages.len();
    let images: Vec<crate::message::ImagePart> = if brain.sees_images() {
        input.images.clone()
    } else {
        Vec::new()
    };
    conv.messages.push(Message::user_with_images(
        input.user_text.trim(),
        images.clone(),
    ));
    let kind = brain.kind();
    let session = conv.delegated.as_ref().filter(|d| {
        d.kind == kind
            && (!matches!(kind, ProviderKind::CodexCli | ProviderKind::AgyCli)
                || d.codex_prompt.as_deref() == Some(input.system_prompt.as_str()))
    });
    let system = match &session {
        Some(_) => input.system_prompt.clone(),
        None => with_recap(
            &input.system_prompt,
            &conv.messages[..earlier_len],
            input.language,
        ),
    };

    let speech = input.speech.as_ref().map(|p| {
        let e = emit.clone();
        let on_speaking: Arc<dyn Fn(bool) + Send + Sync> = Arc::new(move |on| {
            e(AgentEvent::Speaking { on });
            if on {
                e(AgentEvent::Status {
                    state: AgentState::Speaking,
                    tool: None,
                });
            }
        });
        (
            SpeechQueue::start_with_stop(
                p.speaker.clone(),
                p.voice_id.clone(),
                on_speaking,
                cancel.child_token(),
            ),
            p.stream_sentences,
        )
    });
    let splitter = Arc::new(Mutex::new(SentenceSplitter::new()));
    let spoke = Arc::new(AtomicBool::new(false));
    let workflow_said = Arc::new(Mutex::new(None::<String>));
    let shown = Arc::new(crate::display::Shown::for_turn(
        input.speech.as_ref().is_some_and(|p| p.display_mutes),
        &input.user_text,
    ));
    bridge.begin(ActiveTurn {
        emit: emit.clone(),
        cancel: cancel.clone(),
        speech: speech.as_ref().map(|(q, s)| (q.handle(), *s)),
        splitter: splitter.clone(),
        spoke_with_tool: spoke.clone(),
        workflow_said: workflow_said.clone(),
        shown: shown.clone(),
        records: Mutex::new(Vec::new()),
        config: config.clone(),
        waited: Mutex::new((Duration::ZERO, None)),
    });
    emit(AgentEvent::Status {
        state: AgentState::Thinking,
        tool: None,
    });

    let state = Mutex::new((String::new(), None::<f64>, None::<String>));
    let web_sources = Mutex::new(crate::web::SourceSet::default());
    let stream_speech = speech.as_ref().filter(|(_, s)| *s).map(|(q, _)| q.handle());
    let on_event = |ev: DelegatedEvent| match ev {
        DelegatedEvent::Text(t) => {
            {
                let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                st.1.get_or_insert_with(|| started.elapsed().as_secs_f64());
                st.0.push_str(&t);
            }
            if let Some(q) = &stream_speech
                && !spoke.load(Ordering::SeqCst)
            {
                let done = splitter.lock().unwrap_or_else(|e| e.into_inner()).push(&t);
                for s in done {
                    if let Some(s) = shown.keep(&s) {
                        q.say(&s);
                    }
                }
            }
            emit(AgentEvent::Delta { text: t });
        }
        DelegatedEvent::Notice(n) => emit(AgentEvent::Provider(n)),
        DelegatedEvent::Session(id) => {
            state.lock().unwrap_or_else(|e| e.into_inner()).2 = Some(id);
        }
        DelegatedEvent::ServerTool(name) => emit(AgentEvent::Status {
            state: AgentState::CallingTool,
            tool: Some(name),
        }),
        DelegatedEvent::Sources(s) => web_sources
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .merge(s),
    };
    // The CLI's own history has the whole of an answer the user cut: say
    // what they heard of it (a new session's recap has it already).
    let cut = conv.cut_answer.take().filter(|_| session.is_some());
    let user_text = match &cut {
        Some(heard) => format!(
            "{}\n\n{}",
            cut_note(input.language, heard),
            input.user_text.trim()
        ),
        None => input.user_text.trim().to_string(),
    };
    let req = DelegatedRequest {
        system: &system,
        user_text: &user_text,
        resume: session.as_ref().map(|s| s.session.as_str()),
        mcp,
        web: input.web,
        images: &images,
    };
    // The turn's deadline moves by the time spent waiting for the user in
    // `ui_ask` / `workflow_answer`; past it, the CLI is cancelled (its
    // process group killed) and the turn ends in a timeout.
    let run_cancel = cancel.child_token();
    let begun = tokio::time::Instant::now();
    let result = {
        let call = brain.run(&req, &on_event, &run_cancel);
        tokio::pin!(call);
        loop {
            let (waited, waiting) = bridge.waited();
            let mut deadline = begun + config.request_timeout + waited;
            if waiting {
                // Looked at again every second while the user is being waited for.
                deadline = deadline.max(tokio::time::Instant::now() + Duration::from_secs(1));
            }
            tokio::select! {
                r = &mut call => break r,
                _ = tokio::time::sleep_until(deadline) => {
                    let (now_waited, now_waiting) = bridge.waited();
                    if waiting || now_waiting || now_waited > waited {
                        continue;
                    }
                    run_cancel.cancel();
                    let _ = (&mut call).await;
                    break Err(ProviderError::Timeout(format!(
                        "no complete answer within {} s",
                        config.request_timeout.as_secs()
                    )));
                }
            }
        }
    };
    let tool_calls = bridge.end();
    let (streamed, first, new_session) = state.into_inner().unwrap_or_else(|e| e.into_inner());
    let spoke_with_tool = spoke.load(Ordering::SeqCst);

    let mut report = TurnReport {
        outcome: TurnOutcome::Complete,
        answer: String::new(),
        error: None,
        tool_calls,
        spoke_with_tool,
        usage: None,
        timings: TurnTimings {
            first_token_secs: first,
            steps: 1,
            ..TurnTimings::default()
        },
        dropped_turns: 0,
        sources: web_sources
            .into_inner()
            .unwrap_or_else(|e| e.into_inner())
            .finish(),
    };
    // The session continues even after a failure: the CLI kept what was
    // said.
    let session_id = match &result {
        Ok(r) => r.session.clone().or(new_session),
        Err(_) => new_session,
    }
    .or_else(|| session.as_ref().map(|s| s.session.clone()));
    let mut total = session.as_ref().and_then(|s| s.total);
    let mut answer: String;
    let mut fixed: Option<String> = None;
    match result {
        Ok(r) => {
            if let Some(u) = r.usage {
                if r.usage_cumulative {
                    report.usage = Some(minus(&u, total.as_ref()));
                    total = Some(u);
                } else {
                    report.usage = Some(u);
                }
            }
            answer = if r.text.trim().is_empty() {
                streamed.clone()
            } else {
                r.text.clone()
            };
            if streamed.is_empty() && !r.text.is_empty() {
                // A CLI that gave its text only at the end.
                emit(AgentEvent::Delta {
                    text: r.text.clone(),
                });
                if let Some(q) = &stream_speech
                    && !spoke_with_tool
                {
                    let done = splitter
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push(&r.text);
                    for s in done {
                        if let Some(s) = shown.keep(&s) {
                            q.say(&s);
                        }
                    }
                }
            }
            if answer.trim().is_empty() && report.tool_calls.is_empty() {
                fixed = Some(canned(input.language, Canned::Refused));
            }
        }
        Err(e) => {
            answer = streamed.clone();
            if matches!(e, ProviderError::Cancelled) || cancel.is_cancelled() {
                report.outcome = TurnOutcome::Cancelled;
            } else {
                log::warn!("assistant (CLI) turn failed: {}", e.kind());
                report.outcome = TurnOutcome::Error;
                report.error = Some(TurnError {
                    kind: e.kind().into(),
                    message: e.to_string(),
                    memory: None,
                });
            }
        }
    }
    conv.delegated = session_id.map(|session| DelegatedSession {
        kind,
        session,
        codex_prompt: matches!(kind, ProviderKind::CodexCli | ProviderKind::AgyCli)
            .then_some(input.system_prompt),
        total,
    });
    if let Some(msg) = fixed.as_deref() {
        emit(AgentEvent::Delta {
            text: msg.to_string(),
        });
        answer = msg.to_string();
    }
    let answer_msg = (!answer.trim().is_empty()).then(|| {
        conv.messages.push(Message::Assistant {
            text: answer.clone(),
            tool_calls: vec![],
            raw: None,
        });
        conv.messages.len() - 1
    });
    report.timings.text_secs = started.elapsed().as_secs_f64();

    if let Some((q, streaming)) = speech {
        let cancelled = report.outcome == TurnOutcome::Cancelled || cancel.is_cancelled();
        let prompt = workflow_said
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if !cancelled && let Some(p) = prompt {
            q.say(&p);
        }
        if cancelled {
            q.stop();
        } else if !spoke_with_tool {
            if streaming {
                let rest = splitter.lock().unwrap_or_else(|e| e.into_inner()).finish();
                if let Some(rest) = rest
                    && let Some(rest) = shown.keep(&rest)
                {
                    q.say(&rest);
                }
                if let Some(msg) = fixed.as_deref() {
                    q.say(msg);
                }
            } else if let Some(said) = shown.filter_text(&answer) {
                q.say(&said);
            }
        }
        let stopper = q.stopper();
        let finish = q.finish();
        tokio::pin!(finish);
        let stats = tokio::select! {
            s = &mut finish => s,
            _ = cancel.cancelled() => {
                report.outcome = TurnOutcome::Cancelled;
                stopper.cancel();
                finish.await
            }
        };
        // The queue stops with the turn (its token is a child of it): it may
        // have finished first.
        if cancel.is_cancelled() {
            report.outcome = TurnOutcome::Cancelled;
        }
        // Cut while read aloud: keep what was heard (one message: every
        // sentence is its own).
        if report.outcome == TurnOutcome::Cancelled
            && !spoke_with_tool
            && let Some(i) = answer_msg
        {
            let heard: Vec<_> = stats
                .heard
                .iter()
                .cloned()
                .map(|mut h| {
                    h.tag = i as u64;
                    h
                })
                .collect();
            crate::agent::keep_what_was_heard(&mut conv.messages, &[i], &heard);
            conv.cut_answer = Some(
                heard
                    .iter()
                    .map(|h| h.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        report.timings.speech = Some(stats);
    }
    report.answer = answer.trim().to_string();
    report.timings.total_secs = started.elapsed().as_secs_f64();
    report
}

/// The private MCP instance a delegated agent uses: the same tools as the
/// user-facing local API (`tools`), behind `bridge`, on a free loopback
/// port with a fresh random token. Never shown in the UI; the host stops
/// it (`LocalServer::stop`) when no CLI provider is active any more.
pub async fn start_private_mcp(
    tools: cs_server::Tools,
    bridge: Arc<TurnBridge>,
) -> Result<(cs_server::LocalServer, McpAccess), String> {
    let token = cs_server::generate_token().map_err(|e| e.to_string())?;
    let handler = cs_server::HookedTools::new(tools, bridge);
    let server = cs_server::start_with(handler, 0, cs_server::TokenCell::new(token.clone()))
        .await
        .map_err(|e| e.to_string())?;
    let url = server.mcp_url();
    Ok((server, McpAccess { url, token }))
}
