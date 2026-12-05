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

//! Projects: work the assistant does with one brain, which the user starts
//! by voice ("start a new project, …", "I want to work on …") and comes
//! back to from the Projects screen or by name.
//!
//! A project is a record, one JSON file per project under
//! `<data root>/projects/` (a corrupt file loses that project only), plus
//! the id of the current one in `current`. The data root is a parameter:
//! the first-run mode's root keeps its own projects.
//!
//! What a project holds never reaches a model by itself: its folder is a
//! path of the user's disk (developer mode's repository, which developer
//! mode already tells its coding turns), and its session id goes back to
//! the vendor's program only, as `--resume` / `exec resume` does today.

use cs_lang::Lang;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// One project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    /// Letters and digits only (it names the project's file).
    pub id: String,
    /// Short, from the name said or the goal.
    pub title: String,
    /// What the user said they want done, when they said it.
    #[serde(default)]
    pub goal: Option<String>,
    /// The brain it runs with: its provider (`codex-cli`, `claude-cli`…)…
    pub provider: String,
    /// …and that provider's model (`None`: the provider's own default).
    #[serde(default)]
    pub model: Option<String>,
    /// The folder it works in: developer mode's repository for a project
    /// on the app's own code; `None` for the others (not editable yet).
    #[serde(default)]
    pub folder: Option<String>,
    /// Unix milliseconds.
    pub created_at: u64,
    pub last_used_at: u64,
    /// The vendor program's session (Claude session id, Codex thread id),
    /// once a coding turn of this project gave one.
    #[serde(default)]
    pub session: Option<String>,
}

/// What a new project is made of.
#[derive(Debug, Clone, Default)]
pub struct NewProject {
    pub title: String,
    pub goal: Option<String>,
    pub provider: String,
    pub model: Option<String>,
    pub folder: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("no such project")]
    NotFound,
    #[error("project store: {0}")]
    Io(#[from] std::io::Error),
    #[error("project store: {0}")]
    Json(#[from] serde_json::Error),
    #[error("project store: a task failed")]
    Join,
}

pub type Result<T> = std::result::Result<T, ProjectError>;

/// The projects of one data root.
#[derive(Clone)]
pub struct ProjectStore {
    inner: Arc<Inner>,
}

struct Inner {
    dir: PathBuf,
    /// One change at a time (a read, a change and a write).
    write: tokio::sync::Mutex<()>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// An id that can name a file: letters and digits, at most 40.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

fn new_id() -> String {
    let mut b = [0u8; 6];
    // Without the OS's randomness, the time alone (and the existing files
    // are checked before writing) still gives a usable id.
    let _ = getrandom::fill(&mut b);
    let rand: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("p{:x}{rand}", now_ms())
}

/// The blocking part: plain file I/O on the store's folder.
mod disk {
    use super::*;

    pub fn read(dir: &Path, id: &str) -> Result<Project> {
        if !valid_id(id) {
            return Err(ProjectError::NotFound);
        }
        let bytes = match std::fs::read(dir.join(format!("{id}.json"))) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(ProjectError::NotFound);
            }
            Err(e) => return Err(e.into()),
        };
        let p: Project = serde_json::from_slice(&bytes)?;
        if p.id != id {
            return Err(ProjectError::NotFound);
        }
        Ok(p)
    }

    /// Written whole, then renamed over the old file: a crash leaves the
    /// old one or the new one, never half of one.
    pub fn write(dir: &Path, p: &Project) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{}.json.tmp", p.id));
        std::fs::write(&tmp, serde_json::to_vec_pretty(p)?)?;
        std::fs::rename(&tmp, dir.join(format!("{}.json", p.id)))?;
        Ok(())
    }

    /// Every readable project, most recently used first. A file that does
    /// not parse is skipped (logged), the others are kept.
    pub fn list(dir: &Path) -> Vec<Project> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out: Vec<Project> = entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let id = name.strip_suffix(".json")?.to_string();
                match read(dir, &id) {
                    Ok(p) => Some(p),
                    Err(err) => {
                        log::warn!("projects: {name} skipped: {err}");
                        None
                    }
                }
            })
            .collect();
        out.sort_by(|a, b| {
            b.last_used_at
                .cmp(&a.last_used_at)
                .then(b.created_at.cmp(&a.created_at))
        });
        out
    }

    pub fn current(dir: &Path) -> Option<String> {
        let id = std::fs::read_to_string(dir.join("current")).ok()?;
        let id = id.trim().to_string();
        valid_id(&id).then_some(id)
    }

    pub fn set_current(dir: &Path, id: Option<&str>) -> Result<()> {
        let path = dir.join("current");
        match id {
            Some(id) => {
                std::fs::create_dir_all(dir)?;
                std::fs::write(path, id)?;
            }
            None => match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            },
        }
        Ok(())
    }
}

