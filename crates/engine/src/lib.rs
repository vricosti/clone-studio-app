//! Clone Studio engine: model downloads, the uv-managed Python environment,
//! the two TTS models (OmniVoice through a Python sidecar, ZONOS3-Mini
//! through its native server, see `registry` and `zonos`), speech-to-text
//! (a registry of Whisper models, one in memory at a time, see `stt`), and
//! reference audio taken from a YouTube video (`media`). No Tauri here:
//! progress goes through callbacks and the app turns it into events.
//!
//! Start with [`Engine`]; the modules are public for finer control.

pub mod artifacts;
pub mod audiocpp;
pub mod catalogue;
pub mod chatterbox;
pub mod children;
pub mod clean;
pub mod default_voices;
pub mod design;
pub mod downloads;
pub mod edit;
mod engine;
pub mod entry_proposal;
pub mod error;
pub mod facts;
pub mod first_voice;
pub mod hardware;
pub mod isolate;
pub mod llm;
pub mod loudness;
pub mod media;
pub mod model_params;
pub mod models;
pub mod net_guard;
pub mod note_quality;
pub mod progress;
pub mod protocol;
pub mod pyenv;
pub mod reference_edges;
pub mod reference_voices;
pub mod registry;
pub mod separate;
pub mod sidecar;
pub mod speaker;
pub mod stats;
pub mod stt;
pub mod tts;
pub mod tts_models;
pub mod tuning;
pub mod voices;
pub mod zonos;

#[cfg(test)]
mod testutil;

pub use artifacts::{Artifact, ArtifactKind};
pub use clean::{
    AudioCleaner, CleanTarget, CleanerInfo, CleanerSpec, CleaningRecord, CleaningStage,
};
pub use design::{
    DesignedPreview, DesignedSource, GALLERY, GalleryCard, VoiceSpec, design_text, gallery_card,
};
pub use engine::{
    CloneTarget, Engine, EngineOptions, InstallPlan, LlmSession, ModelPaths, Provenance, RefText,
    ResidencyListener, SetupStatus,
};
pub use error::{
    EngineError, HfAccessReason, MediaProblem, RangeOf, RangeProblem, Result, WorkProblem,
};
pub use llm::{LlmEndpoint, LlmModel, LlmModelInfo, LlmRuntimeInfo, MemoryShortfall, Sampling};
pub use media::AudioFileInfo;
pub use media::{ImportProgressFn, ImportedAudio, MediaImporter, MediaOptions};
pub use progress::{
    ImportProgress, ImportStage, LlmModelProgress, ModelProgress, ResidencyEvent, SetupProgress,
    SetupStep, StepStatus, SttCompareProgress, SttCompareStatus, SttModelProgress, UnloadReason,
    VoiceProgress, VoiceStage,
};
pub use registry::{CloneFacts, CloneState, Component, ModelId, ModelInfo};
pub use sidecar::{DevicePreference, LoadInfo};
pub use stt::junk::{
    Junk, Utterance as JudgedUtterance, judge as judge_utterance, usable_transcript,
};
pub use stt::vad::SileroVad;
pub use stt::{
    DEFAULT_STT_MODEL, SttComparison, SttEngine, SttModel, SttModelInfo, Transcriber,
    Transcription, WHISPER_SAMPLE_RATE,
};
pub use tokio_util::sync::CancellationToken;
pub use tts::{
    CreateVoiceRequest, GenerateInfo, GenerateOptions, GenerateRequest, ProgressFn, TtsEngine,
    VoiceInfo,
};
pub use voices::{
    DefaultSource, FileSource, FileStatus, MAX_VOICE_NAME_CHARS, PresetSource, RefTextSource,
    ReferenceSource, VideoSource, VoiceMeta, VoiceStore,
};
