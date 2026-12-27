//! `doctor`: whether this machine is ready to dictate, and why not.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::audio::capture::{Limits, Source};
use crate::audio::mic::{self, Microphone};
use crate::config::{DEFAULT_LANGUAGE, Loaded, Settings};
use crate::error::Exit;
use crate::gpu;
use crate::keys::Keys;
use crate::models;
use crate::record::{self, Recording, Stop};

/// How long the microphone test records.
const MIC_TEST: Duration = Duration::from_secs(3);

/// What `doctor` found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub version: &'static str,
    /// What the model is decoded on, and why.
    pub backend: String,
    /// The settings file, `null` without a home directory.
    pub config: Option<PathBuf>,
    pub config_found: bool,
    pub language: String,
    pub model: Item,
    pub vad: Item,
    pub input: Item,
    /// How many inputs there are.
    pub inputs: usize,
    /// The level the microphone test measured, when it ran.
    pub mic_test: Option<Level>,
}

/// One thing `doctor` checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    /// What the settings ask for.
    pub wanted: String,
    /// What was found: a file, or a device and its format.
    pub found: Option<String>,
    /// Why it cannot be used, or what to do about it.
    pub problem: Option<String>,
}

/// Peak and RMS of a recording, in dB below full scale.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Level {
    pub peak_dbfs: f64,
    pub rms_dbfs: f64,
}

/// Checks everything a dictation needs. Only records when `mic_test`.
pub fn run(loaded: &Loaded, settings: &Settings, mic_test: bool) -> Report {
    let dirs = models::search_dirs();
    let input = input(settings.device.as_deref());
    let mic_test = (mic_test && input.problem.is_none())
        .then(|| test_microphone(settings.device.clone()))
        .flatten();
    let model = whisper(&settings.model, &dirs);
    Report {
        version: env!("CARGO_PKG_VERSION"),
        backend: gpu::describe(settings.gpu, model.found.as_deref().map(Path::new)),
        config: loaded.path.clone(),
        config_found: loaded.found,
        language: settings.language.clone(),
        model,
        vad: vad(settings.vad, &dirs),
        input,
        inputs: mic::list().map_or(0, |devices| devices.len()),
        mic_test,
    }
}

/// The exit code: whether a dictation can run.
pub fn exit(report: &Report) -> Exit {
    if report.model.problem.is_some() {
        Exit::ModelUnavailable
    } else if report.input.problem.is_some() {
        Exit::CaptureFailed
    } else {
        Exit::Success
    }
}

fn whisper(model: &str, dirs: &[PathBuf]) -> Item {
    let (found, problem) = match models::resolve_model(model, dirs) {
        Ok(path) => (Some(path.display().to_string()), None),
        Err(e) => (None, Some(e.to_string())),
    };
    Item {
        wanted: model.to_string(),
        found,
        problem,
    }
}

fn vad(wanted: bool, dirs: &[PathBuf]) -> Item {
    let found = models::find_vad(dirs).map(|path| path.display().to_string());
    let problem = (wanted && found.is_none()).then(|| {
        "Not installed, so silence is not cut out: `media-dictate models download vad`".to_string()
    });
    Item {
        wanted: if wanted { "on" } else { "off" }.to_string(),
        found,
        problem,
    }
}

/// Opens the input to name it, without recording.
fn input(device: Option<&str>) -> Item {
    let (found, problem) = match Microphone::open(device) {
        Ok(microphone) => {
            let format = microphone.format();
            let found = format!(
                "{} ({} Hz, {} ch)",
                microphone.name(),
                format.sample_rate,
                format.channels
            );
            (Some(found), None)
        }
        Err(e) => (None, Some(e.to_string())),
    };
    Item {
        wanted: device.unwrap_or("the system's default input").to_string(),
        found,
        problem,
    }
}

/// Records [`MIC_TEST`] and measures it. `None` when it could not record;
/// the error is on stderr.
fn test_microphone(device: Option<String>) -> Option<Level> {
    eprintln!("Microphone test: say something.");
    let limits = Limits {
        max_duration: MIC_TEST,
        ..Limits::default()
    };
    let recording = record::record_from(
        move || Microphone::open(device.as_deref()),
        Stop::After(MIC_TEST),
        limits,
        Keys::none,
    );
    match recording {
        Ok(Recording::Done(captured)) => Some(level(&captured.samples)),
        Ok(Recording::Cancelled) => None,
        Err(e) => {
            eprintln!("error: {e}");
            None
        }
    }
}

/// Peak and RMS of `samples`, floored at -120 dBFS for silence.
pub fn level(samples: &[f32]) -> Level {
    let peak = samples.iter().fold(0.0_f32, |max, s| max.max(s.abs()));
    let mean_square = if samples.is_empty() {
        0.0
    } else {
        samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / samples.len() as f64
    };
    Level {
        peak_dbfs: dbfs(f64::from(peak)),
        rms_dbfs: dbfs(mean_square.sqrt()),
    }
}

fn dbfs(amplitude: f64) -> f64 {
    (20.0 * amplitude.max(1e-6).log10() * 10.0).round() / 10.0
}

/// What the level says about the microphone, if anything is wrong.
fn level_problem(level: &Level) -> Option<&'static str> {
    if level.peak_dbfs <= -120.0 {
        Some("only digital silence: the input is muted or not connected")
    } else if level.peak_dbfs < -50.0 {
        Some("very quiet: speak during the test, or raise the input volume")
    } else {
        None
    }
}