impl ProjectStore {
    /// The store of `data_root` (its `projects` folder, made on the first
    /// write).
    pub fn new(data_root: &Path) -> Self {
        Self {
            inner: Arc::new(Inner {
                dir: data_root.join("projects"),
                write: tokio::sync::Mutex::new(()),
            }),
        }
    }

    async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Path) -> T + Send + 'static,
    ) -> std::result::Result<T, ProjectError> {
        let dir = self.inner.dir.clone();
        tokio::task::spawn_blocking(move || f(&dir))
            .await
            .map_err(|_| ProjectError::Join)
    }

    /// Every project, most recently used first.
    pub async fn list(&self) -> Vec<Project> {
        self.blocking(disk::list).await.unwrap_or_default()
    }

    pub async fn get(&self, id: &str) -> Result<Project> {
        let id = id.to_string();
        self.blocking(move |d| disk::read(d, &id)).await?
    }

    pub async fn create(&self, new: NewProject) -> Result<Project> {
        let _w = self.inner.write.lock().await;
        let at = now_ms();
        let p = Project {
            id: new_id(),
            title: new.title,
            goal: new.goal,
            provider: new.provider,
            model: new.model,
            folder: new.folder,
            created_at: at,
            last_used_at: at,
            session: None,
        };
        let w = p.clone();
        self.blocking(move |d| disk::write(d, &w)).await??;
        Ok(p)
    }

    /// Changes one project with `f` and saves it.
    async fn change(
        &self,
        id: &str,
        f: impl FnOnce(&mut Project) + Send + 'static,
    ) -> Result<Project> {
        let _w = self.inner.write.lock().await;
        let id = id.to_string();
        self.blocking(move |d| {
            let mut p = disk::read(d, &id)?;
            f(&mut p);
            disk::write(d, &p)?;
            Ok(p)
        })
        .await?
    }

    /// Used now: it moves to the top of the list.
    pub async fn touch(&self, id: &str) -> Result<Project> {
        let at = now_ms();
        self.change(id, move |p| p.last_used_at = at.max(p.last_used_at + 1))
            .await
    }

    /// The brain it runs with from now on.
    pub async fn set_brain(
        &self,
        id: &str,
        provider: &str,
        model: Option<&str>,
    ) -> Result<Project> {
        let (provider, model) = (provider.to_string(), model.map(String::from));
        self.change(id, move |p| {
            if p.provider != provider {
                // Another vendor's program cannot resume this session.
                p.session = None;
            }
            p.provider = provider;
            p.model = model;
        })
        .await
    }

    /// The vendor program's session this project continues.
    pub async fn set_session(&self, id: &str, session: &str) -> Result<Project> {
        let session = session.to_string();
        self.change(id, move |p| p.session = Some(session)).await
    }

    /// Associates a user-selected local repository folder with this project.
    pub async fn set_folder(&self, id: &str, folder: Option<String>) -> Result<Project> {
        self.change(id, move |p| p.folder = folder).await
    }

    /// Removes it (and makes no project current if it was). `false`: there
    /// was no such project.
    pub async fn remove(&self, id: &str) -> Result<bool> {
        let _w = self.inner.write.lock().await;
        if !valid_id(id) {
            return Ok(false);
        }
        let id = id.to_string();
        self.blocking(move |d| {
            let gone = match std::fs::remove_file(d.join(format!("{id}.json"))) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(e) => return Err(e.into()),
            };
            if disk::current(d).as_deref() == Some(id.as_str()) {
                disk::set_current(d, None)?;
            }
            Ok(gone)
        })
        .await?
    }

    /// The project the assistant works on now, if any.
    pub async fn current(&self) -> Option<Project> {
        self.blocking(|d| disk::current(d).and_then(|id| disk::read(d, &id).ok()))
            .await
            .ok()
            .flatten()
    }

    pub async fn set_current(&self, id: Option<&str>) -> Result<()> {
        let _w = self.inner.write.lock().await;
        if let Some(id) = id {
            self.get(id).await?;
        }
        let id = id.map(String::from);
        self.blocking(move |d| disk::set_current(d, id.as_deref()))
            .await?
    }

    /// The project whose title is `name` as said (case, accents and
    /// punctuation aside; a word of four letters or more within one letter,
    /// as speech to text spells names), the most recent first.
    pub async fn find_named(&self, name: &str) -> Option<Project> {
        let want = cs_lang::fold(name);
        if want.is_empty() {
            return None;
        }
        let list = self.list().await;
        list.iter()
            .find(|p| cs_lang::fold(&p.title) == want)
            .or_else(|| {
                list.iter().find(|p| {
                    let words = vec![p.title.clone()];
                    let title_words = cs_lang::fold(&p.title).split(' ').count();
                    title_words == want.split(' ').count()
                        && crate::workflows::said_loosely(&words, name)
                })
            })
            .cloned()
    }
}

