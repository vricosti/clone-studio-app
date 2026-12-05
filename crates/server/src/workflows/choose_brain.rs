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

//! Trusted model cards. Spoken ordinals and clicks use the same displayed order.
//!
//! The setup mode (first run) also installs a vendor's program: a program
//! that is missing, or found but unusable (too old, or it does not run),
//! leads to a trusted question, "let Clone Studio install it?", showing the
//! exact command. *Yes* (a click on the trusted confirm, its box ticked)
//! runs the guarded installation; *No* shows the commands to run by hand
//! for each OS, with Copy buttons, a terminal, the vendor's page and "Done,
//! check". No branch ends the workflow without a step saying why and what
//! to do next.
use super::params::{Param, Source, Ty};
use super::{Ctx, Expect, Field, Input, Next, Opt, Step, Workflow, WorkflowDef};
use crate::brains::{
    self, BrainChoice, BrainsHost, BrainsReport, CliCheck, CliInstall, CliInstallPlan, CliPresence,
    CliSignIn, CliSignInView, CliSignInWay, CliStale, CliTerminalColor, CliTerminalInput,
    CliTerminalRun, CliTerminalView, SwitchOrigin, Target,
};
use crate::stage::protocol::Node;
use async_trait::async_trait;
use cs_lang::lex::choose_brain as w;
use cs_lang::mt;
use cs_lang::{Lang, tr};
use serde_json::{Map, Value, json};
use std::sync::Arc;

pub struct Def {
    pub brains: Arc<dyn BrainsHost>,
}

/// What the choice takes, declared: the provider whose models to show
/// (named in the request, read in code from the lexicon of provider
/// names), a model of it, and the reasoning effort (a level the model
/// declares; its words are the lexicon's). The model and the effort are
/// asked by the setup's own steps, each preselected on the provider's
/// default: none is required, so a user who says nothing is never held.
static PARAMS: &[Param] = &[
    Param::new("provider", Ty::Provider, "brain").from(&[Source::Request, Source::Args]),
    Param::new("model", Ty::Choice, "setup-model"),
    Param::new("effort", Ty::Effort, "setup-model").from(&[Source::Request, Source::Args]),
];

const PAGE_SIZE: usize = 24;

/// How often a running sign-in is read.
const SIGN_IN_POLL: std::time::Duration = std::time::Duration::from_millis(300);
/// How long a sign-in just started may take to show its link (20 s): a
/// program that shows nothing by then is not one the host can read.
const SIGN_IN_SHOWS_POLLS: u32 = 66;
/// How long "Done, check" waits for the program to end by itself (6 s)
/// before reading the signed-in state anyway.
const SIGN_IN_ENDS_POLLS: u32 = 20;

/// How long the program's own sign-in screen may take to show something
/// readable: past it, the vendor's methods from the table are listed.
const TERMINAL_SHOWS: std::time::Duration = std::time::Duration::from_secs(8);
/// The pause before the mirrored screen is read again: at most about
/// three updates of the step a second, however fast the program draws.
const TERMINAL_REFRESH: std::time::Duration = std::time::Duration::from_millis(300);
/// The longest single wait for a change of the mirrored screen.
const TERMINAL_WATCH: std::time::Duration = std::time::Duration::from_secs(5);
/// How long the screen is given to react to a key before the step is
/// shown again (the watch shows what comes later).
const TERMINAL_REACTS: std::time::Duration = std::time::Duration::from_millis(120);
/// How often the vendor's own status command is asked whether the
/// program is signed in while its sign-in screen is shown: the screen is
/// closed as soon as it is, so the user never types into the program's
/// own interface.
const TERMINAL_STATUS_EVERY: std::time::Duration = std::time::Duration::from_secs(4);
/// The pieces of a link's cells the terminal block takes.
const TERMINAL_LINK_ROWS: usize = 8;
/// The stage's terminal block takes this much: a host's view is cropped
/// to it whatever the host did.
const TERMINAL_ROWS: usize = 40;
const TERMINAL_COLS: usize = 160;
/// The rows of its history (what scrolled off the top) the block takes.
const TERMINAL_HISTORY: usize = 500;

/// The status poll of a mirrored sign-in screen.
struct TermPoll {
    /// The vendor's status command said "signed in".
    signed_in: std::sync::atomic::AtomicBool,
    /// One is being asked: never two at once.
    asking: std::sync::atomic::AtomicBool,
    asked: std::sync::Mutex<tokio::time::Instant>,
    /// Wakes the step's watch when `signed_in` is set.
    woke: tokio::sync::Notify,
}

type TermStatus = Arc<TermPoll>;

fn new_term_status() -> TermStatus {
    Arc::new(TermPoll {
        signed_in: std::sync::atomic::AtomicBool::new(false),
        asking: std::sync::atomic::AtomicBool::new(false),
        asked: std::sync::Mutex::new(tokio::time::Instant::now()),
        woke: tokio::sync::Notify::new(),
    })
}

/// Where the first-run setup of one provider is.
#[derive(Debug, Clone, PartialEq)]
enum Setup {
    /// The provider cards.
    Idle,
    /// Is its program installed and usable?
    Checking(BrainChoice),
    /// The install command shown: "let Clone Studio install it?", waiting
    /// for the trusted confirm (yes) or its decline (no: [`Setup::Manual`]).
    Confirm(BrainChoice, Box<CliInstall>),
    /// Running the confirmed install; `Option<String>` is the chosen method
    /// name (`None` for the primary plan, `Some("Homebrew")` for the macOS
    /// Homebrew alternative).
    Installing(BrainChoice, Box<CliInstall>, Option<String>),
    /// The commands to run by hand, then "Done, check".
    Manual(BrainChoice, Box<CliInstall>),
    CheckManual(BrainChoice, Box<CliInstall>),
    /// Installed but not signed in, and its own screen cannot be shown:
    /// the one way there is, a terminal with its command, or check again.
    SignIn(BrainChoice, CliSignIn),
    /// As above, for a program that offers several sign-in methods: which
    /// one, a terminal with its command, or check again.
    Methods(BrainChoice, CliSignIn),
    /// The host starts the program's own sign-in and waits for what it
    /// shows (a link, a code, a prompt).
    /// The `String` is the method started, an id of the host's.
    StartSignIn(BrainChoice, CliSignIn, String),
    /// The program's sign-in runs: its link, its one-time code, the field
    /// for the code its page gives, then "Done, check".
    SigningIn(BrainChoice, CliSignIn),
    CheckSignIn(BrainChoice),
    /// The host starts the program's own sign-in screen in a
    /// pseudo-terminal and waits for it to show something: where a
    /// signed-out program leads when the host can show its screen.
    StartTerminal(BrainChoice, CliSignIn),
    /// The program's own screen, mirrored, with its controls (the view
    /// shown is [`Chooser::term`]).
    Terminal(BrainChoice, CliSignIn),
    /// A text went to the program: the step comes back, its field empty.
    CheckTerminal(BrainChoice, CliSignIn),
    /// The folded "Other options": API keys and the local model.
    Others,
    /// Set up on its recommended model: keep it or pick another, with the
    /// reasoning effort of a model that declares levels. Holds the
    /// provider, the model in use, its level in use and the result to
    /// finish with.
    Model(String, String, Option<String>, Value),
}

/// The id of the list's effort control (`act-<name>`: its change is the
/// action `<name>-<level>`).
const EFFORT_CONTROL: &str = "act-effort";
const EFFORT_ACTION: &str = "effort-";

/// The options of an effort control: `levels`, lowest first as the model
/// declares them, each with its word and, as its description, the line
/// shown while it is the level chosen.
fn effort_options(lang: Lang, levels: &[String]) -> Vec<Opt> {
    levels
        .iter()
        .map(|e| {
            let opt = Opt::new(
                &crate::stage::scene::option_key(e),
                brains::effort_label(lang, e),
            );
            match brains::effort_hint(lang, e) {
                Some(h) => opt.describe(h),
                None => opt,
            }
        })
        .collect()
}

/// The effort control of the list: the levels of the model in use.
fn effort_control(lang: Lang, model: &str, levels: &[String], value: Option<&str>) -> Node {
    let mut node = Node::trusted(EFFORT_CONTROL, "input")
        .prop("kind", "steps")
        .prop(
            "label",
            format!("{} · {model}", tr!(lang, choose_brain::EFFORT))
                .chars()
                .take(200)
                .collect::<String>(),
        )
        .prop(
            "options",
            super::options_json(&effort_options(lang, levels)),
        );
    if let Some(v) = value {
        node = node.prop("value", crate::stage::scene::option_key(v));
    }
    node
}

/// The ids of the two choices every sign-in step without the program's
/// own screen ends with.
const OPEN_TERMINAL: &str = "open-terminal";
const CHECK: &str = "check";

/// A colour of a mirrored run as the terminal block takes it: one of its
/// sixteen (a number), or `#rrggbb`. A named colour out of range is none.
fn colour_json(c: CliTerminalColor) -> Option<Value> {
    match c {
        CliTerminalColor::Ansi(n) => (n < 16).then(|| json!(n)),
        CliTerminalColor::Rgb(r, g, b) => Some(json!(format!("#{r:02x}{g:02x}{b:02x}"))),
    }
}

/// How the rows of a mirrored screen are drawn, as the terminal block's
/// `styles`: one list of runs per row of `lines`, each run cut to what is
/// left of its row (a host's view is bounded here whatever the host did).
/// Lengths, colours and flags only: nothing of it is text.
fn styles_json(styles: &[Vec<CliTerminalRun>], lines: &[String]) -> Value {
    let row = |i: usize, line: &String| -> Value {
        let mut left = line.chars().count();
        let mut out = Vec::new();
        for run in styles.get(i).map_or(&[][..], Vec::as_slice) {
            let len = usize::from(run.len).min(left);
            if len == 0 {
                break;
            }
            left -= len;
            let mut o = Map::new();
            o.insert("len".into(), json!(len));
            for (key, colour) in [("fg", run.fg), ("bg", run.bg)] {
                if let Some(c) = colour.and_then(colour_json) {
                    o.insert(key.into(), c);
                }
            }
            for (key, on) in [
                ("bold", run.bold),
                ("dim", run.dim),
                ("italic", run.italic),
                ("underline", run.underline),
                ("inverse", run.inverse),
            ] {
                if on {
                    o.insert(key.into(), true.into());
                }
            }
            out.push(Value::Object(o));
        }
        // The plain end of a row needs no run.
        while out
            .last()
            .is_some_and(|o| o.as_object().is_some_and(|o| o.len() == 1))
        {
            out.pop();
        }
        Value::Array(out)
    };
    Value::Array(lines.iter().enumerate().map(|(i, l)| row(i, l)).collect())
}

/// The card that unfolds the options other than the vendors' programs.
const OTHERS: &str = "others";

/// The setup's vendor programs: (provider, card label, the program
/// installed, as the card says it). Also read by [`crate::brains::lines`].
/// Their icon is [`crate::brains::icon`]'s.
pub(crate) const CLIS: [(&str, &str, &str); 6] = [
    ("claude-cli", "Claude", "Claude Code"),
    ("codex-cli", "ChatGPT", "Codex"),
    ("agy-cli", "Antigravity", "Antigravity CLI"),
    ("opencode-cli", "opencode", "opencode"),
    ("grok-cli", "Grok", "Grok CLI"),
    ("copilot-cli", "GitHub Copilot", "GitHub Copilot CLI"),
];

/// "~/.nvm/versions/node/v20.19.5/bin": the folder of `path`, the home
/// folder written `~`.
fn folder(path: &str) -> String {
    let dir = std::path::Path::new(path)
        .parent()
        .map_or_else(|| path.to_string(), |d| d.display().to_string());
    // Windows: the profile folder is USERPROFILE (HOME is a Unix shell's),
    // and names are compared without case, as the file system does.
    let home = if cfg!(windows) {
        std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME"))
    } else {
        std::env::var("HOME")
    };
    match home {
        Ok(home)
            if !home.is_empty()
                && dir.len() >= home.len()
                && dir.is_char_boundary(home.len())
                && (dir.starts_with(&home)
                    || (cfg!(windows) && dir[..home.len()].eq_ignore_ascii_case(&home))) =>
        {
            format!("~{}", &dir[home.len()..])
        }
        _ => dir,
    }
}

/// What was found and why it cannot be used, in one sentence.
fn stale_sentence(lang: Lang, tool: &str, s: &CliStale) -> String {
    let dir = folder(&s.path);
    let at = match &s.version {
        Some(v) => tr!(
            lang,
            choose_brain::stale::VERSION_IN,
            version = v,
            dir = dir
        ),
        None => tr!(lang, choose_brain::stale::IN, dir = dir),
    };
    match (&s.minimum, s.broken) {
        (Some(_), true) => tr!(lang, choose_brain::stale::OLD_BROKEN, tool = tool, at = at),
        (Some(min), false) => tr!(
            lang,
            choose_brain::stale::OLD,
            tool = tool,
            at = at,
            min = min
        ),
        (None, _) => tr!(lang, choose_brain::stale::BROKEN, tool = tool, at = at),
    }
}

/// A setup card's second line: the program it installs, and its state.
fn cli_card_text(lang: Lang, tool: &str, presence: Option<&CliPresence>) -> String {
    let state = match presence {
        Some(CliPresence::Usable) => tr!(lang, choose_brain::INSTALLED_ON_THIS_COMPUTER),
        Some(CliPresence::NeedsSignIn) => tr!(lang, choose_brain::INSTALLED_SIGN_IN_NEEDED),
        Some(CliPresence::Unusable(s)) => format!(
            "{} {}",
            stale_sentence(lang, tool, s),
            tr!(lang, choose_brain::CLONE_STUDIO_CAN_INSTALL_THE)
        ),
        Some(CliPresence::Missing) | None => {
            tr!(lang, choose_brain::NOT_INSTALLED_CLONE_STUDIO_CAN)
        }
    };
    format!(
        "{tool} ({}) · {state}",
        tr!(lang, choose_brain::COMMAND_LINE_TOOL)
    )
}

/// The install method as the user reads it.
fn method_name(lang: Lang, method: &str) -> String {
    match method {
        "official install script" => tr!(lang, choose_brain::OFFICIAL_SCRIPT),
        m => m.to_string(),
    }
}

/// "9,5 Go" / "9.5 GB".
fn gigabytes(bytes: u64, lang: Lang) -> String {
    tr!(
        lang,
        choose_brain::GIGABYTES,
        size = cs_lang::decimal(lang, bytes as f64 / 1e9, 1)
    )
}

/// The setup's other options: each provider used with an API key, then the
/// local model with the memory it needs and whether it fits here.
fn other_options(report: &BrainsReport, lang: Lang) -> Vec<Opt> {
    let mut out = Vec::new();
    for id in ["anthropic", "openai", "google", "custom"] {
        let Some(b) = report.get(id) else {
            continue;
        };
        let state = if b.ready() {
            tr!(lang, choose_brain::READY)
        } else {
            b.user_must.clone().unwrap_or_else(|| b.state.clone())
        };
        out.push(
            Opt::new(id, b.name.clone())
                .icon(brains::icon(id))
                .describe(format!(
                    "{} · {state}",
                    tr!(lang, choose_brain::API_KEY_BILLED_PER_USE)
                )),
        );
    }
    let mut desc = vec![tr!(lang, choose_brain::ON_THIS_COMPUTER)];
    let model = report.get("local").and_then(|b| {
        b.models
            .iter()
            .find(|m| m.recommended)
            .or_else(|| b.models.iter().find(|m| m.current))
            .or_else(|| b.models.first())
    });
    if let Some(m) = model {
        desc.push(
            m.name
                .clone()
                .unwrap_or_else(|| brains::spoken_model(&m.id)),
        );
        if let Some(bytes) = m.memory_bytes {
            desc.push(tr!(
                lang,
                choose_brain::OF_MEMORY,
                size = gigabytes(bytes, lang)
            ));
        }
        match m.fit.as_deref() {
            Some("fits") => desc.push(tr!(lang, choose_brain::FITS_IN_MEMORY_HERE)),
            Some("tight") => desc.push(tr!(lang, choose_brain::TIGHT_IN_MEMORY_HERE)),
            Some("does_not_fit") => desc.push(tr!(lang, choose_brain::DOES_NOT_FIT_IN_MEMORY)),
            _ => {}
        }
    }
    out.push(
        Opt::new("local", tr!(lang, choose_brain::LOCAL_LLM))
            .icon(brains::icon("local"))
            .describe(desc.join(" · ")),
    );
    out
}

struct Chooser {
    setup: bool,
    setup_state: Setup,
    /// The provider cards' step, to come back to.
    list_step: Option<Step>,
    /// Said once the brain is ready (where the program was installed).
    installed_note: Option<String>,
    cards: Vec<Opt>,
    offset: usize,
    lang: Lang,
    host: Arc<dyn BrainsHost>,
    report: BrainsReport,
    choices: Vec<BrainChoice>,
    step: Step,
    result: Option<Next>,
    /// The mirrored screen as last shown ([`Setup::Terminal`]). Another
    /// program's data: on the step's terminal block only.
    term: Option<CliTerminalView>,
    /// The status poll of the mirrored screen: it said "signed in", and
    /// when it was last asked.
    term_status: TermStatus,
    /// The program's own screen could not be shown in this run: its
    /// sign-in goes by the vendor's methods from the table.
    no_terminal: bool,
    /// The effort level asked with the start (the `effort` parameter):
    /// preselected at the setup's model step.
    wanted_effort: Option<String>,
    /// The list's effort control: the brain in use (provider and model),
    /// the model's name and its levels.
    list_effort: Option<(BrainChoice, String, Vec<String>)>,
}

