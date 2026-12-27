//! Errors and the exit codes they map to.

use media_transcriber_core::Error as CoreError;

use crate::audio::capture::CaptureError;

/// Exit codes other programs can rely on, such as the adapters that insert
/// the text into a prompt. `2` is a command-line usage error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Success = 0,
    /// Anything not listed below, such as stdout being closed.
    Failure = 1,
    /// The Whisper model is missing or cannot be loaded.
    ModelUnavailable = 3,
    /// The audio or an option is invalid.
    InvalidInput = 4,
    /// Decoding failed.
    InferenceFailed = 5,
    /// The audio holds no speech, so there is no text to insert.
    NoSpeech = 6,
    /// The microphone could not record, or audio was lost while it did.
    CaptureFailed = 7,
    /// The user cancelled the recording: nothing was written.
    Cancelled = 8,
}

impl From<Exit> for std::process::ExitCode {
    fn from(exit: Exit) -> Self {
        // Every variant is a small explicit discriminant.
        Self::from(exit as u8)
    }
}

/// Why a command failed.
#[derive(Debug, thiserror::Error)]
pub enum DictateError {
    #[error("{0}")]
    ModelMissing(String),
    #[error("{0}")]
    InvalidInput(String),
    #[error(transparent)]
    Core(#[from] CoreError),
    #[error(transparent)]
    Capture(#[from] CaptureError),
    /// `models download` failed; the message says why.
    #[error("{0}")]
    Download(String),
    /// `warm-up` failed: dictations stay on the CPU.
    #[error("Cannot try the GPU: {0}")]
    Trial(#[source] std::io::Error),
    #[error("Cannot write the output: {0}")]
    Output(#[from] std::io::Error),
}

impl DictateError {
    pub fn exit(&self) -> Exit {
        match self {
            Self::ModelMissing(_) => Exit::ModelUnavailable,
            Self::InvalidInput(_) => Exit::InvalidInput,
            Self::Core(e) => core_exit(e),
            Self::Capture(_) => Exit::CaptureFailed,
            Self::Download(_) | Self::Trial(_) | Self::Output(_) => Exit::Failure,
        }
    }
}

fn core_exit(error: &CoreError) -> Exit {
    match error {
        CoreError::ModelMissing { .. }
        | CoreError::ModelPathNotUtf8 { .. }
        | CoreError::ModelLoad { .. } => Exit::ModelUnavailable,
        CoreError::InvalidAudio { .. }
        | CoreError::InvalidLanguage(_)
        | CoreError::TooManyReplacements(_)
        | CoreError::EmptyReplacementKey => Exit::InvalidInput,
        CoreError::Inference(_) => Exit::InferenceFailed,
        _ => Exit::Failure,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_exit_codes_are_stable() {
        let codes = [
            (Exit::Success, 0),
            (Exit::Failure, 1),
            (Exit::ModelUnavailable, 3),
            (Exit::InvalidInput, 4),
            (Exit::InferenceFailed, 5),
            (Exit::NoSpeech, 6),
            (Exit::CaptureFailed, 7),
            (Exit::Cancelled, 8),
        ];
        for (exit, code) in codes {
            assert_eq!(exit as u8, code, "{exit:?}");
        }
    }

    #[test]
    fn test_core_errors_map_to_their_exit_code() {
        let path = PathBuf::from("/models/ggml-base.bin");
        let cases = [
            (
                CoreError::ModelMissing { path: path.clone() },
                Exit::ModelUnavailable,
            ),
            (
                CoreError::ModelLoad {
                    path,
                    reason: "corrupt".into(),
                },
                Exit::ModelUnavailable,
            ),
            (CoreError::InvalidAudio { index: 3 }, Exit::InvalidInput),
            (CoreError::InvalidLanguage("xx1".into()), Exit::InvalidInput),
            (CoreError::Inference("boom".into()), Exit::InferenceFailed),
        ];
        for (error, exit) in cases {
            assert_eq!(DictateError::Core(error).exit(), exit);
        }
    }

    #[test]
    fn test_own_errors_map_to_their_exit_code() {
        assert_eq!(
            DictateError::ModelMissing("x".into()).exit(),
            Exit::ModelUnavailable
        );
        assert_eq!(
            DictateError::InvalidInput("x".into()).exit(),
            Exit::InvalidInput
        );
        let closed = || std::io::Error::from(std::io::ErrorKind::BrokenPipe);
        assert_eq!(DictateError::Output(closed()).exit(), Exit::Failure);
        assert_eq!(DictateError::Trial(closed()).exit(), Exit::Failure);
        assert_eq!(
            DictateError::Capture(CaptureError::Overrun).exit(),
            Exit::CaptureFailed
        );
        assert_eq!(DictateError::Download("x".into()).exit(), Exit::Failure);
    }
}
