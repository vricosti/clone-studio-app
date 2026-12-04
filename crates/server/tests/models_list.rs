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

//! The models of a family on the stage (`models_list`): the installed ones
//! first and marked, then those that can be installed; an item's Install,
//! clicked or said, files the normal install request and downloads
//! nothing. And `request_model_install` with a name several models fit.
//! A fake engine: no model, no device.

use async_trait::async_trait;
use cs_engine::facts::{ReportInputs, build};
use cs_engine::stt::STT_MODELS;
use cs_engine::{ModelId, ModelInfo, SttModelInfo, Transcription, VoiceMeta};
use cs_server::clone_queue::{CloneQueue, Notify};
use cs_server::model_install::RecordedInstalls;
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::models_list::{Def, ModelUseHost, StudioModels, VoiceUse};
use cs_server::workflows::{Origin, Workflows};
use cs_server::{
    AgentCloneQueue, ApiError, ApiResult, BrainEntry, BrainsHost, BrainsReport, CliPresence,
    Generated, ModelFacts, Studio, SwitchOrigin, SwitchOutcome, Tools,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The speech-to-text model installed and in use.
const ACTIVE: &str = "qwen3-asr-0.6b-q8_0";

struct Fake {
    root: PathBuf,
    /// The machine's memory.
    total: Option<u64>,
    /// The speech-to-text model in use (installed).
    active: Mutex<String>,
    /// Other speech-to-text models installed.
    installed: Vec<String>,
    /// What the user made the one in use, in order (`stt:` / `voice:`).
    used: Mutex<Vec<String>>,
}

impl Fake {
    fn active(&self) -> String {
        self.active.lock().unwrap().clone()
    }
    fn stt_installed(&self, id: &str) -> bool {
        id == ACTIVE || id == self.active() || self.installed.iter().any(|i| i == id)
    }
}

#[async_trait]
impl ModelUseHost for Fake {
    async fn use_speech_to_text(&self, id: &str) -> ApiResult<()> {
        assert!(self.stt_installed(id), "{id}");
        *self.active.lock().unwrap() = id.to_string();
        self.used.lock().unwrap().push(format!("stt:{id}"));
        Ok(())
    }
    async fn use_voice(&self, id: &str) -> ApiResult<VoiceUse> {
        self.used.lock().unwrap().push(format!("voice:{id}"));
        Ok(VoiceUse::Choose)
    }
}

#[async_trait]
impl Studio for Fake {
    async fn voices(&self) -> Vec<VoiceMeta> {
        Vec::new()
    }
    async fn models(&self) -> Vec<ModelInfo> {
        ModelId::all()
            .into_iter()
            .map(|m| ModelInfo::new(m, m == ModelId::Zonos3Mini))
            .collect()
    }
    async fn stt_models(&self) -> Vec<SttModelInfo> {
        STT_MODELS
            .iter()
            .map(|m| SttModelInfo::new(m, self.stt_installed(m.id), m.id == self.active()))
            .collect()
    }
    async fn last_voice_id(&self) -> Option<String> {
        None
    }
    async fn generate(&self, _v: &str, _t: &str) -> ApiResult<Generated> {
        Err(ApiError::unavailable("no"))
    }
    async fn transcribe(&self, _s: Vec<f32>, _l: Option<String>) -> ApiResult<Transcription> {
        Err(ApiError::unavailable("no"))
    }
    async fn model_facts(&self) -> ApiResult<ModelFacts> {
        let inputs = ReportInputs {
            models_root: self.root.join("models"),
            voice_installed: ModelId::all()
                .into_iter()
                .map(|m| (m, m == ModelId::Zonos3Mini))
                .collect(),
            stt_active: Some(self.active()),
            total_bytes: self.total,
            available_bytes: self.total.map(|t| t / 3),
            ..Default::default()
        };
        let mut report = build(&inputs, &|_| None);
        // Installed is read from the files; the fake has none.
        for m in &mut report.models {
            if m.family == cs_engine::facts::Family::SpeechToText && self.stt_installed(&m.id) {
                m.installed = true;
            }
        }
        Ok(ModelFacts {
            report,
            brain: None,
        })
    }
}

struct Env {
    _dir: tempfile::TempDir,
    stage: Arc<Stage>,
    wf: Arc<Workflows>,
    installs: Arc<RecordedInstalls>,
    tools: Tools,
    studio: Arc<Fake>,
}

fn env() -> Env {
    env_with("en", Some(16_000_000_000))
}

/// A stage in `lang` (the assistant's language) on a machine of `total`
/// bytes of memory (a third of it available).
fn env_with(lang: &str, total: Option<u64>) -> Env {
    env_installed(lang, total, &[])
}

/// [`env_with`], with these speech-to-text models installed besides the
/// active one.
fn env_installed(lang: &str, total: Option<u64>, installed: &[&str]) -> Env {
    env_brains(lang, total, installed, None)
}

/// [`env_installed`], with the assistant's brains.
fn env_brains(
    lang: &str,
    total: Option<u64>,
    installed: &[&str],
    brains: Option<Arc<dyn BrainsHost>>,
) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let studio = Arc::new(Fake {
        root: dir.path().to_path_buf(),
        total,
        active: Mutex::new(ACTIVE.into()),
        installed: installed.iter().map(|s| s.to_string()).collect(),
        used: Mutex::default(),
    });
    let installs = Arc::new(RecordedInstalls::default());
    let stage = Stage::new(lang);
    let wf = Workflows::with(
        stage.clone(),
        Arc::new(FakeHost::default()),
        vec![Arc::new(Def {
            host: Arc::new(StudioModels {
                studio: studio.clone(),
                installs: installs.clone(),
                uses: Some(studio.clone()),
                brains,
            }),
        })],
        Duration::from_secs(600),
    );
    let notify: Notify = Arc::new(|_| {});
    let queue = Arc::new(CloneQueue::new(dir.path().join("q"), notify));
    let tools = Tools::new(studio.clone(), None, AgentCloneQueue::new(queue))
        .with_model_install(installs.clone());
    Env {
        _dir: dir,
        stage,
        wf,
        installs,
        tools,
        studio,
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(60)).await;
}

