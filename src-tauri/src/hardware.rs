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

//! Hardware changes between launches: the fingerprint of the machine
//! (memory, graphics adapter) is kept in the settings; when it differs at a
//! launch and the local language model in use is no longer the one that
//! suits the machine, the assistant suggests the other one, once. Nothing is
//! installed or switched by itself.

use std::time::Duration;

use cs_agent::{PromptLanguage, ProviderKind};
use cs_engine::hardware::{Hardware, recommended_llm};
use cs_lang::tr;
use cs_server::stage::Tone;
use tauri::{AppHandle, Manager};

use crate::commands::blocking;
use crate::settings;
use crate::state::AppState;

/// Between tries to say the suggestion while the assistant is busy.
const RETRY_EVERY: Duration = Duration::from_secs(20);
const TRIES: u32 = 15;

/// What the stored fingerprint and the one read now mean.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    /// Nothing stored: an installation made before this, or a first launch.
    First,
    Same,
    Changed,
}

fn compare(stored: Option<&str>, now: &str) -> Seen {
    match stored {
        None => Seen::First,
        Some(s) if s == now => Seen::Same,
        Some(_) => Seen::Changed,
    }
}

pub fn at_launch(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Ok(hw) = blocking(Hardware::probe).await else {
            return;
        };
        let now = hw.fingerprint();
        let state = app.state::<AppState>();
        let (seen, suggest, lang) = {
            let mut s = state.settings.lock().await;
            let seen = compare(s.hardware_fingerprint.as_deref(), &now);
            if seen != Seen::Same {
                s.hardware_fingerprint = Some(now.clone());
                let (path, copy) = (state.settings_path.clone(), s.clone());
                match blocking(move || settings::save(&path, &copy)).await {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => log::warn!("hardware: the fingerprint was not saved: {e}"),
                    Err(e) => log::warn!("hardware: the fingerprint was not saved: {e}"),
                }
            }
            let suited = recommended_llm(&hw);
            let in_use = s
                .llm_model_id
                .clone()
                .unwrap_or_else(|| cs_engine::llm::registry::DEFAULT_LLM_MODEL.to_string());
            let suggest = (seen == Seen::Changed
                && s.assistant_provider == ProviderKind::Local
                && !s.init.assistant_declined
                && in_use != suited.id)
                .then_some(suited.name);
            let lang = PromptLanguage::from_code(&crate::assistant::language_of(&s));
            (seen, suggest, lang)
        };
        log::info!(
            "hardware: {now} ({seen:?}); local model suited: {}",
            recommended_llm(&hw).id
        );
        let Some(model) = suggest else {
            return;
        };
        let line = tr!(lang, app_brains::HARDWARE_CHANGED, model = model);
        for _ in 0..TRIES {
            tokio::time::sleep(RETRY_EVERY).await;
            crate::stage::toast(&app, Tone::Info, &line);
            if crate::assistant::say_alone(&app, &line).await {
                return;
            }
        }
        log::info!("hardware: the suggestion was shown but never said (the assistant stayed busy)");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_stored_and_different_fingerprint_is_a_change() {
        assert_eq!(compare(None, "ram=32;gpu=A;vram=8"), Seen::First);
        assert_eq!(
            compare(Some("ram=32;gpu=A;vram=8"), "ram=32;gpu=A;vram=8"),
            Seen::Same
        );
        assert_eq!(
            compare(Some("ram=32;gpu=A;vram=8"), "ram=32;gpu=B;vram=16"),
            Seen::Changed
        );
    }
}
