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

//! `new_project`: "start a new project, I want you to optimise your code",
//! or "I want to work on Clone Studio". A project named that exists is
//! resumed with its brain; otherwise the app asks which ready brain to work
//! with, creates the project, switches the assistant to that brain through
//! the one switch path (`BrainsHost::switch`), and tells the user to
//! dictate what they want done: what they say next is an ordinary request
//! of that brain.
//!
//! A project on the app's own code works in developer mode's repository,
//! whose rules stay the host's: a coding turn needs the brain developer
//! mode runs with ([`ProjectsHost::codes_with`]) and a repository the user
//! chose in the settings (a folder dialog: only their click selects it).
//! Other brains are shown disabled with why; a repository not chosen is
//! said, with a button that opens the settings. Nothing here selects it.
//!
//! | step | expects | then |
//! |---|---|---|
//! | `project-goal` | text (dictation): the goal, when neither a goal nor a name was said | `project-brain` |
//! | `project-brain` | choice: the brains, the one in use first | progress, then done or `project-repository` |
//! | `project-repository` | choice: `settings` (opens the settings), `close` | done |

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::Arc;

use super::params::{Param, Source, Ty};
use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef};
use crate::brains::{self, BrainChoice, BrainsHost, BrainsReport, SwitchOrigin, Target};
use crate::projects::{self, NewProject, Project, ProjectStore};

pub const NAME: &str = "new_project";

const PARAMS: &[Param] = &[
    Param::new("name", Ty::Project, "project-goal")
        .from(&[Source::Args, Source::Request])
        .said(),
    Param::new("goal", Ty::Goal, "project-goal").from(&[Source::Args, Source::Request]),
    // Asked on its step: said or clicked there, never passed at the start.
    Param::new("brain", Ty::Choice, "project-brain")
        .required()
        .from(&[]),
];

/// What the workflow needs from the app.
#[async_trait]
pub trait ProjectsHost: Send + Sync + 'static {
    fn store(&self) -> &ProjectStore;
    /// The repository developer mode works in, when the user chose one.
    async fn developer_repository(&self) -> Option<PathBuf>;
    /// Coding turns run with this provider (developer mode's own rule).
    fn codes_with(&self, provider: &str) -> bool;
    /// `project` is now the current one: the host starts its coding
    /// conversation on the project's session and tells the window.
    async fn opened(&self, project: &Project);
    /// Opens the assistant's settings (developer mode is there).
    fn open_settings(&self);
}

pub struct Def {
    pub brains: Arc<dyn BrainsHost>,
    pub host: Arc<dyn ProjectsHost>,
}

#[derive(Debug, Clone, PartialEq)]
enum At {
    Goal,
    Brain,
    /// Switching to the chosen brain, then creating the project.
    Create(BrainChoice),
    /// Switching to an existing project's brain.
    Resume(Box<Project>),
    /// Done, but coding needs the repository chosen in the settings.
    Repository(String),
}

struct Run {
    brains: Arc<dyn BrainsHost>,
    host: Arc<dyn ProjectsHost>,
    lang: Lang,
    name: Option<String>,
    goal: Option<String>,
    /// A project on the app's own code (developer mode's repository).
    app: bool,
    /// The project being resumed whose brain is chosen again (its own was
    /// not ready): it takes the new one rather than a new project.
    existing: Option<Project>,
    report: BrainsReport,
    cards: Vec<Opt>,
    choices: Vec<BrainChoice>,
    at: At,
    notice: Option<String>,
}

