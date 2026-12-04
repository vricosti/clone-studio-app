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

//! Speech-to-text: a registry of models ([`registry`]), engines behind
//! [`SttEngine`] (every family runs on transcribe.cpp, [`native`]), and the
//! [`Transcriber`], which keeps at most one model in memory and times every
//! transcription. Also: what a transcript is worth ([`junk`]) and the
//! speech detector for hands-free listening ([`vad`]).

pub mod junk;
pub mod native;
pub mod online;
pub mod recommended;
pub mod registry;
pub mod vad;

pub use recommended::{Recommendation, recommendations, recommended_stt};
pub use registry::{
    DEFAULT_STT_MODEL, STT_DIR, STT_MODELS, SttCaution, SttFamily, SttModel, SttModelInfo,
    SttSizeClass, default_stt_model, stt_model,
};

use crate::error::{EngineError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

/// Sample rate every speech-to-text engine takes.
pub const WHISPER_SAMPLE_RATE: u32 = 16_000;

/// A loaded speech-to-text model. Blocking.
pub trait SttEngine: Send {
    /// Transcribes 16 kHz mono samples in [-1, 1]. `language` is an ISO code
    /// such as "fr"; `None` auto-detects. A model that cannot be forced
    /// ([`SttModel::forces_language`] false) ignores it. With `cancel`, a
    /// cancel stops the run as soon as the engine allows and returns
    /// `Cancelled`.
    fn transcribe(
        &self,
        samples_16k: &[f32],
        language: Option<&str>,
        cancel: Option<&CancellationToken>,
    ) -> Result<String>;
}

/// Loads a model file into an [`SttEngine`]. Blocking.
pub trait SttLoader: Send + Sync {
    fn load(&self, model: &SttModelInfo, path: &Path) -> Result<Box<dyn SttEngine>>;
}

/// Loads every family with transcribe.cpp ([`native::NativeModel`]), which
/// drives each family with its own options. A family on another runtime
/// would be one match on `model.family` here.
pub struct DefaultLoader;

impl SttLoader for DefaultLoader {
    fn load(&self, model: &SttModelInfo, path: &Path) -> Result<Box<dyn SttEngine>> {
        Ok(Box::new(native::NativeModel::load(path, model.family)?))
    }
}

/// `Transcription` in api.ts: a transcription and how long it took.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transcription {
    pub model_id: String,
    pub text: String,
    /// Duration of the audio transcribed.
    pub audio_secs: f64,
    /// Time spent loading the model, when this call loaded it.
    pub load_secs: Option<f64>,
    /// Inference time, model load excluded.
    pub transcribe_secs: f64,
}

struct Loaded {
    model: SttModelInfo,
    engine: Box<dyn SttEngine>,
}

/// Holds the active model and at most one loaded model.
///
/// Every method blocks (stats, model loads of a second or more, inference):
/// call them from a blocking thread. Transcriptions are serialised.
pub struct Transcriber {
    models_root: PathBuf,
    loader: Arc<dyn SttLoader>,
    /// The model transcriptions use. Never held together with `loaded`
    /// except in the order `loaded` then `active`.
    active: Mutex<SttModelInfo>,
    /// Held for a whole load and transcription.
    loaded: Mutex<Option<Loaded>>,
}

impl Transcriber {
    /// `models_root`: `<app data>/models`. The default model is active.
    pub fn new(models_root: impl Into<PathBuf>) -> Self {
        Self::with_loader(models_root, Arc::new(DefaultLoader))
    }

    /// With another loader (tests, another runtime).
    pub fn with_loader(models_root: impl Into<PathBuf>, loader: Arc<dyn SttLoader>) -> Self {
        Self {
            models_root: models_root.into(),
            loader,
            active: Mutex::new(SttModelInfo::new(default_stt_model(), false, false)),
            loaded: Mutex::new(None),
        }
    }

    pub fn models_root(&self) -> &Path {
        &self.models_root
    }

    /// Where `model`'s file lives, installed or not.
    pub fn path(&self, model: &SttModel) -> PathBuf {
        model.path_in(&self.models_root)
    }

    pub fn is_installed(&self, model: &SttModel) -> bool {
        model.installed_in(&self.models_root)
    }

    /// Every model with its state, in display order.
    pub fn list(&self) -> Vec<SttModelInfo> {
        let active = self.active().id;
        let mut all: Vec<_> = STT_MODELS
            .iter()
            .map(|m| SttModelInfo::new(m, false, false))
            .collect();
        all.extend(online::list(&self.models_root));
        for m in &mut all {
            m.installed = m.installed_in(&self.models_root);
            m.active = m.id == active;
        }
        all
    }

