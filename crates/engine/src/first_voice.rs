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

//! The first voice of a fresh installation: on a machine with no voice
//! model, which model to install and which ready-made voices to offer, for
//! which language. One replaceable policy ([`FirstVoicePolicy`]); the one in
//! use is [`policy`]: ZONOS3-Mini and the default voices shipped with the
//! app ([`ZonosDefaultVoices`], `default_voices.rs`: a woman and a man per
//! language, `source.kind: "default"` with a credit line), the user's
//! choice of 2026-11-25 ("utilise ZONOS3-mini par défaut lors d'une
//! première install"). The other candidates come from the catalogue: every
//! manifest marked `first_run` ([`ManifestPresets`], its presets with their
//! licences): Kokoro, Pocket TTS. The first of them that needs no token
//! (Kokoro) is [`fallback`], offered by the install page when ZONOS3-Mini
//! cannot be installed (its runtime comes from a development build today).
//! The first-run voice step (cs-server `owner_voice`), the install page and
//! the setup's install plan only read these.
//!
//! An installation that already has a voice model or a voice is never
//! changed by it ([`needs_first_voice`]).

use crate::error::{EngineError, Result};
use crate::registry::{ModelId, ModelInfo};
use crate::voices::VoiceMeta;
use crate::{Engine, ReferenceSource};
use async_trait::async_trait;
use std::path::PathBuf;

/// A ready-made voice the policy offers.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadyVoiceSpec {
    /// The policy's own key ("kokoro:ff_siwis").
    pub key: String,
    pub label: String,
    pub language: String,
    pub gender: Option<String>,
    /// A credit line to show with it, when its licence asks for one.
    pub credit: Option<String>,
    /// Set when the voice is usable with limits: why (English, from its
    /// trial). Dutch default voices.
    pub limits: Option<String>,
    /// The voice's own licence (SPDX, or "unknown"), when declared.
    pub licence: Option<String>,
    /// Upstream's default voice for its language: preselected.
    pub default: bool,
}

#[async_trait]
pub trait FirstVoicePolicy: Send + Sync {
    /// The model installed on a machine with no voice model.
    fn model(&self) -> ModelId;
    /// The ready-made voices on offer once [`model`](Self::model) is
    /// installed, in no particular order.
    fn voices(&self) -> Vec<ReadyVoiceSpec>;
    /// The voice given to the assistant right after the install, for the
    /// OS language: one of that language, else English.
    fn default_for(&self, language: &str) -> Option<String> {
        let v = self.voices();
        let lang = language.split(['-', '_']).next().unwrap_or("");
        let of = |l: &str| {
            v.iter()
                .find(|x| x.language == l && x.default)
                .or_else(|| v.iter().find(|x| x.language == l))
        };
        of(lang).or_else(|| of("en")).map(|x| x.key.clone())
    }
    /// One sentence about the offer (where more voices come from).
    fn note(&self, lang: cs_lang::Lang) -> Option<String>;
    /// Its sample, generated the first time and cached. Returns the WAV.
    async fn preview(&self, engine: &Engine, key: &str) -> Result<PathBuf>;
    /// Adds it as a voice of the user's (once: an existing one is reused).
    async fn adopt(&self, engine: &Engine, key: &str) -> Result<VoiceMeta>;
    /// `voice` is this offer's `key`.
    fn is(&self, voice: &VoiceMeta, key: &str) -> bool;
}

/// A catalogue model marked `first_run` and its presets (Kokoro's 54, one
/// of them French; Pocket TTS's 27 per language, each with its licence).
/// Keys are `<model id>:<preset id>` ("kokoro:ff_siwis").
pub struct ManifestPresets {
    model: ModelId,
}

impl ManifestPresets {
    fn preset_of<'a>(&self, key: &'a str) -> Result<&'a str> {
        key.strip_prefix(self.model.as_str())
            .and_then(|k| k.strip_prefix(':'))
            .ok_or_else(|| EngineError::UnknownPreset(self.model, key.to_string()))
    }
}

