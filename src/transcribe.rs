//! Transcription with media-transcriber-core: options in, text and
//! warnings out.

use std::path::Path;
use std::time::{Duration, Instant};

use media_transcriber_core::{
    DecodeOptions, Engine, EngineConfig, Language, ModelLoad, ModelSpec, Pcm16kMono,
    PreviewOptions, SAMPLE_RATE, sanitize_prompt,
};
use serde::Serialize;

use crate::audio::wav;
use crate::error::DictateError;
use crate::models;

/// Threads for a preview, at most. A few seconds of audio gain little from
/// more, and the rest of the machine is left to the user.
const PREVIEW_THREADS: u16 = 4;

/// What a transcription asks for, wherever the audio comes from.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    /// A code, `auto`, or several codes separated by commas: see
    /// [`spoken_language`].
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
    /// The language of the text: the requested one or the detected one.
    /// `null` when there was no speech to detect it in.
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
        language: spoken_language(request.language)?,
        initial_prompt: request.prompt.and_then(sanitize_prompt),
        ..DecodeOptions::default()
    })
}

/// [`decode_options`] for a recording. It is short, so Whisper need not hear
/// 30 s, and the text is there sooner.
fn recording_options(request: &Request<'_>) -> Result<DecodeOptions, DictateError> {
    Ok(DecodeOptions {
        fit_window: true,
        ..decode_options(request)?
    })
}

/// The language setting: one code, `auto`, or the codes of the languages the
/// user switches between, separated by commas, to detect it among them.
fn spoken_language(tag: &str) -> Result<Language, DictateError> {
    if !tag.contains(',') {
        let language = Language::parse(Some(tag))?;
        if language == Language::auto() {
            return Ok(Language::detect::<&str>(&[])?);
        }
        return Ok(language);
    }
    let codes: Vec<&str> = tag.split(',').map(str::trim).collect();
    if codes.iter().any(|code| code.eq_ignore_ascii_case("auto")) {
        return Err(DictateError::InvalidInput(format!(
            "Invalid language '{tag}': 'auto' goes on its own, or list only the languages to detect"
        )));
    }
    Ok(Language::detect(&codes)?)
}

