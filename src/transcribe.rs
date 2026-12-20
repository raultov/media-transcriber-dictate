//! Transcription with media-transcriber-core: options in, text and
//! warnings out.

use std::path::Path;
use std::time::{Duration, Instant};

use media_transcriber_core::{
    DecodeOptions, Engine, EngineConfig, Language, ModelLoad, ModelSpec, Pcm16kMono, SAMPLE_RATE,
    sanitize_prompt,
};
use serde::Serialize;

use crate::audio::wav;
use crate::error::DictateError;
use crate::models;

/// What a transcription asks for, wherever the audio comes from.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub language: &'a str,
    /// A known model name or the path to a GGML file.
    pub model: &'a str,
    /// Cut the silence out with Silero VAD when its model is installed.
    pub vad: bool,
    pub prompt: Option<&'a str>,
    pub no_gpu: bool,
}

/// The result of one transcription, as the JSON output writes it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Outcome {
    /// The text without timestamps; empty when there was no speech.
    pub text: String,
    /// The requested language, or `null` when it was detected.
    pub language: Option<String>,
    pub audio_secs: f64,
    /// File name of the Whisper model.
    pub model: String,
    /// Whether VAD cut the silence out before decoding.
    pub vad: bool,
    /// The compute backend, and why it was chosen.
    pub backend: String,
    pub warnings: Vec<String>,
    pub timings: Timings,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Timings {
    pub load_secs: f64,
    pub transcribe_secs: f64,
}

/// The decoder settings for `request`: those of `media-transcriber-mcp`
/// (beam 5, the default thread count), with the request's language and
/// vocabulary.
pub fn decode_options(request: &Request<'_>) -> Result<DecodeOptions, DictateError> {
    Ok(DecodeOptions {
        language: Language::parse(Some(request.language))?,
        initial_prompt: request.prompt.and_then(sanitize_prompt),
        ..DecodeOptions::default()
    })
}

/// Transcribes a 16 kHz mono 16-bit WAV file.
///
/// The cheap checks run first, so a bad option or file fails before the
/// model is loaded.
pub fn transcribe_file(wav_path: &Path, request: &Request<'_>) -> Result<Outcome, DictateError> {
    let options = decode_options(request)?;
    let samples = wav::read_pcm16k_mono(wav_path)?;
    Prepared::with_options(options, request)?.run(samples, Vec::new())
}

/// A transcription ready to run: the options are valid and the models
/// found, but not loaded yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    options: DecodeOptions,
    model: ModelSpec,
    no_gpu: bool,
    warnings: Vec<String>,
}

impl Prepared {
    /// Checks the options and finds the models, so the request fails before
    /// any audio is recorded.
    pub fn new(request: &Request<'_>) -> Result<Self, DictateError> {
        Self::with_options(decode_options(request)?, request)
    }

    fn with_options(options: DecodeOptions, request: &Request<'_>) -> Result<Self, DictateError> {
        let dirs = models::search_dirs();
        let whisper = models::resolve_model(request.model, &dirs)?;
        let mut warnings = Vec::new();
        let vad = if request.vad {
            let found = models::find_vad(&dirs);
            if found.is_none() {
                warnings.push("Silero VAD model not found; transcribing without VAD".to_string());
            }
            found
        } else {
            None
        };
        Ok(Self {
            options,
            model: ModelSpec { whisper, vad },
            no_gpu: request.no_gpu,
            warnings,
        })
    }

    /// Loads the model and transcribes `samples`, 16 kHz mono. `warnings`
    /// come before those of the transcription.
    pub fn run(self, samples: Vec<f32>, warnings: Vec<String>) -> Result<Outcome, DictateError> {
        let mut engine = Engine::new(self.engine_config(None));
        self.run_on(&mut engine, samples, warnings)
    }

    /// [`Prepared::run`] on an engine that may hold the model already. It
    /// must have been created with [`Prepared::engine_config`].
    pub fn run_on(
        self,
        engine: &mut Engine,
        samples: Vec<f32>,
        warnings: Vec<String>,
    ) -> Result<Outcome, DictateError> {
        let mut all = self.warnings;
        all.extend(warnings);
        transcribe_with(engine, &self.model, samples, &self.options, all)
    }

    /// The engine this transcription needs, keeping its model for
    /// `idle_timeout` between calls.
    pub fn engine_config(&self, idle_timeout: Option<Duration>) -> EngineConfig {
        EngineConfig {
            no_gpu: self.no_gpu,
            gpu_device: 0,
            idle_timeout,
        }
    }