impl Env {
    async fn start(&self, args: Value) {
        self.wf
            .start("models_list", args.as_object().unwrap(), Origin::Model)
            .await
            .unwrap();
        settle().await;
    }
    /// Every available model shown, group after group.
    fn available(&self) -> Vec<Value> {
        let scene = self.stage.scene().expect("a scene");
        let mut out = Vec::new();
        fn walk(n: &cs_server::stage::protocol::Node, out: &mut Vec<Value>) {
            if n.id.starts_with("act-available") {
                out.extend(n.props["items"].as_array().unwrap().iter().cloned());
            }
            for c in &n.children {
                walk(c, out);
            }
        }
        walk(&scene, &mut out);
        out
    }
    fn items(&self, list: &str) -> Vec<Value> {
        let scene = self.stage.scene().expect("a scene");
        scene.find(list).expect("the list").props["items"]
            .as_array()
            .unwrap()
            .clone()
    }
    async fn step(&self) -> Option<String> {
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        self.wf
            .status()
            .await
            .and_then(|s| s["step"]["id"].as_str().map(String::from))
    }
    fn requested(&self) -> Vec<String> {
        self.installs
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|m| m.id.clone())
            .collect()
    }
}

#[tokio::test]
async fn installed_first_and_marked_then_installable_with_install() {
    let e = env();
    e.start(json!({"family": "speech_to_text"})).await;
    assert_eq!(e.step().await.as_deref(), Some("models-list"));
    let installed = e.items("act-installed");
    assert_eq!(installed.len(), 1, "{installed:?}");
    assert_eq!(installed[0]["title"], "Qwen3-ASR 0.6B Q8_0");
    assert_eq!(installed[0]["current"], true);
    let available = e.available();
    assert_eq!(available.len(), STT_MODELS.len() - 1);
    assert!(
        available
            .iter()
            .all(|i| i["actions"][0]["id"] == "install" && i.get("current").is_none())
    );
    let whisper = available
        .iter()
        .find(|i| i["title"] == "Whisper base")
        .unwrap();
    assert!(whisper["meta"].as_str().unwrap().contains("MIT"));
    // Only speech-to-text models: no other family.
    assert!(!available.iter().any(|i| i["title"] == "OmniVoice"));
    fixture(&e, "models_list.json");
    // A click on Install files the request, then the list ends (the
    // install card takes the stage); nothing is downloaded here.
    let item = whisper["id"].as_str().unwrap().to_string();
    e.stage.on_client(ClientMsg::Event {
        rev: e.stage.rev(),
        id: "act-available-general".into(),
        name: EventName::Press,
        value: Some(json!({"item": item, "action": "install"})),
    });
    settle().await;
    assert_eq!(e.requested(), ["whisper-base"]);
    assert_eq!(e.step().await, None);
}

#[tokio::test]
async fn said_install_picks_the_one_model_or_narrows_to_those_that_fit() {
    let e = env();
    e.start(json!({"family": "speech_to_text"})).await;
    // Several fit: only those are shown, nothing is requested.
    e.wf.spoken("install whisper small").await;
    settle().await;
    assert!(e.requested().is_empty());
    let titles: Vec<String> = e
        .items("act-available")
        .iter()
        .map(|i| i["title"].as_str().unwrap().to_string())
        .collect();
    assert!(titles.len() >= 2, "{titles:?}");
    assert!(titles.iter().all(|t| t.starts_with("Whisper small")));
    // One fits: requested.
    e.wf.spoken("install whisper base").await;
    settle().await;
    assert_eq!(e.requested(), ["whisper-base"]);
}

#[tokio::test]
async fn a_query_narrows_the_list_and_show_all_brings_it_back() {
    let e = env();
    e.start(json!({"family": "speech_to_text", "query": "parakeet"}))
        .await;
    let n = e.available().len();
    assert!(n >= 1 && n < STT_MODELS.len() - 1);
    e.stage.on_client(ClientMsg::Event {
        rev: e.stage.rev(),
        id: "answer".into(),
        name: EventName::Select,
        value: Some(json!("show_all")),
    });
    settle().await;
    assert_eq!(e.available().len(), STT_MODELS.len() - 1);
}

