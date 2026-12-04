//! The host side of projects (`cs_server::projects`, the `new_project`
//! workflow): the store of this data root, developer mode's repository,
//! and the window's Projects screen. Wiring only.
use async_trait::async_trait;
use cs_server::projects::{Project, ProjectStore};
use cs_server::settings::{View, ViewHost};
use cs_server::workflows::new_project::{self, ProjectsHost};
use serde::Serialize;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

use crate::cli_brain::CliBrains;

/// `onProjectsChanged` in api.ts.
pub const EV_PROJECTS_CHANGED: &str = "projects://changed";

/// The projects of this data root, managed by Tauri.
pub struct Projects(pub ProjectStore);

pub struct AppProjects {
    pub app: AppHandle,
    pub store: ProjectStore,
}

#[async_trait]
impl ProjectsHost for AppProjects {
    fn store(&self) -> &ProjectStore {
        &self.store
    }

    async fn developer_repository(&self) -> Option<PathBuf> {
        let cli = self.app.try_state::<CliBrains>()?;
        let ws = cli.developer.workspace.lock().await;
        ws.as_ref().map(|w| w.path.clone())
    }

    fn codes_with(&self, provider: &str) -> bool {
        provider == cs_agent::ProviderKind::CodexCli.as_str()
    }

    async fn opened(&self, project: &Project) {
        // The coding conversation starts again on this project's session
        // (`CliBrains::run_turn` restores it); a turn running keeps its own.
        if let Some(cli) = self.app.try_state::<CliBrains>()
            && let Some(ws) = cli.developer.workspace.lock().await.as_ref()
        {
            match ws.conversation.try_lock() {
                Ok(mut c) => c.clear(),
                Err(_) => log::info!("projects: the coding conversation is busy; kept"),
            }
        }
        log::info!("projects: {} is the current project", project.id);
        crate::commands::emit(&self.app, EV_PROJECTS_CHANGED, ());
    }

    fn open_settings(&self) {
        let _ = crate::settings_api::AppViews {
            app: self.app.clone(),
        }
        .show_view(View::Settings);
    }
}

pub fn host(app: &AppHandle) -> AppProjects {
    AppProjects {
        app: app.clone(),
        store: app.state::<Projects>().0.clone(),
    }
}

/// `ProjectList` in api.ts.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectListDto {
    /// Most recently used first.
    pub projects: Vec<Project>,
    pub current: Option<String>,
}

#[tauri::command]
pub async fn list_projects(app: AppHandle) -> Result<ProjectListDto, String> {
    let store = app.state::<Projects>().0.clone();
    Ok(ProjectListDto {
        current: store.current().await.map(|p| p.id),
        projects: store.list().await,
    })
}

/// The user's Resume: the project becomes the current one, the assistant on
/// its brain (refused, nothing changed, when that brain is not ready).
#[tauri::command]
pub async fn resume_project(app: AppHandle, id: String) -> Result<(), String> {
    let brains = crate::brains::AppBrains(app.clone());
    new_project::resume(&brains, &host(&app), &id)
        .await
        .map(|_| ())
        .map_err(|e| e.message)
}

/// The user's Remove, after the window's confirmation.
#[tauri::command]
pub async fn remove_project(app: AppHandle, id: String) -> Result<(), String> {
    let store = app.state::<Projects>().0.clone();
    store.remove(&id).await.map_err(|e| e.to_string())?;
    crate::commands::emit(&app, EV_PROJECTS_CHANGED, ());
    Ok(())
}
