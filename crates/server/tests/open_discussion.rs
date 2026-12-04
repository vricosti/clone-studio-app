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

//! `open_discussion` with a fake page: "go to WhatsApp and open the
//! discussion with Alice" opens the site, waits while the user signs in,
//! opens the discussion by the name as heard and ends there (nothing asked);
//! a name that fits none or several asks, with the page's discussions as
//! buttons; no clone or send task is started (the discussion open as the
//! recipient of a voice message: `open_files.rs`, `voice_message.rs`).

use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::open_discussion::read_request;
use cs_server::workflows::voice_message::{self, FakeMessages};
use cs_server::workflows::{Origin, PageReadiness, Workflows};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;

struct Env {
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    wf: Arc<Workflows>,
}

fn env(chats: Option<Vec<&str>>) -> Env {
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::default());
    *host.chats.lock().unwrap() = chats.map(|c| c.into_iter().map(String::from).collect());
    let msgs = Arc::new(FakeMessages::default());
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![
            Arc::new(cs_server::workflows::open_discussion::Def),
            Arc::new(voice_message::Def::new(msgs)),
            Arc::new(cs_server::workflows::clone_voice::Def),
        ],
        Duration::from_secs(600),
    );
    Env { stage, host, wf }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(80)).await;
}

impl Env {
    /// What the app does with the utterance: read in code, then started.
    async fn said(&self, text: &str) -> Value {
        let r = read_request(cs_lang::Lang::French, text).expect("read in code");
        let mut a = Map::new();
        if let Some(s) = r.site {
            a.insert("site".into(), s.into());
        }
        match r.person {
            Some(p) => a.insert("person".into(), p.into()),
            None => a.insert("site_only".into(), true.into()),
        };
        self.wf
            .start_for("open_discussion", &a, Origin::Click, text)
            .await
            .map(|o| o.view)
            .unwrap_or_else(|e| json!({"error": e.message}))
    }
    async fn step(&self) -> Option<String> {
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        self.wf
            .status()
            .await
            .and_then(|s| s["step"]["id"].as_str().map(String::from))
    }
    fn scene(&self) -> String {
        serde_json::to_string(&self.stage.scene()).unwrap()
    }
    async fn click(&self, id: &str, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name,
            value: Some(value),
        });
        settle().await;
        settle().await;
    }
}

#[tokio::test]
async fn one_sentence_opens_the_site_and_the_discussion() {
    let e = env(None);
    *e.host.readiness.lock().unwrap() = vec![
        PageReadiness::Loading,
        PageReadiness::SignIn,
        PageReadiness::Ready,
    ];
    // The page lists its discussions once the site is open.
    let host = e.host.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        *host.chats.lock().unwrap() = Some(vec!["Alice Taylor".into(), "Bob Miller".into()]);
    });
    let v = e
        .said("Va sur WhatsApp et ouvre la discussion avec Alice Taylor.")
        .await;
    assert_eq!(v["done"], true, "{v}");
    let calls = e.host.calls();
    assert!(
        calls.iter().any(|c| c == "open_site web.whatsapp.com"),
        "{calls:?}"
    );
    assert!(
        calls.iter().filter(|c| *c == "readiness").count() >= 3,
        "{calls:?}"
    );
    assert_eq!(e.host.asked.lock().unwrap().as_slice(), ["Alice Taylor"]);
    assert_eq!(e.host.opened.lock().unwrap().as_slice(), ["Alice Taylor"]);
    assert!(e.wf.status().await.is_none(), "nothing left on screen");
    assert!(e.wf.current_task().is_none(), "no clone task");
}

