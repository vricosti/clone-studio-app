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

//! The app commands that are not workflows, declared as data: the
//! interpreter may choose one ([`super::Decision::Command`]), and the host
//! executes it with the executor the matched command uses today
//! (`voice_commands::WindowCommand`, `HistoryCommand`, the volume, the
//! brain). Adding one: an entry here, its summary in
//! `files/model/interpreter.toml` `[texts.commands]`, and its arm in the
//! host's executor.

use super::{CommandDecl, ParamDecl};
use cs_lang::mt;

/// The commands' names, in the order they are offered.
pub const NAMES: [&str; 18] = [
    "show_assistant",
    "hide_assistant",
    "show_captions",
    "hide_captions",
    "close_page",
    "cancel_all",
    "back",
    "forward",
    "set_volume",
    "volume_up",
    "volume_down",
    "current_brain",
    "use_voice_model",
    "use_stt_model",
    "voice_filter_on",
    "voice_filter_off",
    "use_cloned_voice",
    "clear_active_voice",
];

fn summary(name: &str) -> String {
    match name {
        "show_assistant" => mt!(interpreter::commands::SHOW_ASSISTANT),
        "hide_assistant" => mt!(interpreter::commands::HIDE_ASSISTANT),
        "show_captions" => mt!(interpreter::commands::SHOW_CAPTIONS),
        "hide_captions" => mt!(interpreter::commands::HIDE_CAPTIONS),
        "close_page" => mt!(interpreter::commands::CLOSE_PAGE),
        "cancel_all" => mt!(interpreter::commands::CANCEL_ALL),
        "back" => mt!(interpreter::commands::BACK),
        "forward" => mt!(interpreter::commands::FORWARD),
        "set_volume" => mt!(interpreter::commands::SET_VOLUME),
        "volume_up" => mt!(interpreter::commands::VOLUME_UP),
        "volume_down" => mt!(interpreter::commands::VOLUME_DOWN),
        "current_brain" => mt!(interpreter::commands::CURRENT_BRAIN),
        "use_voice_model" => mt!(interpreter::commands::USE_VOICE_MODEL),
        "use_stt_model" => mt!(interpreter::commands::USE_STT_MODEL),
        "voice_filter_on" => mt!(interpreter::commands::VOICE_FILTER_ON),
        "voice_filter_off" => mt!(interpreter::commands::VOICE_FILTER_OFF),
        "use_cloned_voice" => mt!(interpreter::commands::USE_CLONED_VOICE),
        "clear_active_voice" => mt!(interpreter::commands::CLEAR_ACTIVE_VOICE),
        _ => String::new(),
    }
}

fn arg(key: &str, ty: &str) -> ParamDecl {
    ParamDecl {
        key: key.into(),
        ty: ty.into(),
        required: true,
        user_only: false,
        options: Vec::new(),
    }
}

/// Whether `utterance` names what command `name` acts on, for the commands
/// that change who the assistant listens to: one of the language's words
/// for the voice filter (`owner.toml` `filter_said`, with English's) must
/// have been said, so a model's reading of unrelated words cannot touch
/// it. Every other command: true.
pub fn said(name: &str, utterance: &str, language: &str) -> bool {
    match name {
        "voice_filter_on" | "voice_filter_off" => {
            cs_lang::lexicon(cs_lang::Lang::from_code(language))
                .has(cs_lang::lex::owner::FILTER_SAID, utterance)
        }
        _ => true,
    }
}

/// The declared commands, with their arguments.
pub fn declared() -> Vec<CommandDecl> {
    NAMES
        .iter()
        .map(|&n| CommandDecl {
            name: n.into(),
            summary: summary(n),
            args: match n {
                "set_volume" => vec![arg("percent", "number")],
                "use_voice_model" => vec![arg("model", "voice-model")],
                "use_stt_model" => vec![arg("model", "stt-model")],
                "use_cloned_voice" => vec![arg("voice", "voice-name")],
                _ => Vec::new(),
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_filter_commands_need_the_filter_named() {
        use super::said;
        assert!(said("voice_filter_off", "turn the voice filter off", "en"));
        assert!(said("voice_filter_off", "listen to everyone", "en"));
        assert!(said("voice_filter_on", "écoute seulement ma voix", "fr"));
        assert!(said("voice_filter_off", "désactive le filtre", "fr"));
        // English's words are read in every language.
        assert!(said("voice_filter_off", "stop filtering", "fr"));
        assert!(!said("voice_filter_off", "turn it off", "en"));
        assert!(!said("voice_filter_on", "allume la lumière", "fr"));
        assert!(said("back", "anything", "en"));
    }

    #[test]
    fn every_command_has_a_summary() {
        for c in super::declared() {
            assert!(!c.summary.is_empty(), "{}", c.name);
        }
    }
}