impl Chooser {
    #[cfg(test)]
    fn new(host: Arc<dyn BrainsHost>, report: BrainsReport, lang: Lang, setup: bool) -> Self {
        Self::with_installed(host, report, lang, setup, &[], None)
    }

    /// `only`: the one provider whose models are asked for (the `provider`
    /// parameter); the list then shows its section alone.
    fn with_installed(
        host: Arc<dyn BrainsHost>,
        report: BrainsReport,
        lang: Lang,
        setup: bool,
        clis: &[(String, CliPresence)],
        only: Option<&str>,
    ) -> Self {
        let mut options = Vec::new();
        let mut choices = Vec::new();
        if setup {
            let title = tr!(lang, choose_brain::WHICH_PROVIDER_WOULD_YOU_LIKE);
            let presence = |id: &str| clis.iter().find(|(p, _)| p == id).map(|(_, s)| s);
            // Installed only when it can be used (or signed in to): a copy
            // that is too old or does not run is not "installed".
            let installed = |id: &str| {
                matches!(
                    presence(id),
                    Some(CliPresence::Usable | CliPresence::NeedsSignIn)
                )
            };
            // The vendors' programs on the user's own subscription come
            // first, those already on this computer on top (a stable sort
            // keeps the order otherwise).
            let mut list = CLIS;
            list.sort_by_key(|(id, ..)| !installed(id));
            // The one in use (a replay of the first run) before them all.
            let in_use = report.current().map(|b| b.provider.clone());
            let list = crate::current::ordered(
                list.to_vec(),
                &[(crate::current::Role::InUse, &|(id, ..): &(
                    &str,
                    &str,
                    &str,
                )| {
                    in_use.as_deref() == Some(*id) && installed(id)
                })],
            );
            for (id, label, tool) in list {
                options.push(
                    Opt::new(id, label)
                        .icon(brains::icon(id))
                        .describe(cli_card_text(lang, tool, presence(id))),
                );
                choices.push(BrainChoice {
                    provider: id.into(),
                    model: None,
                    effort: None,
                });
            }
            // The rest is folded under one card: API keys and the local model.
            let others = other_options(&report, lang);
            options.push(
                Opt::new(OTHERS, tr!(lang, choose_brain::OTHER_OPTIONS))
                    .icon("plus")
                    .describe(tr!(lang, choose_brain::A_PROVIDER_S_API_KEY)),
            );
            let mut step = Step::new(
                "setup-provider",
                title.clone(),
                title,
                Expect::Choice {
                    options: options.clone(),
                },
            );
            // The setup's first screen: nothing is behind it, so it offers
            // no Back (which also keeps the stage's back arrow off).
            step.can_back = false;
            let mut cards = options;
            for o in others {
                choices.push(BrainChoice {
                    provider: o.id.clone(),
                    model: None,
                    effort: None,
                });
                cards.push(o);
            }
            return Self {
                list_step: Some(step.clone()),
                setup,
                setup_state: Setup::Idle,
                installed_note: None,
                host,
                report,
                choices,
                step,
                result: None,
                term: None,
                term_status: new_term_status(),
                no_terminal: false,
                wanted_effort: None,
                list_effort: None,
                cards,
                offset: 0,
                lang,
            };
        }
        // One section per provider, its models under it: the provider in
        // use first, and in each its model in use first (`crate::current`,
        // the grouped rule); spoken ordinals count in this order.
        let shown = report.clone().current_first();
        let only = only.filter(|id| shown.get(id).is_some());
        let mut groups = Vec::new();
        let mut list_effort = None;
        let mut body = Vec::new();
        for b in shown
            .brains
            .iter()
            .filter(|b| only.is_none_or(|id| id == b.provider))
        {
            // The provider's state, once, on its heading. A program whose
            // models were never listed says so: they come with its setup.
            let ready = tr!(lang, choose_brain::READY);
            let mut state = b.user_must.clone().unwrap_or(ready);
            if b.provider.ends_with("-cli") && b.models_from == "configured" {
                state = format!(
                    "{state} · {}",
                    tr!(lang, choose_brain::MODELS_NOT_KNOWN_YET)
                );
            }
            groups.push(super::OptGroup {
                id: b.provider.chars().take(40).collect(),
                title: b.name.chars().take(120).collect(),
                icon: Some(brains::icon(&b.provider)),
                meta: Some(state.chars().take(200).collect()),
                current: b.current && b.ready(),
            });
            // Show an unconfigured provider once, with its remedy. Configured
            // providers show every cached model.
            let mut models: Vec<_> = b.models.iter().map(Some).collect();
            if b.model.is_empty() && b.ready() && !models.is_empty() {
                models.insert(0, None);
            }
            if models.is_empty() || (!b.ready() && b.provider != "local") {
                models = vec![None];
            }
            for m in models {
                let model = m.map(|m| m.id.as_str()).unwrap_or(&b.model);
                let name = m
                    .and_then(|m| m.name.clone())
                    .unwrap_or_else(|| brains::spoken_model(model));
                // The model's name alone: its provider is the heading. A
                // provider without a model of its own offers itself (a
                // program on its default model, one still to set up).
                let label = if !name.is_empty() {
                    name
                } else if b.ready() && b.provider.ends_with("-cli") {
                    tr!(lang, choose_brain::DEFAULT_MODEL)
                } else {
                    tr!(lang, choose_brain::USE_PROVIDER, name = b.name)
                };
                // What is the model's own: a local model's download size,
                // as in Settings, and why it cannot be chosen now.
                let mut facts = Vec::new();
                if let Some(bytes) = m.and_then(|m| m.disk_bytes) {
                    facts.push(gigabytes(bytes, lang));
                }
                if let Some(why) = m.and_then(|m| m.unavailable.as_deref()) {
                    facts.push(why.to_owned());
                }
                let current = b.current && b.ready() && model == b.model;
                let mut opt = Opt::new(
                    &format!("brain{}", choices.len()),
                    label.chars().take(120).collect::<String>(),
                )
                .group(b.provider.chars().take(40).collect::<String>())
                // Said with its provider: a model's name may be another
                // provider's too.
                .aliases(&[&format!("{} {label}", b.name)]);
                if !facts.is_empty() {
                    opt = opt.describe(facts.join(" · "));
                }
                if current {
                    opt = opt.current(crate::current::Role::InUse);
                }
                // The one in use shows its level; its control is above the
                // list when the model has several.
                let level = b
                    .effort
                    .as_deref()
                    .filter(|e| current && m.is_some_and(|m| m.efforts.iter().any(|l| l == e)));
                if let Some(m) = m.filter(|m| current && m.efforts.len() > 1) {
                    body = vec![effort_control(lang, &label, &m.efforts, level)];
                    list_effort = Some((
                        BrainChoice {
                            provider: b.provider.clone(),
                            model: Some(m.id.clone()),
                            effort: None,
                        },
                        label.clone(),
                        m.efforts.clone(),
                    ));
                }
                let marks: Vec<String> = level
                    .map(|e| brains::effort_label(lang, e))
                    .into_iter()
                    .chain(
                        m.is_some_and(|m| m.recommended)
                            .then(|| tr!(lang, choose_brain::RECOMMENDED_FOR_CONVERSATION)),
                    )
                    .collect();
                if !marks.is_empty() {
                    opt = opt.badge(marks.join(" · ").chars().take(40).collect::<String>());
                }
                options.push(opt);
                choices.push(BrainChoice {
                    provider: b.provider.clone(),
                    model: m.map(|m| m.id.clone()),
                    effort: None,
                });
            }
        }
        let title = match only.and_then(|id| shown.get(id)) {
            Some(b) => tr!(lang, choose_brain::PROVIDER_MODELS, name = b.name),
            None => tr!(lang, choose_brain::ASSISTANT_BRAINS),
        };
        let mut step = Step::new(
            "brain",
            title,
            brains::current_line(lang, &report),
            Expect::Choice { options: vec![] },
        );
        step.groups = groups;
        step.body = body;
        let mut chooser = Self {
            setup,
            setup_state: Setup::Idle,
            list_step: None,
            installed_note: None,
            host,
            report,
            choices,
            step,
            result: None,
            term: None,
            term_status: new_term_status(),
            no_terminal: false,
            wanted_effort: None,
            list_effort,
            cards: options,
            offset: 0,
            lang,
        };
        chooser.show_page();
        chooser
    }

    fn show_page(&mut self) {
        let mut options: Vec<_> = self
            .cards
            .iter()
            .skip(self.offset)
            .take(PAGE_SIZE)
            .cloned()
            .collect();
        if self.offset > 0 {
            options.push(Opt::new("prev", tr!(self.lang, choose_brain::PREVIOUS)));
        }
        if self.offset + PAGE_SIZE < self.cards.len() {
            options.push(Opt::new("next", tr!(self.lang, choose_brain::NEXT)));
        }
        self.step.can_back = self.offset > 0;
        self.step.expects = Expect::Choice { options };
    }

    fn begin_setup(&mut self, choice: BrainChoice) -> Result<Next, String> {
        let card = self
            .cards
            .iter()
            .find(|c| c.id == choice.provider)
            .ok_or("Unknown provider.")?;
        // A sign-in left for another provider (named aloud) ends here.
        if matches!(self.setup_state, Setup::SigningIn(..) | Setup::Terminal(..)) {
            self.host.sign_in_stop();
            self.term = None;
            // Its screen and controls go with it.
            self.step.body.clear();
            self.step.after.clear();
        }
        self.step.notice = None;
        self.step.expects = Expect::Progress {
            label: tr!(self.lang, choose_brain::SETTING_UP, name = card.label),
        };
        self.setup_state = Setup::Checking(choice);
        Ok(Next::Show)
    }

    fn card_label(&self, choice: &BrainChoice) -> String {
        self.cards
            .iter()
            .find(|c| c.id == choice.provider)
            .map_or_else(|| choice.provider.clone(), |c| c.label.clone())
    }

    /// Back to the provider cards, with `notice`.
    fn show_list(&mut self, notice: Option<String>) -> Next {
        self.setup_state = Setup::Idle;
        if let Some(step) = &self.list_step {
            self.step = step.clone();
        }
        self.step.notice = notice;
        Next::Show
    }

    fn working(&mut self, label: String, state: Setup) -> Next {
        self.step.notice = None;
        self.step.body.clear();
        self.step.after.clear();
        self.step.cancellable = false;
        self.step.expects = Expect::Progress { label };
        self.setup_state = state;
        Next::Show
    }

    /// "Let Clone Studio install it?": the exact command and the official
    /// URL, on the trusted confirm. Its box ticked and "Yes, install"
    /// clicked is the only way to the installation; "No" is a decline that
    /// leads to the manual commands, not the end of the workflow.
    fn confirm_step(&self, install: &CliInstall, plan: &CliInstallPlan) -> Step {
        let lang = self.lang;
        let name = &install.name;
        let question = tr!(lang, choose_brain::WOULD_YOU_LIKE_CLONE_STUDIO, name = name);
        let say = match &install.stale {
            Some(s) => format!(
                "{} {}",
                stale_sentence(lang, name, s),
                tr!(lang, choose_brain::INSTALL_CURRENT)
            ),
            None => {
                tr!(lang, choose_brain::IS_NOT_INSTALLED_ON_THIS, name = name)
            }
        };
        let (confirm_label, alt_label) = match &install.alt_plan {
            Some(alt) if alt.method == "Homebrew" => (
                tr!(lang, choose_brain::YES_INSTALL_STANDARD),
                Some(tr!(lang, choose_brain::YES_INSTALL_HOMEBREW)),
            ),
            Some(alt) => (
                tr!(lang, choose_brain::YES_INSTALL_STANDARD),
                Some(method_name(lang, &alt.method)),
            ),
            None => (tr!(lang, choose_brain::YES_INSTALL), None),
        };
        let mut step = Step::new(
            "install-cli",
            format!("{} {name}", tr!(lang, choose_brain::INSTALL)),
            say,
            Expect::Confirm {
                title: question,
                check: tr!(lang, choose_brain::I_HAVE_READ_THE_COMMAND),
                confirm: confirm_label,
                cancel: tr!(lang, choose_brain::NO_I_WILL_DO_IT),
                decline: true,
                alt: alt_label,
            },
        );
        step.can_back = true;
        step.notice = install
            .stale
            .as_ref()
            .map(|s| stale_sentence(lang, name, s));
        let text = |id: &str, s: String| Node::trusted(id, "text").prop("text", s);
        let mono = |id: &str, s: &str| {
            Node::trusted(id, "text")
                .prop("text", s.to_string())
                .prop("mono", true)
        };
        step.body.push(text(
            "install-method",
            format!(
                "{} {}",
                tr!(lang, choose_brain::METHOD),
                method_name(lang, &plan.method)
            ),
        ));
        if let Some(url) = &plan.download {
            step.body.push(text(
                "install-download-label",
                tr!(lang, choose_brain::DOWNLOADED_FIRST_FROM_THE_OFFICIAL),
            ));
            step.body.push(mono("install-download", url));
        }
        step.body.push(text(
            "install-command-label",
            tr!(lang, choose_brain::THEN_RUN),
        ));
        step.body.push(mono("install-command", &plan.command));
        if let Some(alt) = &install.alt_plan {
            step.body.push(text(
                "install-alt-label",
                tr!(
                    lang,
                    choose_brain::OR_WITH_METHOD,
                    method = method_name(lang, &alt.method)
                ),
            ));
            step.body.push(mono("install-alt-command", &alt.command));
        }
        if !plan.skipped.is_empty() {
            step.body.push(
                text(
                    "install-skipped",
                    format!(
                        "{} {}",
                        tr!(lang, choose_brain::NOT_USED),
                        plan.skipped.join("; ")
                    ),
                )
                .prop("tone", "muted"),
            );
        }
        step.body.push(
            text(
                "install-notes",
                format!(
                    "{} {}",
                    tr!(lang, choose_brain::NO_SUDO_FOR_YOUR_ACCOUNT),
                    plan.docs
                ),
            )
            .prop("tone", "muted"),
        );
        step
    }

    /// "Install it yourself": every OS's commands from the vendor's table
    /// (this computer's first), each with Copy, then the sign-in command;
    /// a terminal, the vendor's page, and "Done, check".
    fn manual_step(&self, install: &CliInstall, notice: Option<String>) -> Step {
        let lang = self.lang;
        let name = &install.name;
        let m = &install.manual;
        let say = match &m.sign_in {
            Some(cmd) => tr!(
                lang,
                choose_brain::MANUAL_SAY_SIGN_IN,
                name = name,
                cmd = cmd
            ),
            None => tr!(lang, choose_brain::MANUAL_SAY, name = name),
        };
        let mut options = vec![
            Opt::new("check", tr!(lang, choose_brain::DONE_CHECK)).said(lang, w::CHECK),
            Opt::new("open-terminal", tr!(lang, choose_brain::OPEN_A_TERMINAL))
                .said(lang, w::TERMINAL),
            Opt::new("open-docs", tr!(lang, choose_brain::OPEN_THE_INSTALL_PAGE)),
        ];
        if install.plan.is_ok() {
            options.push(Opt::new(
                "install",
                tr!(lang, choose_brain::LET_CLONE_STUDIO_INSTALL_IT),
            ));
        }
        let mut step = Step::new(
            "install-manual",
            tr!(lang, choose_brain::INSTALL_YOURSELF, name = name),
            say,
            Expect::Choice { options },
        );
        step.can_back = true;
        // Its check can lead to the program's own sign-in screen.
        step.by_user = true;
        step.notice = notice;
        let text = |id: String, s: String| Node::trusted(&id, "text").prop("text", s);
        let command = |id: String, s: &str| {
            Node::trusted(&id, "text")
                .prop("text", s.to_string())
                .prop("mono", true)
                .prop("copy", true)
        };
        step.body.push(text(
            "manual-intro".into(),
            tr!(lang, choose_brain::RUN_ONE_OF_THESE_COMMANDS),
        ));
        for (i, sys) in m.systems.iter().enumerate() {
            let os = if sys.this_computer {
                format!("{} ({})", sys.os, tr!(lang, choose_brain::THIS_COMPUTER))
            } else {
                sys.os.clone()
            };
            step.body.push(
                Node::trusted(format!("manual-os-{i}"), "heading")
                    .prop("text", os)
                    .prop("level", 3),
            );
            for (j, (method, line)) in sys.commands.iter().enumerate() {
                step.body.push(
                    text(format!("manual-{i}-{j}-method"), method_name(lang, method))
                        .prop("tone", "muted")
                        .prop("size", "sm"),
                );
                step.body.push(command(format!("manual-{i}-{j}"), line));
            }
        }
        if let Some(cmd) = &m.sign_in {
            step.body.push(text(
                "manual-sign-in-label".into(),
                tr!(lang, choose_brain::THEN_SIGN_IN_TO_YOUR),
            ));
            step.body.push(command("manual-sign-in".into(), cmd));
        }
        if let Some(cmd) = install.stale.as_ref().and_then(|s| s.uninstall.as_ref()) {
            step.body.push(text(
                "manual-uninstall-label".into(),
                tr!(lang, choose_brain::TO_REMOVE_THE_OLD_VERSION),
            ));
            step.body.push(command("manual-uninstall".into(), cmd));
        }
        step.body.push(
            text(
                "manual-docs".into(),
                format!("{} {}", tr!(lang, choose_brain::INSTALL_PAGE), m.docs),
            )
            .prop("tone", "muted"),
        );
        step
    }

