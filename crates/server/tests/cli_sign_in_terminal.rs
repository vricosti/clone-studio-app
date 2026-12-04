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

//! The sign-in step that mirrors a vendor program's own screen, end to end
//! on the stage with a scripted host (no program runs): the screen in a
//! terminal block, its numbered choices as buttons, the keys, the field for
//! the code, the link's button; what a model may not do there; what is kept
//! of the screen once the step is left (nothing); the vendor's methods when
//! the screen cannot be shown; the program stopped when the step is left.

use async_trait::async_trait;
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::{Origin, Workflows, choose_brain};
use cs_server::{
    ApiError, ApiResult, BrainChoice, BrainsHost, BrainsReport, CliCheck, CliSignIn,
    CliSignInMethod, CliSignInWay, CliTerminalInput, CliTerminalOption, CliTerminalView,
    SwitchOrigin, SwitchOutcome,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Words only the program's screen holds.
const HEADER: &str = "Choose how you want to use Zed-screen-words";
const FIRST: &str = "Sign in with the first-option-words";
const SECOND: &str = "Sign in with the second-option-words";
/// A code as a vendor's page would give it.
const PAGE_CODE: &str = "4/0AbCdEf-page-code";

#[derive(Default)]
struct Host {
    signed_in: Mutex<bool>,
    /// The screen once started.
    script: Mutex<CliTerminalView>,
    view: Mutex<Option<CliTerminalView>>,
    /// No pseudo-terminal on this host.
    start_fails: bool,
    started: AtomicU32,
    sent: Mutex<Vec<CliTerminalInput>>,
    stops: AtomicU32,
    switched: Mutex<Vec<String>>,
    /// A text sent signs the user in and ends the program.
    text_signs_in: bool,
    /// A press is refused, with this reason.
    refuses: Option<&'static str>,
}

fn option(number: u32, label: &str, selected: bool) -> CliTerminalOption {
    CliTerminalOption {
        number,
        label: label.into(),
        selected,
    }
}

fn menu() -> CliTerminalView {
    CliTerminalView {
        lines: vec![
            HEADER.into(),
            String::new(),
            format!("> 1. {FIRST}"),
            format!("  2. {SECOND}"),
            String::new(),
            "Press enter to continue".into(),
        ],
        cursor: Some((2, 0)),
        options: vec![option(1, FIRST, true), option(2, SECOND, false)],
        link: false,
        refused_link: false,
        running: true,
        revision: 1,
    }
}

#[async_trait]
impl BrainsHost for Host {
    async fn brains(&self) -> BrainsReport {
        BrainsReport {
            brains: vec![],
            pending: None,
        }
    }
    async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
        self.switched.lock().unwrap().push(c.provider.clone());
        Ok(SwitchOutcome {
            status: "switched".into(),
            provider: c.provider.clone(),
            provider_name: "Codex".into(),
            model: String::new(),
            effort: None,
            say_now: String::new(),
        })
    }
    fn open_settings(&self) {}
    async fn cli_check(&self, c: &BrainChoice) -> ApiResult<CliCheck> {
        if c.provider != "codex-cli" || *self.signed_in.lock().unwrap() {
            return Ok(CliCheck::Ready);
        }
        let m = |id: &str, label: &str, way| CliSignInMethod {
            id: id.into(),
            label: label.into(),
            way,
        };
        Ok(CliCheck::SignIn(CliSignIn {
            name: "Codex".into(),
            command: "codex login".into(),
            methods: vec![
                m(
                    "chatgpt",
                    "Table method one",
                    CliSignInWay::Terminal("codex login".into()),
                ),
                m("device", "Table method two", CliSignInWay::Here),
            ],
            left: None,
            terminal: true,
        }))
    }
    async fn terminal_start(&self, _: &BrainChoice) -> ApiResult<()> {
        if self.start_fails {
            return Err(ApiError::unavailable("no pseudo-terminal"));
        }
        self.started.fetch_add(1, Ordering::SeqCst);
        *self.view.lock().unwrap() = Some(self.script.lock().unwrap().clone());
        Ok(())
    }
    async fn terminal_view(
        &self,
        _: &BrainChoice,
        seen: Option<u64>,
        wait: Duration,
    ) -> Option<CliTerminalView> {
        let now = || self.view.lock().unwrap().clone();
        if now().is_some_and(|v| Some(v.revision) == seen) {
            tokio::time::sleep(wait.min(Duration::from_millis(40))).await;
        }
        now()
    }
    async fn terminal_send(&self, _: &BrainChoice, input: CliTerminalInput) -> ApiResult<()> {
        if let Some(why) = self.refuses {
            return Err(ApiError::unavailable(why));
        }
        let mut g = self.view.lock().unwrap();
        let Some(view) = g.as_mut() else {
            return Err(ApiError::unavailable("Sign-in stopped."));
        };
        // The program answers a key: its screen changes.
        view.revision += 1;
        match &input {
            CliTerminalInput::Option(n) => {
                for o in &mut view.options {
                    o.selected = o.number == *n;
                }
            }
            CliTerminalInput::Text(_) if self.text_signs_in => {
                *self.signed_in.lock().unwrap() = true;
                view.running = false;
            }
            _ => {}
        }
        self.sent.lock().unwrap().push(input);
        Ok(())
    }
    fn sign_in_stop(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
        *self.view.lock().unwrap() = None;
    }
}