#[tokio::test]
async fn every_family_lists_voice_models_with_the_installed_one_first() {
    let e = env();
    e.start(json!({})).await;
    let installed = e.items("act-installed-voice");
    assert!(installed.iter().any(|i| i["title"] == "ZONOS3-Mini"));
    // Language models are listed, installed elsewhere: no Install.
    let available = e.available();
    assert!(available.iter().any(|i| i.get("actions").is_none()));
    assert!(available.iter().any(|i| i["title"] == "OmniVoice"));
}

#[tokio::test]
async fn a_name_several_models_fit_is_refused_with_them() {
    let e = env();
    let call = |id: &str| {
        let args = json!({"model_id": id});
        let tools = e.tools.clone();
        async move {
            let r = tools
                .call("request_model_install", args.as_object().cloned())
                .await
                .unwrap();
            let v = serde_json::to_value(&r).unwrap();
            (
                v["isError"].as_bool().unwrap_or(false),
                v["content"][0]["text"].as_str().unwrap_or("").to_string(),
            )
        }
    };
    let (err, text) = call("Whisper").await;
    assert!(err);
    assert!(text.contains("models_list"), "{text}");
    assert!(text.contains("Whisper base"), "{text}");
    assert!(e.requested().is_empty());
    let (err, text) = call("whisper base").await;
    assert!(!err, "{text}");
    assert_eq!(e.requested(), ["whisper-base"]);
}

/// Writes the scene on screen as a stage fixture (`STAGE_FIXTURES_WRITE=1`).
fn fixture(e: &Env, name: &str) {
    if std::env::var_os("STAGE_FIXTURES_WRITE").is_none() {
        return;
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/stage_fixtures/server/models_list")
        .join(name);
    let v = serde_json::to_value(cs_server::stage::protocol::ServerMsg::Scene {
        rev: 1,
        root: e.stage.scene(),
        title: Some("t".into()),
    })
    .unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap() + "\n").unwrap();
}

