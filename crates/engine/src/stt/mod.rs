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
use crate::progress::{SttCompareProgress, SttCompareStatus};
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

/// `SttComparison` in api.ts: one model's row of a comparison.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SttComparison {
    pub model_id: String,
    pub audio_secs: f64,
    /// `None` when the model failed (see `error`).
    pub text: Option<String>,
    /// `None` when the model was already loaded (the active one) or could
    /// not be loaded.
    pub load_secs: Option<f64>,
    pub transcribe_secs: Option<f64>,
    /// English, for the user. `None` on success.
    pub error: Option<String>,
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

    /// One row of a comparison: loads `id` in place of whatever is loaded
    /// (never two models at once), transcribes, and frees it again unless it
    /// is the active model. The model's own failures (unknown, not
    /// installed, load or inference error) are in the row; only a cancel is
    /// an `Err`.
    pub fn compare_one(
        &self,
        id: &str,
        samples_16k: &[f32],
        language: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<SttComparison> {
        let audio_secs = samples_16k.len() as f64 / WHISPER_SAMPLE_RATE as f64;
        let mut row = SttComparison {
            model_id: id.to_string(),
            audio_secs,
            text: None,
            load_secs: None,
            transcribe_secs: None,
            error: None,
        };
        let Some(model) = self.lookup(id) else {
            row.error = Some(EngineError::UnknownSttModel(id.to_string()).to_string());
            return Ok(row);
        };
        let mut slot = self.lock_loaded()?;
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        let outcome = self.ensure_loaded(&mut slot, &model).and_then(|load| {
            row.load_secs = load;
            let engine = loaded_engine(&slot)?;
            let t = Instant::now();
            let text = engine.transcribe(
                samples_16k,
                model.inference_language(language),
                Some(cancel),
            )?;
            Ok((text, t.elapsed().as_secs_f64()))
        });
        if model.id != self.active().id {
            *slot = None;
        }
        match outcome {
            Ok((text, secs)) => {
                log_timing(&model.id, audio_secs, row.load_secs, secs);
                row.text = Some(text);
                row.transcribe_secs = Some(secs);
            }
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(e) => {
                log::warn!("comparison: {} failed: {e}", model.id);
                row.error = Some(e.to_string());
            }
        }
        Ok(row)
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

/// Transcribes the same samples with each model of `ids`, in order, one
/// model in memory at a time (see [`Transcriber::compare_one`]). Emits a
/// `Running` then a `Done` event per model. A failing model gets an error
/// row and the others still run; a cancel stops at once with `Cancelled`
/// (rows already done were in the events). The active model is unchanged;
/// it is left loaded only if it was compared.
pub async fn compare(
    transcriber: Arc<Transcriber>,
    samples_16k: Arc<Vec<f32>>,
    language: Option<String>,
    ids: Vec<String>,
    progress: &(dyn Fn(SttCompareProgress) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<Vec<SttComparison>> {
    let total = ids.len();
    let mut rows = Vec::with_capacity(total);
    for (index, id) in ids.into_iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        progress(SttCompareProgress {
            index,
            total,
            model_id: id.clone(),
            status: SttCompareStatus::Running,
            result: None,
        });
        let (t, s, l, c, i) = (
            transcriber.clone(),
            samples_16k.clone(),
            language.clone(),
            cancel.clone(),
            id.clone(),
        );
        let row = tokio::task::spawn_blocking(move || t.compare_one(&i, &s, l.as_deref(), &c))
            .await
            .map_err(|e| EngineError::Internal(format!("comparison task: {e}")))??;
        progress(SttCompareProgress {
            index,
            total,
            model_id: id,
            status: SttCompareStatus::Done,
            result: Some(row.clone()),
        });
        rows.push(row);
    }
    Ok(rows)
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
        fail_load: Option<&'static str>,
        fail_transcribe: Option<&'static str>,
        cancel_on: Option<(&'static str, CancellationToken)>,
    }

    struct FakeEngine {
        id: String,
        live: Arc<AtomicUsize>,
        fail: bool,
        cancel: Option<CancellationToken>,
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
            if let Some(t) = &self.cancel {
                t.cancel();
            }
            if cancel.is_some_and(|c| c.is_cancelled()) {
                return Err(EngineError::Cancelled);
            }
            if self.fail {
                return Err(EngineError::Stt("boom".into()));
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
            if self.fail_load == Some(model.id.as_str()) {
                return Err(EngineError::Stt("could not load the model: bad".into()));
            }
            let now = self.live.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_live.fetch_max(now, Ordering::SeqCst);
            Ok(Box::new(FakeEngine {
                id: model.id.clone(),
                live: self.live.clone(),
                fail: self.fail_transcribe == Some(model.id.as_str()),
                cancel: self
                    .cancel_on
                    .as_ref()
                    .filter(|(id, _)| *id == model.id)
                    .map(|(_, t)| t.clone()),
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

    fn ids(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    type Events = Arc<Mutex<Vec<SttCompareProgress>>>;

    fn recorder() -> (Events, impl Fn(SttCompareProgress) + Send + Sync) {
        let ev: Events = Arc::default();
        let e2 = ev.clone();
        (ev, move |p| e2.lock().unwrap().push(p))
    }

    #[tokio::test]
    async fn comparison_runs_in_order_one_model_at_a_time_and_isolates_errors() {
        let installed = [
            DEFAULT,
            "whisper-base",
            "whisper-small",
            "whisper-medium-q5_0",
        ];
        let (_tmp, fake, t) = setup(
            &installed,
            Fake {
                fail_load: Some("whisper-small"),
                fail_transcribe: Some("whisper-medium-q5_0"),
                ..Fake::default()
            },
        );
        // The active model is in memory before the comparison.
        t.load().unwrap();
        let samples = Arc::new(vec![0.0f32; 48_000]);
        let (events, cb) = recorder();
        let rows = compare(
            t.clone(),
            samples,
            Some("fr".into()),
            ids(&[
                "whisper-base",
                "whisper-small",
                "whisper-large-v3", // not installed
                "whisper-nope",     // unknown
                DEFAULT,
                "whisper-medium-q5_0",
            ]),
            &cb,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        let order: Vec<_> = rows.iter().map(|r| r.model_id.as_str()).collect();
        assert_eq!(
            order,
            [
                "whisper-base",
                "whisper-small",
                "whisper-large-v3",
                "whisper-nope",
                DEFAULT,
                "whisper-medium-q5_0"
            ]
        );
        assert!(rows.iter().all(|r| r.audio_secs == 3.0));
        let ok = &rows[0];
        assert_eq!(
            ok.text.as_deref(),
            Some("whisper-base heard 48000 samples in fr")
        );
        assert!(ok.load_secs.is_some() && ok.transcribe_secs.is_some() && ok.error.is_none());
        let bad_load = &rows[1];
        assert!(bad_load.text.is_none() && bad_load.transcribe_secs.is_none());
        assert!(
            bad_load
                .error
                .as_deref()
                .unwrap()
                .contains("could not load")
        );
        assert!(rows[2].error.as_deref().unwrap().contains("not installed"));
        assert!(rows[3].error.as_deref().unwrap().contains("whisper-nope"));
        assert!(rows[4].text.is_some() && rows[4].load_secs.is_some());
        let bad_run = &rows[5];
        assert!(bad_run.load_secs.is_some() && bad_run.text.is_none());
        assert!(bad_run.error.as_deref().unwrap().contains("boom"));

        // Never two models at once, the active one included.
        assert_eq!(fake.max_live.load(Ordering::SeqCst), 1);
        assert_eq!(
            *fake.loads.lock().unwrap(),
            [
                DEFAULT, // t.load() above
                "whisper-base",
                "whisper-small",
                DEFAULT,
                "whisper-medium-q5_0"
            ]
        );
        // The active model is unchanged, and nothing else stays in memory.
        assert_eq!(t.active().id, DEFAULT);
        assert_eq!(t.loaded_model(), None);
        assert_eq!(fake.live.load(Ordering::SeqCst), 0);

        // Two events per model, in order, the second with the row.
        let ev = events.lock().unwrap();
        assert_eq!(ev.len(), 12);
        for (i, pair) in ev.chunks(2).enumerate() {
            assert_eq!(pair[0].index, i);
            assert_eq!(pair[0].total, 6);
            assert_eq!(pair[0].status, SttCompareStatus::Running);
            assert!(pair[0].result.is_none());
            assert_eq!(pair[1].status, SttCompareStatus::Done);
            assert_eq!(pair[1].result.as_ref(), Some(&rows[i]));
        }
    }

    #[tokio::test]
    async fn comparison_keeps_the_active_model_loaded_when_it_ran_last() {
        let (_tmp, fake, t) = setup(&[DEFAULT, "whisper-base"], Fake::default());
        let (_, cb) = recorder();
        compare(
            t.clone(),
            Arc::new(vec![0.0; 16_000]),
            None,
            ids(&["whisper-base", DEFAULT]),
            &cb,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(t.loaded_model().as_deref(), Some(DEFAULT));
        assert_eq!(fake.live.load(Ordering::SeqCst), 1);
        // The next transcription reuses it.
        assert_eq!(
            t.transcribe(&vec![0.0; 16_000], None).unwrap().load_secs,
            None
        );
    }

    #[tokio::test]
    async fn comparison_cancel_stops_and_frees_memory() {
        let cancel = CancellationToken::new();
        let (_tmp, fake, t) = setup(
            &[DEFAULT, "whisper-base", "whisper-small"],
            Fake {
                cancel_on: Some(("whisper-small", cancel.clone())),
                ..Fake::default()
            },
        );
        let (events, cb) = recorder();
        let err = compare(
            t.clone(),
            Arc::new(vec![0.0; 16_000]),
            Some("en".into()),
            ids(&["whisper-base", "whisper-small", DEFAULT]),
            &cb,
            &cancel,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, EngineError::Cancelled), "{err:?}");
        // The default never ran; the cancelled model was freed.
        assert_eq!(
            *fake.loads.lock().unwrap(),
            ["whisper-base", "whisper-small"]
        );
        assert_eq!(fake.live.load(Ordering::SeqCst), 0);
        assert_eq!(t.active().id, DEFAULT);
        let done: Vec<_> = events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.status == SttCompareStatus::Done)
            .map(|e| e.model_id.clone())
            .collect();
        assert_eq!(done, ["whisper-base"]);

        // Cancelled before it starts: no model is touched.
        let fresh = CancellationToken::new();
        fresh.cancel();
        let before = fake.loads.lock().unwrap().len();
        assert!(matches!(
            compare(
                t.clone(),
                Arc::new(vec![0.0; 16_000]),
                None,
                ids(&["whisper-base"]),
                &cb,
                &fresh
            )
            .await,
            Err(EngineError::Cancelled)
        ));
        assert_eq!(fake.loads.lock().unwrap().len(), before);
    }

    #[tokio::test]
    async fn parakeet_takes_its_turn_like_any_model() {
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
        // A comparison across families still holds one model at a time and
        // leaves the active one (Parakeet) loaded when it ran last.
        let (_, cb) = recorder();
        let rows = compare(
            t.clone(),
            Arc::new(vec![0.0; 16_000]),
            Some("fr".into()),
            ids(&[DEFAULT, PARAKEET]),
            &cb,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(rows.iter().all(|r| r.error.is_none()), "{rows:?}");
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
    fn rows_serialise_like_api_ts() {
        let row = SttComparison {
            model_id: "whisper-base".into(),
            audio_secs: 3.5,
            text: None,
            load_secs: Some(0.5),
            transcribe_secs: None,
            error: Some("x".into()),
        };
        assert_eq!(
            serde_json::to_value(&row).unwrap(),
            serde_json::json!({"modelId":"whisper-base","audioSecs":3.5,"text":null,
                "loadSecs":0.5,"transcribeSecs":null,"error":"x"})
        );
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