// ---------------------------------------------------------------- words

/// `text` from `start` to `end` (byte offsets), without the punctuation and
/// spaces speech to text puts around it.
fn cleaned(text: &str) -> String {
    text.trim_matches(|c: char| {
        c.is_whitespace() || (!c.is_alphanumeric() && c != '"' && c != '\'')
    })
    .trim()
    .to_string()
}

/// Where the longest form of `c` is in `text`, as byte offsets of the
/// original text.
fn found(lang: Lang, c: cs_lang::Concept, text: &str) -> Option<(usize, usize)> {
    let (s, e) = cs_lang::lexicon(lang).find(c, text)?;
    let toks = cs_lang::tokens(text);
    Some((toks.get(s)?.start, toks.get(e.checked_sub(1)?)?.end))
}

/// `text` without a form of `c` at its start.
fn without_lead(lang: Lang, c: cs_lang::Concept, text: &str) -> String {
    let text = cleaned(text);
    match found(lang, c, &text) {
        Some((0, end)) => cleaned(&text[end..]),
        _ => text,
    }
}

/// `text` without a form of `c` at its end.
fn without_end(lang: Lang, c: cs_lang::Concept, text: &str) -> String {
    let lex = cs_lang::lexicon(lang);
    let toks = cs_lang::tokens(text);
    let folded: Vec<&str> = toks.iter().map(|t| t.folded.as_str()).collect();
    for (i, t) in toks.iter().enumerate().skip(1) {
        if lex.starts_at(c, &folded, i) == Some(toks.len() - i) {
            return cleaned(&text[..t.start]);
        }
    }
    cleaned(text)
}

/// The goal said with a request to start a project ("start a new project,
/// I want you to optimise your code" → "optimise your code"): what follows
/// the request, its lead-in words off. `None` without the request's words
/// or without a goal after them.
pub fn goal_said(lang: Lang, text: &str) -> Option<String> {
    use cs_lang::lex::projects as w;
    let (_, end) = found(lang, w::NEW_PROJECT, text)?;
    let goal = without_lead(lang, w::GOAL_LEAD, &text[end..]);
    (!goal.is_empty()).then_some(goal)
}