    pub fn lookup(&self, id: &str) -> Option<SttModelInfo> {
        stt_model(id)
            .map(|m| SttModelInfo::new(m, false, false))
            .or_else(|| online::get(&self.models_root, id))
    }

    pub fn active(&self) -> SttModelInfo {
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// At startup, from the saved choice: that model if it is known and
    /// installed, else the first installed model (the default first), else
    /// the default (which setup then installs).
    pub fn restore(&self, saved: Option<&str>) -> SttModelInfo {
        let chosen = saved
            .and_then(|id| self.lookup(id))
            .filter(|m| m.installed_in(&self.models_root))
            .unwrap_or_else(|| {
                let default = SttModelInfo::new(default_stt_model(), false, false);
                if default.installed_in(&self.models_root) {
                    default
                } else {
                    self.list()
                        .into_iter()
                        .find(|m| m.installed)
                        .unwrap_or(default)
                }
            });
        if let Some(s) = saved
            && s != chosen.id
        {
            log::warn!(
                "speech-to-text model {s:?} is unknown or not installed, using {}",
                chosen.id
            );
        }
        self.set_active(chosen.clone());
        chosen
    }

    /// Makes `id` the active model and frees the loaded one if it differs
    /// (waiting for a transcription in progress); the next transcription
    /// loads the new one. `UnknownSttModel`, `SttModelNotInstalled`.
    pub fn select(&self, id: &str) -> Result<SttModelInfo> {
        let model = self
            .lookup(id)
            .ok_or_else(|| EngineError::UnknownSttModel(id.to_string()))?;
        if !model.installed_in(&self.models_root) {
            return Err(EngineError::SttModelNotInstalled(model.name.clone()));
        }
        let previous = self.set_active(model.clone());
        if previous.id != model.id {
            log::info!("speech-to-text model: {} -> {}", previous.id, model.id);
        }
        let mut loaded = self.lock_loaded()?;
        if loaded.as_ref().is_some_and(|l| l.model.id != model.id) {
            *loaded = None;
        }
        Ok(model)
    }

    fn set_active(&self, model: SttModelInfo) -> SttModelInfo {
        let mut a = self.active.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::replace(&mut *a, model)
    }

    /// Id of the model in memory, if any. Waits for a transcription in
    /// progress.
    pub fn loaded_model(&self) -> Option<String> {
        self.lock_loaded()
            .ok()?
            .as_ref()
            .map(|l| l.model.id.clone())
    }

    /// Loads the active model now (otherwise the first transcription does).
    /// Returns the load time when it loaded one.
    pub fn load(&self) -> Result<Option<f64>> {
        let mut slot = self.lock_loaded()?;
        let model = self.active();
        self.ensure_loaded(&mut slot, &model)
    }

    /// Frees the model in memory; the next transcription loads it again.
    pub fn unload(&self) {
        if let Ok(mut g) = self.loaded.lock() {
            *g = None;
        }
    }

    /// Transcribes with the active model, loading it first if needed, and
    /// logs the timings. `samples_16k`: 16 kHz mono in [-1, 1].
    pub fn transcribe(&self, samples_16k: &[f32], language: Option<&str>) -> Result<Transcription> {
        let audio_secs = samples_16k.len() as f64 / WHISPER_SAMPLE_RATE as f64;
        let mut slot = self.lock_loaded()?;
        let model = self.active();
        if samples_16k.is_empty() {
            return Ok(Transcription {
                model_id: model.id.to_string(),
                text: String::new(),
                audio_secs,
                load_secs: None,
                transcribe_secs: 0.0,
            });
        }
        let load_secs = self.ensure_loaded(&mut slot, &model)?;
        let engine = loaded_engine(&slot)?;
        let t = Instant::now();
        let text = engine.transcribe(samples_16k, model.inference_language(language), None)?;
        let transcribe_secs = t.elapsed().as_secs_f64();
        log_timing(&model.id, audio_secs, load_secs, transcribe_secs);
        Ok(Transcription {
            model_id: model.id.to_string(),
            text,
            audio_secs,
            load_secs,
            transcribe_secs,
        })
    }

    pub fn verify_online(&self, model: &SttModelInfo) -> Result<()> {
        let mut slot = self.lock_loaded()?;
        *slot = None;
        self.loader.load(model, &model.path_in(&self.models_root))?;
        Ok(())
    }

    fn lock_loaded(&self) -> Result<MutexGuard<'_, Option<Loaded>>> {
        self.loaded.lock().map_err(|_| {
            EngineError::Internal("speech-to-text lock poisoned by an earlier panic".into())
        })
    }