impl Run {
    /// The brain cards: the one in use first (`crate::current`), each ready
    /// provider's models; a brain that is not ready, or that cannot code
    /// on a project in the app's code, disabled with why.
    fn cards(&mut self) {
        let lang = self.lang;
        let shown = self.report.clone().current_first();
        self.cards.clear();
        self.choices.clear();
        for b in &shown.brains {
            let mut models: Vec<Option<&brains::BrainModel>> = if b.ready() {
                b.models.iter().map(Some).collect()
            } else {
                Vec::new()
            };
            if models.is_empty() {
                models.push(None);
            }
            for m in models {
                let model = m.map(|m| m.id.as_str()).unwrap_or(&b.model);
                let name = m
                    .and_then(|m| m.name.clone())
                    .unwrap_or_else(|| brains::spoken_model(model));
                let label = if name.is_empty() {
                    b.name.clone()
                } else {
                    format!("{} · {name}", b.name)
                };
                let current = b.current && b.ready() && model == b.model;
                let mut desc = if current {
                    tr!(lang, projects::IN_USE)
                } else {
                    tr!(lang, projects::READY)
                };
                let mut o = Opt::new(&format!("brain{}", self.choices.len()), label);
                let why = if !b.ready() {
                    Some(b.user_must.clone().unwrap_or_else(|| b.state.clone()))
                } else if self.app && !self.host.codes_with(&b.provider) {
                    Some(tr!(lang, projects::CODEX_ONLY))
                } else {
                    m.and_then(|m| m.unavailable.clone())
                };
                if let Some(why) = why {
                    desc = why.clone();
                    o = o.disabled(why);
                }
                self.cards.push(o.describe(desc));
                self.choices.push(BrainChoice {
                    provider: b.provider.clone(),
                    model: m.map(|m| m.id.clone()),
                    effort: None,
                });
            }
        }
        if !self.cards.iter().any(|c| c.disabled.is_none()) {
            self.notice = Some(tr!(lang, projects::NO_BRAIN));
        }
    }

    fn pick(&mut self, id: &str) -> Result<Next, String> {
        let i = id
            .strip_prefix("brain")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|i| self.cards.get(*i).is_some_and(|c| c.disabled.is_none()))
            .ok_or_else(|| mt!(workflows::new_project::CHOOSE))?;
        self.notice = None;
        self.at = At::Create(self.choices[i].clone());
        Ok(Next::Show)
    }

    /// The card a brain named in words stands for ("Codex", "GPT 6 Luna"):
    /// the same matching as the brain chooser's.
    fn named(&self, text: &str) -> Option<String> {
        let Target::One(c) = brains::match_target(self.lang, text, &self.report)? else {
            return None;
        };
        let i = self.choices.iter().enumerate().position(|(i, x)| {
            x.provider == c.provider
                && (c.model.is_none() || x.model == c.model)
                && self.cards[i].disabled.is_none()
        })?;
        Some(format!("brain{i}"))
    }

    /// Where the project stands once its brain is in place: the line said,
    /// and whether the repository must still be chosen.
    async fn ready(&mut self, p: &Project, provider_name: &str, created: bool) -> Next {
        let lang = self.lang;
        let model = p.model.clone().unwrap_or_default();
        let brain = brains::spoken_brain(lang, &p.provider, provider_name, &model);
        let first = if created {
            tr!(lang, projects::CREATED, title = p.title, brain = brain)
        } else {
            tr!(lang, projects::RESUMED, title = p.title, brain = brain)
        };
        let coding = p.folder.is_some() || self.app;
        let then = if !coding {
            if self.name.is_some() {
                tr!(lang, projects::NOT_APP)
            } else {
                tr!(lang, projects::DICTATE)
            }
        } else if !self.host.codes_with(&p.provider) {
            tr!(lang, projects::DICTATE)
        } else if self.host.developer_repository().await.is_some() {
            tr!(lang, projects::DEVELOPER_ON)
        } else {
            self.at = At::Repository(format!(
                "{first} {}",
                tr!(lang, projects::CHOOSE_REPOSITORY)
            ));
            return Next::Show;
        };
        Next::Done(json!({
            "status": if created { "created" } else { "resumed" },
            "project": p.title,
            "provider": p.provider,
            "say": format!("{first} {then}"),
        }))
    }

    async fn create(&mut self, choice: BrainChoice) -> Next {
        let out = match self.brains.switch(&choice, SwitchOrigin::Direct).await {
            Ok(o) => o,
            Err(e) => {
                self.at = At::Brain;
                self.notice = Some(e.message);
                return Next::Show;
            }
        };
        let folder = if self.app {
            self.host
                .developer_repository()
                .await
                .map(|p| p.to_string_lossy().into_owned())
        } else {
            None
        };
        let new = NewProject {
            title: projects::title_for(self.lang, self.name.as_deref(), self.goal.as_deref()),
            goal: self.goal.clone(),
            provider: out.provider.clone(),
            model: Some(out.model.clone()).filter(|m| !m.is_empty()),
            folder,
        };
        let store = self.host.store();
        let created = self.existing.is_none();
        let made = match self.existing.take() {
            Some(p) => {
                store
                    .set_brain(&p.id, &new.provider, new.model.as_deref())
                    .await
            }
            None => store.create(new).await,
        };
        let made = match made {
            Ok(p) => p,
            Err(e) => {
                log::warn!("projects: not created: {e}");
                return Next::Done(json!({"status": "failed", "say": e.to_string()}));
            }
        };
        if let Err(e) = store.set_current(Some(&made.id)).await {
            log::warn!("projects: not made current: {e}");
        }
        self.host.opened(&made).await;
        self.ready(&made, &out.provider_name, created).await
    }

    async fn resume(&mut self, p: Project) -> Next {
        match resume(self.brains.as_ref(), self.host.as_ref(), &p.id).await {
            Ok((p, provider_name)) => self.ready(&p, &provider_name, false).await,
            Err(e) => {
                // Its brain is not ready now: another one, chosen here,
                // becomes the project's.
                self.at = At::Brain;
                self.notice = Some(e.message);
                self.name = Some(p.title.clone());
                self.existing = Some(p);
                Next::Show
            }
        }
    }
}