/// The project named in "I want to work on Clone Studio" (and the languages
/// whose verb comes last, "Clone Studioの作業をしたい"). `None` for a request
/// to start a new project (its words after it are a goal, not a name).
pub fn name_said(lang: Lang, text: &str) -> Option<String> {
    use cs_lang::lex::projects as w;
    if found(lang, w::NEW_PROJECT, text).is_some() {
        return None;
    }
    let (start, end) = found(lang, w::WORK_ON, text)?;
    let after = cleaned(&text[end..]);
    let name = if after.is_empty() {
        cleaned(&text[..start])
    } else {
        after
    };
    let name = without_end(lang, w::NAME_END, &name);
    (!name.is_empty() && name.chars().count() <= 80).then_some(name)
}

/// `name` names the app's own source code ("Clone Studio").
pub fn is_app(lang: Lang, name: &str) -> bool {
    let lex = cs_lang::lexicon(lang);
    lex.is(cs_lang::lex::projects::APP, name)
        || cs_lang::fold(name).replace(' ', "") == "clonestudio"
}

/// A short title for a project: the name said, else the goal's first words
/// (at most 48 characters, cut between words), its first letter capital.
pub fn title_for(lang: Lang, name: Option<&str>, goal: Option<&str>) -> String {
    let base = match (name, goal) {
        (Some(n), _) if !n.trim().is_empty() => cleaned(n),
        (_, Some(g)) => without_lead(lang, cs_lang::lex::projects::GOAL_LEAD, g),
        _ => String::new(),
    };
    let mut title = String::new();
    for word in base.split_whitespace() {
        let next = if title.is_empty() {
            word.to_string()
        } else {
            format!("{title} {word}")
        };
        if next.chars().count() > 48 {
            if title.is_empty() {
                title = next.chars().take(48).collect();
            }
            title.push('…');
            break;
        }
        title = next;
    }
    let title = title.trim_end_matches([',', ';', ':', '.']).to_string();
    let mut chars = title.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => cs_lang::tr!(lang, projects::TITLE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(title: &str) -> NewProject {
        NewProject {
            title: title.into(),
            goal: Some("optimise the code".into()),
            provider: "codex-cli".into(),
            model: Some("gpt-x".into()),
            folder: None,
        }
    }

    #[tokio::test]
    async fn create_list_touch_remove() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProjectStore::new(dir.path());
        assert!(store.list().await.is_empty());
        assert!(store.current().await.is_none());
        let a = store.create(new("Alpha")).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        let b = store.create(new("Beta")).await.unwrap();
        let titles = |l: Vec<Project>| l.into_iter().map(|p| p.title).collect::<Vec<_>>();
        // Most recent first.
        assert_eq!(titles(store.list().await), ["Beta", "Alpha"]);
        store.touch(&a.id).await.unwrap();
        assert_eq!(titles(store.list().await), ["Alpha", "Beta"]);
        // The current one, and its session.
        store.set_current(Some(&b.id)).await.unwrap();
        store.set_session(&b.id, "0123abcd-4567").await.unwrap();
        let cur = store.current().await.unwrap();
        assert_eq!(cur.id, b.id);
        assert_eq!(cur.session.as_deref(), Some("0123abcd-4567"));
        // Another vendor: the session does not carry over.
        let moved = store.set_brain(&b.id, "claude-cli", None).await.unwrap();
        assert_eq!(moved.session, None);
        assert!(store.set_current(Some("nope")).await.is_err());
        // Removing the current one leaves none current.
        assert!(store.remove(&b.id).await.unwrap());
        assert!(!store.remove(&b.id).await.unwrap());
        assert!(store.current().await.is_none());
        assert_eq!(titles(store.list().await), ["Alpha"]);
        // Ids never reach outside the folder.
        assert!(!store.remove("../x").await.unwrap());
        assert!(store.get("../current").await.is_err());
    }

    #[tokio::test]
    async fn a_corrupt_file_loses_only_its_project() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProjectStore::new(dir.path());
        let a = store.create(new("Alpha")).await.unwrap();
        let b = store.create(new("Beta")).await.unwrap();
        std::fs::write(
            dir.path().join("projects").join(format!("{}.json", b.id)),
            "{not json",
        )
        .unwrap();
        std::fs::write(dir.path().join("projects").join("stray.txt"), "x").unwrap();
        let list = store.list().await;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, a.id);
        // The store still writes.
        store.create(new("Gamma")).await.unwrap();
        assert_eq!(store.list().await.len(), 2);
    }

    #[tokio::test]
    async fn a_project_is_found_by_its_name_as_said() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProjectStore::new(dir.path());
        let p = store.create(new("Clone Studio")).await.unwrap();
        assert_eq!(store.find_named("clone studio").await.unwrap().id, p.id);
        assert_eq!(store.find_named("Clone Stüdio.").await.unwrap().id, p.id);
        assert_eq!(store.find_named("Clone Stidio").await.unwrap().id, p.id);
        assert!(store.find_named("Clone").await.is_none());
        assert!(store.find_named("Alice").await.is_none());
    }

    #[test]
    fn goals_and_names_are_read_from_what_was_said() {
        let en = Lang::English;
        let fr = Lang::French;
        assert_eq!(
            goal_said(
                en,
                "Jarvis, start a new project, I want you to optimise your code."
            )
            .as_deref(),
            Some("optimise your code")
        );
        assert_eq!(
            goal_said(
                fr,
                "Jarvis, démarre un nouveau projet, je veux que tu optimises ton code"
            )
            .as_deref(),
            Some("optimises ton code")
        );
        assert_eq!(goal_said(fr, "nouveau projet").as_deref(), None);
        assert_eq!(goal_said(en, "optimise your code"), None);
        assert_eq!(
            name_said(fr, "Jarvis, je souhaite travailler sur Clone Studio.").as_deref(),
            Some("Clone Studio")
        );
        assert_eq!(
            name_said(en, "I want to work on Clone Studio please").as_deref(),
            Some("Clone Studio")
        );
        assert_eq!(
            name_said(Lang::from_code("de"), "Ich möchte an Clone Studio arbeiten").as_deref(),
            Some("Clone Studio")
        );
        assert_eq!(
            name_said(Lang::from_code("ja"), "Clone Studioの作業をしたい").as_deref(),
            Some("Clone Studio")
        );
        // A goal is not a name.
        assert_eq!(
            name_said(en, "start a new project, I want to work on the UI"),
            None
        );
        assert_eq!(name_said(en, "what is the weather"), None);
        assert!(is_app(fr, "Clone Studio"));
        assert!(is_app(en, "clonestudio"));
        assert!(!is_app(en, "Garden planner"));
    }

    #[test]
    fn every_language_reads_its_own_start_words() {
        // The first form of each language's request, followed by a goal.
        for lang in Lang::all() {
            let lex = cs_lang::lexicon(lang);
            let form = lex.forms(cs_lang::lex::projects::NEW_PROJECT)[0].clone();
            let said = format!("{form}, Clone Studio");
            assert_eq!(
                goal_said(lang, &said).as_deref(),
                Some("Clone Studio"),
                "{lang:?} {said}"
            );
        }
    }

    #[test]
    fn titles_are_short_and_start_with_a_capital() {
        let en = Lang::English;
        assert_eq!(
            title_for(en, None, Some("optimise your code")),
            "Optimise your code"
        );
        assert_eq!(
            title_for(en, Some("clone studio"), Some("x")),
            "Clone studio"
        );
        let long = "make every screen of the application load faster on older computers please";
        let t = title_for(en, None, Some(long));
        assert!(t.chars().count() <= 49 && t.ends_with('…'), "{t}");
        assert_eq!(title_for(en, None, None), "Project");
    }
}