/// Transcribes a 16 kHz mono 16-bit WAV file.
///
/// The cheap checks run first, so a bad option or file fails before the
/// model is loaded. The text is the one `media-transcriber-mcp` returns.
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
    /// For a recording: checks the options and finds the models, so the
    /// request fails before any audio is recorded.
    pub fn new(request: &Request<'_>) -> Result<Self, DictateError> {
        Self::with_options(recording_options(request)?, request)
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
        self.run_on(&mut engine, samples, warnings, &mut None)
    }

    /// [`Prepared::run`] on an engine that may hold the model already. It
    /// must have been created with [`Prepared::engine_config`].
    ///
    /// `heard` is the language the user was last heard in without a doubt. It
    /// decides when a few words are not enough to detect theirs, and it is
    /// updated when they are.
    pub fn run_on(
        mut self,
        engine: &mut Engine,
        samples: Vec<f32>,
        warnings: Vec<String>,
        heard: &mut Option<String>,
    ) -> Result<Outcome, DictateError> {
        if let Some(previous) = heard {
            self.options.language = self.options.language.with_previous(previous)?;
        }
        self.warnings.extend(warnings);
        transcribe_with(self, engine, samples, heard)
    }

    /// How to listen to a recording that goes on.
    ///
    /// `language` is the one a previous preview was certain of, and `heard`
    /// is that of [`Prepared::run_on`].
    pub fn preview_options(
        &self,
        language: Option<&str>,
        heard: Option<&str>,
    ) -> Result<PreviewOptions, DictateError> {
        let language = match (language, heard) {
            (Some(code), _) => Language::parse(Some(code))?,
            (None, Some(previous)) => self.options.language.clone().with_previous(previous)?,
            (None, None) => self.options.language.clone(),
        };
        let threads = self.options.threads.min(PREVIEW_THREADS);
        Ok(PreviewOptions::new(language, threads))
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
    prepared: Prepared,
    engine: &mut Engine,
    samples: Vec<f32>,
    heard: &mut Option<String>,
) -> Result<Outcome, DictateError> {
    let Prepared {
        options,
        model,
        mut warnings,
        ..
    } = prepared;
    let audio_secs = samples.len() as f64 / f64::from(SAMPLE_RATE);

    let started = Instant::now();
    if let ModelLoad::Loaded {
        gpu_fallback: Some(reason),
        ..
    } = engine.load(&model)?
    {
        warnings.push(reason);
    }
    let load_secs = started.elapsed().as_secs_f64();

    let started = Instant::now();
    let transcript = engine.transcribe(&model, Pcm16kMono::try_new(samples)?, &options, None)?;
    let transcribe_secs = started.elapsed().as_secs_f64();

    warnings.extend(transcript.warnings.iter().map(ToString::to_string));
    let text = transcript.plain_text();
    let language = match transcript.language {
        Some(spoken) => {
            if spoken.certain {
                *heard = Some(spoken.code.clone());
            }
            Some(spoken.code)
        }
        None => fixed_language(&options.language),
    };
    Ok(Outcome {
        text,
        language,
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

/// The language that was asked for, unless it was left to detect.
fn fixed_language(language: &Language) -> Option<String> {
    let tag = language.as_str();
    (tag != "auto" && !tag.contains(',')).then(|| tag.to_string())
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
        assert_eq!(options.fit_window, mcp.fit_window);
        // A dictation, which is short, only differs in this.
        let dictation = recording_options(&request("ES")).unwrap();
        assert!(dictation.fit_window);
        let whole = DecodeOptions {
            fit_window: false,
            ..dictation
        };
        assert_eq!(whole, options);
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
    fn test_several_languages_are_detected_among() {
        let options = decode_options(&request("es, EN ,ru")).unwrap();
        assert_eq!(
            options.language,
            Language::detect(&["es", "en", "ru"]).unwrap()
        );
        let options = decode_options(&request("AUTO")).unwrap();
        assert_eq!(options.language, Language::detect::<&str>(&[]).unwrap());
        // Repeating one code asks for that language.
        let options = decode_options(&request("es,es")).unwrap();
        assert_eq!(options.language, Language::parse(Some("es")).unwrap());
    }

    #[test]
    fn test_a_preview_detects_the_language_until_it_is_settled() {
        let prepared = Prepared {
            options: DecodeOptions {
                threads: 16,
                ..decode_options(&request("es,en")).unwrap()
            },
            model: ModelSpec {
                whisper: "ggml-base.bin".into(),
                vad: None,
            },
            no_gpu: true,
            warnings: Vec::new(),
        };
        let detect = Language::detect(&["es", "en"]).unwrap();
        let options = |language, heard| prepared.preview_options(language, heard).unwrap();
        assert_eq!(options(None, None).language, detect);
        assert_eq!(options(None, None).threads, PREVIEW_THREADS);
        assert_eq!(
            options(None, Some("en")).language,
            detect.with_previous("en").unwrap()
        );
        assert_eq!(
            options(Some("es"), Some("en")).language,
            Language::parse(Some("es")).unwrap()
        );
    }

    #[test]
    fn test_a_bad_list_of_languages_is_invalid_input() {
        for (tag, reason) in [
            ("es,spanish", "Invalid language code 'spanish'"),
            ("es,xx", "Invalid language code 'xx'"),
            ("es,", "Invalid language code ''"),
            ("es,auto", "'auto' goes on its own"),
        ] {
            let err = decode_options(&request(tag)).unwrap_err();
            assert_eq!(err.exit(), crate::error::Exit::InvalidInput, "{tag}");
            assert!(err.to_string().contains(reason), "{tag}: {err}");
        }
    }

    #[test]
    fn test_only_a_fixed_language_is_known_without_speech() {
        let known = |tag| fixed_language(&spoken_language(tag).unwrap());
        assert_eq!(known("auto"), None);
        assert_eq!(known("es,en,ru"), None);
        assert_eq!(known("es").as_deref(), Some("es"));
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
