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

use super::*;
use crate::brains::tests::report;
use crate::workflows::{IDLE_TIMEOUT, Origin, Workflows, fake::FakeHost};
use crate::{ApiResult, SwitchOutcome, stage::Stage};
use std::sync::Mutex;

#[derive(Default)]
struct Brains(Mutex<Vec<BrainChoice>>);

#[async_trait]
impl BrainsHost for Brains {
    async fn brains(&self) -> BrainsReport {
        report()
    }
    async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
        self.0.lock().unwrap().push(c.clone());
        Ok(SwitchOutcome {
            provider: c.provider.clone(),
            provider_name: "Codex".into(),
            model: c.model.clone().unwrap_or_default(),
            effort: None,
            status: "switched".into(),
            say_now: String::new(),
        })
    }
    fn open_settings(&self) {}
}

struct Host {
    store: ProjectStore,
    repo: Option<PathBuf>,
    opened: Mutex<Vec<String>>,
    settings: Mutex<u32>,
}

#[async_trait]
impl ProjectsHost for Host {
    fn store(&self) -> &ProjectStore {
        &self.store
    }
    async fn developer_repository(&self) -> Option<PathBuf> {
        self.repo.clone()
    }
    fn codes_with(&self, provider: &str) -> bool {
        provider == "codex-cli"
    }
    async fn opened(&self, p: &Project) {
        self.opened.lock().unwrap().push(p.id.clone());
    }
    fn open_settings(&self) {
        *self.settings.lock().unwrap() += 1;
    }
}

fn setup(dir: &std::path::Path, repo: bool) -> (Arc<Workflows>, Arc<Brains>, Arc<Host>) {
    let brains = Arc::new(Brains::default());
    let host = Arc::new(Host {
        store: ProjectStore::new(dir),
        repo: repo.then(|| PathBuf::from("/repo")),
        opened: Mutex::new(Vec::new()),
        settings: Mutex::new(0),
    });
    let wf = Workflows::with(
        Stage::new("fr"),
        Arc::new(FakeHost::default()),
        vec![Arc::new(Def {
            brains: brains.clone(),
            host: host.clone(),
        })],
        IDLE_TIMEOUT,
    );
    (wf, brains, host)
}

fn obj(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn options(view: &Value) -> Vec<Value> {
    view["step"]["expects"]["options"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

#[tokio::test]
async fn a_new_project_asks_the_brain_and_only_codex_codes_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let (wf, brains, host) = setup(dir.path(), true);
    let start = wf
        .start(
            NAME,
            &obj(json!({"goal": "optimise ton code"})),
            Origin::Voice,
        )
        .await
        .unwrap();
    assert_eq!(start.view["step"]["id"], "project-brain", "{}", start.view);
    let options = options(&start.view);
    // The brain in use (Claude Code) first, disabled: it cannot code here.
    assert!(
        options[0]["label"]
            .as_str()
            .unwrap()
            .starts_with("Claude Code"),
        "{options:?}"
    );
    assert!(options[0]["disabled"] == true, "{options:?}");
    // A brain that is not ready is disabled too.
    assert!(options.iter().any(|o| {
        o["label"]
            .as_str()
            .unwrap()
            .starts_with("Claude (Anthropic)")
            && o["disabled"] == true
    }));
    let enabled: Vec<_> = options.iter().filter(|o| o["disabled"] != true).collect();
    assert_eq!(enabled.len(), 1, "{options:?}");
    assert!(enabled[0]["label"].as_str().unwrap().starts_with("Codex"));
    // Named by voice.
    let done = wf.spoken("Codex").await.unwrap();
    assert_eq!(done.view["done"], true, "{}", done.view);
    assert!(done.say.unwrap().contains("Optimise ton code"));
    assert_eq!(brains.0.lock().unwrap()[0].provider, "codex-cli");
    let list = host.store.list().await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].title, "Optimise ton code");
    assert_eq!(list[0].folder.as_deref(), Some("/repo"));
    assert_eq!(list[0].model.as_deref(), Some("gpt-6-luna"));
    assert_eq!(host.store.current().await.unwrap().id, list[0].id);
    assert_eq!(*host.opened.lock().unwrap(), [list[0].id.clone()]);
}

#[tokio::test]
async fn without_the_repository_the_step_says_so_and_opens_the_settings() {
    let dir = tempfile::tempdir().unwrap();
    let (wf, _, host) = setup(dir.path(), false);
    let start = wf.start(NAME, &Map::new(), Origin::Voice).await.unwrap();
    // Neither a goal nor a name: the goal is asked first.
    assert_eq!(start.view["step"]["id"], "project-goal", "{}", start.view);
    // The goal given as the step's value (what the interpreter's `answer`
    // does with the words said).
    let goal = obj(json!({"goal": "rendre l'interface plus rapide"}));
    let next = wf
        .answer_from_model(None, None, None, Some(&goal), None)
        .await
        .unwrap();
    assert_eq!(next.view["step"]["id"], "project-brain", "{}", next.view);
    let repo = wf.spoken("Codex").await.unwrap();
    assert_eq!(
        repo.view["step"]["id"], "project-repository",
        "{}",
        repo.view
    );
    let done = wf.spoken("ouvrir les réglages").await.unwrap();
    assert_eq!(done.view["done"], true, "{}", done.view);
    assert_eq!(*host.settings.lock().unwrap(), 1);
    assert_eq!(host.store.list().await[0].folder, None);
}

#[tokio::test]
async fn working_on_a_named_project_resumes_it_with_its_brain() {
    let dir = tempfile::tempdir().unwrap();
    let (wf, brains, host) = setup(dir.path(), true);
    let p = host
        .store
        .create(NewProject {
            title: "Clone Studio".into(),
            provider: "codex-cli".into(),
            model: Some("gpt-6-luna".into()),
            folder: Some("/repo".into()),
            ..NewProject::default()
        })
        .await
        .unwrap();
    let done = wf
        .start(NAME, &obj(json!({"name": "clone studio"})), Origin::Voice)
        .await
        .unwrap();
    assert_eq!(done.view["done"], true, "{}", done.view);
    assert_eq!(done.view["result"]["status"], "resumed");
    assert_eq!(
        brains.0.lock().unwrap()[0].model.as_deref(),
        Some("gpt-6-luna")
    );
    assert_eq!(host.store.current().await.unwrap().id, p.id);
    // Another name: a new project, its brain asked; not the app's code, so
    // every ready brain may run it.
    let start = wf
        .start(NAME, &obj(json!({"name": "Garden planner"})), Origin::Voice)
        .await
        .unwrap();
    assert_eq!(start.view["step"]["id"], "project-brain", "{}", start.view);
    assert!(options(&start.view)[0]["disabled"] != true);
}