    /// Makes `model` the loaded one, freeing the previous one first.
    fn ensure_loaded(
        &self,
        slot: &mut Option<Loaded>,
        model: &SttModelInfo,
    ) -> Result<Option<f64>> {
        if slot.as_ref().is_some_and(|l| l.model.id == model.id) {
            return Ok(None);
        }
        // Freed before the next load: two large models would not fit.
        *slot = None;
        if !model.installed_in(&self.models_root) {
            return Err(EngineError::SttModelNotInstalled(model.name.clone()));
        }
        let t = Instant::now();
        let engine = self.loader.load(model, &model.path_in(&self.models_root))?;
        let secs = t.elapsed().as_secs_f64();
        log::info!("speech-to-text model {} loaded in {secs:.2} s", model.id);
        *slot = Some(Loaded {
            model: model.clone(),
            engine,
        });
        Ok(Some(secs))
    }
}

fn loaded_engine(slot: &Option<Loaded>) -> Result<&dyn SttEngine> {
    slot.as_ref()
        .map(|l| l.engine.as_ref())
        .ok_or_else(|| EngineError::Internal("speech-to-text model missing after load".into()))
}

fn log_timing(model: &str, audio_secs: f64, load_secs: Option<f64>, transcribe_secs: f64) {
    match load_secs {
        Some(load) => log::info!(
            "transcribed {audio_secs:.1} s of audio with {model} in {transcribe_secs:.2} s (model loaded first in {load:.2} s)"
        ),
        None => log::info!(
            "transcribed {audio_secs:.1} s of audio with {model} in {transcribe_secs:.2} s"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Counts live engines and records loads; `fail_load` and
    /// `fail_transcribe` name models that fail; `cancel_on` cancels the
    /// token while that model transcribes.
    #[derive(Default)]
    struct Fake {
        live: Arc<AtomicUsize>,
        max_live: Arc<AtomicUsize>,
        loads: Mutex<Vec<String>>,
    }

    struct FakeEngine {
        id: String,
        live: Arc<AtomicUsize>,
        seen: Mutex<Vec<usize>>,
    }

    impl Drop for FakeEngine {
        fn drop(&mut self) {
            self.live.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl SttEngine for FakeEngine {
        fn transcribe(
            &self,
            samples: &[f32],
            language: Option<&str>,
            cancel: Option<&CancellationToken>,
        ) -> Result<String> {
            self.seen.lock().unwrap().push(samples.len());
            if cancel.is_some_and(|c| c.is_cancelled()) {
                return Err(EngineError::Cancelled);
            }
            Ok(format!(
                "{} heard {} samples in {}",
                self.id,
                samples.len(),
                language.unwrap_or("auto")
            ))
        }
    }

    impl SttLoader for Fake {
        fn load(&self, model: &SttModelInfo, path: &Path) -> Result<Box<dyn SttEngine>> {
            assert!(path.ends_with(model.path_in(Path::new(""))));
            self.loads.lock().unwrap().push(model.id.clone());
            let now = self.live.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_live.fetch_max(now, Ordering::SeqCst);
            Ok(Box::new(FakeEngine {
                id: model.id.clone(),
                live: self.live.clone(),
                seen: Mutex::default(),
            }))
        }
    }

    /// Sparse files with the pinned sizes: "installed" without the bytes.
    fn install(root: &Path, ids: &[&str]) {
        for id in ids {
            let m = stt_model(id).unwrap();
            let p = m.path_in(root);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::File::create(&p)
                .unwrap()
                .set_len(m.file.size)
                .unwrap();
        }
    }

    fn setup(installed: &[&str], fake: Fake) -> (tempfile::TempDir, Arc<Fake>, Arc<Transcriber>) {
        let tmp = tempfile::tempdir().unwrap();
        install(tmp.path(), installed);
        let fake = Arc::new(fake);
        let t = Arc::new(Transcriber::with_loader(tmp.path(), fake.clone()));
        (tmp, fake, t)
    }

    const DEFAULT: &str = DEFAULT_STT_MODEL;

    #[test]
    fn transcribes_with_the_active_model_and_times_the_load() {
        let (_tmp, fake, t) = setup(&[DEFAULT], Fake::default());
        let samples = vec![0.0; 32_000];
        let first = t.transcribe(&samples, Some("fr")).unwrap();
        assert_eq!(first.model_id, DEFAULT);
        assert_eq!(first.audio_secs, 2.0);
        assert!(first.load_secs.is_some());
        assert!(first.text.ends_with("32000 samples in fr-FR"));
        let second = t.transcribe(&samples, Some("fr")).unwrap();
        assert_eq!(second.load_secs, None, "kept loaded");
        assert_eq!(*fake.loads.lock().unwrap(), [DEFAULT]);
        assert_eq!(t.loaded_model().as_deref(), Some(DEFAULT));
        t.unload();
        assert_eq!(t.loaded_model(), None);
        assert_eq!(fake.live.load(Ordering::SeqCst), 0);
        // Nothing to hear: no load at all.
        let empty = t.transcribe(&[], None).unwrap();
        assert_eq!((empty.text.as_str(), empty.load_secs), ("", None));
        assert_eq!(t.loaded_model(), None);
    }

    #[test]
    fn missing_file_is_a_typed_error() {
        let (_tmp, _fake, t) = setup(&[], Fake::default());
        let err = t.transcribe(&vec![0.0; 16_000], Some("fr")).unwrap_err();
        assert!(
            matches!(
                err,
                EngineError::SttModelNotInstalled(ref name) if name == default_stt_model().name
            ),
            "{err:?}"
        );
    }

    #[test]
    fn select_checks_and_unloads() {
        let (_tmp, fake, t) = setup(&[DEFAULT, "whisper-base"], Fake::default());
        t.transcribe(&vec![0.0; 16_000], None).unwrap();
        assert!(matches!(
            t.select("whisper-nope"),
            Err(EngineError::UnknownSttModel(_))
        ));
        assert!(matches!(
            t.select("whisper-small"),
            Err(EngineError::SttModelNotInstalled(name)) if name=="Whisper small"
        ));
        assert_eq!(t.active().id, DEFAULT, "a refused select changes nothing");
        assert_eq!(t.loaded_model().as_deref(), Some(DEFAULT));
        t.select("whisper-base").unwrap();
        assert_eq!(t.active().id, "whisper-base");
        assert_eq!(t.loaded_model(), None, "the old model is freed at once");
        assert_eq!(fake.live.load(Ordering::SeqCst), 0);
        let r = t.transcribe(&vec![0.0; 16_000], None).unwrap();
        assert_eq!(r.model_id, "whisper-base");
        let info = t.list();
        assert_eq!(info.len(), STT_MODELS.len());
        let active: Vec<_> = info.iter().filter(|m| m.active).map(|m| &m.id).collect();
        assert_eq!(active, ["whisper-base"]);
        assert_eq!(info.iter().filter(|m| m.installed).count(), 2);
    }

    #[test]
    fn restore_falls_back_to_an_installed_model() {
        let (_tmp, _f, t) = setup(&["whisper-small", "whisper-base"], Fake::default());
        assert_eq!(t.restore(Some("whisper-small")).id, "whisper-small");
        // Unknown (a newer version wrote it) or gone: the default if it is
        // there, else the first installed one in display order.
        assert_eq!(t.restore(Some("whisper-future")).id, "whisper-base");
        assert_eq!(t.restore(Some("whisper-medium")).id, "whisper-base");
        assert_eq!(t.restore(None).id, "whisper-base");
        install(t.models_root(), &[DEFAULT]);
        assert_eq!(t.restore(None).id, DEFAULT);
        assert_eq!(t.active().id, DEFAULT);
        let (_tmp, _f, empty) = setup(&[], Fake::default());
        assert_eq!(empty.restore(Some("whisper-base")).id, DEFAULT);
    }

    #[test]
    fn parakeet_is_a_model_like_any_other() {
        const PARAKEET: &str = "parakeet-tdt-0.6b-v3-q8_0";
        let (tmp, fake, t) = setup(&[DEFAULT, PARAKEET], Fake::default());
        // Its file is in its own family folder, not in Whisper's.
        assert!(
            t.path(stt_model(PARAKEET).unwrap())
                .starts_with(tmp.path().join("parakeet"))
        );
        t.select(PARAKEET).unwrap();
        let r = t.transcribe(&vec![0.0; 16_000], Some("fr")).unwrap();
        assert_eq!(r.model_id, PARAKEET);
        assert_eq!(fake.max_live.load(Ordering::SeqCst), 1);
        assert_eq!(t.loaded_model().as_deref(), Some(PARAKEET));
        let info = t.list();
        let p = info.iter().find(|m| m.id == PARAKEET).unwrap();
        assert!(p.active && p.installed && !p.forces_language && !p.is_default);
        assert!(
            info.iter()
                .filter(|m| m.forces_language)
                .all(|m| m.family != SttFamily::Parakeet)
        );
    }

    #[test]
    fn transcription_serialises_like_api_ts() {
        let t = Transcription {
            model_id: "m".into(),
            text: "t".into(),
            audio_secs: 1.0,
            load_secs: None,
            transcribe_secs: 0.25,
        };
        assert_eq!(
            serde_json::to_value(&t).unwrap(),
            serde_json::json!({"modelId":"m","text":"t","audioSecs":1.0,"loadSecs":null,
                "transcribeSecs":0.25})
        );
    }
}