/// Makes project `id` the current one, the assistant on its brain (the one
/// switch path, refused when that brain is not ready: then nothing
/// changed). The Projects screen's Resume and "I want to work on …" both
/// come here. Returns the project and its provider's name.
pub async fn resume(
    brains: &dyn BrainsHost,
    host: &dyn ProjectsHost,
    id: &str,
) -> crate::ApiResult<(Project, String)> {
    let store = host.store();
    let p = store
        .get(id)
        .await
        .map_err(|e| crate::ApiError::invalid(e.to_string()))?;
    let choice = BrainChoice {
        provider: p.provider.clone(),
        model: p.model.clone(),
        effort: None,
    };
    let out = brains.switch(&choice, SwitchOrigin::Direct).await?;
    let p = store.touch(&p.id).await.unwrap_or(p);
    if let Err(e) = store.set_current(Some(&p.id)).await {
        log::warn!("projects: not made current: {e}");
    }
    host.opened(&p).await;
    Ok((p, out.provider_name))
}

#[async_trait]
impl Workflow for Run {
    fn step(&self) -> Step {
        let lang = self.lang;
        let title = tr!(lang, projects::TITLE);
        let mut s = match &self.at {
            At::Goal => super::params::ask_step(&PARAMS[1], lang, title, Vec::new(), String::new()),
            At::Brain => {
                let mut s = Step::new(
                    "project-brain",
                    title,
                    tr!(lang, projects::ASK_BRAIN),
                    Expect::Choice {
                        options: self.cards.clone(),
                    },
                );
                s.can_back = false;
                s
            }
            At::Create(_) | At::Resume(_) => Step::new(
                "project-brain",
                title,
                String::new(),
                Expect::Progress {
                    label: String::new(),
                },
            ),
            At::Repository(say) => {
                let mut s = Step::new(
                    "project-repository",
                    title,
                    say.clone(),
                    Expect::Choice {
                        options: vec![
                            Opt::new("settings", tr!(lang, projects::OPEN_SETTINGS))
                                .icon("settings"),
                            Opt::new("close", tr!(lang, projects::CLOSE)).icon("close"),
                        ],
                    },
                );
                s.can_back = false;
                s
            }
        };
        s.notice = self.notice.clone();
        s
    }