/// "Ouvre WhatsApp": the site opened, the sign-in waited for, nothing
/// asked, nothing opened.
#[tokio::test]
async fn a_site_alone_is_opened_and_waited_for() {
    let e = env(None);
    *e.host.readiness.lock().unwrap() = vec![PageReadiness::SignIn, PageReadiness::Ready];
    let v = e.said("ouvre WhatsApp").await;
    assert_eq!(v["done"], true, "{v}");
    assert_eq!(v["result"]["say"], "WhatsApp est ouvert.", "{v}");
    let calls = e.host.calls();
    assert!(
        calls.iter().any(|c| c == "open_site web.whatsapp.com"),
        "{calls:?}"
    );
    assert!(e.host.opened.lock().unwrap().is_empty());
    assert!(e.wf.status().await.is_none(), "nothing left on screen");
}

#[tokio::test]
async fn the_page_shown_is_the_site_when_none_is_said() {
    let e = env(Some(vec!["Alice Taylor", "Bob Miller"]));
    *e.host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
    let v = e.said("ouvre la discussion avec Bob").await;
    assert_eq!(v["done"], true, "{v}");
    assert_eq!(e.host.opened.lock().unwrap().as_slice(), ["Bob Miller"]);
    // No page and no site said: refused with what to say.
    let e = env(None);
    let v = e.said("ouvre la discussion avec Bob").await;
    assert!(
        v["error"].as_str().is_some_and(|m| m.contains("WhatsApp")),
        "{v}"
    );
}

#[tokio::test]
async fn only_a_failure_asks_and_the_answer_is_a_name_or_a_row() {
    let e = env(Some(vec!["Alice Taylor", "Alice Miller", "Bob Miller"]));
    *e.host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
    // Several fit: asked, the page's discussions as buttons.
    let v = e.said("ouvre la discussion avec Alice").await;
    assert_eq!(v["step"]["id"], "od-who", "{v}");
    let scene = e.scene();
    assert!(scene.contains("act-row-0"), "{scene}");
    // Said: the name heard, without the full stop speech to text adds.
    e.wf.spoken("Bob.").await.expect("the name, in code");
    settle().await;
    assert!(e.wf.status().await.is_none(), "opened");
    assert_eq!(
        e.host.asked.lock().unwrap().last().map(String::as_str),
        Some("Bob")
    );
    // None fits: asked again with why; a row pressed opens it.
    let e = env(Some(vec!["Alice Taylor", "Bob Miller", "Carol"]));
    *e.host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
    let v = e.said("ouvre la discussion avec Dave").await;
    assert_eq!(v["step"]["id"], "od-who", "{v}");
    assert!(e.scene().contains("Dave"), "why, with the name");
    e.click("act-row-2", EventName::Press, json!(null)).await;
    assert_eq!(e.step().await, None);
    assert!(
        e.host.calls().iter().any(|c| c.contains("Carol")),
        "{:?}",
        e.host.calls()
    );
}

/// A site given without a person, from any origin (the interpreter's or a
/// model's start, without the code path's own flag): the site opened,
/// nothing asked. Without a site either, the discussion is asked as before.
#[tokio::test]
async fn a_site_without_a_person_opens_the_site_whoever_starts_it() {
    for origin in [Origin::Voice, Origin::Model] {
        let e = env(None);
        let mut a = Map::new();
        a.insert("site".into(), "whatsapp".into());
        let v =
            e.wf.start_for("open_discussion", &a, origin, "ouvre WhatsApp")
                .await
                .map(|o| o.view)
                .unwrap();
        assert_eq!(v["done"], true, "{origin:?}: {v}");
        assert_eq!(v["result"]["say"], "WhatsApp est ouvert.", "{v}");
        assert!(e.host.opened.lock().unwrap().is_empty());
        assert!(e.wf.status().await.is_none());
    }
    // The page shown, nobody and no site named: whose discussion is asked
    // (the site shown is not taken as a site named).
    let e = env(Some(vec!["Alice Taylor", "Bob Miller"]));
    *e.host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
    let v =
        e.wf.start_for(
            "open_discussion",
            &Map::new(),
            Origin::Model,
            "ouvre une discussion",
        )
        .await
        .map(|o| o.view)
        .unwrap();
    assert_eq!(v["step"]["id"], "od-who", "{v}");
}