    /// Why the program still cannot be used, after "Done, check" or an
    /// installation.
    fn still_missing(&self, install: &CliInstall) -> String {
        let lang = self.lang;
        match &install.stale {
            Some(s) => stale_sentence(lang, &install.name, s),
            None => {
                tr!(lang, choose_brain::STILL_MISSING, name = install.name)
            }
        }
    }

    fn show_manual(
        &mut self,
        choice: BrainChoice,
        install: Box<CliInstall>,
        notice: Option<String>,
    ) -> Next {
        self.step = self.manual_step(&install, notice);
        self.setup_state = Setup::Manual(choice, install);
        Next::Show
    }

    /// The program's own sign-in screen is the way: the host can show it
    /// and it did not fail in this run.
    fn mirrors(&self, s: &CliSignIn) -> bool {
        s.terminal && !self.no_terminal
    }

    /// Where a signed-out program leads: its own sign-in screen, started
    /// at once, when the host can show it (no step in between: the pick of
    /// the provider is the user's click or words, and every way here goes
    /// through one, see [`Step::by_user`] and [`Workflow::model_fills`]);
    /// else the vendor's methods when its program offers several, else the
    /// one way there is, both with a terminal on its command.
    fn show_sign_in(&mut self, choice: BrainChoice, s: CliSignIn, notice: Option<String>) -> Next {
        self.term = None;
        self.term_status = new_term_status();
        if self.mirrors(&s) {
            // The terminal's window at once, at the place and size it will
            // have, with why nothing is in it yet: the program's start and
            // its first screen take seconds.
            let label = tr!(self.lang, choose_brain::SIGN_IN_STARTING, name = s.name);
            self.step = self.starting_step(&s, label);
            self.setup_state = Setup::StartTerminal(choice, s);
            return Next::Show;
        }
        if s.methods.len() > 1 {
            self.step = self.methods_step(&s, notice);
            self.setup_state = Setup::Methods(choice, s);
        } else {
            self.step = self.sign_in_step(&s, notice);
            self.setup_state = Setup::SignIn(choice, s);
        }
        Next::Show
    }

    /// The methods the vendor's own program offers, in its order and with
    /// its words (the host's table, never the program's live output),
    /// then a terminal on its sign-in command (shown, with Copy) and
    /// "Done, check": the step of a program whose own screen cannot be
    /// shown.
    fn methods_step(&self, s: &CliSignIn, notice: Option<String>) -> Step {
        let lang = self.lang;
        let mut options: Vec<Opt> = s
            .methods
            .iter()
            .map(|m| {
                let o = Opt::new(&m.id, m.label.clone());
                match m.way.clone() {
                    CliSignInWay::Terminal(command) => o.describe(command.clone()),
                    CliSignInWay::Here | CliSignInWay::Settings => o,
                }
            })
            .collect();
        // A method of the host's table keeps its id: ours are not added
        // over one.
        let free = |id: &str| !s.methods.iter().any(|m| m.id == id);
        if free(OPEN_TERMINAL) {
            options.push(
                Opt::new(OPEN_TERMINAL, tr!(lang, choose_brain::OPEN_A_TERMINAL))
                    .describe(s.command.clone())
                    .said(lang, w::TERMINAL),
            );
        }
        if free(CHECK) {
            options.push(Opt::new(CHECK, tr!(lang, choose_brain::DONE_CHECK)).said(lang, w::CHECK));
        }
        let mut step = Step::new(
            "sign-in-method",
            format!("{} {}", tr!(lang, choose_brain::SIGN_IN_TO), s.name),
            tr!(lang, choose_brain::SIGN_IN_METHOD_SAY, name = s.name),
            Expect::Choice { options },
        );
        step.can_back = true;
        // A method the host runs starts its program on the pick.
        step.by_user = true;
        step.body.push(
            Node::trusted("sign-in-command", "text")
                .prop("text", s.command.clone())
                .prop("mono", true)
                .prop("copy", true),
        );
        step.body.push(
            Node::trusted("sign-in-note", "text")
                .prop("text", tr!(lang, choose_brain::SIGN_IN_HAPPENS_IN_THE))
                .prop("tone", "muted"),
        );
        step.notice = notice;
        step
    }

    /// The method picked on [`Self::methods_step`]: the host's sign-in
    /// starts at once (the pick is the user's click), a terminal method
    /// shows its command, a key leads to the app's settings.
    fn pick_method(&mut self, choice: BrainChoice, s: CliSignIn, id: &str) -> Result<Next, String> {
        let Some(m) = s.methods.iter().find(|m| m.id == id).cloned() else {
            return Err(tr!(self.lang, choose_brain::CHOOSE_AN_ACTION_SHOWN));
        };
        match m.way.clone() {
            CliSignInWay::Settings => {
                self.host.open_settings();
                let notice = tr!(self.lang, choose_brain::AN_API_KEY_IS_ENTERED);
                Ok(self.show_sign_in(choice, s, Some(notice)))
            }
            CliSignInWay::Here => {
                let label = tr!(self.lang, choose_brain::SIGN_IN_STARTING, name = s.name);
                let next = self.working(label, Setup::StartSignIn(choice, s, m.id));
                self.step.cancellable = true;
                Ok(next)
            }
            CliSignInWay::Terminal(command) => {
                let one = CliSignIn {
                    command,
                    methods: vec![m],
                    ..s
                };
                self.step = self.sign_in_step(&one, None);
                self.setup_state = Setup::SignIn(choice, one);
                Ok(Next::Show)
            }
        }
    }

    fn sign_in_step(&self, s: &CliSignIn, notice: Option<String>) -> Step {
        let lang = self.lang;
        let now = tr!(lang, choose_brain::SIGN_IN_NOW);
        let mut options = vec![
            Opt::new(OPEN_TERMINAL, tr!(lang, choose_brain::OPEN_A_TERMINAL))
                .describe(s.command.clone())
                .said(lang, w::TERMINAL),
            Opt::new(CHECK, tr!(lang, choose_brain::DONE_CHECK)).said(lang, w::CHECK),
        ];
        // The step of a program whose own screen cannot be shown: "Sign in
        // now" is its one method, when the host runs it.
        let here = matches!(s.methods.as_slice(), [m] if m.way == CliSignInWay::Here);
        let say = if here {
            options.insert(0, Opt::new("sign-in-now", now.clone()));
            tr!(
                lang,
                choose_brain::SIGN_IN_NOW_SAY,
                name = s.name,
                button = now
            )
        } else {
            tr!(
                lang,
                choose_brain::SIGN_IN_SAY,
                name = s.name,
                command = s.command
            )
        };
        let mut step = Step::new(
            "sign-in",
            format!("{} {}", tr!(lang, choose_brain::SIGN_IN_TO), s.name),
            say,
            Expect::Choice { options },
        );
        step.can_back = true;
        // "Sign in now" starts the program.
        step.by_user = true;
        step.body.push(
            Node::trusted("sign-in-command", "text")
                .prop("text", s.command.clone())
                .prop("mono", true)
                .prop("copy", true),
        );
        step.body.push(
            Node::trusted("sign-in-note", "text")
                .prop("text", tr!(lang, choose_brain::SIGN_IN_HAPPENS_IN_THE))
                .prop("tone", "muted"),
        );
        step.notice = notice;
        step
    }

    /// The running sign-in as the host reads it: the link (the browser has
    /// it already; shown to copy when it did not open), the one-time code
    /// to type on the page, and, when the program waits for one, a field
    /// for the code the page gives. The field's value goes to the program
    /// and nowhere else: the step is answered on the page only
    /// (`sign-in-live` is refused to a model by the engine).
    fn live_step(&self, s: &CliSignIn, view: &CliSignInView, notice: Option<String>) -> Step {
        let lang = self.lang;
        let check = tr!(lang, choose_brain::DONE_CHECK);
        let expects = if view.wants_code {
            Expect::Form {
                fields: vec![Field::text(
                    "code",
                    tr!(lang, choose_brain::SIGN_IN_CODE_FIELD),
                )],
                submit: check.clone(),
            }
        } else {
            Expect::Choice {
                options: vec![Opt::new("check", check.clone()).said(lang, w::CHECK)],
            }
        };
        let mut step = Step::new(
            "sign-in-live",
            format!("{} {}", tr!(lang, choose_brain::SIGN_IN_TO), s.name),
            tr!(lang, choose_brain::SIGN_IN_LIVE_SAY, check = check),
            expects,
        );
        step.can_back = true;
        if view.wants_code {
            step.paste = vec!["code"];
        }
        if let Some(code) = &view.code {
            step.body.push(
                Node::trusted("sign-in-code-label", "text")
                    .prop("text", tr!(lang, choose_brain::SIGN_IN_ONE_TIME_CODE)),
            );
            step.body.push(
                Node::trusted("sign-in-code", "text")
                    .prop("text", code.clone())
                    .prop("mono", true)
                    .prop("copy", true),
            );
        }
        if let Some(link) = &view.link {
            step.body.push(
                Node::trusted("sign-in-link-label", "text")
                    .prop("text", tr!(lang, choose_brain::SIGN_IN_PAGE))
                    .prop("tone", "muted"),
            );
            step.body.push(
                Node::trusted("sign-in-link", "text")
                    .prop("text", link.clone())
                    .prop("mono", true)
                    .prop("copy", true),
            );
        }
        step.body.push(
            Node::trusted("sign-in-note", "text")
                .prop("text", tr!(lang, choose_brain::SIGN_IN_HAPPENS_IN_THE))
                .prop("tone", "muted"),
        );
        step.notice = notice;
        step
    }

    fn show_live(
        &mut self,
        choice: BrainChoice,
        s: CliSignIn,
        view: &CliSignInView,
        notice: Option<String>,
    ) -> Next {
        self.step = self.live_step(&s, view, notice);
        self.setup_state = Setup::SigningIn(choice, s);
        Next::Show
    }

    /// Starts the program's sign-in and waits for what it shows. Anything
    /// the host cannot read (no link, a link it does not know, a program
    /// that ends) stops it and leads back to the terminal way, said
    /// plainly.
    async fn start_sign_in(
        &mut self,
        ctx: &Ctx<'_>,
        choice: BrainChoice,
        s: CliSignIn,
        method: String,
    ) -> Next {
        if let Err(e) = self.host.sign_in_start(&choice, &method).await {
            return self.show_sign_in(choice, s, Some(e.message));
        }
        let mut seen: Option<CliSignInView> = None;
        for _ in 0..SIGN_IN_SHOWS_POLLS {
            if ctx.stop.is_cancelled() {
                self.host.sign_in_stop();
                let notice = tr!(self.lang, choose_brain::SIGN_IN_STOPPED);
                return self.show_sign_in(choice, s, Some(notice));
            }
            let Some(view) = self.host.sign_in_view(&choice).await else {
                break;
            };
            let settled = seen.as_ref() == Some(&view);
            let ended = !view.running;
            let shows = view.link.is_some() || view.refused_link;
            seen = Some(view);
            // Twice the same: the prompt that follows a link has arrived.
            if ended || (shows && settled) {
                break;
            }
            tokio::time::sleep(SIGN_IN_POLL).await;
        }
        match seen {
            Some(view) if view.running && view.link.is_some() => {
                self.show_live(choice, s, &view, None)
            }
            // Ended at once: signed in already, or nothing to show.
            Some(view) if !view.running => {
                self.host.sign_in_stop();
                match self.host.cli_check(&choice).await {
                    Ok(CliCheck::Ready) => self.configure(choice).await,
                    _ => {
                        let notice = tr!(
                            self.lang,
                            choose_brain::SIGN_IN_NOTHING_SHOWN,
                            name = s.name
                        );
                        self.show_sign_in(choice, s, Some(notice))
                    }
                }
            }
            other => {
                self.host.sign_in_stop();
                let notice = if other.is_some_and(|v| v.refused_link) {
                    tr!(self.lang, choose_brain::SIGN_IN_LINK_REFUSED, name = s.name)
                } else {
                    tr!(
                        self.lang,
                        choose_brain::SIGN_IN_NOTHING_SHOWN,
                        name = s.name
                    )
                };
                self.show_sign_in(choice, s, Some(notice))
            }
        }
    }

    /// The program's own screen could not be shown, or it closed without
    /// a sign-in: the vendor's methods from the table and a terminal on
    /// its command, for the rest of this run, saying so.
    fn fall_back(&mut self, choice: BrainChoice, s: CliSignIn, notice: String) -> Next {
        self.host.sign_in_stop();
        self.no_terminal = true;
        self.show_sign_in(choice, s, Some(notice))
    }

    /// The mirrored screen as a step: the program's rows in a terminal
    /// block that takes the keyboard (what the user types, presses or
    /// pastes there goes to the program as a terminal would send it; the
    /// link the host may open is a control in place), the note, and
    /// "Done, check". Nothing else: no key, choice or field of ours.
    ///
    /// Everything on it but our labels is the program's data: it is in
    /// the scene's trusted blocks only, never in the prompt, the notice or
    /// the answer's description (what the engine gives a model), and the
    /// step is `mirror`: the engine refuses a model's answer, values and
    /// presses there. The nodes keep their ids and order whatever the
    /// screen shows, so that a change is a patch.
    fn terminal_step(&self, s: &CliSignIn, view: &CliTerminalView, notice: Option<String>) -> Step {
        let lang = self.lang;
        let check = tr!(lang, choose_brain::DONE_CHECK);
        let mut step = Step::new(
            "sign-in-terminal",
            format!("{} {}", tr!(lang, choose_brain::SIGN_IN_TO), s.name),
            tr!(
                lang,
                choose_brain::SIGN_IN_TERMINAL_SAY,
                name = s.name,
                check = check
            ),
            Expect::Choice {
                options: vec![Opt::new(CHECK, check)],
            },
        );
        step.can_back = true;
        step.mirror = true;
        let crop = |t: &str, n: usize| t.chars().take(n).collect::<String>();
        let lines: Vec<String> = view
            .lines
            .iter()
            .take(TERMINAL_ROWS)
            .map(|l| crop(l, TERMINAL_COLS))
            .collect();
        // Where the link the host may open is written, inside the rows
        // shown: the page makes those cells the link's own control.
        let link: Vec<Value> = view
            .link_cells
            .iter()
            .filter(|_| view.link)
            .filter(|(row, col, len)| {
                lines.get(usize::from(*row)).is_some_and(|l| {
                    *len > 0 && usize::from(*col) + usize::from(*len) <= l.chars().count()
                })
            })
            .take(TERMINAL_LINK_ROWS)
            .map(|(row, col, len)| json!({"row": row, "col": col, "len": len}))
            .collect();
        let mut screen = Node::trusted("sign-in-screen", "terminal")
            .prop("styles", styles_json(&view.styles, &lines))
            .prop("lines", json!(lines))
            .prop("label", crop(&s.name, 200))
            .prop("interactive", true)
            .prop("link", link)
            .prop(
                "linkLabel",
                tr!(lang, choose_brain::SIGN_IN_TERMINAL_OPEN_PAGE),
            );
        // What scrolled off the top, the newest rows when a host gave more
        // than the block takes. Absent when there is none, so that a
        // screen that never scrolled is the same scene as before.
        let skip = view.history.len().saturating_sub(TERMINAL_HISTORY);
        let history: Vec<String> = view.history[skip..]
            .iter()
            .map(|l| crop(l, TERMINAL_COLS))
            .collect();
        if !history.is_empty() {
            let styles = view.history_styles.get(skip..).unwrap_or(&[]);
            screen = screen
                .prop("historyStyles", styles_json(styles, &history))
                .prop("history", json!(history));
        }
        if let Some((row, col)) = view
            .cursor
            .filter(|(r, c)| usize::from(*r) < TERMINAL_ROWS && usize::from(*c) < TERMINAL_COLS)
        {
            screen = screen.prop("cursor", json!({"row": row, "col": col}));
        }
        step.body.push(screen);
        // Under the terminal, nothing but the step's answer; a link the
        // app does not open is the one thing said there (the program's
        // screen shows the address, which nothing can press).
        if view.refused_link && !view.link {
            step.body.push(
                Node::trusted("sign-in-note", "text")
                    .prop(
                        "text",
                        tr!(
                            lang,
                            choose_brain::SIGN_IN_TERMINAL_LINK_NOT_OPENED,
                            name = s.name
                        ),
                    )
                    .prop("tone", "muted"),
            );
        }
        step.notice = notice;
        step
    }