    async fn answer(&mut self, _: &Ctx<'_>, input: Input) -> Result<Next, String> {
        match (&self.at, input) {
            (At::Goal, Input::Text(t)) => {
                let t = cs_lang::trim_heard(&t).to_string();
                if t.is_empty() {
                    return Err(tr!(self.lang, projects::ASK_GOAL));
                }
                self.goal = Some(t);
                self.at = At::Brain;
                Ok(Next::Show)
            }
            (At::Brain, Input::Choice(id)) => self.pick(&id),
            (At::Brain, Input::Text(t)) => {
                let id = self
                    .named(&t)
                    .ok_or_else(|| mt!(workflows::new_project::CHOOSE))?;
                self.pick(&id)
            }
            (At::Repository(_), Input::Choice(id)) if id == "settings" => {
                self.host.open_settings();
                Ok(Next::Done(json!({"status": "created", "settings": true})))
            }
            (At::Repository(_), Input::Choice(id)) if id == "close" => {
                Ok(Next::Done(json!({"status": "created"})))
            }
            _ => Err(mt!(workflows::new_project::CHOOSE)),
        }
    }

    async fn progress(&mut self, _: &Ctx<'_>) -> Next {
        match std::mem::replace(&mut self.at, At::Brain) {
            At::Create(choice) => self.create(choice).await,
            At::Resume(p) => self.resume(*p).await,
            other => {
                self.at = other;
                Next::Show
            }
        }
    }

    fn back(&mut self) -> bool {
        false
    }

    async fn cleanup(&mut self, _: &Ctx<'_>) {}

    fn spoken_values(&self, text: &str) -> Option<Map<String, Value>> {
        if self.at != At::Brain {
            return None;
        }
        let id = self.named(text)?;
        json!({"brain": id}).as_object().cloned()
    }

    async fn fill(
        &mut self,
        _: &Ctx<'_>,
        values: &Map<String, Value>,
    ) -> Result<Vec<String>, String> {
        let mut keys = Vec::new();
        if let Some(g) = values.get("goal").and_then(Value::as_str) {
            let g = cs_lang::trim_heard(g);
            if !g.is_empty() {
                self.goal = Some(g.to_string());
                if self.at == At::Goal {
                    self.at = At::Brain;
                }
                keys.push("goal".to_string());
            }
        }
        if let Some(b) = values.get("brain").and_then(Value::as_str) {
            if self.at != At::Brain {
                return Err(mt!(workflows::new_project::CHOOSE));
            }
            let id = if b.starts_with("brain") {
                b.to_string()
            } else {
                self.named(b)
                    .ok_or_else(|| mt!(workflows::new_project::CHOOSE))?
            };
            self.pick(&id)?;
            keys.push("brain".to_string());
        }
        if keys.is_empty() {
            return Err(mt!(workflows::run::TAKES_NO_VALUES));
        }
        Ok(keys)
    }

    fn slots(&self) -> Value {
        super::params::status(
            PARAMS,
            &Map::new(),
            &json!({
                "goal": self.goal,
                "name": self.name,
                "brain": matches!(self.at, At::Create(_) | At::Repository(_)),
            }),
        )
    }
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> String {
        mt!(workflows::new_project::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::new_project::ARGS)
    }
    fn params(&self) -> &'static [Param] {
        PARAMS
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let get = |k: &str| {
            args.get(k)
                .and_then(Value::as_str)
                .map(cs_lang::trim_heard)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let name = get("name");
        let goal = get("goal");
        let existing = match &name {
            Some(n) => self.host.store().find_named(n).await,
            None => None,
        };
        // A new project without a name is one on the app's own code ("your
        // code"); a named one only when the name is the app's.
        let app = existing.as_ref().is_some_and(|p| p.folder.is_some())
            || name
                .as_deref()
                .is_none_or(|n| projects::is_app(ctx.lang, n));
        let at = match existing {
            Some(p) => At::Resume(Box::new(p)),
            None if name.is_none() && goal.is_none() => At::Goal,
            None => At::Brain,
        };
        let mut run = Run {
            brains: self.brains.clone(),
            host: self.host.clone(),
            lang: ctx.lang,
            name,
            goal,
            app,
            existing: None,
            report: self.brains.brains().await,
            cards: Vec::new(),
            choices: Vec::new(),
            at,
            notice: None,
        };
        run.cards();
        Ok(Box::new(run))
    }
}

#[cfg(test)]
mod tests;