    /// The model files, to load before the audio arrives.
    pub fn model(&self) -> &ModelSpec {
        &self.model
    }
}

/// Loads the model, transcribes `samples` and collects what to report.
fn transcribe_with(
    engine: &mut Engine,
    model: &ModelSpec,
    samples: Vec<f32>,
    options: &DecodeOptions,
    mut warnings: Vec<String>,
) -> Result<Outcome, DictateError> {
    let audio_secs = samples.len() as f64 / f64::from(SAMPLE_RATE);

    let started = Instant::now();
    if let ModelLoad::Loaded {
        gpu_fallback: Some(reason),
        ..
    } = engine.load(model)?
    {
        warnings.push(reason);
    }
    let load_secs = started.elapsed().as_secs_f64();

    let started = Instant::now();
    let transcript = engine.transcribe(model, Pcm16kMono::try_new(samples)?, options, None)?;
    let transcribe_secs = started.elapsed().as_secs_f64();

    warnings.extend(transcript.warnings.iter().map(ToString::to_string));
    Ok(Outcome {
        text: transcript.plain_text(),
        language: requested_language(&options.language),
        audio_secs,
        model: models::file_label(&model.whisper),
        vad: transcript.vad.is_some(),
        backend: engine.gpu().describe(),
        warnings,
        timings: Timings {
            load_secs,
            transcribe_secs,
        },
    })
}

fn requested_language(language: &Language) -> Option<String> {
    (*language != Language::auto()).then(|| language.as_str().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(language: &str) -> Request<'_> {
        Request {
            language,
            model: "base",
            vad: true,
            prompt: Some("  Kafka,\0 PostgreSQL  "),
            no_gpu: true,
        }
    }

    #[test]
    fn test_decode_options_keep_the_mcp_defaults() {
        let options = decode_options(&request("ES")).unwrap();
        let mcp = DecodeOptions::default();
        assert_eq!(options.language.as_str(), "es");
        assert_eq!(options.initial_prompt.as_deref(), Some("Kafka, PostgreSQL"));
        assert_eq!(options.beam_size, mcp.beam_size);
        assert_eq!(options.threads, mcp.threads);
        assert_eq!(options.task, mcp.task);
        assert!(!options.speaker_turns);
        assert_eq!(options.start_offset_secs, 0);
    }

    #[test]
    fn test_invalid_language_is_invalid_input() {
        let err = decode_options(&request("spanish")).unwrap_err();
        assert_eq!(err.exit(), crate::error::Exit::InvalidInput);
        assert_eq!(
            err.to_string(),
            "Invalid language code 'spanish': use a 2-3 letter ISO-639 code or 'auto'"
        );
    }

    #[test]
    fn test_bad_input_fails_before_any_model_lookup() {
        // The model does not exist, but the language is checked first.
        let mut req = request("xx1");
        req.model = "/no/such/model.bin";
        let err = transcribe_file(Path::new("/no/such.wav"), &req).unwrap_err();
        assert_eq!(err.exit(), crate::error::Exit::InvalidInput);
        assert!(Prepared::new(&req).is_err_and(|e| e.exit() == crate::error::Exit::InvalidInput));
    }

    #[test]
    fn test_a_missing_model_fails_the_preparation() {
        let mut req = request("es");
        req.model = "/no/such/model.bin";
        let err = Prepared::new(&req).err().unwrap();
        assert_eq!(err.exit(), crate::error::Exit::ModelUnavailable);
    }

    #[test]
    fn test_requested_language_is_null_when_detected() {
        assert_eq!(requested_language(&Language::auto()), None);
        let es = Language::parse(Some("es")).unwrap();
        assert_eq!(requested_language(&es).as_deref(), Some("es"));
    }

    #[test]
    fn test_outcome_json_fields() {
        let outcome = Outcome {
            text: "Hola.".into(),
            language: None,
            audio_secs: 1.5,
            model: "ggml-base.bin".into(),
            vad: true,
            backend: "CPU (built without GPU support)".into(),
            warnings: vec![],
            timings: Timings {
                load_secs: 0.25,
                transcribe_secs: 0.5,
            },
        };
        assert_eq!(
            serde_json::to_value(&outcome).unwrap(),
            serde_json::json!({
                "text": "Hola.",
                "language": null,
                "audio_secs": 1.5,
                "model": "ggml-base.bin",
                "vad": true,
                "backend": "CPU (built without GPU support)",
                "warnings": [],
                "timings": { "load_secs": 0.25, "transcribe_secs": 0.5 }
            })
        );
    }
}