#[async_trait]
impl FirstVoicePolicy for ManifestPresets {
    fn model(&self) -> ModelId {
        self.model
    }

    fn voices(&self) -> Vec<ReadyVoiceSpec> {
        self.model
            .entry()
            .map(|m| {
                m.presets
                    .iter()
                    .map(|p| ReadyVoiceSpec {
                        key: format!("{}:{}", m.id, p.id),
                        label: p.name.clone(),
                        language: p.language.clone(),
                        gender: p.gender.clone(),
                        credit: p.credit.clone(),
                        limits: None,
                        licence: p.licence.clone(),
                        // A voice cloned from a shipped recording: the
                        // woman first, as the default voices.
                        default: p.language_default
                            || (p.reference.is_some() && p.gender.as_deref() == Some("female")),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn note(&self, lang: cs_lang::Lang) -> Option<String> {
        let m = self.model.entry()?;
        // A model that does not clone says where more voices come from.
        Some(if m.capabilities.clones {
            cs_lang::tr!(lang, first_voice::PRESETS_NOTE, model = m.name)
        } else {
            cs_lang::tr!(lang, first_voice::KOKORO_NOTE)
        })
    }

    async fn preview(&self, engine: &Engine, key: &str) -> Result<PathBuf> {
        engine
            .preview_preset(self.model, self.preset_of(key)?, None, &|_| {})
            .await
    }

    async fn adopt(&self, engine: &Engine, key: &str) -> Result<VoiceMeta> {
        if let Some(v) = engine
            .list_voices()
            .await
            .into_iter()
            .find(|v| self.is(v, key))
        {
            return Ok(v);
        }
        engine
            .add_preset_voice(self.model, self.preset_of(key)?, None, None)
            .await
    }

    fn is(&self, voice: &VoiceMeta, key: &str) -> bool {
        matches!(&voice.source, Some(ReferenceSource::Preset(p))
            if p.model == self.model.as_str() && Some(p.preset.as_str()) == self.preset_of(key).ok())
    }
}

/// ZONOS3-Mini (`light`: next to the local language model, spoken sentence
/// by sentence) and the default voices shipped with the app: a woman and a
/// man per language (none yet for Arabic and Hebrew: English is offered),
/// the woman first (the default given to the assistant).
pub struct ZonosDefaultVoices;

#[async_trait]
impl FirstVoicePolicy for ZonosDefaultVoices {
    /// The entry the default voices are made for (`default_voices = true`).
    fn model(&self) -> ModelId {
        ModelId::all()
            .into_iter()
            .find(|m| m.entry().is_some_and(|e| e.default_voices))
            .unwrap_or_default()
    }

    fn voices(&self) -> Vec<ReadyVoiceSpec> {
        crate::default_voices::all()
            .iter()
            .map(|v| ReadyVoiceSpec {
                key: v.id.clone(),
                label: v.name.clone(),
                language: v.language.clone(),
                gender: Some(v.gender.clone()),
                credit: Some(v.source.attribution.clone()),
                limits: (v.status == crate::default_voices::Status::Limited)
                    .then(|| v.status_note.clone().unwrap_or_default()),
                licence: Some(v.source.licence.clone()),
                default: v.gender == "female",
            })
            .collect()
    }

    fn note(&self, lang: cs_lang::Lang) -> Option<String> {
        Some(cs_lang::tr!(lang, first_voice::ZONOS_NOTE))
    }

    async fn preview(&self, engine: &Engine, key: &str) -> Result<PathBuf> {
        engine.preview_default_voice(key, &|_| {}).await
    }

    async fn adopt(&self, engine: &Engine, key: &str) -> Result<VoiceMeta> {
        engine.add_default_voice(key, None).await
    }

    fn is(&self, voice: &VoiceMeta, key: &str) -> bool {
        matches!(&voice.source, Some(ReferenceSource::Default(d)) if d.id == key)
    }
}

/// The policy in use for a fresh installation.
pub fn policy() -> &'static dyn FirstVoicePolicy {
    &ZonosDefaultVoices
}

/// The catalogue's first-run candidates, in its order.
static MANIFEST_CANDIDATES: std::sync::LazyLock<Vec<ManifestPresets>> =
    std::sync::LazyLock::new(|| {
        // Any engine kind: what makes a candidate is declared by the entry.
        crate::tts_models::entries()
            .into_iter()
            .filter(|m| (m.first_run || m.first_run_others) && !m.presets.is_empty())
            .map(|m| ManifestPresets {
                model: ModelId::from_static(m.id.as_str()),
            })
            .collect()
    });

/// `model` is offered in the wizard's list of other models (not as a line
/// of its own), where it speaks the wizard's language.
pub fn among_others(model: ModelId) -> bool {
    model.entry().is_some_and(|m| m.first_run_others)
}

/// The candidates the wizard offers for `language` (a locale: its region
/// is ignored): every one of the main list, and of the others those that
/// speak it.
pub fn candidates_for(language: &str) -> Vec<&'static dyn FirstVoicePolicy> {
    let lang = language.split(['-', '_']).next().unwrap_or("");
    candidates()
        .into_iter()
        .filter(|p| !among_others(p.model()) || p.model().speaks(lang))
        .collect()
}

/// Every model the first-run wizard may install first: [`policy`], then the
/// catalogue's `first_run` and `first_run_others` entries.
pub fn candidates() -> Vec<&'static dyn FirstVoicePolicy> {
    std::iter::once(policy())
        .chain(
            MANIFEST_CANDIDATES
                .iter()
                .map(|p| p as &'static dyn FirstVoicePolicy),
        )
        .collect()
}

/// The alternative the install page offers when [`policy`]'s model cannot
/// be installed (ZONOS3-Mini's runtime missing), so a first run is never
/// stuck: among the catalogue's candidates that need no token, the smallest
/// to install (the quickest way out of a failed install, and the one most
/// machines hold).
pub fn fallback() -> &'static dyn FirstVoicePolicy {
    MANIFEST_CANDIDATES
        .iter()
        // Of the main list only: the others are a deliberate choice.
        .filter(|p| p.model.entry().is_some_and(|m| m.first_run && !m.gated()))
        .min_by_key(|p| p.model.install_bytes())
        .map_or(policy(), |p| p as &'static dyn FirstVoicePolicy)
}

/// The policy of a model the setup may install: one of [`candidates`].
pub fn for_model(model: ModelId) -> Option<&'static dyn FirstVoicePolicy> {
    candidates().into_iter().find(|p| p.model() == model)
}

/// The candidate one of whose voices is `key`.
pub fn for_key(key: &str) -> Option<&'static dyn FirstVoicePolicy> {
    candidates()
        .into_iter()
        .find(|p| p.voices().iter().any(|v| v.key == key))
}

/// The policy whose voices to offer now: [`policy`] when its model is
/// installed or none is, else the first candidate installed (a first run
/// that installed Kokoro or Pocket TTS instead).
pub async fn active(engine: &Engine) -> &'static dyn FirstVoicePolicy {
    if engine.model_installed(policy().model()).await {
        return policy();
    }
    for p in candidates() {
        if engine.model_installed(p.model()).await {
            return p;
        }
    }
    policy()
}

