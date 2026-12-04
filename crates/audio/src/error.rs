use thiserror::Error;

#[derive(Debug, Error)]
pub enum AudioError {
    /// The requested device id is not (or no longer) present. Callers can fall
    /// back to the default device by passing `None`.
    #[error("audio device not found: {0}")]
    DeviceNotFound(String),

    /// The host reports no default device for this direction.
    #[error("no default {0} device")]
    NoDefaultDevice(&'static str),

    /// The OS refused access, typically the microphone privacy setting.
    #[error("access to the audio device was denied: {0}")]
    PermissionDenied(cpal::Error),

    #[error("unsupported sample format: {0}")]
    UnsupportedFormat(String),

    #[error("audio backend error: {0}")]
    Backend(cpal::Error),

    #[error("an input stream is busy: {0}")]
    Busy(&'static str),

    #[error("not recording")]
    NotRecording,

    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    #[error("WAV error: {0}")]
    Wav(#[from] hound::Error),

    #[error("resampling failed: {0}")]
    Resample(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// The engine thread is gone (it panicked or was shut down).
    #[error("audio engine stopped")]
    EngineStopped,
}

impl From<cpal::Error> for AudioError {
    fn from(e: cpal::Error) -> Self {
        match e.kind() {
            cpal::ErrorKind::PermissionDenied => AudioError::PermissionDenied(e),
            _ => AudioError::Backend(e),
        }
    }
}

pub type Result<T> = std::result::Result<T, AudioError>;