struct Env {
    stage: Arc<Stage>,
    wf: Arc<Workflows>,
    host: Arc<Host>,
}

fn env(host: Host) -> Env {
    let stage = Stage::new("en");
    let host = Arc::new(host);
    let wf = Workflows::with(
        stage.clone(),
        Arc::new(FakeHost::speaking("en")),
        vec![Arc::new(choose_brain::Def {
            brains: host.clone(),
        })],
        Duration::from_secs(600),
    );
    Env { stage, wf, host }
}

fn with_menu() -> Host {
    Host {
        script: Mutex::new(menu()),
        ..Default::default()
    }
}

impl Env {
    async fn event(&self, id: &str, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name,
            value: Some(value),
        });
    }

    async fn press(&self, id: &str) {
        self.event(id, EventName::Press, json!(null)).await;
    }

    async fn step(&self) -> Option<String> {
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        Some(
            self.wf.status().await?["step"]["id"]
                .as_str()
                .unwrap()
                .to_string(),
        )
    }

    async fn until(&self, id: &str) {
        for _ in 0..600 {
            if self.step().await.as_deref() == Some(id) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("step {id:?} never came: {:?}", self.step().await);
    }

    /// Waits until `ready` holds (the host answers on other tasks).
    async fn wait(&self, what: &str, ready: impl Fn() -> bool) {
        for _ in 0..400 {
            if ready() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("never: {what}");
    }

    /// The provider card, then "Sign in now": the user's click that starts
    /// the program's own screen.
    async fn sign_in_now(&self) {
        let args = json!({"setup": true}).as_object().unwrap().clone();
        self.wf
            .start("choose_brain", &args, Origin::Click)
            .await
            .unwrap();
        self.until("setup-provider").await;
        self.event("answer", EventName::Select, json!("codex-cli"))
            .await;
        self.until("sign-in").await;
        assert_eq!(self.host.started.load(Ordering::SeqCst), 0, "no click yet");
        self.event("answer", EventName::Select, json!("sign-in-now"))
            .await;
    }

    async fn on_the_screen(&self) {
        self.sign_in_now().await;
        self.until("sign-in-terminal").await;
    }

    fn scene(&self) -> String {
        serde_json::to_string(&self.stage.scene().unwrap()).unwrap()
    }

    fn sent(&self) -> Vec<CliTerminalInput> {
        self.host.sent.lock().unwrap().clone()
    }

    /// What the engine keeps and gives a model: the workflow's status and
    /// the model's view of the history.
    async fn for_a_model(&self) -> String {
        format!(
            "{:?}\n{}",
            self.wf.status().await,
            self.wf.history_context()
        )
    }

    /// Everything kept once a step is left: the scene, the resync, the
    /// status, the history.
    async fn kept(&self) -> String {
        format!(
            "{}\n{}\n{}",
            self.scene(),
            self.stage.resync().join("\n"),
            self.for_a_model().await
        )
    }

    async fn ended(&self) {
        for _ in 0..400 {
            if self.wf.status().await.is_none() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the workflow still runs: {:?}", self.step().await);
    }
}

#[tokio::test]
async fn the_programs_screen_is_shown_and_cropped_to_the_block() {
    // A host that crops nothing: 60 rows of 300 characters, a cursor
    // outside the block, more choices than buttons, a long label, a number
    // twice.
    let mut view = menu();
    view.lines.extend(vec!["\u{e9}".repeat(300); 60]);
    view.cursor = Some((45, 3));
    view.options = (1..=30)
        .map(|n| option(n, &format!("{FIRST} {}", "x".repeat(200)), n == 1))
        .collect();
    view.options
        .insert(1, option(1, "the same number again", false));
    let e = env(Host {
        script: Mutex::new(view),
        ..Default::default()
    });
    e.on_the_screen().await;
    assert_eq!(e.host.started.load(Ordering::SeqCst), 1);

    let scene = e.stage.scene().unwrap();
    let screen = scene.find("sign-in-screen").unwrap();
    assert_eq!(screen.kind, "terminal");
    assert_eq!(screen.props["label"], "Codex");
    let lines = screen.props["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 40);
    assert_eq!(lines[0], HEADER);
    assert!(
        lines
            .iter()
            .all(|l| l.as_str().unwrap().chars().count() <= 160)
    );
    assert!(screen.props.get("cursor").is_none(), "outside the block");

    let items = scene.find("act-options").unwrap().props["items"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(items.len(), 12, "a bounded number of buttons");
    assert_eq!(items[0]["id"], "1");
    assert_eq!(items[1]["id"], "2", "each number once");
    let label = items[0]["actions"][0]["label"].as_str().unwrap();
    assert!(label.starts_with(FIRST) && label.chars().count() <= 60);
    assert_eq!(items[0]["actions"][0]["id"], "choose");

    // The keys, the field with its Paste button, "Done, check", Back.
    for id in [
        "act-key-up",
        "act-key-down",
        "act-key-enter",
        "act-check",
        "back",
    ] {
        assert!(scene.find(id).is_some(), "{id}");
    }
    let answer = scene.find("answer").unwrap();
    assert_eq!(answer.kind, "form");
    assert_eq!(answer.props["fields"][0]["id"], "code");
    assert!(answer.props["fields"][0]["pasteLabel"].is_string());
    assert!(answer.props["fields"][0].get("value").is_none());
    // No link on the screen: its button is there, disabled.
    assert_eq!(scene.find("act-open-link").unwrap().props["disabled"], true);
}

#[tokio::test]
async fn nothing_of_the_screen_reaches_a_model_or_stays_once_the_step_is_left() {
    let e = env(with_menu());
    e.on_the_screen().await;
    // On the step: the user sees the screen, the engine's status and the
    // model's view of the history hold none of it.
    assert!(e.scene().contains(HEADER) && e.scene().contains(SECOND));
    let model = e.for_a_model().await;
    for words in [HEADER, FIRST, SECOND, "Press enter"] {
        assert!(!model.contains(words), "{words}: {model}");
    }
    // The model reads no action of the step but Back.
    let status = e.wf.status().await.unwrap();
    let actions: Vec<&str> = status["step"]["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    assert_eq!(actions, ["back"], "{status}");

    // Back: the program is stopped and nothing kept holds its screen.
    e.event("back", EventName::Press, json!(null)).await;
    e.until("setup-provider").await;
    assert_eq!(e.host.stops.load(Ordering::SeqCst), 1);
    let kept = e.kept().await;
    for words in [HEADER, FIRST, SECOND, "Press enter"] {
        assert!(!kept.contains(words), "{words}: {kept}");
    }
}

#[tokio::test]
async fn the_buttons_press_the_programs_keys() {
    let e = env(with_menu());
    e.on_the_screen().await;

    // A numbered choice: its number goes to the host, which selects it in
    // the program.
    e.event(
        "act-options",
        EventName::Press,
        json!({"item": "2", "action": "choose"}),
    )
    .await;
    e.wait("the choice", || e.sent().len() == 1).await;
    assert_eq!(e.sent(), [CliTerminalInput::Option(2)]);

    e.press("act-key-down").await;
    e.wait("Down", || e.sent().len() == 2).await;
    e.press("act-key-up").await;
    e.wait("Up", || e.sent().len() == 3).await;
    e.press("act-key-enter").await;
    e.wait("Enter", || e.sent().len() == 4).await;
    assert_eq!(
        e.sent()[1..],
        [
            CliTerminalInput::Down,
            CliTerminalInput::Up,
            CliTerminalInput::Enter
        ]
    );
    assert_eq!(e.step().await.as_deref(), Some("sign-in-terminal"));

    // A choice the screen does not show is not on the page (the stage
    // drops the press), and nothing is sent for it.
    e.event(
        "act-options",
        EventName::Press,
        json!({"item": "9", "action": "choose"}),
    )
    .await;
    // No link on the screen: the disabled button's press is dropped too.
    e.press("act-open-link").await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(e.sent().len(), 4);
}

#[tokio::test]
async fn a_press_the_program_refuses_says_why_on_the_step() {
    let e = env(Host {
        refuses: Some("The menu did not move."),
        ..with_menu()
    });
    e.on_the_screen().await;
    e.event(
        "act-options",
        EventName::Press,
        json!({"item": "2", "action": "choose"}),
    )
    .await;
    e.wait("the reason", || {
        e.scene().contains("The menu did not move.")
    })
    .await;
    assert_eq!(e.step().await.as_deref(), Some("sign-in-terminal"));
    // It stays while the screen is watched.
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(e.scene().contains("The menu did not move."));
}

#[tokio::test]
async fn the_code_goes_to_the_program_once_and_is_kept_nowhere() {
    let e = env(with_menu());
    e.on_the_screen().await;

    // Nothing typed: nothing sent.
    e.event("answer", EventName::Submit, json!({"code": "  "}))
        .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(e.sent().is_empty());

    e.event("answer", EventName::Submit, json!({"code": PAGE_CODE}))
        .await;
    e.wait("the code", || !e.sent().is_empty()).await;
    // The step comes back, its field empty.
    tokio::time::sleep(Duration::from_millis(300)).await;
    e.until("sign-in-terminal").await;
    e.wait("the step shown again", || {
        e.stage
            .scene()
            .is_some_and(|s| s.find("sign-in-screen").is_some())
    })
    .await;
    assert_eq!(e.sent(), [CliTerminalInput::Text(PAGE_CODE.into())]);
    let scene = e.stage.scene().unwrap();
    assert!(
        scene.find("answer").unwrap().props["fields"][0]
            .get("value")
            .is_none()
    );
    let kept = e.kept().await;
    assert!(!kept.contains(PAGE_CODE), "{kept}");
    assert!(!format!("{:?}", e.sent()).contains(PAGE_CODE));
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(e.sent().len(), 1, "sent once");
}

#[tokio::test]
async fn a_model_can_answer_nothing_on_the_step() {
    let e = env(with_menu());
    e.on_the_screen().await;
    let answer = json!({"code": PAGE_CODE});
    let by_answer =
        e.wf.answer_from_model(None, None, Some(&answer), None, None)
            .await;
    assert!(by_answer.is_err(), "{by_answer:?}");
    let by_values =
        e.wf.answer_from_model(None, None, None, answer.as_object(), None)
            .await;
    assert!(by_values.is_err(), "{by_values:?}");
    for action in [
        "key-enter",
        "key-down",
        "choose-1",
        "check",
        "open-link",
        "submit",
    ] {
        let by_press =
            e.wf.answer_from_model(None, None, None, None, Some(action))
                .await;
        assert!(by_press.is_err(), "{action}: {by_press:?}");
        // The interpreter's press of an action (a spoken request) finds
        // none of the program's keys either.
        assert!(e.wf.press_spoken(action).await.is_none(), "{action}");
    }
    // Speech names no key and no choice of the program.
    for said in ["Enter", "Down", "Send", "Done, check", "two", FIRST] {
        let _ = e.wf.spoken(said).await;
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(e.sent().is_empty(), "{:?}", e.sent());
    assert_eq!(e.step().await.as_deref(), Some("sign-in-terminal"));
    assert_eq!(e.host.stops.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_link_the_host_may_open_has_its_button_and_another_one_is_said() {
    let mut view = menu();
    view.link = true;
    let e = env(Host {
        script: Mutex::new(view),
        ..Default::default()
    });
    e.on_the_screen().await;
    let scene = e.stage.scene().unwrap();
    assert!(
        scene
            .find("act-open-link")
            .unwrap()
            .props
            .get("disabled")
            .is_none()
    );
    // The press asks the host for the link it holds: no address is passed.
    e.press("act-open-link").await;
    e.wait("the press", || !e.sent().is_empty()).await;
    assert_eq!(e.sent(), [CliTerminalInput::OpenLink]);
    e.wait("the notice", || {
        e.scene().contains("opened in your browser")
    })
    .await;

    // A link the host does not open: no button, and the step says so.
    {
        let mut g = e.host.view.lock().unwrap();
        let v = g.as_mut().unwrap();
        v.link = false;
        v.refused_link = true;
        v.revision += 1;
    }
    e.wait("the note", || e.scene().contains("does not open it"))
        .await;
    let scene = e.stage.scene().unwrap();
    assert_eq!(scene.find("act-open-link").unwrap().props["disabled"], true);
}

#[tokio::test]
async fn the_step_follows_the_screen_and_sends_nothing_when_it_is_still() {
    let e = env(with_menu());
    e.on_the_screen().await;
    // Still: no message goes to the page.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let rev = e.stage.rev();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(e.stage.rev(), rev, "nothing changed, nothing sent");

    // The program draws by itself: the block follows without a click, as
    // a patch (the scene's shape is the same: what is typed stays).
    let shape = |n: &cs_server::stage::protocol::Node| {
        n.walk()
            .iter()
            .map(|n| format!("{}:{}", n.id, n.kind))
            .collect::<Vec<_>>()
    };
    let before = shape(&e.stage.scene().unwrap());
    {
        let mut g = e.host.view.lock().unwrap();
        let v = g.as_mut().unwrap();
        v.lines = vec!["Paste the code shown by the page:".into()];
        v.options.clear();
        v.cursor = None;
        v.revision += 1;
    }
    e.wait("the new screen", || {
        e.scene().contains("Paste the code shown")
    })
    .await;
    assert!(!e.scene().contains(HEADER));
    let scene = e.stage.scene().unwrap();
    assert_eq!(shape(&scene), before);
    assert!(
        scene.find("act-options").unwrap().props["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // A program that draws all the time is shown a few times a second at
    // most.
    let rev = e.stage.rev();
    for i in 0..40 {
        {
            let mut g = e.host.view.lock().unwrap();
            let v = g.as_mut().unwrap();
            v.lines = vec![format!("frame {i}")];
            v.revision += 1;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let sent = e.stage.rev() - rev;
    assert!((1..=5).contains(&sent), "{sent} updates in one second");
}

#[tokio::test]
async fn done_check_sets_the_brain_up_once_signed_in_and_stops_the_program() {
    let e = env(with_menu());
    e.on_the_screen().await;
    // Not signed in yet: the screen stays, the program runs on.
    e.press("act-check").await;
    e.wait("not yet", || e.scene().contains("Not signed in yet"))
        .await;
    e.until("sign-in-terminal").await;
    assert_eq!(e.host.stops.load(Ordering::SeqCst), 0);
    assert!(e.scene().contains(HEADER));

    *e.host.signed_in.lock().unwrap() = true;
    e.press("act-check").await;
    e.ended().await;
    assert_eq!(*e.host.switched.lock().unwrap(), ["codex-cli"]);
    assert!(e.host.stops.load(Ordering::SeqCst) >= 1);
    assert!(e.host.view.lock().unwrap().is_none());
}

#[tokio::test]
async fn a_program_that_ends_signed_in_is_checked_without_a_click() {
    let e = env(Host {
        text_signs_in: true,
        ..with_menu()
    });
    e.on_the_screen().await;
    e.event("answer", EventName::Submit, json!({"code": PAGE_CODE}))
        .await;
    e.ended().await;
    assert_eq!(*e.host.switched.lock().unwrap(), ["codex-cli"]);
    assert_eq!(e.sent().len(), 1);

    // It ends by itself while the step waits: no click either.
    let e = env(with_menu());
    e.on_the_screen().await;
    *e.host.signed_in.lock().unwrap() = true;
    {
        let mut g = e.host.view.lock().unwrap();
        let v = g.as_mut().unwrap();
        v.running = false;
        v.revision += 1;
    }
    e.ended().await;
    assert_eq!(*e.host.switched.lock().unwrap(), ["codex-cli"]);
}

#[tokio::test]
async fn a_program_that_closes_without_a_sign_in_leads_to_its_methods() {
    let e = env(with_menu());
    e.on_the_screen().await;
    {
        let mut g = e.host.view.lock().unwrap();
        let v = g.as_mut().unwrap();
        v.running = false;
        v.revision += 1;
    }
    e.until("sign-in-method").await;
    let scene = e.scene();
    assert!(scene.contains("closed its sign-in screen"), "{scene}");
    assert!(scene.contains("Table method one"), "{scene}");
    assert!(!scene.contains(HEADER));
    assert!(e.host.stops.load(Ordering::SeqCst) >= 1);
}

#[tokio::test]
async fn without_a_pseudo_terminal_the_vendors_methods_are_listed() {
    let e = env(Host {
        start_fails: true,
        ..Default::default()
    });
    e.sign_in_now().await;
    e.until("sign-in-method").await;
    let scene = e.scene();
    assert!(scene.contains("could not be shown here"), "{scene}");
    assert!(scene.contains("Table method one") && scene.contains("Table method two"));
    // The table's flow is the way for the rest of the run: a method that
    // needs a terminal shows its command, and leaving it comes back to the
    // methods, not to the screen that failed.
    e.event("answer", EventName::Select, json!("chatgpt")).await;
    e.until("sign-in").await;
    assert!(!e.scene().contains("sign-in-now"), "{}", e.scene());
    e.event("answer", EventName::Select, json!("check")).await;
    e.until("sign-in-method").await;
    assert_eq!(e.host.started.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_program_that_ends_at_once_leads_to_the_methods() {
    let mut view = menu();
    view.lines = vec!["not a terminal".into()];
    view.options.clear();
    view.running = false;
    let e = env(Host {
        script: Mutex::new(view),
        ..Default::default()
    });
    e.sign_in_now().await;
    e.until("sign-in-method").await;
    assert!(
        e.scene().contains("could not be shown here"),
        "{}",
        e.scene()
    );
    assert!(!e.scene().contains("not a terminal"));
    assert!(e.host.stops.load(Ordering::SeqCst) >= 1);
    assert!(e.host.view.lock().unwrap().is_none());
}

/// The clock is paused: the eight seconds given to the screen pass at once.
#[tokio::test(start_paused = true)]
async fn a_screen_that_stays_blank_leads_to_the_methods() {
    let mut view = menu();
    view.lines = vec!["   ".into()];
    view.options.clear();
    let e = env(Host {
        script: Mutex::new(view),
        ..Default::default()
    });
    e.sign_in_now().await;
    e.until("sign-in-method").await;
    assert!(
        e.scene().contains("could not be shown here"),
        "{}",
        e.scene()
    );
    assert_eq!(e.host.started.load(Ordering::SeqCst), 1);
    assert!(e.host.stops.load(Ordering::SeqCst) >= 1);
    assert!(e.host.view.lock().unwrap().is_none(), "the program stopped");
}

#[tokio::test]
async fn the_end_of_the_workflow_stops_the_program() {
    let e = env(with_menu());
    e.on_the_screen().await;
    assert_eq!(e.host.stops.load(Ordering::SeqCst), 0);
    e.wf.cancel(None).await.unwrap();
    e.ended().await;
    assert!(e.host.stops.load(Ordering::SeqCst) >= 1);
    assert!(e.host.view.lock().unwrap().is_none());
    // Nothing shows the screen again once the workflow is gone.
    tokio::time::sleep(Duration::from_millis(700)).await;
    let kept = format!(
        "{}\n{}",
        e.stage.resync().join("\n"),
        e.wf.history_context()
    );
    assert!(!kept.contains(HEADER), "{kept}");
}