/// A machine that needs its first voice: no voice model installed and no
/// voice at all. Anything else is an existing installation and is left as
/// it is.
pub fn needs_first_voice(models: &[ModelInfo], voices: &[VoiceMeta]) -> bool {
    voices.is_empty() && !models.iter().any(|m| m.installed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(v: &[&'static dyn FirstVoicePolicy]) -> Vec<&'static str> {
        v.iter().map(|p| p.model().as_str()).collect()
    }

    /// The wizard's other models: every one has voices ready, is offered
    /// only in a language it speaks, and is never the way out of a failed
    /// install.
    #[test]
    fn the_others_follow_the_wizard_language() {
        let others: Vec<_> = candidates()
            .into_iter()
            .filter(|p| among_others(p.model()))
            .collect();
        for id in [
            "ming-3.0-tts-0.5b",
            "breeze-tts-2",
            "fish-audio-s2-pro",
            "magpie-tts-357m",
            "phonon-31m-en",
        ] {
            assert!(ids(&others).contains(&id), "{id}");
        }
        for p in &others {
            assert!(!p.voices().is_empty(), "{}", p.model().as_str());
            assert!(!among_others(fallback().model()));
        }
        let (fr, en, ja) = (
            ids(&candidates_for("fr-FR")),
            ids(&candidates_for("en")),
            ids(&candidates_for("ja")),
        );
        // English-only entries are not offered to a French wizard.
        assert!(fr.contains(&"ming-3.0-tts-0.5b") && fr.contains(&"magpie-tts-357m"));
        assert!(!fr.contains(&"breeze-tts-2") && !fr.contains(&"phonon-31m-en"));
        assert!(en.contains(&"breeze-tts-2") && en.contains(&"phonon-31m-en"));
        assert!(!ja.contains(&"magpie-tts-357m") && !ja.contains(&"phonon-31m-en"));
        // The main list does not depend on the language.
        let main = |v: &[&'static str]| -> Vec<&'static str> {
            v.iter()
                .copied()
                .filter(|id| !others.iter().any(|p| p.model().as_str() == *id))
                .collect()
        };
        assert_eq!(main(&fr), main(&ja));
        assert_eq!(main(&fr)[0], policy().model().as_str());
    }

    /// A cloning entry's ready-made voices are shipped recordings: a woman
    /// and a man per language, the woman by default, each credited.
    #[test]
    fn reference_presets_offer_a_credited_pair() {
        for (id, langs) in [
            ("ming-3.0-tts-0.5b", vec!["fr", "en"]),
            ("breeze-tts-2", vec!["en"]),
            ("fish-audio-s2-pro", vec!["fr", "en"]),
        ] {
            let p = for_model(ModelId::from_static(id)).unwrap();
            let v = p.voices();
            assert_eq!(v.len(), langs.len() * 2, "{id}");
            for lang in langs {
                let of: Vec<_> = v.iter().filter(|x| x.language == lang).collect();
                assert_eq!(of.len(), 2, "{id} {lang}");
                assert!(of.iter().all(|x| x.credit.is_some()), "{id} {lang}");
                let default = p.default_for(lang).unwrap();
                let d = of.iter().find(|x| x.key == default).unwrap();
                assert_eq!(d.gender.as_deref(), Some("female"), "{id} {lang}");
            }
        }
    }

    #[test]
    fn zonos_offers_a_woman_and_a_man_per_language() {
        let p = policy();
        assert_eq!(p.model(), ModelId::Zonos3Mini);
        let v = p.voices();
        assert_eq!(v.len(), 20);
        // The woman by default, for each of the twelve interface languages;
        // English for Arabic and Hebrew (no voice ready yet) and for any
        // other language. Region tags are ignored.
        for (lang, want) in [
            ("fr-FR", "default-fr-f"),
            ("en", "default-en-f"),
            ("de", "default-de-f"),
            ("es", "default-es-f"),
            ("it", "default-it-f"),
            ("pt-BR", "default-pt-f"),
            ("nl", "default-nl-f"),
            ("zh-CN", "default-zh-f"),
            ("zh_TW", "default-zh-f"),
            ("ja", "default-ja-f"),
            ("ko", "default-ko-f"),
            ("ar", "default-en-f"),
            ("he", "default-en-f"),
            ("", "default-en-f"),
        ] {
            assert_eq!(p.default_for(lang).as_deref(), Some(want), "{lang}");
        }
        assert!(v.iter().all(|x| x.credit.is_some() && x.gender.is_some()));
        // Dutch says it is usable with limits; the others do not.
        for x in &v {
            assert_eq!(x.limits.is_some(), x.language == "nl", "{}", x.key);
        }
        assert!(
            p.note(cs_lang::Lang::French)
                .unwrap()
                .contains("voix masculine")
        );
        // Light and fast: next to the local language model.
        assert!(!p.model().heavy());
        assert_eq!(for_model(ModelId::Zonos3Mini).unwrap().model(), p.model());
        assert_eq!(for_model(KOKORO).unwrap().model(), fallback().model());
        assert!(for_model(ModelId::Omnivoice).is_none());
    }

    const KOKORO: ModelId = ModelId::from_static("kokoro");

    #[test]
    fn kokoro_offers_its_presets_and_a_voice_per_language() {
        let p = fallback();
        assert_eq!(p.model(), KOKORO);
        let v = p.voices();
        assert!(v.len() >= 50, "{}", v.len());
        assert_eq!(p.default_for("fr-FR").as_deref(), Some("kokoro:ff_siwis"));
        // A language without a preset: English.
        let en = p.default_for("de").unwrap();
        assert!(v.iter().any(|x| x.key == en && x.language == "en"));
        assert!(
            p.note(cs_lang::Lang::French)
                .unwrap()
                .contains("une voix française")
        );
        // Each language with a preset gets one of its own; the others
        // (de, nl, ko, ar, he...) English. Region tags are ignored.
        for (lang, want) in [
            ("fr", "fr"),
            ("fr_CA", "fr"),
            ("es", "es"),
            ("it", "it"),
            ("pt-BR", "pt"),
            ("ja", "ja"),
            ("zh", "zh"),
            ("en-GB", "en"),
            ("nl", "en"),
            ("ko", "en"),
            ("ar", "en"),
            ("he", "en"),
            ("", "en"),
        ] {
            let k = p.default_for(lang).unwrap();
            let got = v.iter().find(|x| x.key == k).unwrap();
            assert_eq!(got.language, want, "{lang}");
        }
        // Light: next to the local language model, spoken sentence by
        // sentence (the app's "fast voice").
        assert!(!p.model().heavy());
    }

    #[test]
    fn only_a_machine_without_voice_model_nor_voice_needs_one() {
        let none = vec![
            ModelInfo::new(ModelId::Omnivoice, false),
            ModelInfo::new(ModelId::Zonos3Mini, false),
        ];
        assert!(needs_first_voice(&none, &[]));
        let zonos = vec![ModelInfo::new(ModelId::Zonos3Mini, true)];
        assert!(!needs_first_voice(&zonos, &[]));
    }

    #[test]
    fn the_catalogue_offers_pocket_tts_with_upstreams_voice_per_language() {
        let pocket = ModelId::from_static("pocket-tts");
        let p = for_model(pocket).expect("a first-run candidate");
        assert_eq!(
            p.default_for("fr-FR").as_deref(),
            Some("pocket-tts:fr-estelle")
        );
        assert_eq!(
            p.default_for("de").as_deref(),
            Some("pocket-tts:de-juergen")
        );
        assert_eq!(p.default_for("ja").as_deref(), Some("pocket-tts:en-alba"));
        let v = p.voices();
        assert_eq!(v.iter().filter(|x| x.language == "fr").count(), 27);
        assert!(v.iter().all(|x| x.licence.is_some()));
        assert!(
            p.note(cs_lang::Lang::French)
                .unwrap()
                .contains("Pocket TTS")
        );
        // Not the fallback: its cloning needs a token.
        assert_eq!(fallback().model(), KOKORO);
        let models: Vec<ModelId> = candidates().iter().map(|p| p.model()).collect();
        assert_eq!(models[0], ModelId::Zonos3Mini);
        assert!(models.contains(&KOKORO) && models.contains(&pocket));
    }
}