/// The report as aligned lines.
pub fn write_text(out: &mut impl Write, report: &Report) -> std::io::Result<()> {
    writeln!(out, "media-dictate {}", report.version)?;
    writeln!(out, "backend   {}", report.backend)?;
    let config = report.config.as_ref().map_or_else(
        || "none: no home directory".to_string(),
        |path| {
            let state = if report.config_found {
                "loaded"
            } else {
                "not found, defaults"
            };
            format!("{} ({state})", path.display())
        },
    );
    writeln!(out, "settings  {config}")?;
    let hint = if report.language == DEFAULT_LANGUAGE {
        ": any. If you dictate in a few, name them: `media-dictate languages es en`"
    } else {
        ""
    };
    writeln!(out, "language  {}{hint}", report.language)?;
    write_item(out, "model", &report.model)?;
    write_item(out, "vad", &report.vad)?;
    write_item(out, "input", &report.input)?;
    writeln!(
        out,
        "inputs    {}, listed by `media-dictate devices list`",
        report.inputs
    )?;
    match &report.mic_test {
        Some(level) => writeln!(
            out,
            "mic test  peak {:.1} dBFS, RMS {:.1} dBFS{}",
            level.peak_dbfs,
            level.rms_dbfs,
            level_problem(level).map_or_else(String::new, |p| format!(": {p}"))
        ),
        None => writeln!(
            out,
            "mic test  not run: `media-dictate doctor --mic-test` records 3 s"
        ),
    }
}

fn write_item(out: &mut impl Write, label: &str, item: &Item) -> std::io::Result<()> {
    let found = item.found.as_deref().unwrap_or("-");
    match &item.problem {
        None => writeln!(out, "{label:<9} {}: {found}", item.wanted),
        Some(problem) => writeln!(out, "{label:<9} {}: PROBLEM: {problem}", item.wanted),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(wanted: &str, found: Option<&str>, problem: Option<&str>) -> Item {
        Item {
            wanted: wanted.into(),
            found: found.map(Into::into),
            problem: problem.map(Into::into),
        }
    }

    fn report() -> Report {
        Report {
            version: "0.1.0",
            backend: "CPU (built without GPU support)".into(),
            config: Some(PathBuf::from(
                "/home/u/.config/media-transcriber-dictate/config.toml",
            )),
            config_found: false,
            language: "auto".into(),
            model: item("base", Some("/home/u/.cache/ggml-base.bin"), None),
            vad: item("on", None, Some("Not installed")),
            input: item(
                "the system's default input",
                Some("Mic (48000 Hz, 2 ch)"),
                None,
            ),
            inputs: 3,
            mic_test: None,
        }
    }

    fn text(report: &Report) -> String {
        let mut out = Vec::new();
        write_text(&mut out, report).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn test_the_text_report() {
        let text = text(&report());
        assert!(text.starts_with("media-dictate 0.1.0\n"), "{text}");
        assert!(text.contains("config.toml (not found, defaults)"), "{text}");
        assert!(
            text.contains("model     base: /home/u/.cache/ggml-base.bin\n"),
            "{text}"
        );
        assert!(
            text.contains("vad       on: PROBLEM: Not installed\n"),
            "{text}"
        );
        assert!(text.contains("mic test  not run"), "{text}");
    }

    #[test]
    fn test_the_text_report_says_how_to_name_the_languages() {
        let mut report = report();
        assert!(text(&report).contains("language  auto: any. "));
        report.language = "es,en".into();
        assert!(text(&report).contains("language  es,en\n"));
    }

    #[test]
    fn test_the_exit_code_says_what_is_missing() {
        let mut report = report();
        // A missing VAD model only costs quality.
        assert_eq!(exit(&report), Exit::Success);
        report.input.problem = Some("No microphone found".into());
        assert_eq!(exit(&report), Exit::CaptureFailed);
        report.model.problem = Some("Model 'base' not found".into());
        assert_eq!(exit(&report), Exit::ModelUnavailable);
    }

    #[test]
    fn test_the_json_report() {
        let mut report = report();
        report.mic_test = Some(Level {
            peak_dbfs: -6.0,
            rms_dbfs: -20.0,
        });
        let value = serde_json::to_value(&report).unwrap();
        assert_eq!(value["model"]["found"], "/home/u/.cache/ggml-base.bin");
        assert_eq!(value["vad"]["problem"], "Not installed");
        assert_eq!(value["mic_test"]["peak_dbfs"], -6.0);
        assert_eq!(value["config_found"], false);
    }

    #[test]
    fn test_level_of_known_signals() {
        let half = vec![0.5_f32, -0.5, 0.5, -0.5];
        assert_eq!(
            level(&half),
            Level {
                peak_dbfs: -6.0,
                rms_dbfs: -6.0
            }
        );
        let silence = level(&[0.0; 16]);
        assert_eq!(silence.peak_dbfs, -120.0);
        assert_eq!(level(&[]).rms_dbfs, -120.0);
    }

    #[test]
    fn test_level_problems() {
        let at = |peak_dbfs| Level {
            peak_dbfs,
            rms_dbfs: peak_dbfs - 10.0,
        };
        assert!(level_problem(&at(-120.0)).unwrap().contains("muted"));
        assert!(level_problem(&at(-60.0)).unwrap().contains("quiet"));
        assert_eq!(level_problem(&at(-20.0)), None);
    }
}