#[tokio::test]
async fn the_models_made_for_the_language_come_first_in_their_group() {
    let e = env_with("fr", Some(16_000_000_000));
    e.start(json!({"family": "speech_to_text"})).await;
    let scene = e.stage.scene().unwrap();
    let made_for = scene.find("act-available-made-for").expect("a group");
    let titles: Vec<&str> = made_for.props["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles.len(), 4, "{titles:?}");
    assert!(titles.iter().all(|t| t.contains("French")));
    // The catalogue's recommendations for French first in each group.
    assert_eq!(titles[0], "Whisper large-v3 French q5_0");
    let general_items = scene.find("act-available-general").unwrap().props["items"]
        .as_array()
        .unwrap();
    assert_eq!(
        general_items[0]["title"].as_str().unwrap(),
        "Nemotron 3.5 ASR Streaming 0.6B Q8_0"
    );
    assert_eq!(
        general_items[1]["title"].as_str().unwrap(),
        "Parakeet TDT 0.6B v3 Q8_0"
    );
    let heading = scene.find("made-for-title").unwrap().props["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(heading.contains("français"), "{heading}");
    // Then the general ones; the first available models are the French ones.
    assert!(scene.find("act-available-general").is_some());
    assert!(
        e.available()[0]["title"]
            .as_str()
            .unwrap()
            .contains("French")
    );
    // In English, the French models do not cover the language: last.
    let e = env();
    e.start(json!({"family": "speech_to_text"})).await;
    let all = e.available();
    let last = all.last().unwrap()["title"].as_str().unwrap();
    assert!(last.contains("French"), "{last}");
    assert!(
        e.stage
            .scene()
            .unwrap()
            .find("act-available-made-for")
            .is_none()
    );
    fixture(&e, "models_list_groups.json");
}

#[tokio::test]
async fn a_model_too_large_for_this_computer_is_marked_and_still_installable() {
    let e = env_with("en", Some(2_000_000_000));
    e.start(json!({"family": "speech_to_text"})).await;
    let all = e.available();
    let big = all
        .iter()
        .find(|i| i["title"] == "Whisper large-v3")
        .unwrap();
    let warning = big["subtitle"].as_str().unwrap();
    assert!(
        warning.starts_with("Too large for this computer"),
        "{warning}"
    );
    assert!(warning.contains("2.0 GB in all"), "{warning}");
    assert!(big["meta"].as_str().unwrap().contains("3.1 GB"));
    assert!(
        big["actions"][0]["label"]
            .as_str()
            .unwrap()
            .contains("anyway")
    );
    let small = all.iter().find(|i| i["title"] == "Whisper base").unwrap();
    assert!(small.get("subtitle").is_none());
    fixture(&e, "models_list_too_large.json");
    // The model is told too.
    let r = e
        .tools
        .call(
            "describe_models",
            json!({"family": "speech_to_text"}).as_object().cloned(),
        )
        .await
        .unwrap();
    let v = serde_json::to_value(&r).unwrap();
    let available = v["structuredContent"]["available"].as_array().unwrap();
    let big = available
        .iter()
        .find(|m| m["id"] == "whisper-large-v3")
        .unwrap();
    assert!(
        big["too_large"]
            .as_str()
            .unwrap()
            .contains("too large for this computer")
    );
    assert!(
        available
            .iter()
            .find(|m| m["id"] == "whisper-base")
            .unwrap()
            .get("too_large")
            .is_none()
    );
    let french = available
        .iter()
        .find(|m| m["id"] == "whisper-large-v3-french-q5_0")
        .unwrap();
    assert_eq!(french["optimised_for"], json!(["fr"]));
}

/// A caution an entry declares shows under it, and the model is told.
#[tokio::test]
async fn a_declared_caution_is_shown_under_the_model() {
    let e = env();
    e.start(json!({"family": "speech_to_text"})).await;
    let all = e.available();
    let cautioned: Vec<_> = cs_engine::stt::STT_MODELS
        .iter()
        .filter(|m| !m.cautions.is_empty())
        .collect();
    assert!(!cautioned.is_empty());
    for m in &cautioned {
        let item = all.iter().find(|i| i["title"] == m.name).unwrap();
        let line = item["subtitle"].as_str().unwrap();
        assert!(line.contains("instead of transcribing"), "{line}");
    }
    let small = all.iter().find(|i| i["title"] == "Whisper base").unwrap();
    assert!(small.get("subtitle").is_none());
    let r = e
        .tools
        .call(
            "describe_models",
            json!({"family": "speech_to_text"}).as_object().cloned(),
        )
        .await
        .unwrap();
    let v = serde_json::to_value(&r).unwrap();
    let available = v["structuredContent"]["available"].as_array().unwrap();
    for m in &cautioned {
        let a = available.iter().find(|a| a["id"] == m.id).unwrap();
        assert_eq!(a["cautions"], json!(["may-answer"]));
    }
}

/// Every speech-to-text family of the registry (Whisper, Parakeet,
/// Qwen3-ASR) installs through the one request, by its id.
#[tokio::test]
async fn every_speech_to_text_entry_is_a_normal_install_request() {
    let e = env();
    let mut families = std::collections::BTreeSet::new();
    for m in STT_MODELS.iter().filter(|m| m.id != ACTIVE) {
        let r = e
            .tools
            .call(
                "request_model_install",
                json!({"model_id": m.id}).as_object().cloned(),
            )
            .await
            .unwrap();
        let v = serde_json::to_value(&r).unwrap();
        assert_ne!(v["isError"], true, "{}: {v}", m.id);
        assert_eq!(v["structuredContent"]["kind"], "speech-to-text");
        assert_eq!(v["structuredContent"]["download_bytes"], m.file.size);
        families.insert(format!("{:?}", m.family));
    }
    let requested = e.requested();
    assert_eq!(requested.len(), STT_MODELS.len() - 1);
    assert!(families.len() >= 2, "{families:?}");
    // The one in use is not asked again.
    let r = e
        .tools
        .call(
            "request_model_install",
            json!({"model_id": ACTIVE}).as_object().cloned(),
        )
        .await
        .unwrap();
    assert_eq!(serde_json::to_value(&r).unwrap()["isError"], true);
}

fn id_named(name: &str) -> String {
    STT_MODELS
        .iter()
        .find(|m| m.name == name)
        .unwrap()
        .id
        .to_string()
}

/// A model said as speech to text spells it ("paraquet", "para kit"), with
/// or without its quantisation, with "the model" before it, in French and
/// English: its Install, as the click.
#[tokio::test]
async fn a_model_named_as_heard_is_installed_like_the_click() {
    let ultra = id_named("Parakeet Ultra Q8_0");
    for (lang, said) in [
        ("fr", "installe Parakeet Ultra"),
        ("fr", "Installe paraquet ultra."),
        ("fr", "installe-moi le modèle parakit ultra"),
        ("fr", "installe para kit ultra"),
        ("en", "install parakeet ultra"),
        ("en", "install the model para keet ultra q eight"),
        ("en", "please install parrakeet ultra"),
    ] {
        let e = env_with(lang, Some(16_000_000_000));
        e.start(json!({"family": "speech_to_text"})).await;
        e.wf.spoken(said).await;
        settle().await;
        assert_eq!(
            e.requested(),
            std::slice::from_ref(&ultra),
            "{lang}: {said:?}"
        );
    }
    // "v three" with spaces: several fit, the list narrowed to them.
    let e = env();
    e.start(json!({"family": "speech_to_text"})).await;
    e.wf.spoken("install whisper large v three turbo").await;
    settle().await;
    assert!(e.requested().is_empty());
    let titles: Vec<String> = e
        .items("act-available")
        .iter()
        .map(|i| i["title"].as_str().unwrap().to_string())
        .collect();
    assert!(titles.len() >= 2, "{titles:?}");
    assert!(
        titles
            .iter()
            .all(|t| t.starts_with("Whisper large-v3-turbo")),
        "{titles:?}"
    );
    // The quantisation said: that one.
    e.wf.spoken("install whisper large v3 turbo q5").await;
    settle().await;
    assert_eq!(e.requested(), [id_named("Whisper large-v3-turbo q5_0")]);
}

/// The verb said with a name no model has: the list answers it itself, in
/// the user's language, and nothing goes to the brain; a weak verb ("je
/// veux") with no model's name is a request of another kind.
#[tokio::test]
async fn a_name_no_model_has_is_answered_by_the_list() {
    let e = env_with("fr", Some(16_000_000_000));
    e.start(json!({"family": "speech_to_text"})).await;
    let out =
        e.wf.spoken("installe banane cosmique")
            .await
            .expect("answered");
    settle().await;
    assert!(e.requested().is_empty());
    assert_eq!(
        out.say.as_deref(),
        Some(cs_lang::tr!(cs_lang::Lang::French, models_list::NONE_FITS).as_str())
    );
    assert_eq!(e.step().await.as_deref(), Some("models-list"));
    assert!(
        e.wf.spoken("je veux aller sur le site du journal")
            .await
            .is_none()
    );
}

/// What the model reads of the list: the Install actions by id with their
/// label and item (catalogue data); pressing one does what the click does;
/// `values {model}` resolves like the spoken name; a refusal is never said.
#[tokio::test]
async fn the_model_sees_the_actions_and_presses_one_as_the_click() {
    let e = env();
    e.start(json!({"family": "speech_to_text"})).await;
    let status = e.wf.status().await.unwrap();
    let actions = status["step"]["actions"].as_array().unwrap().clone();
    let ultra = actions
        .iter()
        .find(|a| a["item"] == "Parakeet Ultra Q8_0")
        .expect("the row's Install");
    assert_eq!(ultra["kind"], "item");
    assert_eq!(ultra["label"], "Install Parakeet Ultra Q8_0");
    assert!(actions.len() <= 40);
    let id = ultra["id"].as_str().unwrap().to_string();
    assert!(id.starts_with("install-"), "{id}");
    // An id that is not one of the step's: refused, nothing said.
    let out =
        e.wf.answer_from_model(None, None, None, None, Some("install-999"))
            .await
            .unwrap();
    assert!(out.view.get("invalid").is_some());
    assert!(out.say.is_none() && out.view.get("say_now").is_none());
    // Values the list does not take: refused for the model, never said by
    // the app (the reason is the model's English).
    let out =
        e.wf.answer_from_model(None, None, None, json!({"mode": "x"}).as_object(), None)
            .await
            .unwrap();
    assert!(out.view.get("invalid").is_some(), "{}", out.view);
    assert!(out.say.is_none() && out.view.get("say_now").is_none());
    assert!(e.requested().is_empty());
    e.wf.answer_from_model(None, None, None, None, Some(&id))
        .await
        .unwrap();
    settle().await;
    assert_eq!(e.requested(), [id_named("Parakeet Ultra Q8_0")]);

    // The name as the user said it, relayed.
    let e = env();
    e.start(json!({"family": "speech_to_text"})).await;
    e.wf.answer_from_model(
        None,
        None,
        None,
        json!({"model": "paraquet ultra"}).as_object(),
        None,
    )
    .await
    .unwrap();
    settle().await;
    assert_eq!(e.requested(), [id_named("Parakeet Ultra Q8_0")]);
}

/// The registry's Voxtral entry (installed besides the active model in
/// these tests), and its first word as speech to text clips it: the first
/// syllable lost ("xtral").
fn voxtral() -> (String, String, String) {
    let m = STT_MODELS
        .iter()
        .find(|m| m.name.starts_with("Voxtral"))
        .expect("a Voxtral entry");
    let word = m.name.split(' ').next().unwrap().to_lowercase();
    (m.id.to_string(), m.name.to_string(), word[2..].to_string())
}

impl Env {
    fn used(&self) -> Vec<String> {
        self.studio.used.lock().unwrap().clone()
    }
    fn installed_titles(&self) -> Vec<(String, bool)> {
        self.items("act-installed")
            .iter()
            .map(|i| {
                (
                    i["title"].as_str().unwrap().to_string(),
                    i["current"].as_bool().unwrap_or(false),
                )
            })
            .collect()
    }
}

/// An installed model that is not the one in use has Use, the one in use
/// none; a click makes it the active one, the list shows it marked, and
/// the confirmation is the step's new prompt (said once).
#[tokio::test]
async fn an_installed_model_is_used_by_click() {
    let (id, name, _) = voxtral();
    let e = env_installed("en", Some(16_000_000_000), &[&id]);
    e.start(json!({"family": "speech_to_text"})).await;
    let installed = e.items("act-installed");
    assert_eq!(installed.len(), 2, "{installed:?}");
    assert!(installed[0].get("actions").is_none(), "the one in use");
    let row = installed.iter().find(|i| i["title"] == name).unwrap();
    assert_eq!(row["actions"][0]["id"], "use");
    assert_eq!(row["actions"][0]["label"], format!("Use {name}"));
    fixture(&e, "models_list_installed.json");
    let item = row["id"].as_str().unwrap().to_string();
    e.stage.on_client(ClientMsg::Event {
        rev: e.stage.rev(),
        id: "act-installed".into(),
        name: EventName::Press,
        value: Some(json!({"item": item, "action": "use"})),
    });
    settle().await;
    assert_eq!(e.used(), [format!("stt:{id}")]);
    assert!(e.requested().is_empty());
    assert_eq!(e.step().await.as_deref(), Some("models-list"));
    let rows = e.installed_titles();
    assert_eq!(rows[0], (name.clone(), true), "{rows:?}");
    let status = e.wf.status().await.unwrap();
    let line = format!("{name} is now the speech recognition model in use.");
    assert_eq!(status["step"]["prompt"], line.as_str(), "{status}");
}

/// Said: "use" and the name as speech to text clips it, in French and
/// English; an ordinal counts the installed rows; the one in use says so.
#[tokio::test]
async fn an_installed_model_is_used_by_voice_as_heard() {
    let (id, name, clipped) = voxtral();
    for (lang, said) in [
        ("fr", format!("utilise le modèle {clipped}")),
        ("fr", format!("Utilise {clipped}.")),
        ("en", format!("use the {clipped} model")),
        ("en", format!("switch to {clipped}")),
        ("en", "use the second one".to_string()),
    ] {
        let e = env_installed(lang, Some(16_000_000_000), &[&id]);
        e.start(json!({"family": "speech_to_text"})).await;
        let out = e.wf.spoken(&said).await;
        let out = out.unwrap_or_else(|| panic!("{lang}: {said:?} not answered"));
        settle().await;
        assert_eq!(e.used(), [format!("stt:{id}")], "{lang}: {said:?}");
        let rows = e.installed_titles();
        assert_eq!(rows[0], (name.clone(), true), "{lang}: {said:?}");
        assert!(
            out.say.is_some_and(|s| s.contains(&name)),
            "{lang}: {said:?}"
        );
    }
    // The one in use already: said, nothing changes.
    let e = env_installed("en", Some(16_000_000_000), &[&id]);
    e.start(json!({"family": "speech_to_text"})).await;
    let out = e.wf.spoken("use qwen3 asr").await.expect("answered");
    assert!(e.used().is_empty());
    assert!(out.say.unwrap().contains("already in use"));
}

/// "Use" with the name of a model not installed: said so, the list
/// narrowed to it with its Install; no fit anywhere: the list's own answer;
/// a weak verb with no model's name goes on as a request.
#[tokio::test]
async fn using_a_model_not_installed_points_to_its_install() {
    let e = env_with("fr", Some(16_000_000_000));
    e.start(json!({"family": "speech_to_text"})).await;
    let out =
        e.wf.spoken("utilise le modèle parakeet ultra")
            .await
            .expect("answered");
    settle().await;
    assert!(e.used().is_empty() && e.requested().is_empty());
    let say = out.say.unwrap();
    assert!(
        say.contains("Parakeet Ultra") && say.contains("pas encore installé"),
        "{say}"
    );
    let titles: Vec<String> = e
        .available()
        .iter()
        .map(|i| i["title"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(titles, ["Parakeet Ultra Q8_0"]);
    let out =
        e.wf.spoken("utilise le modèle banane cosmique")
            .await
            .expect("answered");
    assert_eq!(
        out.say.as_deref(),
        Some(cs_lang::tr!(cs_lang::Lang::French, models_list::NONE_FITS).as_str())
    );
    assert!(e.wf.spoken("prends un café").await.is_none());
}

/// "Install" said for a model already installed: said so, nothing filed.
#[tokio::test]
async fn installing_an_installed_model_says_it_is_installed() {
    let (id, name, _) = voxtral();
    let e = env_installed("en", Some(16_000_000_000), &[&id]);
    e.start(json!({"family": "speech_to_text"})).await;
    let out = e.wf.spoken("install voxtral").await.expect("answered");
    assert!(e.requested().is_empty());
    let say = out.say.unwrap();
    assert!(
        say.contains(&name) && say.contains("already installed"),
        "{say}"
    );
    let out = e.wf.spoken("install qwen3 asr").await.expect("answered");
    assert!(out.say.unwrap().contains("already in use"));
    assert!(e.requested().is_empty());
}

/// The model sees each installed model's Use with its label; its press of
/// a speech-to-text Use files the "use it" request (a card the user
/// confirms) and never switches by itself.
#[tokio::test]
async fn the_models_use_is_a_request_the_user_confirms() {
    let (id, name, _) = voxtral();
    let e = env_installed("en", Some(16_000_000_000), &[&id]);
    e.start(json!({"family": "speech_to_text"})).await;
    let status = e.wf.status().await.unwrap();
    let actions = status["step"]["actions"].as_array().unwrap().clone();
    let using = actions
        .iter()
        .find(|a| a["item"] == name.as_str())
        .expect("the row's Use");
    assert_eq!(using["label"], format!("Use {name}"));
    let action = using["id"].as_str().unwrap().to_string();
    assert!(action.starts_with("use-"), "{action}");
    assert!(!actions.iter().any(|a| a["item"] == "Qwen3-ASR 0.6B Q8_0"));
    e.wf.answer_from_model(None, None, None, None, Some(&action))
        .await
        .unwrap();
    settle().await;
    assert!(e.used().is_empty(), "the model never switches");
    let filed = e.installs.0.lock().unwrap().clone();
    assert_eq!(filed.len(), 1);
    assert_eq!(filed[0].id, id);
    assert_eq!(filed[0].bytes, 0, "a use request, nothing to download");
    assert!(filed[0].use_it);
    assert_eq!(e.step().await, None, "the card takes the stage");
}

/// A voice model's Use goes through "use model X": never used, the list
/// hands over to the voice chooser.
#[tokio::test]
async fn a_voice_models_use_hands_over_to_the_chooser() {
    let e = env();
    e.start(json!({"family": "voice"})).await;
    let installed = e.items("act-installed");
    let zonos = installed
        .iter()
        .find(|i| i["title"] == "ZONOS3-Mini")
        .unwrap();
    let item = zonos["id"].as_str().unwrap().to_string();
    if zonos.get("current").is_some() {
        // The model of the assistant's voice: no Use.
        assert!(zonos.get("actions").is_none());
        return;
    }
    e.stage.on_client(ClientMsg::Event {
        rev: e.stage.rev(),
        id: "act-installed".into(),
        name: EventName::Press,
        value: Some(json!({"item": item, "action": "use"})),
    });
    settle().await;
    assert_eq!(e.used(), ["voice:zonos3-mini"]);
    assert_eq!(e.step().await, None);
}

/// Claude Code set up and in use, the API not set up; Codex found and
/// usable, Antigravity found and signed out, Grok missing.
struct Brains;

fn brain(provider: &str, name: &str, state: &str, current: bool) -> BrainEntry {
    BrainEntry {
        provider: provider.into(),
        name: name.into(),
        runs_on: "x".into(),
        state: state.into(),
        why: None,
        user_must: None,
        quota_resets_at: None,
        current,
        model: if current {
            "sonnet".into()
        } else {
            String::new()
        },
        effort: None,
        models_from: "configured".into(),
        models: Vec::new(),
    }
}

#[async_trait]
impl BrainsHost for Brains {
    async fn brains(&self) -> BrainsReport {
        BrainsReport {
            brains: vec![
                brain("anthropic", "Claude (Anthropic)", "needs_key", false),
                brain("claude-cli", "Claude Code (CLI)", "ready", true),
            ],
            pending: None,
        }
    }
    async fn switch(
        &self,
        _: &cs_server::BrainChoice,
        _: SwitchOrigin,
    ) -> ApiResult<SwitchOutcome> {
        panic!("the models list never switches a brain")
    }
    fn open_settings(&self) {}
    async fn clis(&self) -> Vec<(String, CliPresence)> {
        vec![
            ("claude-cli".into(), CliPresence::Usable),
            ("codex-cli".into(), CliPresence::Usable),
            ("agy-cli".into(), CliPresence::NeedsSignIn),
            ("grok-cli".into(), CliPresence::Missing),
        ]
    }
}

fn with_brains(lang: &str) -> Env {
    env_brains(lang, Some(16_000_000_000), &[], Some(Arc::new(Brains)))
}

impl Env {
    /// The sections shown, in order: (family key, title, meta).
    fn sections(&self) -> Vec<(String, String, String)> {
        let scene = self.stage.scene().expect("a scene");
        scene
            .walk()
            .into_iter()
            .filter(|n| n.kind == "card" && n.id.starts_with("section-"))
            .map(|n| {
                assert_eq!(n.props["look"], "hud", "{}", n.id);
                (
                    n.id["section-".len()..].to_string(),
                    n.props["title"].as_str().unwrap().to_string(),
                    n.props["meta"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }
    fn families(&self) -> Vec<String> {
        self.sections().into_iter().map(|s| s.0).collect()
    }
    async fn options(&self) -> Vec<String> {
        let status = self.wf.status().await.unwrap();
        status["step"]["expects"]["options"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["id"].as_str().unwrap().to_string())
            .collect()
    }
}

/// Every family: one panel per family with rows, speech synthesis, speech
/// recognition, the brain, then the helpers; each with its installed then
/// its to-install lists, the rows ordered by section so ordinals count as
/// shown; the brain section lists the assistant's brains too.
#[tokio::test]
async fn every_family_is_shown_by_section_with_the_brains() {
    let e = with_brains("fr");
    e.start(json!({})).await;
    assert_eq!(e.step().await.as_deref(), Some("models-list"));
    let sections = e.sections();
    let keys: Vec<&str> = sections.iter().map(|s| s.0.as_str()).collect();
    assert_eq!(&keys[..3], ["voice", "speech_to_text", "language"]);
    assert_eq!(sections[0].1, "Synthèse vocale");
    assert_eq!(sections[1].1, "Reconnaissance vocale");
    assert_eq!(sections[2].1, "Intelligence");
    assert!(
        sections[1].2.starts_with("1 installé · "),
        "{:?}",
        sections[1]
    );
    assert!(sections[1].2.ends_with(" à installer"), "{:?}", sections[1]);
    assert!(
        sections[2].2.starts_with("3 intelligences"),
        "{:?}",
        sections[2]
    );
    let scene = e.stage.scene().unwrap();
    assert_eq!(
        scene.find("section-speech_to_text").unwrap().props["icon"],
        "ear"
    );
    // Rows by section: the voice rows' indices before the speech
    // recognition ones.
    let ids = |list: &str| -> Vec<usize> {
        e.items(list)
            .iter()
            .map(|i| i["id"].as_str().unwrap().parse().unwrap())
            .collect()
    };
    let voice = ids("act-installed-voice");
    let stt = ids("act-installed-speech_to_text");
    assert!(!voice.is_empty() && !stt.is_empty());
    assert!(voice.iter().max() < stt.iter().min(), "{voice:?} {stt:?}");
    assert_eq!(
        e.items("act-installed-speech_to_text")[0]["title"],
        "Qwen3-ASR 0.6B Q8_0"
    );
    // No family word in a line's facts: the section says it.
    assert!(!e.available().iter().any(|i| {
        i["meta"]
            .as_str()
            .unwrap()
            .contains("reconnaissance vocale")
    }));
    // The brains: the one in use first and marked, the programs found
    // once each, nothing for a key not set or a program missing.
    let brains = e.items("brains-language");
    let rows: Vec<(&str, &str)> = brains
        .iter()
        .map(|i| (i["title"].as_str().unwrap(), i["meta"].as_str().unwrap()))
        .collect();
    assert_eq!(
        rows,
        [
            ("Claude Code (CLI)", "Claude Sonnet · En cours"),
            ("Codex", "Installé sur cet ordinateur"),
            ("Antigravity CLI", "Installé ; connexion à faire"),
        ]
    );
    assert_eq!(brains[0]["current"], true);
    assert!(brains.iter().all(|i| i.get("actions").is_none()));
    // The local models' own empty line says what it is.
    assert_eq!(
        scene.find("act-installed-language").unwrap().props["empty"],
        "Aucun modèle local n’est installé."
    );
    // The brains are the user's to read: not in what the model is given.
    let status = e.wf.status().await.unwrap().to_string();
    assert!(!status.contains("Antigravity"), "{status}");
    // Every family shown: its filters, all but "all".
    assert_eq!(
        &e.options().await[..3],
        ["family-voice", "family-speech_to_text", "family-language"]
    );
    fixture(&e, "models_list_sections.json");
}

/// A family said while the list is open narrows it to that section,
/// whatever the verb ("only", "just"); "LLM" and "brain" name the brain
/// section; "all the models" and the option bring every family back.
#[tokio::test]
async fn a_family_said_or_pressed_shows_only_its_section() {
    let e = with_brains("fr");
    e.start(json!({})).await;
    e.wf.spoken("N'affiche que les modèles de reconnaissance vocale.")
        .await
        .expect("answered");
    settle().await;
    assert_eq!(e.families(), ["speech_to_text"]);
    // One family: the lists keep their ids.
    assert_eq!(e.items("act-installed")[0]["title"], "Qwen3-ASR 0.6B Q8_0");
    let options = e.options().await;
    assert!(options.contains(&"family-all".to_string()), "{options:?}");
    assert!(!options.contains(&"family-speech_to_text".to_string()));
    e.wf.spoken("seulement les LLM").await.expect("answered");
    settle().await;
    assert_eq!(e.families(), ["language"]);
    assert!(e.stage.scene().unwrap().find("brains").is_some());
    // The family shown already: not an answer of the list.
    assert!(e.wf.spoken("montre les cerveaux").await.is_none());
    e.wf.spoken("affiche tous les modèles")
        .await
        .expect("answered");
    settle().await;
    assert_eq!(&e.families()[..3], ["voice", "speech_to_text", "language"]);
    // By click.
    e.stage.on_client(ClientMsg::Event {
        rev: e.stage.rev(),
        id: "answer".into(),
        name: EventName::Select,
        value: Some(json!("family-voice")),
    });
    settle().await;
    assert_eq!(e.families(), ["voice"]);
    assert_eq!(e.step().await.as_deref(), Some("models-list"));
    fixture(&e, "models_list_voice.json");
    // English: the brain words, then the speech to text words, then LLMs.
    let e = with_brains("en");
    e.start(json!({"family": "voice"})).await;
    e.wf.spoken("show only the brains").await.expect("answered");
    settle().await;
    assert_eq!(e.families(), ["language"]);
    e.wf.spoken("just the speech to text models please")
        .await
        .expect("answered");
    settle().await;
    assert_eq!(e.families(), ["speech_to_text"]);
    e.wf.spoken("only the LLMs").await.expect("answered");
    settle().await;
    assert_eq!(e.families(), ["language"]);
    // The model relays a family as a value.
    e.wf.answer_from_model(
        None,
        None,
        None,
        json!({"family": "voice"}).as_object(),
        None,
    )
    .await
    .unwrap();
    settle().await;
    assert_eq!(e.families(), ["voice"]);
}