    /// The mirrored screen's step while its program starts: the same
    /// window, empty, with a spinner and `label` in it (the block's
    /// `busy`), and the work as the step's progress (its Cancel where the
    /// step's answer will be). The window takes no input yet.
    fn starting_step(&self, s: &CliSignIn, label: String) -> Step {
        let mut step = self.terminal_step(s, &CliTerminalView::default(), None);
        step.body = vec![
            Node::trusted("sign-in-screen", "terminal")
                .prop("lines", json!([]))
                .prop("label", s.name.chars().take(200).collect::<String>())
                .prop("busy", label.chars().take(200).collect::<String>()),
        ];
        step.expects = Expect::Progress { label };
        step.cancellable = true;
        // Leaving is the progress's Cancel until the program is there.
        step.can_back = false;
        step
    }

    fn show_terminal(
        &mut self,
        choice: BrainChoice,
        s: CliSignIn,
        view: CliTerminalView,
        notice: Option<String>,
    ) -> Next {
        self.step = self.terminal_step(&s, &view, notice);
        self.term = Some(view);
        self.setup_state = Setup::Terminal(choice, s);
        Next::Show
    }

    /// Starts the program's own sign-in screen and waits for it to show
    /// something. No pseudo-terminal, a program that ends at once or one
    /// that shows nothing readable in time: the vendor's methods from the
    /// table, said plainly.
    async fn start_terminal(&mut self, ctx: &Ctx<'_>, choice: BrainChoice, s: CliSignIn) -> Next {
        let fallback = tr!(
            self.lang,
            choose_brain::SIGN_IN_TERMINAL_FALLBACK,
            name = s.name
        );
        if self.host.terminal_start(&choice).await.is_err() {
            return self.fall_back(choice, s, fallback);
        }
        // The runtime's clock: a test passes the wait at once.
        let deadline = tokio::time::Instant::now() + TERMINAL_SHOWS;
        let mut view: Option<CliTerminalView> = None;
        loop {
            if ctx.stop.is_cancelled() {
                // Stopped by the user while it started: back to the
                // cards (the sign-in step would start it again).
                self.host.sign_in_stop();
                let notice = tr!(self.lang, choose_brain::SIGN_IN_STOPPED);
                return self.show_list(Some(notice));
            }
            let seen = view.as_ref().map(|v| v.revision);
            view = self.host.terminal_view(&choice, seen, SIGN_IN_POLL).await;
            let settled = view.as_ref().is_none_or(|v| v.readable() || !v.running);
            if settled || tokio::time::Instant::now() >= deadline {
                break;
            }
            // A host that answers at once is not asked in a tight loop.
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        match view {
            Some(v) if v.running && v.readable() => self.show_terminal(choice, s, v, None),
            // Ended at once: signed in already, or not a screen to show.
            Some(v) if !v.running => {
                self.host.sign_in_stop();
                match self.host.cli_check(&choice).await {
                    Ok(CliCheck::Ready) => self.configure(choice).await,
                    _ => self.fall_back(choice, s, fallback),
                }
            }
            _ => self.fall_back(choice, s, fallback),
        }
    }

    /// The mirrored screen read again after a key or a text went to the
    /// program (it is given a moment to react).
    async fn reread(&mut self, choice: &BrainChoice) -> Option<CliTerminalView> {
        let seen = self.term.as_ref().map(|v| v.revision);
        self.host.terminal_view(choice, seen, TERMINAL_REACTS).await
    }

    /// What the user did on the mirrored terminal: it goes to the program
    /// and the step shows what it answers. Only a refusal the user can
    /// act on is said (the program is gone: the check runs).
    async fn terminal_input(&mut self, choice: BrainChoice, s: CliSignIn, typed: &Value) -> Next {
        let Some(input) = CliTerminalInput::from_event(typed) else {
            return Next::Show;
        };
        let (opens, sizes) = (
            input == CliTerminalInput::OpenLink,
            matches!(input, CliTerminalInput::Resize { .. }),
        );
        let notice = match self.host.terminal_send(&choice, input).await {
            Ok(()) if opens => Some(tr!(self.lang, choose_brain::SIGN_IN_TERMINAL_PAGE_OPENED)),
            Ok(()) => None,
            // A size the terminal did not take changes nothing to say.
            Err(_) if sizes => None,
            Err(e) => Some(e.message),
        };
        self.after_send(choice, s, notice).await
    }

    /// The step again, with what the screen shows now; a program that is
    /// gone is checked.
    async fn after_send(
        &mut self,
        choice: BrainChoice,
        s: CliSignIn,
        notice: Option<String>,
    ) -> Next {
        match self.reread(&choice).await.filter(|v| v.running) {
            Some(view) => self.show_terminal(choice, s, view, notice),
            None => {
                let label = tr!(self.lang, choose_brain::SIGN_IN_WAITING, name = s.name);
                self.working(label, Setup::CheckTerminal(choice, s))
            }
        }
    }

    /// "Done, check" on the mirrored screen, or the program ended by
    /// itself: the signed-in state is read. Signed in: the program is
    /// stopped and the brain set up. Not yet, the program running: its
    /// screen stays. Not yet and the program gone: the vendor's methods.
    async fn check_terminal(&mut self, choice: BrainChoice, s: CliSignIn) -> Next {
        let view = self
            .host
            .terminal_view(&choice, None, std::time::Duration::ZERO)
            .await
            .filter(|v| v.running);
        match self.host.cli_check(&choice).await {
            Ok(CliCheck::SignIn(now)) => match view {
                Some(v) => {
                    let notice = tr!(self.lang, choose_brain::SIGN_IN_NOT_YET);
                    self.show_terminal(choice, s, v, Some(notice))
                }
                None => {
                    let notice = tr!(
                        self.lang,
                        choose_brain::SIGN_IN_TERMINAL_ENDED,
                        name = now.name
                    );
                    self.fall_back(choice, now, notice)
                }
            },
            Ok(CliCheck::Install(install)) => {
                self.host.sign_in_stop();
                self.term = None;
                let notice = self.still_missing(&install);
                self.show_manual(choice, install, Some(notice))
            }
            Ok(CliCheck::Ready) => {
                self.host.sign_in_stop();
                self.term = None;
                self.configure(choice).await
            }
            Err(e) => {
                self.host.sign_in_stop();
                self.term = None;
                self.show_list(Some(e.message))
            }
        }
    }

    /// "Done, check" while a sign-in runs: the program is given a moment
    /// to finish (it ends by itself once signed in), then the state is
    /// read again. Still signed out with the program running: its step
    /// stays; otherwise the first sign-in step, with why.
    async fn check_sign_in(&mut self, choice: BrainChoice) -> Next {
        let mut view = self.host.sign_in_view(&choice).await;
        for _ in 0..SIGN_IN_ENDS_POLLS {
            if !view.as_ref().is_some_and(|v| v.running) {
                break;
            }
            tokio::time::sleep(SIGN_IN_POLL).await;
            view = self.host.sign_in_view(&choice).await;
        }
        match self.host.cli_check(&choice).await {
            Ok(CliCheck::SignIn(s)) => match view.filter(|v| v.running && v.link.is_some()) {
                Some(v) => {
                    let notice = tr!(self.lang, choose_brain::SIGN_IN_NOT_YET);
                    self.show_live(choice, s, &v, Some(notice))
                }
                None => {
                    self.host.sign_in_stop();
                    let notice = tr!(self.lang, choose_brain::NOT_SIGNED_IN_YET_FINISH);
                    self.show_sign_in(choice, s, Some(notice))
                }
            },
            Ok(CliCheck::Install(install)) => {
                self.host.sign_in_stop();
                let notice = self.still_missing(&install);
                self.show_manual(choice, install, Some(notice))
            }
            Ok(CliCheck::Ready) => {
                self.host.sign_in_stop();
                self.configure(choice).await
            }
            Err(e) => {
                self.host.sign_in_stop();
                self.show_list(Some(e.message))
            }
        }
    }

    /// Where the check left the program: set up, sign in, or install (the
    /// question when the app can install it, else the manual commands with
    /// why).
    async fn after_check(&mut self, choice: BrainChoice, check: CliCheck) -> Next {
        match check {
            CliCheck::Ready => self.configure(choice).await,
            CliCheck::SignIn(s) => self.show_sign_in(choice, s, None),
            CliCheck::Install(install) => match &install.plan {
                Ok(plan) => {
                    self.step = self.confirm_step(&install, plan);
                    self.setup_state = Setup::Confirm(choice, install);
                    Next::Show
                }
                Err(why) => {
                    let notice = tr!(self.lang, choose_brain::CANNOT_INSTALL_HERE, why = why);
                    let notice = match &install.stale {
                        Some(s) => {
                            format!("{} {notice}", stale_sentence(self.lang, &install.name, s))
                        }
                        None => notice,
                    };
                    self.show_manual(choice, install, Some(notice))
                }
            },
        }
    }

    async fn configure(&mut self, choice: BrainChoice) -> Next {
        self.setup_state = Setup::Idle;
        match self.host.configure(&choice).await {
            // A program the assistant cannot run as its brain yet: nothing
            // was chosen. Back to the cards with why, so that the choice
            // never looks made while the assistant stays on another brain.
            Ok(o) if o.status == "installed" => {
                self.installed_note = None;
                self.show_list(Some(o.say_now))
            }
            Ok(o) => {
                let say = self.installed_note.take();
                let done = json!({"status":o.status,"provider":o.provider,"model":o.model,
                    "say": say});
                match self.model_step(&o.provider, &o.model).await {
                    Some((step, current, level)) => {
                        self.step = step;
                        self.setup_state = Setup::Model(o.provider, current, level, done);
                        Next::Show
                    }
                    None => Next::Done(done),
                }
            }
            // A vendor's program that still cannot be set up: back to the
            // cards with why (choosing it again checks it again), never a
            // silent end.
            Err(e) if e.code == crate::ErrorCode::Failed || choice.provider.ends_with("-cli") => {
                self.show_list(Some(e.message))
            }
            Err(e) => Next::Done(json!({"status":"refused","say":e.message})),
        }
    }

    /// The folded options: API keys and the local model.
    fn others_step(&self) -> Step {
        let lang = self.lang;
        let options: Vec<Opt> = self
            .cards
            .iter()
            .filter(|c| !c.id.ends_with("-cli") && c.id != OTHERS)
            .cloned()
            .collect();
        let title = tr!(lang, choose_brain::OTHER_OPTIONS);
        let mut step = Step::new(
            "setup-others",
            title,
            tr!(lang, choose_brain::AN_API_KEY_IS_ENTERED),
            Expect::Choice { options },
        );
        step.can_back = true;
        step
    }

    /// The provider just set up, on its model recommended for conversation:
    /// its models one per line, to keep the one selected or take another,
    /// and under them the reasoning effort of the model selected, for a
    /// model that declares levels (`BrainModel::efforts`, the provider's
    /// own declaration; the control follows the selection and is absent
    /// for a model with fewer than two levels). Preselected: the level in
    /// use for the model in use, else the model's default, so Continue on
    /// what is in use changes nothing. `None` when there is nothing to
    /// choose: one model, without levels to choose among.
    ///
    /// Gives the step, the model in use and its level in use.
    async fn model_step(
        &mut self,
        provider: &str,
        model: &str,
    ) -> Option<(Step, String, Option<String>)> {
        let lang = self.lang;
        let report = self.host.brains().await;
        let b = report.get(provider)?;
        let mut models: Vec<_> = b
            .models
            .iter()
            .filter(|m| m.unavailable.is_none())
            .collect();
        if models.len() < 2 && !models.iter().any(|m| m.efforts.len() > 1) {
            return None;
        }
        // The recommended one first, the rest as the provider lists them;
        // the one in use (a replay) before them all (`crate::current`).
        models.sort_by_key(|m| !m.recommended);
        let models = crate::current::ordered(
            models,
            &[(
                crate::current::Role::InUse,
                &|m: &&crate::brains::BrainModel| m.current && b.current,
            )],
        );
        let current = [model, b.model.as_str()]
            .into_iter()
            .find(|id| !id.is_empty() && models.iter().any(|m| m.id == *id))
            .map(String::from)
            .or_else(|| models.iter().find(|m| m.current).map(|m| m.id.clone()))
            .unwrap_or_else(|| models[0].id.clone());
        let key = crate::stage::scene::option_key;
        let options = models
            .iter()
            .map(|m| {
                let name = m
                    .name
                    .clone()
                    .unwrap_or_else(|| brains::spoken_model(&m.id));
                let mut opt = Opt::new(&key(&m.id), name);
                if m.recommended {
                    opt = opt.badge(
                        tr!(lang, choose_brain::RECOMMENDED_FOR_CONVERSATION)
                            .chars()
                            .take(40)
                            .collect::<String>(),
                    );
                }
                if m.current && b.current {
                    opt = opt.current(crate::current::Role::InUse);
                }
                opt
            })
            .collect();
        let mut fields = vec![
            Field::radio("model", tr!(lang, choose_brain::MODEL), options)
                .value(key(&current))
                .help(tr!(
                    lang,
                    choose_brain::THE_RECOMMENDED_MODEL_ANSWERS_QUICKLY
                )),
        ];
        // Each model's levels and the one shown chosen: the level asked
        // with the start when the model declares it, else the level in
        // use (the model in use), else the model's default, else the one
        // recommended with it.
        let wanted = self.wanted_effort.take();
        let mut in_use = None;
        let mut scopes = Vec::new();
        let mut levels: Vec<String> = Vec::new();
        for m in models.iter().filter(|m| !m.efforts.is_empty()) {
            let known = |e: &Option<String>| e.clone().filter(|e| m.efforts.contains(e));
            let mut level = known(&m.default_effort).or_else(|| known(&m.recommended_effort));
            if m.id == current {
                in_use = known(&b.effort);
                level = in_use.clone().or(level);
            }
            let shown = known(&wanted).or(level);
            for e in &m.efforts {
                if !levels.contains(e) {
                    levels.push(e.clone());
                }
            }
            scopes.push(super::FieldScope {
                when: key(&m.id),
                options: m.efforts.iter().map(|e| key(e)).collect(),
                value: shown.map(|e| key(&e)),
            });
        }
        if !scopes.is_empty() {
            // The track's order is the levels' own, lowest first.
            levels.sort_by_key(|l| {
                brains::EFFORT_LEVELS
                    .iter()
                    .position(|x| x == l)
                    .unwrap_or(usize::MAX)
            });
            let mut effort = Field::steps(
                "effort",
                tr!(lang, choose_brain::EFFORT),
                effort_options(lang, &levels),
            );
            if let Some(v) = scopes
                .iter()
                .find(|s| s.when == key(&current))
                .and_then(|s| s.value.clone())
            {
                effort = effort.value(v);
            }
            fields.push(effort.follows("model", scopes));
        }
        let mut step = Step::new(
            "setup-model",
            tr!(lang, choose_brain::MODEL_TITLE, name = b.name),
            tr!(lang, choose_brain::MODEL_SAY, name = b.name),
            Expect::Form {
                fields,
                submit: tr!(lang, choose_brain::CONTINUE),
            },
        );
        step.can_back = false;
        Some((step, current, in_use))
    }

    /// One provider's setup, step by step (see [`Setup`]).
    async fn setup_progress(&mut self, ctx: &Ctx<'_>) -> Next {
        match std::mem::replace(&mut self.setup_state, Setup::Idle) {
            Setup::Checking(choice) => match self.host.cli_check(&choice).await {
                Ok(check) => self.after_check(choice, check).await,
                Err(e) => self.show_list(Some(e.message)),
            },
            Setup::Installing(choice, install, method) => {
                let base = self.card_label(&choice);
                let base = tr!(self.lang, choose_brain::INSTALLING, name = base);
                let shown = std::sync::Mutex::new((
                    self.step.clone(),
                    std::time::Instant::now() - std::time::Duration::from_secs(1),
                ));
                let stage = ctx.stage.clone();
                let lang = self.lang;
                let on_line = move |line: &str| {
                    let mut g = shown.lock().unwrap_or_else(|e| e.into_inner());
                    if g.1.elapsed() < std::time::Duration::from_millis(250) {
                        return;
                    }
                    g.1 = std::time::Instant::now();
                    g.0.expects = Expect::Progress {
                        label: format!("{base} {}", line.chars().take(160).collect::<String>()),
                    };
                    stage.show_host(super::render(&g.0, lang), Some(g.0.title.clone()));
                };
                match self
                    .host
                    .install_cli(&choice, method.as_deref(), &on_line, &ctx.stop)
                    .await
                {
                    Ok(note) => {
                        self.step.cancellable = false;
                        match self.host.cli_check(&choice).await {
                            Ok(CliCheck::Install(now)) => {
                                // Installed, yet still not usable: say what
                                // is wrong and offer the manual way.
                                let notice = format!("{note} {}", self.still_missing(&now));
                                self.show_manual(choice, now, Some(notice))
                            }
                            Ok(check) => {
                                self.installed_note = Some(note);
                                self.after_check(choice, check).await
                            }
                            Err(e) => self.show_manual(choice, install, Some(e.message)),
                        }
                    }
                    Err(e) => {
                        let notice = if ctx.stop.is_cancelled() {
                            tr!(lang, choose_brain::INSTALLATION_CANCELLED)
                        } else {
                            e.message
                        };
                        self.show_manual(choice, install, Some(notice))
                    }
                }
            }
            Setup::StartSignIn(choice, s, method) => {
                self.start_sign_in(ctx, choice, s, method).await
            }
            Setup::CheckSignIn(choice) => self.check_sign_in(choice).await,
            Setup::StartTerminal(choice, s) => self.start_terminal(ctx, choice, s).await,
            Setup::CheckTerminal(choice, s) => self.check_terminal(choice, s).await,

            Setup::CheckManual(choice, install) => match self.host.cli_check(&choice).await {
                Ok(CliCheck::Install(now)) => {
                    let notice = self.still_missing(&now);
                    self.show_manual(choice, now, Some(notice))
                }
                Ok(CliCheck::SignIn(s)) => {
                    let notice = tr!(self.lang, choose_brain::STILL_SIGN_IN, name = s.name);
                    self.show_sign_in(choice, s, Some(notice))
                }
                Ok(CliCheck::Ready) => self.configure(choice).await,
                Err(e) => self.show_manual(choice, install, Some(e.message)),
            },
            other => {
                self.setup_state = other;
                Next::Show
            }
        }
    }

    async fn setup_answer(&mut self, input: Input) -> Result<Next, String> {
        match (self.setup_state.clone(), input) {
            (Setup::Confirm(choice, install), Input::Confirm(Some(_))) => {
                let label = tr!(self.lang, choose_brain::INSTALLING, name = install.name);
                self.step = Step::new(
                    "install-cli",
                    format!("{} {}", tr!(self.lang, choose_brain::INSTALL), install.name),
                    String::new(),
                    Expect::Progress {
                        label: label.clone(),
                    },
                );
                self.step.can_back = false;
                self.step.cancellable = true;
                self.setup_state = Setup::Installing(choice, install, None);
                Ok(Next::Show)
            }
            (Setup::Confirm(choice, install), Input::ConfirmAlt(Some(_))) => {
                let method = install.alt_plan.as_ref().map(|p| p.method.clone());
                let label = tr!(self.lang, choose_brain::INSTALLING, name = install.name);
                self.step = Step::new(
                    "install-cli",
                    format!("{} {}", tr!(self.lang, choose_brain::INSTALL), install.name),
                    String::new(),
                    Expect::Progress {
                        label: label.clone(),
                    },
                );
                self.step.can_back = false;
                self.step.cancellable = true;
                self.setup_state = Setup::Installing(choice, install, method);
                Ok(Next::Show)
            }
            (Setup::Confirm(..), Input::Confirm(None) | Input::ConfirmAlt(None)) => {
                Err(tr!(self.lang, choose_brain::TICK_THE_BOX_TO_CONFIRM))
            }
            (Setup::Confirm(choice, install), Input::Action(a)) if a == "decline" => {
                Ok(self.show_manual(choice, install, None))
            }
            (Setup::Manual(choice, install), Input::Choice(id)) => match id.as_str() {
                "check" => {
                    let label = tr!(self.lang, choose_brain::CHECKING);
                    Ok(self.working(label, Setup::CheckManual(choice, install)))
                }
                "open-terminal" => {
                    let notice = match self.host.open_terminal().await {
                        Ok(()) => tr!(self.lang, choose_brain::TERMINAL_OPENED_PASTE_A_COMMAND),
                        Err(e) => e.message,
                    };
                    Ok(self.show_manual(choice, install, Some(notice)))
                }
                "open-docs" => {
                    let notice = match self.host.open_install_page(&choice).await {
                        Ok(()) => tr!(self.lang, choose_brain::INSTALL_PAGE_OPENED_IN_YOUR),
                        Err(e) => e.message,
                    };
                    Ok(self.show_manual(choice, install, Some(notice)))
                }
                "install" => match &install.plan {
                    Ok(plan) => {
                        self.step = self.confirm_step(&install, plan);
                        self.setup_state = Setup::Confirm(choice, install);
                        Ok(Next::Show)
                    }
                    Err(why) => Err(why.clone()),
                },
                _ => Err(tr!(self.lang, choose_brain::CHOOSE_AN_ACTION_SHOWN)),
            },
            (Setup::Terminal(choice, s), Input::Action(a) | Input::Choice(a)) if a == CHECK => {
                let label = tr!(self.lang, choose_brain::SIGN_IN_WAITING, name = s.name);
                Ok(self.working(label, Setup::CheckTerminal(choice, s)))
            }
            (Setup::Terminal(choice, s), Input::Terminal(typed)) => {
                Ok(self.terminal_input(choice, s, &typed.0).await)
            }
            (Setup::SignIn(choice, s), Input::Choice(id)) if id == OPEN_TERMINAL => {
                // The command the step shows: its one method's when that
                // is one the user runs in a terminal, else the program's
                // sign-in command.
                let opened = match s.methods.first() {
                    Some(m) if matches!(m.way, CliSignInWay::Terminal(_)) => {
                        self.host.open_sign_in_method(&choice, &m.id).await
                    }
                    _ => self.host.open_sign_in(&choice).await,
                };
                let notice = match opened {
                    Ok(()) => tr!(self.lang, choose_brain::TERMINAL_OPENED_SIGN_IN_THEN),
                    Err(e) => e.message,
                };
                self.step = self.sign_in_step(&s, Some(notice));
                self.setup_state = Setup::SignIn(choice, s);
                Ok(Next::Show)
            }
            (Setup::SignIn(choice, _), Input::Choice(id)) if id == CHECK => {
                let label = tr!(self.lang, choose_brain::CHECKING);
                Ok(self.working(label, Setup::CheckSignIn(choice)))
            }
            // A method of the host's table first, whatever its id.
            (Setup::Methods(choice, s), Input::Choice(id))
                if s.methods.iter().any(|m| m.id == id) =>
            {
                self.pick_method(choice, s, &id)
            }
            (Setup::Methods(choice, _), Input::Choice(id)) if id == CHECK => {
                let label = tr!(self.lang, choose_brain::CHECKING);
                Ok(self.working(label, Setup::CheckSignIn(choice)))
            }
            (Setup::Methods(choice, s), Input::Choice(id)) if id == OPEN_TERMINAL => {
                // The program's sign-in command, as the step shows it.
                let notice = match self.host.open_sign_in(&choice).await {
                    Ok(()) => tr!(self.lang, choose_brain::TERMINAL_OPENED_SIGN_IN_THEN),
                    Err(e) => e.message,
                };
                self.step = self.methods_step(&s, Some(notice));
                self.setup_state = Setup::Methods(choice, s);
                Ok(Next::Show)
            }
            (Setup::Methods(choice, s), Input::Choice(id)) => self.pick_method(choice, s, &id),
            (Setup::SignIn(choice, s), Input::Choice(id))
                if id == "sign-in-now"
                    && matches!(s.methods.as_slice(), [m] if m.way == CliSignInWay::Here) =>
            {
                let label = tr!(self.lang, choose_brain::SIGN_IN_STARTING, name = s.name);
                let method = s.methods[0].id.clone();
                let next = self.working(label, Setup::StartSignIn(choice, s, method));
                self.step.cancellable = true;
                Ok(next)
            }
            (Setup::SigningIn(choice, s), Input::Choice(id)) if id == "check" => {
                let label = tr!(self.lang, choose_brain::SIGN_IN_WAITING, name = s.name);
                Ok(self.working(label, Setup::CheckSignIn(choice)))
            }
            (Setup::SigningIn(choice, s), Input::Form(values)) => {
                // The code the vendor's page gave, typed or pasted in the
                // step's field: handed to the program and dropped. Empty:
                // the page asked for none, only the check.
                let code = values.get("code").and_then(Value::as_str).unwrap_or("");
                if !code.trim().is_empty() {
                    self.host
                        .sign_in_code(&choice, code)
                        .await
                        .map_err(|e| e.message)?;
                }
                let label = tr!(self.lang, choose_brain::SIGN_IN_WAITING, name = s.name);
                Ok(self.working(label, Setup::CheckSignIn(choice)))
            }
            (Setup::Idle, Input::Choice(id)) if id == OTHERS => {
                self.step = self.others_step();
                self.setup_state = Setup::Others;
                Ok(Next::Show)
            }
            (Setup::Model(provider, current, level, mut done), Input::Form(values)) => {
                let said = |k: &str| {
                    values
                        .get(k)
                        .and_then(Value::as_str)
                        .and_then(crate::stage::scene::option_unkey)
                        .filter(|v| !v.is_empty())
                };
                let model = said("model").unwrap_or_else(|| current.clone());
                // Absent for a model without levels to choose among.
                let effort = said("effort");
                // What is shown is what is in use only when the provider
                // has this model configured and the level is the one in
                // use: Continue then changes nothing. With no model
                // configured (the program's own default), another model
                // or another level, confirming records the choice shown,
                // so that it is the one displayed and used afterwards.
                let configured = done["model"].as_str().unwrap_or("") == model;
                if model == current && configured && (effort.is_none() || effort == level) {
                    return Ok(Next::Done(done));
                }
                let choice = BrainChoice {
                    provider: provider.clone(),
                    model: Some(model),
                    effort,
                };
                match self.host.switch(&choice, SwitchOrigin::Direct).await {
                    Ok(o) => {
                        done["model"] = o.model.into();
                        if let Some(e) = o.effort {
                            done["effort"] = e.into();
                        }
                        Ok(Next::Done(done))
                    }
                    // Still on what was in use: say why, keep the step.
                    Err(e) => {
                        self.setup_state = Setup::Model(provider, current, level, done);
                        Err(e.message)
                    }
                }
            }
            (Setup::Idle | Setup::Others, Input::Choice(id)) => {
                let choice = self
                    .choices
                    .iter()
                    .find(|choice| choice.provider == id)
                    .ok_or("Unknown provider.")?;
                self.begin_setup(choice.clone())
            }
            _ => Err(tr!(self.lang, choose_brain::ANSWER_THE_STEP_SHOWN)),
        }
    }

    async fn select(&self, choice: &BrainChoice) -> Next {
        // The host rechecks readiness even when the displayed list is old.
        let result = self.host.switch(choice, SwitchOrigin::Direct).await;
        match result {
            Ok(o) => Next::Done(json!({"status":o.status, "provider":o.provider, "model":o.model})),
            Err(e) => Next::Done(json!({"status":"refused", "say":e.message})),
        }
    }
}

#[async_trait]
impl Workflow for Chooser {
    fn step(&self) -> Step {
        let mut step = self.step.clone();
        // The setup has no Cancel button: its cards are where every step
        // returns to (Back), and leaving the setup is the host screen's
        // choice (the wizard's "No", another destination). A Cancel there
        // ended the workflow and left an empty stage. The install confirm
        // keeps its own decline, a running install its stop.
        if self.setup {
            step.can_cancel = false;
        }
        step
    }
    async fn answer(&mut self, _: &Ctx<'_>, input: Input) -> Result<Next, String> {
        if self.setup && self.setup_state != Setup::Idle {
            return self.setup_answer(input).await;
        }
        // The list's effort control: the level of the brain in use,
        // changed through the same entry point as a card. The list stays.
        if let Input::Action(a) = &input
            && let Some(level) = a
                .strip_prefix(EFFORT_ACTION)
                .and_then(crate::stage::scene::option_unkey)
            && let Some((brain, name, levels)) = self.list_effort.clone()
        {
            let choice = BrainChoice {
                effort: Some(level),
                ..brain
            };
            let o = self
                .host
                .switch(&choice, SwitchOrigin::Direct)
                .await
                .map_err(|e| e.message)?;
            self.step.body = vec![effort_control(
                self.lang,
                &name,
                &levels,
                o.effort.as_deref(),
            )];
            return Ok(Next::Show);
        }
        let Input::Choice(id) = input else {
            return Err(mt!(workflows::choose_brain::CHOOSE));
        };
        if id == "next" && self.offset + PAGE_SIZE < self.cards.len() {
            self.offset += PAGE_SIZE;
            self.show_page();
            return Ok(Next::Show);
        }
        if id == "prev" && self.offset >= PAGE_SIZE {
            self.offset -= PAGE_SIZE;
            self.show_page();
            return Ok(Next::Show);
        }
        if self.setup {
            return self.setup_answer(Input::Choice(id)).await;
        }
        let choice = id
            .strip_prefix("brain")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(|i| self.choices.get(i))
            .ok_or("Unknown brain.")?;
        Ok(self.select(choice).await)
    }
    async fn progress(&mut self, ctx: &Ctx<'_>) -> Next {
        if self.setup && self.setup_state != Setup::Idle {
            return self.setup_progress(ctx).await;
        }
        self.result.take().unwrap_or(Next::Show)
    }
    fn back(&mut self) -> bool {
        if self.setup && self.setup_state != Setup::Idle {
            // Leaving a sign-in ends its program.
            if matches!(self.setup_state, Setup::SigningIn(..) | Setup::Terminal(..)) {
                self.host.sign_in_stop();
                self.term = None;
            }
            // Left without signing in: where that leaves the program,
            // when the host has something to say about it.
            let notice = match &self.setup_state {
                Setup::Methods(_, s)
                | Setup::SignIn(_, s)
                | Setup::SigningIn(_, s)
                | Setup::Terminal(_, s) => s.left.clone(),
                _ => None,
            };
            self.show_list(notice);
            return true;
        }
        if self.offset == 0 {
            return false;
        }
        self.offset = self.offset.saturating_sub(PAGE_SIZE);
        self.show_page();
        true
    }
    async fn cleanup(&mut self, _: &Ctx<'_>) {
        // A sign-in still running when the workflow ends is stopped.
        self.host.sign_in_stop();
        self.term = None;
    }
    fn model_fills(&self) -> bool {
        // In the setup a value names the provider to set up, which can
        // start its program's own sign-in screen: the user's words or
        // click only (a model's answer to the cards is refused the same).
        !self.setup
    }
    fn watch(&self) -> Option<super::Watch> {
        let Setup::Terminal(choice, _) = &self.setup_state else {
            return None;
        };
        let (host, choice) = (self.host.clone(), choice.clone());
        let seen = self.term.as_ref().map(|v| v.revision);
        let status = self.term_status.clone();
        Some(Box::pin(async move {
            tokio::time::sleep(TERMINAL_REFRESH).await;
            // The vendor's status command, asked on a task of its own so
            // that neither a key nor the screen waits for it (it is a
            // process); signed in: the wait ends and `refresh` closes the
            // screen.
            use std::sync::atomic::Ordering::SeqCst;
            let asked = *status.asked.lock().unwrap_or_else(|e| e.into_inner());
            let due = TERMINAL_STATUS_EVERY.saturating_sub(asked.elapsed());
            if due.is_zero() && !status.asking.swap(true, SeqCst) {
                *status.asked.lock().unwrap_or_else(|e| e.into_inner()) =
                    tokio::time::Instant::now();
                let (host, choice, status) = (host.clone(), choice.clone(), status.clone());
                tokio::spawn(async move {
                    let yes = host.signed_in_now(&choice).await == Some(true);
                    status.asking.store(false, SeqCst);
                    if yes {
                        status.signed_in.store(true, SeqCst);
                        status.woke.notify_one();
                    }
                });
            }
            tokio::select! {
                _ = host.terminal_view(&choice, seen, TERMINAL_WATCH) => {}
                () = status.woke.notified() => {}
                () = tokio::time::sleep(due.max(TERMINAL_REFRESH)) => {}
            }
        }))
    }
    async fn refresh(&mut self, _: &Ctx<'_>) -> bool {
        let Setup::Terminal(choice, s) = self.setup_state.clone() else {
            return false;
        };
        if self
            .term_status
            .signed_in
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            // Signed in while the program still runs (it went on to its
            // own interface): what "Done, check" does, without a click.
            let label = tr!(self.lang, choose_brain::SIGN_IN_WAITING, name = s.name);
            self.working(label, Setup::CheckTerminal(choice, s));
            return true;
        }
        let view = self
            .host
            .terminal_view(&choice, None, std::time::Duration::ZERO)
            .await;
        match view.filter(|v| v.running) {
            Some(v) if self.term.as_ref() == Some(&v) => false,
            Some(v) => {
                // The notice of the last press stays until the next one.
                let notice = self.step.notice.clone();
                self.show_terminal(choice, s, v, notice);
                true
            }
            // The program ended by itself (signed in, or closed): the
            // check runs without a click.
            None => {
                let label = tr!(self.lang, choose_brain::SIGN_IN_WAITING, name = s.name);
                self.working(label, Setup::CheckTerminal(choice, s));
                true
            }
        }
    }
    fn spoken_values(&self, text: &str) -> Option<Map<String, Value>> {
        let lex = cs_lang::lexicon(self.lang);
        let normalized = crate::brains::normalise(text);
        let target = lex
            .strip_start(w::ACTUALLY, &normalized)
            .filter(|t| !t.is_empty())
            .unwrap_or(normalized);
        if self.setup {
            let id = [
                (w::provider::AGY, "agy-cli"),
                (w::provider::CLAUDE, "claude-cli"),
                (w::provider::CODEX, "codex-cli"),
                (w::provider::OPENCODE, "opencode-cli"),
                (w::provider::GROK, "grok-cli"),
                (w::provider::COPILOT, "copilot-cli"),
                (w::provider::LOCAL, "local"),
            ]
            .into_iter()
            .find(|(c, _)| lex.is(*c, &target))?
            .1;
            return Some(json!({"provider":id}).as_object()?.clone());
        }
        let Target::One(choice) = brains::match_target(self.lang, &target, &self.report)? else {
            return None;
        };
        serde_json::to_value(choice).ok()?.as_object().cloned()
    }
    fn spoken_answer(
        &self,
        step: &Step,
        text: &str,
        lang: cs_lang::Lang,
    ) -> Option<super::voice::Spoken> {
        // The mirrored screen's controls press another program's keys:
        // a click only. Speech still goes back or cancels.
        if matches!(self.setup_state, Setup::Terminal(..)) {
            return super::voice::match_spoken(step, text, lang)
                .filter(|s| !matches!(s, super::voice::Spoken::Input(_)));
        }
        if self.setup && self.setup_state != Setup::Idle {
            return super::voice::match_spoken(step, text, lang);
        }
        let i = self.offset
            + super::voice::ordinal(
                lang,
                text,
                (self.choices.len() - self.offset).min(PAGE_SIZE),
            )?;
        Some(super::voice::Spoken::Input(Input::Choice(
            self.cards[i].id.clone(),
        )))
    }
    async fn fill(
        &mut self,
        _: &Ctx<'_>,
        values: &Map<String, Value>,
    ) -> Result<Vec<String>, String> {
        let choice: BrainChoice =
            serde_json::from_value(Value::Object(values.clone())).map_err(|e| e.to_string())?;
        // The engine settles progress steps after filling named values.
        if self.setup {
            if !self.choices.contains(&choice) {
                return Err(mt!(workflows::choose_brain::CHOOSE_DISPLAYED));
            }
            self.begin_setup(choice)?;
            return Ok(values.keys().cloned().collect());
        }
        let result = self.select(&choice).await;
        self.result = Some(result);
        self.step.expects = Expect::Progress {
            label: String::new(),
        };
        Ok(values.keys().cloned().collect())
    }
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "choose_brain"
    }
    fn description(&self) -> String {
        mt!(workflows::choose_brain::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::choose_brain::ARGS)
    }
    fn params(&self) -> &'static [Param] {
        PARAMS
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let setup = args.get("setup").and_then(Value::as_bool).unwrap_or(false);
        // Setup reads it too: the other options' states and the local
        // model's memory need (cached lists only, nothing fetched).
        let report = self.brains.brains().await;
        let installed = if setup {
            self.brains.clis().await
        } else {
            Vec::new()
        };
        // The provider whose models are asked for ("show me the models of
        // <provider>"): its id, or one of its names.
        let only = args
            .get("provider")
            .and_then(Value::as_str)
            .and_then(|s| brains::provider_of(ctx.lang, s));
        let mut chooser = Chooser::with_installed(
            self.brains.clone(),
            report,
            ctx.lang,
            setup,
            &installed,
            only.filter(|_| !setup),
        );
        chooser.wanted_effort = args
            .get("effort")
            .and_then(Value::as_str)
            .and_then(brains::effort_of)
            .map(String::from);
        Ok(Box::new(chooser))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brains::tests::report;
    use crate::workflows::{IDLE_TIMEOUT, Origin, Workflows, fake::FakeHost};
    use crate::{ApiResult, SwitchOutcome, stage::Stage};

    #[derive(Default)]
    struct Host(std::sync::Mutex<Vec<BrainChoice>>);
    #[async_trait]
    impl BrainsHost for Host {
        async fn brains(&self) -> BrainsReport {
            report()
        }
        async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
            self.0.lock().unwrap().push(c.clone());
            Ok(SwitchOutcome {
                provider: c.provider.clone(),
                provider_name: c.provider.clone(),
                model: c.model.clone().unwrap_or_default(),
                effort: None,
                status: "scheduled".into(),
                say_now: String::new(),
            })
        }
        fn open_settings(&self) {}
    }

    #[tokio::test]
    async fn setup_shows_each_provider_once_and_accepts_a_spoken_choice_without_a_model() {
        let host = Arc::new(Host::default());
        let wf = Workflows::with(
            Stage::new("fr"),
            Arc::new(FakeHost::default()),
            vec![Arc::new(Def {
                brains: host.clone(),
            })],
            IDLE_TIMEOUT,
        );
        let args = json!({"setup": true}).as_object().unwrap().clone();
        let start = wf
            .start("choose_brain", &args, Origin::Voice)
            .await
            .unwrap();
        assert_eq!(start.view["step"]["id"], "setup-provider");
        let cards = start.view["step"]["expects"]["options"].as_array().unwrap();
        assert_eq!(
            cards
                .iter()
                .map(|c| c["label"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [
                "Claude",
                "ChatGPT",
                "Antigravity",
                "opencode",
                "Grok",
                "GitHub Copilot",
                "Autres options"
            ]
        );
        assert!(cards.iter().all(|c| c["icon"].is_string()));
        // The local model is folded under "Autres options", still named aloud;
        // set up, it offers its models before the workflow ends.
        let local = wf.spoken("finalement en local").await.unwrap();
        assert_eq!(local.view["step"]["id"], "setup-model", "{}", local.view);
        wf.cancel(None).await.unwrap();
        wf.start("choose_brain", &args, Origin::Voice)
            .await
            .unwrap();
        // Codex has one model with one level: nothing to choose, no step.
        let codex = wf.spoken("Codex").await.unwrap();
        assert_ne!(codex.view["step"]["id"], "setup-model", "{}", codex.view);
        let choices = host.0.lock().unwrap();
        assert_eq!(choices[0].provider, "local");
        assert_eq!(choices[1].provider, "codex-cli");
    }

    #[tokio::test]
    async fn ordinal_and_click_choose_the_same_displayed_card() {
        let h = Arc::new(Host::default());
        let stage = Stage::new("fr");
        let host: Arc<dyn super::super::WorkflowHost> = Arc::new(FakeHost::default());
        let wf = Workflows::with(
            stage.clone(),
            host.clone(),
            vec![Arc::new(Def { brains: h.clone() })],
            IDLE_TIMEOUT,
        );
        wf.start("choose_brain", &Map::new(), Origin::Voice)
            .await
            .unwrap();
        assert!(wf.spoken("pas le deuxième").await.is_none());
        let done = wf.spoken("le deuxième").await.unwrap();
        assert_eq!(done.view["done"], true);
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
        };
        let mut chooser = Chooser::new(h.clone(), report(), Lang::French, false);
        let Expect::Choice { options } = &chooser.step.expects else {
            panic!()
        };
        // Each card names its provider's section, which carries the
        // provider's icon (the one mapping).
        assert_eq!(options[0].group.as_deref(), Some("claude-cli"));
        assert_eq!(chooser.step.groups[0].icon, Some("claude"));
        let id = options[1].id.clone();
        chooser.answer(&ctx, Input::Choice(id)).await.unwrap();
        let choices = h.0.lock().unwrap();
        assert_eq!(choices.len(), 2);
        assert_eq!(choices[0], choices[1]);
        // The brain in use (Claude Code) is listed first: the second card
        // is its second model.
        assert_eq!(choices[0].provider, "claude-cli");
        assert_eq!(choices[0].model.as_deref(), Some("haiku"));
    }

    #[test]
    fn the_recommended_model_says_so_on_its_card() {
        let mut r = report();
        let cc = r
            .brains
            .iter_mut()
            .find(|b| b.provider == "claude-cli")
            .unwrap();
        cc.models
            .iter_mut()
            .find(|m| m.id == "haiku")
            .unwrap()
            .recommended = true;
        for (fr, words) in [
            (true, "Recommandé pour la conversation"),
            (false, "Recommended for conversation"),
        ] {
            let chooser = Chooser::new(Arc::new(Host::default()), r.clone(), lang_for(fr), false);
            let marked: Vec<_> = chooser
                .cards
                .iter()
                .filter(|o| o.badge.as_deref() == Some(words))
                .map(|o| (o.group.as_deref(), o.label.as_str()))
                .collect();
            assert_eq!(marked.len(), 1, "{marked:?}");
            assert_eq!(marked[0].0, Some("claude-cli"));
            assert!(marked[0].1.contains("Haiku") && !marked[0].1.contains("Claude Code"));
        }
    }

    #[test]
    fn the_list_is_one_section_per_provider_the_one_in_use_first() {
        let c = Chooser::new(Arc::new(Host::default()), report(), Lang::English, false);
        let groups: Vec<&str> = c.step.groups.iter().map(|g| g.id.as_str()).collect();
        // The provider in use, then the others in the settings' order.
        assert_eq!(
            groups,
            [
                "claude-cli",
                "local",
                "anthropic",
                "openai",
                "google",
                "codex-cli"
            ]
        );
        assert!(c.step.groups[0].current);
        assert_eq!(c.step.groups.iter().filter(|g| g.current).count(), 1);
        assert!(c.step.groups.iter().all(|g| g.icon.is_some()));
        // Its model in use first and marked; a card is titled by its model
        // alone, under its provider's section.
        assert_eq!(c.cards[0].group.as_deref(), Some("claude-cli"));
        assert_eq!(c.cards[0].current, Some(crate::current::Role::InUse));
        assert_eq!(c.cards.iter().filter(|o| o.current.is_some()).count(), 1);
        assert!(c.cards.iter().all(|o| !o.label.contains("Claude Code")));
        let local: Vec<&str> = c
            .cards
            .iter()
            .filter(|o| o.group.as_deref() == Some("local"))
            .map(|o| o.label.as_str())
            .collect();
        assert_eq!(local.len(), 2);
        assert_eq!(local[0], "Gemma 4 12B");
        // The page gets the sections with the options.
        let scene = serde_json::to_value(super::super::render(&c.step, Lang::English)).unwrap();
        let text = scene.to_string();
        assert!(text.contains("\"groups\"") && text.contains("\"group\":\"claude-cli\""));
    }

    #[test]
    fn a_provider_without_a_listed_model_keeps_its_section_and_its_action() {
        let mut r = report();
        let mut agy = crate::brains::tests::entry("agy-cli", "Antigravity", "ready", vec![]);
        agy.models_from = "configured".into();
        r.brains.push(agy);
        let c = Chooser::new(Arc::new(Host::default()), r, Lang::English, false);
        let g = c.step.groups.iter().find(|g| g.id == "agy-cli").unwrap();
        // Its models were never listed: the section says so.
        assert!(g.meta.as_deref().unwrap().contains("listed once"));
        let mine: Vec<_> = c
            .cards
            .iter()
            .filter(|o| o.group.as_deref() == Some("agy-cli"))
            .collect();
        assert_eq!(mine.len(), 1);
        assert!(!mine[0].label.is_empty());
    }

    #[test]
    fn a_provider_named_shows_its_own_models_only() {
        let h: Arc<Host> = Arc::new(Host::default());
        let c = Chooser::with_installed(
            h.clone(),
            report(),
            Lang::French,
            false,
            &[],
            Some("codex-cli"),
        );
        assert_eq!(c.step.groups.len(), 1);
        assert_eq!(c.step.groups[0].id, "codex-cli");
        assert!(c.step.title.contains("Codex"));
        assert_eq!(c.cards.len(), 1);
        assert_eq!(c.choices[0].provider, "codex-cli");
        assert_eq!(c.choices[0].model.as_deref(), Some("gpt-6-luna"));
        // A provider the listing does not hold: the whole list.
        let all = Chooser::with_installed(h, report(), Lang::French, false, &[], Some("agy-cli"));
        assert_eq!(all.step.groups.len(), 6);
    }

    /// A provider whose models take different levels, one in use at a
    /// level, as a program's folded list gives them.
    fn levelled() -> BrainsReport {
        let mut a = crate::brains::tests::model("model-a", &["low", "medium", "high", "xhigh"]);
        a.name = Some("Model A".into());
        a.default_effort = Some("high".into());
        a.current = true;
        let mut b = crate::brains::tests::model("model-b", &["low", "medium", "high"]);
        b.name = Some("Model B".into());
        b.default_effort = Some("medium".into());
        let mut o = crate::brains::tests::model("model-o", &[]);
        o.name = Some("Model O (Two)".into());
        let mut agy = crate::brains::tests::entry(
            "agy-cli",
            "Antigravity (CLI)",
            crate::brains::READY,
            vec![a, b, o],
        );
        agy.current = true;
        agy.model = "model-a".into();
        agy.effort = Some("high".into());
        BrainsReport {
            brains: vec![agy],
            pending: None,
        }
    }

    /// Answers a fixed report and records the switches, which it applies
    /// as asked.
    struct Fixed(BrainsReport, std::sync::Mutex<Vec<BrainChoice>>);
    #[async_trait]
    impl BrainsHost for Fixed {
        async fn brains(&self) -> BrainsReport {
            self.0.clone()
        }
        async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
            self.1.lock().unwrap().push(c.clone());
            Ok(SwitchOutcome {
                provider: c.provider.clone(),
                provider_name: c.provider.clone(),
                model: c.model.clone().unwrap_or_default(),
                effort: c.effort.clone(),
                status: "scheduled".into(),
                say_now: String::new(),
            })
        }
        fn open_settings(&self) {}
    }

    fn form(pairs: &[(&str, &str)]) -> Input {
        Input::Form(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), Value::from(*v)))
                .collect(),
        )
    }

    #[tokio::test]
    async fn the_setup_has_one_step_for_the_model_and_its_effort() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: Lang::English,
            stop: Default::default(),
        };
        // One model without levels to choose among: no step.
        let plain = Arc::new(Host::default());
        let mut c = Chooser::new(plain, report(), Lang::English, true);
        assert!(c.model_step("codex-cli", "gpt-6-luna").await.is_none());
        assert!(c.model_step("openai", "gpt-5.4").await.is_none());

        let h = Arc::new(Fixed(levelled(), Default::default()));
        let mut c = Chooser::new(h.clone(), levelled(), Lang::English, true);
        let (step, current, level) = c.model_step("agy-cli", "model-a").await.unwrap();
        assert_eq!(step.id, "setup-model");
        assert_eq!(
            (current.as_str(), level.as_deref()),
            ("model-a", Some("high"))
        );
        let Expect::Form { fields, .. } = &step.expects else {
            panic!()
        };
        // The models one per line, the one in use first and marked.
        assert_eq!(fields[0].kind, "radio");
        let models: Vec<(&str, &str)> = fields[0]
            .options
            .iter()
            .map(|o| (o.id.as_str(), o.label.as_str()))
            .collect();
        assert_eq!(
            models,
            [
                ("model-a", "Model A"),
                ("model-b", "Model B"),
                ("model-o", "Model O (Two)")
            ]
        );
        assert_eq!(fields[0].value.as_deref(), Some("model-a"));
        assert!(fields[0].options[0].current.is_some());
        // The effort follows the model: each model's own levels, its level
        // in use or its default shown; none for a model without levels.
        let effort = &fields[1];
        assert_eq!(
            (effort.kind, effort.follows.as_deref()),
            ("steps", Some("model"))
        );
        let levels: Vec<(&str, &str)> = effort
            .options
            .iter()
            .map(|o| (o.id.as_str(), o.label.as_str()))
            .collect();
        assert_eq!(
            levels,
            [
                ("low", "Low"),
                ("medium", "Medium"),
                ("high", "High"),
                ("xhigh", "Extra high")
            ]
        );
        assert!(effort.options.iter().all(|o| o.description.is_some()));
        let scopes: Vec<(&str, usize, Option<&str>)> = effort
            .by
            .iter()
            .map(|s| (s.when.as_str(), s.options.len(), s.value.as_deref()))
            .collect();
        assert_eq!(
            scopes,
            [("model-a", 4, Some("high")), ("model-b", 3, Some("medium"))]
        );
        assert_eq!(effort.value.as_deref(), Some("high"));
        // The scene passes the catalogue's checks.
        let scene = crate::workflows::render(&step, Lang::English);
        crate::stage::scene::check_host_tree(&scene, &Default::default()).unwrap();

        // Continue on what is in use changes nothing.
        let done = json!({"model": "model-a"});
        c.step = step.clone();
        c.setup_state = Setup::Model(
            "agy-cli".into(),
            current.clone(),
            level.clone(),
            done.clone(),
        );
        let next = c
            .answer(&ctx, form(&[("model", "model-a"), ("effort", "high")]))
            .await
            .unwrap();
        assert_eq!(next, Next::Done(done.clone()));
        assert!(h.1.lock().unwrap().is_empty());
        // Another level of the same model: recorded through the switch.
        c.setup_state = Setup::Model(
            "agy-cli".into(),
            current.clone(),
            level.clone(),
            done.clone(),
        );
        let Next::Done(out) = c
            .answer(&ctx, form(&[("model", "model-a"), ("effort", "xhigh")]))
            .await
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(
            (out["model"].as_str(), out["effort"].as_str()),
            (Some("model-a"), Some("xhigh"))
        );
        // Another model with the level shown for it; a model without
        // levels sends none.
        c.setup_state = Setup::Model(
            "agy-cli".into(),
            current.clone(),
            level.clone(),
            done.clone(),
        );
        c.answer(&ctx, form(&[("model", "model-b"), ("effort", "medium")]))
            .await
            .unwrap();
        c.setup_state = Setup::Model(
            "agy-cli".into(),
            current.clone(),
            level.clone(),
            done.clone(),
        );
        c.answer(&ctx, form(&[("model", "model-o")])).await.unwrap();
        // No model configured (the program's own default): confirming the
        // selection records the model and the level shown.
        c.setup_state = Setup::Model("agy-cli".into(), current, level, json!({"model": ""}));
        c.answer(&ctx, form(&[("model", "model-a"), ("effort", "high")]))
            .await
            .unwrap();
        let calls: Vec<(Option<String>, Option<String>)> =
            h.1.lock()
                .unwrap()
                .iter()
                .map(|c| (c.model.clone(), c.effort.clone()))
                .collect();
        let pair = |m: &str, e: Option<&str>| (Some(m.to_string()), e.map(String::from));
        assert_eq!(
            calls,
            [
                pair("model-a", Some("xhigh")),
                pair("model-b", Some("medium")),
                pair("model-o", None),
                pair("model-a", Some("high")),
            ]
        );

        // A level asked with the start is shown chosen where the model
        // declares it.
        c.wanted_effort = Some("xhigh".into());
        let (step, ..) = c.model_step("agy-cli", "model-a").await.unwrap();
        let Expect::Form { fields, .. } = &step.expects else {
            panic!()
        };
        let shown: Vec<Option<&str>> = fields[1].by.iter().map(|s| s.value.as_deref()).collect();
        assert_eq!(shown, [Some("xhigh"), Some("medium")]);
        assert_eq!(c.wanted_effort, None);
    }

    #[tokio::test]
    async fn the_list_shows_base_models_and_changes_the_effort_of_the_one_in_use() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: Lang::English,
            stop: Default::default(),
        };
        let h = Arc::new(Fixed(levelled(), Default::default()));
        let mut c = Chooser::new(h.clone(), levelled(), Lang::English, false);
        // One card per model; the one in use first, with its level.
        let cards: Vec<(&str, Option<&str>)> = c
            .cards
            .iter()
            .map(|o| (o.label.as_str(), o.badge.as_deref()))
            .collect();
        assert_eq!(
            cards,
            [
                ("Model A", Some("High")),
                ("Model B", None),
                ("Model O (Two)", None)
            ]
        );
        assert!(c.cards[0].current.is_some());
        // Under the presence: the base model and its level.
        let badge = crate::stage::protocol::BrainBadge::from_report(&levelled()).unwrap();
        assert_eq!(
            (badge.model.as_str(), badge.effort.as_deref()),
            ("Model A", Some("high"))
        );
        // The window's line: the level on the model answering now.
        let lines = brains::lines(&levelled(), &[]);
        assert_eq!(
            lines[0]
                .models
                .iter()
                .map(|m| (m.name.as_str(), m.effort.as_deref()))
                .collect::<Vec<_>>(),
            [
                ("Model A", Some("high")),
                ("Model B", None),
                ("Model O (Two)", None)
            ]
        );
        // Its effort control: the model's levels, the one in use chosen.
        let control = &c.step.body[0];
        assert_eq!(control.id, EFFORT_CONTROL);
        assert_eq!(control.props["kind"], "steps");
        assert_eq!(control.props["value"], "high");
        assert_eq!(control.props["options"].as_array().unwrap().len(), 4);
        let scene = crate::workflows::render(&c.step(), Lang::English);
        crate::stage::scene::check_host_tree(&scene, &Default::default()).unwrap();
        // A change is the switch of the same brain at that level; the
        // list stays, the control on the new level.
        let next = c
            .answer(&ctx, Input::Action("effort-low".into()))
            .await
            .unwrap();
        assert_eq!(next, Next::Show);
        let calls = h.1.lock().unwrap().clone();
        assert_eq!(calls.len(), 1);
        assert_eq!(
            (
                calls[0].provider.as_str(),
                calls[0].model.as_deref(),
                calls[0].effort.as_deref()
            ),
            ("agy-cli", Some("model-a"), Some("low"))
        );
        assert_eq!(c.step.body[0].props["value"], "low");
        // A card still chooses its model, with no level of its own.
        c.answer(&ctx, Input::Choice("brain1".into()))
            .await
            .unwrap();
        let calls = h.1.lock().unwrap().clone();
        assert_eq!(
            (calls[1].model.as_deref(), calls[1].effort.as_deref()),
            (Some("model-b"), None)
        );
        // A model in use without levels to choose among: no control.
        let mut plain = levelled();
        plain.brains[0].model = "model-o".into();
        plain.brains[0].effort = None;
        plain.brains[0].models[0].current = false;
        plain.brains[0].models[2].current = true;
        let c = Chooser::new(Arc::new(Host::default()), plain, Lang::English, false);
        assert!(c.step.body.is_empty());
        assert_eq!(c.cards[0].badge, None);
    }

    #[tokio::test]
    async fn a_start_with_a_provider_lists_that_provider() {
        let wf = Workflows::with(
            Stage::new("en"),
            Arc::new(FakeHost::default()),
            vec![Arc::new(Def {
                brains: Arc::new(Host::default()),
            })],
            IDLE_TIMEOUT,
        );
        let args = json!({"provider": "codex-cli"})
            .as_object()
            .unwrap()
            .clone();
        let start = wf
            .start("choose_brain", &args, Origin::Voice)
            .await
            .unwrap();
        let options = start.view["step"]["expects"]["options"].as_array().unwrap();
        assert_eq!(options.len(), 1, "{}", start.view);
    }

    #[test]
    fn the_choice_declares_its_provider_model_and_effort() {
        let def = Def {
            brains: Arc::new(Host::default()),
        };
        let keys: Vec<(&str, Ty)> = def.params().iter().map(|p| (p.key, p.ty)).collect();
        assert_eq!(
            keys,
            [
                ("provider", Ty::Provider),
                ("model", Ty::Choice),
                ("effort", Ty::Effort)
            ]
        );
        assert!(def.params().iter().all(|p| !p.required && !p.user_only));
    }

    fn ctx_parts() -> (Arc<Stage>, Arc<dyn super::super::WorkflowHost>) {
        (Stage::new("fr"), Arc::new(FakeHost::default()))
    }

    #[tokio::test]
    async fn setup_lists_installed_programs_first_and_folds_the_other_options() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
        };
        let mut r = report();
        let local = r.brains.iter_mut().find(|b| b.provider == "local").unwrap();
        local.models[0].memory_bytes = Some(9_500_000_000);
        local.models[0].fit = Some("does_not_fit".into());
        let installed = [
            ("grok-cli".to_string(), CliPresence::Usable),
            ("codex-cli".to_string(), CliPresence::NeedsSignIn),
        ];
        let mut c = Chooser::with_installed(
            Arc::new(Host::default()),
            r,
            Lang::French,
            true,
            &installed,
            None,
        );
        let ids = |s: &Step| {
            let Expect::Choice { options } = &s.expects else {
                panic!("{s:?}")
            };
            options.iter().map(|o| o.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(
            ids(&c.step),
            [
                "codex-cli",
                "grok-cli",
                "claude-cli",
                "agy-cli",
                "opencode-cli",
                "copilot-cli",
                OTHERS
            ],
            "installed programs first, in their usual order"
        );
        c.answer(&ctx, Input::Choice(OTHERS.into())).await.unwrap();
        assert_eq!(c.step.id, "setup-others");
        assert!(c.step.can_back);
        assert_eq!(ids(&c.step), ["anthropic", "openai", "google", "local"]);
        let Expect::Choice { options } = &c.step.expects else {
            panic!()
        };
        let local = options.iter().find(|o| o.id == "local").unwrap();
        assert_eq!(
            local.description.as_deref(),
            Some(
                "Sur cet ordinateur · Gemma 4 12B · 9,5 Go de mémoire · ne tient pas en mémoire ici"
            )
        );
        assert!(
            options[0]
                .description
                .as_deref()
                .unwrap()
                .starts_with("Clé d’API")
        );
        assert!(c.back());
        assert_eq!(c.step.id, "setup-provider");
    }

    /// Set up with no model of its own, the host starts it on the model
    /// recommended for conversation (as `AppBrains::prepare`).
    #[derive(Default)]
    struct Recommends(std::sync::Mutex<Vec<BrainChoice>>);
    #[async_trait]
    impl BrainsHost for Recommends {
        async fn brains(&self) -> BrainsReport {
            let mut r = report();
            let cc = r
                .brains
                .iter_mut()
                .find(|b| b.provider == "claude-cli")
                .unwrap();
            cc.models
                .iter_mut()
                .find(|m| m.id == "haiku")
                .unwrap()
                .recommended = true;
            r
        }
        async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
            self.0.lock().unwrap().push(c.clone());
            Ok(SwitchOutcome {
                provider: c.provider.clone(),
                provider_name: "Claude Code".into(),
                model: c.model.clone().unwrap_or_else(|| "haiku".into()),
                effort: None,
                status: "switched".into(),
                say_now: String::new(),
            })
        }
        fn open_settings(&self) {}
    }

    #[tokio::test]
    async fn a_provider_set_up_offers_its_models_with_the_recommended_one_selected() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
        };
        for (pick, switches, model) in [("haiku", 1, "haiku"), ("opus", 2, "opus")] {
            let h = Arc::new(Recommends::default());
            let r = h.brains().await;
            let installed = [("claude-cli".to_string(), CliPresence::Usable)];
            let mut c = Chooser::with_installed(h.clone(), r, Lang::French, true, &installed, None);
            c.answer(&ctx, Input::Choice("claude-cli".into()))
                .await
                .unwrap();
            assert_eq!(c.progress(&ctx).await, Next::Show);
            assert_eq!(c.step.id, "setup-model");
            let Expect::Form { fields, .. } = &c.step.expects else {
                panic!("{:?}", c.step)
            };
            assert_eq!(fields[0].value.as_deref(), Some("haiku"));
            assert_eq!(fields[0].options[0].id, "haiku");
            assert!(
                fields[0].options[0]
                    .badge
                    .as_deref()
                    .unwrap_or_default()
                    .contains("Recommandé pour la conversation")
            );
            assert!(fields[0].help.as_deref().unwrap().contains("plus lents"));
            let mut m = Map::new();
            m.insert("model".into(), pick.into());
            let next = c.answer(&ctx, Input::Form(m)).await.unwrap();
            let Next::Done(done) = next else { panic!() };
            assert_eq!(done["model"], model);
            let calls = h.0.lock().unwrap();
            assert_eq!(calls.len(), switches);
            assert_eq!(calls[0].model, None, "set up on the recommended model");
            if switches == 2 {
                assert_eq!(calls[1].model.as_deref(), Some("opus"));
            }
        }
    }

    /// Set up with no model configured (the program's own default): the
    /// host reports none.
    #[derive(Default)]
    struct NoneConfigured(std::sync::Mutex<Vec<BrainChoice>>);
    #[async_trait]
    impl BrainsHost for NoneConfigured {
        async fn brains(&self) -> BrainsReport {
            report()
        }
        async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
            self.0.lock().unwrap().push(c.clone());
            Ok(SwitchOutcome {
                provider: c.provider.clone(),
                provider_name: "Claude Code".into(),
                model: c.model.clone().unwrap_or_default(),
                effort: None,
                status: "switched".into(),
                say_now: String::new(),
            })
        }
        fn open_settings(&self) {}
    }

    /// The model step shows a model selected even when none is configured:
    /// confirming it records that model, so the choice displayed is kept.
    #[tokio::test]
    async fn confirming_the_selected_model_records_it_when_none_was_configured() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
        };
        let h = Arc::new(NoneConfigured::default());
        let r = h.brains().await;
        let installed = [("claude-cli".to_string(), CliPresence::Usable)];
        let mut c = Chooser::with_installed(h.clone(), r, Lang::French, true, &installed, None);
        c.answer(&ctx, Input::Choice("claude-cli".into()))
            .await
            .unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(c.step.id, "setup-model");
        let Expect::Form { fields, .. } = &c.step.expects else {
            panic!("{:?}", c.step)
        };
        let shown = fields[0].value.clone().unwrap();
        let mut m = Map::new();
        m.insert("model".into(), shown.clone().into());
        let next = c.answer(&ctx, Input::Form(m)).await.unwrap();
        let Next::Done(done) = next else { panic!() };
        assert_eq!(done["model"], shown);
        let calls = h.0.lock().unwrap();
        assert_eq!(calls.last().unwrap().model.as_deref(), Some(shown.as_str()));
    }

    fn plan() -> CliInstallPlan {
        CliInstallPlan {
            name: "Codex".into(),
            method: "official install script".into(),
            download: Some("https://chatgpt.com/codex/install.sh".into()),
            command: "CODEX_NON_INTERACTIVE=1 /bin/sh install.sh".into(),
            docs: "https://github.com/openai/codex#installation".into(),
            skipped: vec![],
        }
    }

    fn manual() -> crate::brains::CliManual {
        crate::brains::CliManual {
            systems: vec![
                crate::brains::CliManualOs {
                    os: "macOS".into(),
                    this_computer: true,
                    commands: vec![
                        (
                            "official install script".into(),
                            "curl -fsSL https://chatgpt.com/codex/install.sh | sh".into(),
                        ),
                        ("Homebrew".into(), "brew install --cask codex".into()),
                        ("npm".into(), "npm install -g @openai/codex".into()),
                    ],
                },
                crate::brains::CliManualOs {
                    os: "Windows".into(),
                    this_computer: false,
                    commands: vec![(
                        "official install script".into(),
                        "irm https://chatgpt.com/codex/install.ps1 | iex".into(),
                    )],
                },
            ],
            docs: "https://github.com/openai/codex#installation".into(),
            sign_in: Some("codex login".into()),
        }
    }

    /// The old npm Codex of the user's test: under a Node that is not the
    /// active one, and it does not run.
    fn stale() -> CliStale {
        CliStale {
            path: "/Users/x/.nvm/versions/node/v20.19.5/bin/codex".into(),
            version: Some("0.115.0".into()),
            minimum: Some("0.163.0".into()),
            broken: true,
            uninstall: Some(
                "PATH=\"/Users/x/.nvm/versions/node/v20.19.5/bin:$PATH\" npm uninstall -g @openai/codex"
                    .into(),
            ),
        }
    }

    fn to_install(stale: Option<CliStale>, automatic: bool) -> CliCheck {
        CliCheck::Install(Box::new(CliInstall {
            name: "Codex".into(),
            stale,
            plan: if automatic {
                Ok(plan())
            } else {
                Err("official install script: curl or wget not found".into())
            },
            alt_plan: None,
            manual: manual(),
        }))
    }

    fn signed_out() -> CliCheck {
        CliCheck::SignIn(CliSignIn {
            name: "Codex".into(),
            command: "codex login".into(),
            methods: Vec::new(),
            left: None,
            terminal: false,
        })
    }

    /// A scripted host: `cli_check` answers from `checks` in turn (the last
    /// one repeats); every installation, terminal and page is counted.
    #[derive(Default)]
    struct Installer {
        checks: std::sync::Mutex<Vec<CliCheck>>,
        installs: std::sync::Mutex<u32>,
        install_methods: std::sync::Mutex<Vec<Option<String>>>,
        install_fails: Option<String>,
        configure_fails: Option<crate::ApiError>,
        configured: std::sync::Mutex<Vec<BrainChoice>>,
        opened: std::sync::Mutex<Vec<&'static str>>,
    }
    impl Installer {
        fn with(checks: Vec<CliCheck>) -> Self {
            Self {
                checks: std::sync::Mutex::new(checks),
                ..Default::default()
            }
        }
    }
    #[async_trait]
    impl BrainsHost for Installer {
        async fn brains(&self) -> BrainsReport {
            report()
        }
        async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
            if let Some(e) = &self.configure_fails {
                return Err(e.clone());
            }
            self.configured.lock().unwrap().push(c.clone());
            Ok(SwitchOutcome {
                provider: c.provider.clone(),
                provider_name: "Codex".into(),
                model: String::new(),
                effort: None,
                status: "switched".into(),
                say_now: String::new(),
            })
        }
        fn open_settings(&self) {}
        async fn cli_check(&self, _: &BrainChoice) -> ApiResult<CliCheck> {
            let mut c = self.checks.lock().unwrap();
            Ok(if c.len() > 1 {
                c.remove(0)
            } else {
                c.first().cloned().unwrap_or(CliCheck::Ready)
            })
        }
        async fn install_cli(
            &self,
            _: &BrainChoice,
            method: Option<&str>,
            on_line: &brains::OnLine,
            _: &tokio_util::sync::CancellationToken,
        ) -> ApiResult<String> {
            on_line("installing");
            *self.installs.lock().unwrap() += 1;
            self.install_methods
                .lock()
                .unwrap()
                .push(method.map(String::from));
            match &self.install_fails {
                Some(e) => Err(crate::ApiError::failed(e.clone())),
                None => Ok("Codex is installed.".into()),
            }
        }
        async fn open_sign_in(&self, _: &BrainChoice) -> ApiResult<()> {
            self.opened.lock().unwrap().push("sign-in");
            Ok(())
        }
        async fn open_terminal(&self) -> ApiResult<()> {
            self.opened.lock().unwrap().push("terminal");
            Ok(())
        }
        async fn open_install_page(&self, _: &BrainChoice) -> ApiResult<()> {
            self.opened.lock().unwrap().push("page");
            Ok(())
        }
    }

    fn empty() -> BrainsReport {
        BrainsReport {
            brains: vec![],
            pending: None,
        }
    }

    fn body(step: &Step) -> String {
        serde_json::to_string(&step.body).unwrap()
    }

    /// Chooses Codex on the setup cards and runs the check.
    fn lang_for(fr: bool) -> Lang {
        if fr { Lang::French } else { Lang::English }
    }

    async fn choose_codex(h: &Arc<Installer>, ctx: &Ctx<'_>, fr: bool) -> Chooser {
        let mut c = Chooser::with_installed(h.clone(), empty(), lang_for(fr), true, &[], None);
        c.answer(ctx, Input::Choice("codex-cli".into()))
            .await
            .unwrap();
        assert_eq!(c.progress(ctx).await, Next::Show);
        c
    }

    fn texts(step: &Step) -> Vec<String> {
        step.body
            .iter()
            .filter(|n| n.props.get("copy") == Some(&Value::Bool(true)))
            .map(|n| n.props["text"].as_str().unwrap().to_string())
            .collect()
    }

    /// The first-run install: nothing runs before the trusted confirm with
    /// its box ticked; then sign-in, checked again, then the brain is set up.
    #[tokio::test]
    async fn a_missing_cli_installs_only_after_the_trusted_confirm_then_signs_in() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: cs_lang::Lang::English,
            stop: Default::default(),
        };
        let h = Arc::new(Installer::with(vec![
            to_install(None, true),
            signed_out(),
            signed_out(),
            CliCheck::Ready,
        ]));
        let c = Chooser::with_installed(
            h.clone(),
            empty(),
            Lang::English,
            true,
            &[("claude-cli".into(), CliPresence::Usable)],
            None,
        );
        let Expect::Choice { options } = &c.step.expects else {
            panic!()
        };
        assert_eq!(
            options[0].description.as_deref(),
            Some("Claude Code (command-line tool) · Installed on this computer")
        );
        assert_eq!(
            options[1].description.as_deref(),
            Some("Codex (command-line tool) · Not installed: Clone Studio can install it")
        );
        let mut c = choose_codex(&h, &ctx, false).await;
        let step = c.step();
        assert_eq!(step.id, "install-cli");
        assert!(step.user_only());
        assert!(step.can_back);
        assert_eq!(
            step.say,
            "Codex is not installed on this computer. Would you like Clone Studio to download and install it?"
        );
        let Expect::Confirm {
            confirm,
            cancel,
            decline,
            ..
        } = &step.expects
        else {
            panic!()
        };
        assert_eq!(
            (confirm.as_str(), cancel.as_str()),
            ("Yes, install", "No, I will do it myself")
        );
        assert!(decline);
        assert!(body(&step).contains("https://chatgpt.com/codex/install.sh"));
        assert!(body(&step).contains("CODEX_NON_INTERACTIVE=1 /bin/sh install.sh"));
        // A spoken or relayed answer cannot stand for the click; an
        // unticked box is refused.
        assert!(
            c.answer(&ctx, Input::Choice("codex-cli".into()))
                .await
                .is_err()
        );
        assert!(c.answer(&ctx, Input::Choice("yes".into())).await.is_err());
        assert!(c.answer(&ctx, Input::Confirm(None)).await.is_err());
        assert!(
            super::super::voice::match_spoken(&step, "oui installe", cs_lang::Lang::English)
                .is_none()
        );
        assert_eq!(*h.installs.lock().unwrap(), 0);
        c.answer(
            &ctx,
            Input::Confirm(Some(crate::stage::Consent::from_card_gesture())),
        )
        .await
        .unwrap();
        assert!(c.step().cancellable);
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(*h.installs.lock().unwrap(), 1);
        assert_eq!(c.step().id, "sign-in");
        assert!(body(&c.step()).contains("codex login"));
        c.answer(&ctx, Input::Choice("check".into())).await.unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(c.step().id, "sign-in");
        assert!(c.step().notice.is_some());
        c.answer(&ctx, Input::Choice("check".into())).await.unwrap();
        let next = c.progress(&ctx).await;
        let Next::Done(done) = next else { panic!() };
        assert_eq!(done["status"], "switched");
        assert_eq!(done["say"], "Codex is installed.");
        assert_eq!(h.configured.lock().unwrap()[0].provider, "codex-cli");
    }

    /// The user's case: an old npm Codex found under another Node that
    /// does not run. Its card does not say installed, it is not sorted on
    /// top, and choosing it asks to install the current version.
    #[tokio::test]
    async fn a_found_but_unusable_cli_is_not_installed_and_leads_to_the_install_step() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
        };
        let h = Arc::new(Installer::with(vec![to_install(Some(stale()), true)]));
        let c = Chooser::with_installed(
            h.clone(),
            empty(),
            Lang::French,
            true,
            &[
                ("codex-cli".into(), CliPresence::Unusable(stale())),
                ("grok-cli".into(), CliPresence::Usable),
            ],
            None,
        );
        let Expect::Choice { options } = &c.step.expects else {
            panic!()
        };
        assert_eq!(
            options[0].id, "grok-cli",
            "only a usable program goes on top"
        );
        let codex = options.iter().find(|o| o.id == "codex-cli").unwrap();
        let d = codex.description.as_deref().unwrap();
        assert!(
            d.starts_with(
                "Codex (outil en ligne de commande) · Une ancienne version de Codex a été trouvée (0.115.0, dans /Users/x/.nvm/versions/node/v20.19.5/bin) : elle ne fonctionne pas et ne peut pas être utilisée."
            ) || d.contains("(0.115.0, dans ~"),
            "{d}"
        );
        assert!(!d.contains("Installé"), "{d}");
        assert_eq!(codex.label, "ChatGPT");
        let c = choose_codex(&h, &ctx, true).await;
        let step = c.step();
        assert_eq!(step.id, "install-cli");
        assert!(step.user_only());
        assert!(
            step.notice
                .as_deref()
                .unwrap()
                .starts_with("Une ancienne version de Codex a été trouvée (0.115.0"),
            "{:?}",
            step.notice
        );
        assert!(step.say.ends_with(
            "Voulez-vous que Clone Studio télécharge et installe la version actuelle ?"
        ));
        assert_eq!(*h.installs.lock().unwrap(), 0);
    }

    /// "No": the manual commands of every OS (this one first), each with
    /// Copy, the sign-in command and the old copy's removal; a terminal,
    /// the vendor's page; "Back" returns to the cards. Then "Done, check":
    /// not found, too old, not signed in, ready.
    #[tokio::test]
    async fn declining_shows_the_manual_commands_and_done_check_says_what_is_missing() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
        };
        let h = Arc::new(Installer::with(vec![
            to_install(Some(stale()), true),
            to_install(None, true),
            to_install(
                Some(CliStale {
                    broken: false,
                    version: Some("0.150.0".into()),
                    path: "/opt/homebrew/bin/codex".into(),
                    uninstall: None,
                    ..stale()
                }),
                true,
            ),
            signed_out(),
            CliCheck::Ready,
        ]));
        let mut c = choose_codex(&h, &ctx, true).await;
        c.answer(&ctx, Input::Action("decline".into()))
            .await
            .unwrap();
        let step = c.step();
        assert_eq!(step.id, "install-manual");
        assert!(step.can_back);
        assert_eq!(*h.installs.lock().unwrap(), 0, "no is no");
        let mut want: Vec<String> = manual()
            .systems
            .iter()
            .flat_map(|s| s.commands.iter().map(|(_, l)| l.clone()))
            .collect();
        want.push("codex login".into());
        want.push(stale().uninstall.unwrap());
        assert_eq!(
            texts(&step),
            want,
            "exactly the host's commands, each copyable"
        );
        let b = body(&step);
        assert!(b.contains("macOS (cet ordinateur)"), "{b}");
        assert!(b.find("macOS").unwrap() < b.find("Windows").unwrap());
        let Expect::Choice { options } = &step.expects else {
            panic!()
        };
        assert_eq!(
            options.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(),
            ["check", "open-terminal", "open-docs", "install"]
        );
        c.answer(&ctx, Input::Choice("open-terminal".into()))
            .await
            .unwrap();
        c.answer(&ctx, Input::Choice("open-docs".into()))
            .await
            .unwrap();
        assert_eq!(*h.opened.lock().unwrap(), ["terminal", "page"]);
        assert_eq!(c.step().id, "install-manual");
        assert!(c.step().notice.is_some());
        // Not found.
        c.answer(&ctx, Input::Choice("check".into())).await.unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(c.step().id, "install-manual");
        assert!(
            c.step()
                .notice
                .unwrap()
                .starts_with("Codex est toujours introuvable")
        );
        // Too old.
        c.answer(&ctx, Input::Choice("check".into())).await.unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        let notice = c.step().notice.unwrap();
        assert!(
            notice.contains("0.150.0") && notice.contains("il faut au moins la 0.163.0"),
            "{notice}"
        );
        // Not signed in: the sign-in step says what is left.
        c.answer(&ctx, Input::Choice("check".into())).await.unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(c.step().id, "sign-in");
        assert_eq!(
            c.step().notice.as_deref(),
            Some("Codex est installé. Il reste à vous connecter.")
        );
        // Ready.
        c.answer(&ctx, Input::Choice("check".into())).await.unwrap();
        let next = c.progress(&ctx).await;
        assert!(matches!(next, Next::Done(_)));
        assert_eq!(h.configured.lock().unwrap().len(), 1);
        assert_eq!(*h.installs.lock().unwrap(), 0);
        // "Back" from the manual commands: the provider cards.
        let h = Arc::new(Installer::with(vec![to_install(None, true)]));
        let mut c = choose_codex(&h, &ctx, true).await;
        c.answer(&ctx, Input::Action("decline".into()))
            .await
            .unwrap();
        assert!(c.back());
        assert_eq!(c.step().id, "setup-provider");
        // Changed their mind: back to the question, still the click only.
        let mut c = choose_codex(&h, &ctx, true).await;
        c.answer(&ctx, Input::Action("decline".into()))
            .await
            .unwrap();
        c.answer(&ctx, Input::Choice("install".into()))
            .await
            .unwrap();
        assert_eq!(c.step().id, "install-cli");
        assert!(c.step().user_only());
    }

    /// The confirm's "No" button is a decline the workflow answers, not the
    /// end of the workflow; other confirms keep their cancel.
    #[test]
    fn the_install_confirm_declines_into_the_workflow() {
        let stage = Stage::new("fr");
        let h: Arc<dyn BrainsHost> = Arc::new(Installer::default());
        let c = Chooser::new(h, empty(), Lang::French, true);
        let mut install = c.confirm_step(
            &CliInstall {
                name: "Codex".into(),
                stale: None,
                plan: Ok(plan()),
                alt_plan: None,
                manual: manual(),
            },
            &plan(),
        );
        let press = |v: &str| crate::stage::Answer::Event {
            id: "answer".into(),
            name: crate::stage::protocol::EventName::Press,
            value: json!(v),
        };
        assert!(matches!(
            super::super::click_input(&install, press("cancel"), &stage),
            super::super::Click::Input(Input::Action(a)) if a == "decline"
        ));
        assert!(matches!(
            super::super::click_input(&install, press("confirm"), &stage),
            super::super::Click::Input(Input::Confirm(None))
        ));
        if let Expect::Confirm { decline, .. } = &mut install.expects {
            *decline = false;
        }
        assert!(matches!(
            super::super::click_input(&install, press("cancel"), &stage),
            super::super::Click::Cancel
        ));
    }

    /// No branch ends the setup silently: a failed check, a failed or
    /// cancelled installation, an installation that leaves the program
    /// unusable, a set-up refused, and no automatic method each land on a
    /// step with a notice and a way forward.
    #[tokio::test]
    async fn no_branch_ends_without_a_step_that_says_why() {
        let (stage, host) = ctx_parts();
        let fr = true;
        let lang = lang_for(fr);
        let way_forward = |s: &Step| {
            assert!(
                s.notice.as_deref().is_some_and(|n| !n.trim().is_empty()),
                "{s:?}"
            );
            let Expect::Choice { options } = &s.expects else {
                panic!("{s:?}")
            };
            assert!(!options.is_empty() || s.can_back);
        };
        // Installation fails, then is cancelled.
        for cancel in [false, true] {
            let ctx = Ctx {
                stage: &stage,
                host: &host,
                lang,
                stop: Default::default(),
            };
            let h = Arc::new(Installer {
                install_fails: Some("Pas de connexion au serveur de l’éditeur.".into()),
                ..Installer::with(vec![to_install(None, true)])
            });
            let mut c = choose_codex(&h, &ctx, fr).await;
            c.answer(
                &ctx,
                Input::Confirm(Some(crate::stage::Consent::from_card_gesture())),
            )
            .await
            .unwrap();
            if cancel {
                ctx.stop.cancel();
            }
            assert_eq!(c.progress(&ctx).await, Next::Show);
            assert_eq!(c.step().id, "install-manual");
            way_forward(&c.step());
            assert_eq!(
                c.step().notice.as_deref().unwrap(),
                if cancel {
                    "Installation annulée."
                } else {
                    "Pas de connexion au serveur de l’éditeur."
                }
            );
        }
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang,
            stop: Default::default(),
        };
        // Installed, still unusable (an older copy wins, say).
        let h = Arc::new(Installer::with(vec![
            to_install(None, true),
            to_install(Some(stale()), true),
        ]));
        let mut c = choose_codex(&h, &ctx, fr).await;
        c.answer(
            &ctx,
            Input::Confirm(Some(crate::stage::Consent::from_card_gesture())),
        )
        .await
        .unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(c.step().id, "install-manual");
        way_forward(&c.step());
        assert!(c.step().notice.unwrap().contains("Codex is installed."));
        // No automatic method here: the manual commands, with why.
        let h = Arc::new(Installer::with(vec![to_install(None, false)]));
        let c = choose_codex(&h, &ctx, fr).await;
        assert_eq!(c.step().id, "install-manual");
        way_forward(&c.step());
        assert!(c.step().notice.unwrap().contains("curl or wget not found"));
        let Expect::Choice { options } = &c.step().expects else {
            panic!()
        };
        assert!(options.iter().all(|o| o.id != "install"));
        // Usable but refused when set up: back to the cards with why.
        let h = Arc::new(Installer {
            configure_fails: Some(crate::ApiError::unavailable("Codex : modèle indisponible.")),
            ..Installer::with(vec![CliCheck::Ready])
        });
        let c = choose_codex(&h, &ctx, fr).await;
        assert_eq!(c.step().id, "setup-provider");
        way_forward(&c.step());
        // The check itself fails.
        struct Broken;
        #[async_trait]
        impl BrainsHost for Broken {
            async fn brains(&self) -> BrainsReport {
                report()
            }
            async fn switch(&self, _: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
                Err(crate::ApiError::unavailable("no"))
            }
            fn open_settings(&self) {}
            async fn cli_check(&self, _: &BrainChoice) -> ApiResult<CliCheck> {
                Err(crate::ApiError::failed("Home directory unavailable."))
            }
        }
        let mut c = Chooser::new(Arc::new(Broken), empty(), lang_for(fr), true);
        c.answer(&ctx, Input::Choice("codex-cli".into()))
            .await
            .unwrap();
        assert_eq!(c.progress(&ctx).await, Next::Show);
        assert_eq!(c.step().id, "setup-provider");
        way_forward(&c.step());
    }

    #[tokio::test]
    async fn macos_alt_plan_offers_standard_or_homebrew_and_passes_chosen_method() {
        let (stage, host) = ctx_parts();
        let ctx = Ctx {
            stage: &stage,
            host: &host,
            lang: Lang::French,
            stop: Default::default(),
        };
        let brew = CliInstallPlan {
            name: "Codex".into(),
            method: "Homebrew".into(),
            download: None,
            command: "brew install --cask codex".into(),
            docs: "https://github.com/openai/codex#installation".into(),
            skipped: vec![],
        };
        let check = CliCheck::Install(Box::new(CliInstall {
            name: "Codex".into(),
            stale: None,
            plan: Ok(plan()),
            alt_plan: Some(brew),
            manual: manual(),
        }));
        let h = Arc::new(Installer::with(vec![check, CliCheck::Ready]));
        let mut c = choose_codex(&h, &ctx, true).await;
        let step = c.step();
        let Expect::Confirm { confirm, alt, .. } = &step.expects else {
            panic!()
        };
        assert_eq!(confirm, "Oui, installation standard");
        assert_eq!(alt.as_deref(), Some("Installer avec Homebrew"));
        assert!(body(&step).contains("brew install --cask codex"));
        // Unticked box refused for alt too.
        assert!(c.answer(&ctx, Input::ConfirmAlt(None)).await.is_err());
        c.answer(
            &ctx,
            Input::ConfirmAlt(Some(crate::stage::Consent::from_card_gesture())),
        )
        .await
        .unwrap();
        let next = c.progress(&ctx).await;
        assert!(matches!(next, Next::Done(_)));
        assert_eq!(
            *h.install_methods.lock().unwrap(),
            vec![Some("Homebrew".to_string())]
        );
    }
}
