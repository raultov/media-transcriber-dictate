//! Command line: arguments, output and exit codes.
//!
//! stdout only ever carries the result, text or JSON, so another program
//! can read it; status and warnings go to stderr.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};

use media_transcriber_core::{Backend, MAX_THREADS};
use serde::Serialize;

use crate::audio::capture::Limits;
use crate::audio::mic::{self, DeviceInfo};
use crate::config::{self, Config, Overrides};
use crate::error::{DictateError, Exit};
use crate::gpu::{self, Choice, Verdict};
use crate::models::{self, Kind};
use crate::record::{self, MAX_SECONDS, Recording, Stop, capture_warnings};
use crate::transcribe::{self, Outcome, Prepared};
use crate::{doctor, draft, install, languages, serve};

#[derive(Parser, Debug)]
#[command(
    name = "media-dictate",
    version,
    about = "Dictation for terminal coding agents, transcribed on this machine",
    arg_required_else_help = true,
    after_help = "Settings live in ~/.config/media-transcriber-dictate/config.toml \
                  (or under $XDG_CONFIG_HOME); arguments override them."
)]
pub struct Cli {
    /// Keep whisper.cpp's own diagnostics on stderr
    #[arg(long, global = true)]
    pub native_logs: bool,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Record from the microphone and write what was said. In a terminal,
    /// Enter stops and Esc cancels
    Record(RecordArgs),
    /// Microphones and other audio inputs
    Devices {
        #[command(subcommand)]
        command: DevicesCommand,
    },
    /// The Whisper and VAD models: where they are, and downloading them
    Models {
        #[command(subcommand)]
        command: ModelsCommand,
    },
    /// The languages you dictate in. Naming them, your mother tongue first,
    /// keeps one from being taken for another. Without arguments, shows them
    Languages(LanguagesArgs),
    /// Check that this machine is ready to dictate
    Doctor(DoctorArgs),
    /// Try the GPU with a model, once: it is used from then on if it is faster
    /// than the CPU. `models download` does it too
    WarmUp(WarmUpArgs),
    /// Transcribe a 16 kHz mono 16-bit WAV file. A diagnostic: not a stable
    /// interface.
    #[command(hide = true)]
    Transcribe(TranscribeArgs),
    /// Serve a client plugin: JSON lines on stdin and stdout, opening the
    /// microphone only when asked. Used by the client plugins: not a stable
    /// interface.
    #[command(hide = true)]
    Serve(ServeArgs),
    /// Append the text in TEXT_FILE to the prompt draft in DRAFT, standing in
    /// for the editor a client opens with `VISUAL`. Used by the client
    /// plugins: not a stable interface.
    #[command(hide = true)]
    Insert(InsertArgs),
}

#[derive(Args, Debug)]
pub struct ServeArgs {
    /// Dictate these recordings, one in each dictation and as fast as they
    /// were said, without opening the microphone: 16 kHz mono 16-bit WAV
    /// files. A diagnostic
    #[arg(long, value_name = "WAV", num_args = 1..)]
    pub play: Vec<PathBuf>,
}

#[derive(Args, Debug)]
pub struct InsertArgs {
    /// File holding the text to insert; deleted once it is inserted
    pub text_file: PathBuf,
    /// The draft, as the client hands it to its editor
    pub draft: PathBuf,
}

#[derive(Subcommand, Debug)]
pub enum DevicesCommand {
    /// List the audio inputs; `*` marks the system's default
    List {
        /// What to write to stdout
        #[arg(long, value_enum, default_value_t = Output::Text)]
        output: Output,
    },
}

#[derive(Subcommand, Debug)]
pub enum ModelsCommand {
    /// The known models, where each is installed and, with `--verify`,
    /// whether its SHA-256 matches; `*` marks the one the settings use
    List {
        /// Hash every installed model, which reads all of them
        #[arg(long)]
        verify: bool,
        /// What to write to stdout
        #[arg(long, value_enum, default_value_t = Output::Text)]
        output: Output,
    },
    /// Download a model into this tool's cache with curl, unless a verified
    /// copy is already installed. Writes its path to stdout
    Download {
        /// base, small, medium, large-v3-turbo-q5_0, or vad for Silero VAD
        name: String,
    },
}

#[derive(Args, Debug)]
pub struct LanguagesArgs {
    /// Their codes or their names in English, such as `es en ru`, to save them
    /// in the settings; or `any`, to detect every language Whisper knows
    #[arg(value_delimiter = ',')]
    pub languages: Vec<String>,
    /// What to write to stdout
    #[arg(long, value_enum, default_value_t = Output::Text)]
    pub output: Output,
}

#[derive(Args, Debug)]
pub struct DoctorArgs {
    /// Also record 3 s and measure the microphone's level
    #[arg(long)]
    pub mic_test: bool,
    /// What to write to stdout
    #[arg(long, value_enum, default_value_t = Output::Text)]
    pub output: Output,
}

#[derive(Args, Debug)]
pub struct WarmUpArgs {
    /// Whisper model, as in `record` [default: the one in the settings]
    #[arg(short, long)]
    pub model: Option<String>,
    /// Try again a GPU that was already tried, such as after a change of
    /// driver
    #[arg(long)]
    pub again: bool,
    /// What to write to stdout
    #[arg(long, value_enum, default_value_t = Output::Text)]
    pub output: Output,
    /// Be the process that tries the GPU, for the one that runs this command
    #[arg(long, hide = true)]
    pub trial: bool,
}

#[derive(Args, Debug)]
pub struct RecordArgs {
    /// The input to record from, by its name or id as `devices list` shows
    /// them [default: the system's default input]
    #[arg(short, long)]
    pub device: Option<String>,
    /// Stop after this many seconds instead of on Enter
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
    pub seconds: Option<u64>,
    /// The recording stops on its own after this many seconds [default:
    /// 120]
    #[arg(long, value_parser = clap::value_parser!(u64).range(1..=MAX_SECONDS))]
    pub max_seconds: Option<u64>,
    #[command(flatten)]
    pub decode: DecodeArgs,
}

impl RecordArgs {
    fn overrides(&self) -> Overrides<'_> {
        Overrides {
            device: self.device.as_deref(),
            max_seconds: self.max_seconds,
            ..self.decode.overrides()
        }
    }
}

#[derive(Args, Debug)]
pub struct TranscribeArgs {
    /// 16 kHz mono 16-bit PCM WAV file
    pub wav: PathBuf,
    /// Threads on the CPU [default: half of the processors]
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..=i64::from(MAX_THREADS)))]
    pub threads: Option<u16>,
    #[command(flatten)]
    pub decode: DecodeArgs,
}

/// How to transcribe and what to write, wherever the audio comes from.
#[derive(Args, Debug)]
pub struct DecodeArgs {
    /// Spoken language: an ISO-639 code such as `es`, `auto` to detect it, or
    /// the ones you switch between, such as `es,en,ru`, to detect it among
    /// them [default: auto]
    #[arg(short, long)]
    pub language: Option<String>,
    /// Whisper model: base, small, medium or large-v3-turbo-q5_0, or the path
    /// to a GGML file [default: base]
    #[arg(short, long)]
    pub model: Option<String>,
    /// Decode the whole audio, without Silero VAD
    #[arg(long)]
    pub no_vad: bool,
    /// Vocabulary hint: jargon and proper nouns expected in the audio
    #[arg(long)]
    pub prompt: Option<String>,
    /// Decode on the CPU even when built with a GPU backend
    #[arg(long)]
    pub no_gpu: bool,
    /// What to write to stdout
    #[arg(long, value_enum, default_value_t = Output::Text)]
    pub output: Output,
}

impl DecodeArgs {
    fn overrides(&self) -> Overrides<'_> {
        Overrides {
            language: self.language.as_deref(),
            model: self.model.as_deref(),
            prompt: self.prompt.as_deref(),
            no_vad: self.no_vad,
            no_gpu: self.no_gpu,
            ..Overrides::default()
        }
    }
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Plain text. A transcription writes the text alone, and nothing when
    /// there was no speech
    Text,
    /// One line of JSON. A transcription writes one object with the text,
    /// the model, the backend, the warnings and the timings
    Json,
}

pub fn run(cli: Cli) -> ExitCode {
    // whisper.cpp writes dozens of lines per run, which a tool in the
    // user's terminal must not show.
    if !cli.native_logs {
        media_transcriber_core::silence_native_logs();
    }
    let result = match cli.command {
        Command::Devices {
            command: DevicesCommand::List { output },
        } => devices_command(output),
        Command::Record(args) => record_command(&args),
        Command::Models {
            command: ModelsCommand::List { verify, output },
        } => models_list(verify, output),
        Command::Models {
            command: ModelsCommand::Download { name },
        } => models_download(&name),
        Command::Languages(args) => languages_command(&args),
        Command::Doctor(args) => doctor_command(&args),
        Command::WarmUp(args) => warm_up_command(&args),
        Command::Transcribe(args) => transcribe_command(&args),
        Command::Serve(args) => serve::serve(&args.play),
        Command::Insert(args) => {
            draft::insert_file(&args.text_file, &args.draft).map(|()| Exit::Success)
        }
    };
    match result {
        Ok(exit) => exit.into(),
        Err(e) => {
            eprintln!("error: {e}");
            e.exit().into()
        }
    }
}

fn devices_command(output: Output) -> Result<Exit, DictateError> {
    let devices = mic::list()?;
    if devices.is_empty() {
        eprintln!("No audio input found");
    }
    write_devices(&mut std::io::stdout().lock(), &devices, output)?;
    Ok(Exit::Success)
}

fn record_command(args: &RecordArgs) -> Result<Exit, DictateError> {
    let settings = config::load()?.config.resolve(&args.overrides());
    // A bad option or a missing model fails before the microphone opens.
    let prepared = Prepared::new(&settings.request())?;
    let stop = args
        .seconds
        .map_or(Stop::Enter, |secs| Stop::After(Duration::from_secs(secs)));
    let limits = Limits {
        max_duration: Duration::from_secs(settings.max_seconds),
        ..Limits::default()
    };
    let captured = match record::record(settings.device.clone(), stop, limits)? {
        Recording::Done(captured) => captured,
        Recording::Cancelled => return Ok(Exit::Cancelled),
    };
    let warnings = capture_warnings(&captured, settings.max_seconds);
    eprintln!("Transcribing…");
    let outcome = prepared.run(captured.samples, warnings)?;
    report(&outcome, args.decode.output)
}

/// A diagnostic: the settings file is not read, so the result only depends
/// on the arguments.
fn transcribe_command(args: &TranscribeArgs) -> Result<Exit, DictateError> {
    let settings = Config::default().resolve(&args.decode.overrides());
    let outcome = transcribe::transcribe_file(&args.wav, &settings.request(), args.threads)?;
    report(&outcome, args.decode.output)
}

fn doctor_command(args: &DoctorArgs) -> Result<Exit, DictateError> {
    let loaded = config::load()?;
    let settings = loaded.config.resolve(&Overrides::default());
    let report = doctor::run(&loaded, &settings, args.mic_test);
    let mut out = std::io::stdout().lock();
    match args.output {
        Output::Text => doctor::write_text(&mut out, &report)?,
        Output::Json => write_json(&mut out, &report)?,
    }
    Ok(doctor::exit(&report))
}

fn languages_command(args: &LanguagesArgs) -> Result<Exit, DictateError> {
    let loaded = config::load()?;
    let setting = if args.languages.is_empty() {
        loaded.config.resolve(&Overrides::default()).language
    } else {
        let setting = languages::setting(&args.languages)?;
        let path = config::save_language(&loaded, &setting)?;
        eprintln!("Saved in {}", path.display());
        setting
    };
    let report = languages::Report::new(&setting, loaded.path);
    let mut out = std::io::stdout().lock();
    match args.output {
        Output::Text => languages::write_text(&mut out, &report)?,
        Output::Json => write_json(&mut out, &report)?,
    }
    Ok(Exit::Success)
}

fn warm_up_command(args: &WarmUpArgs) -> Result<Exit, DictateError> {
    let settings = config::load()?.config.resolve(&Overrides {
        model: args.model.as_deref(),
        ..Overrides::default()
    });
    let model = models::resolve_model(&settings.model, &models::search_dirs())?;
    let mut out = std::io::stdout().lock();
    if args.trial {
        gpu::run_trial(&model, &mut out)?;
        return Ok(Exit::Success);
    }
    let verdict = if settings.gpu {
        gpu::warm_up(&model, args.again)?
    } else {
        Verdict::cpu("the settings turn the GPU off")
    };
    match args.output {
        Output::Text => writeln!(out, "{verdict}")?,
        Output::Json => write_json(&mut out, &verdict)?,
    }
    Ok(Exit::Success)
}

fn models_list(verify: bool, output: Output) -> Result<Exit, DictateError> {
    let settings = config::load()?.config.resolve(&Overrides::default());
    let mut statuses = models::statuses(&models::search_dirs(), verify);
    for status in statuses.iter_mut().filter(|s| s.kind == Kind::Whisper) {
        status.gpu = match status.path.as_deref().map(gpu::choose) {
            Some(Choice::Gpu(_)) => Some(settings.gpu),
            Some(Choice::Cpu) => Some(false),
            Some(Choice::Untried) | None => None,
        };
    }
    let mut out = std::io::stdout().lock();
    match output {
        Output::Text => models::write_list(&mut out, &statuses, &settings.model)?,
        Output::Json => write_json(&mut out, &statuses)?,
    }
    Ok(Exit::Success)
}

fn models_download(name: &str) -> Result<Exit, DictateError> {
    let model = models::known(name).ok_or_else(|| {
        DictateError::InvalidInput(format!(
            "Unknown model '{name}': use {} or vad",
            models::known_names(Kind::Whisper)
        ))
    })?;
    let installed = install::install(model, &models::search_dirs(), |url, dest| {
        eprintln!(
            "Downloading {} ({}) from {url}",
            model.file,
            models::size_label(model.size)
        );
        install::curl(url, dest)
    })?;
    for warning in &installed.warnings {
        eprintln!("warning: {warning}");
    }
    let what = if installed.downloaded {
        "Downloaded and verified"
    } else {
        "Already installed and verified"
    };
    eprintln!("{what}: {}", installed.path.display());
    if model.kind == Kind::Whisper {
        try_gpu(&installed.path);
    }
    writeln!(std::io::stdout().lock(), "{}", installed.path.display())?;
    Ok(Exit::Success)
}

/// So the first dictation with a model that was just downloaded finds the GPU
/// ready. If it fails, dictations stay on the CPU.
fn try_gpu(model: &Path) {
    let wanted = config::load().is_ok_and(|l| l.config.resolve(&Overrides::default()).gpu);
    if !wanted || !Backend::compiled().is_gpu() {
        return;
    }
    eprintln!("Trying the GPU with it, only once…");
    match gpu::warm_up(model, false) {
        Ok(verdict) => eprintln!("{verdict}"),
        Err(e) => eprintln!("warning: {e}"),
    }
}

/// Warnings on stderr, the result on stdout.
fn report(outcome: &Outcome, output: Output) -> Result<Exit, DictateError> {
    for warning in &outcome.warnings {
        eprintln!("warning: {warning}");
    }
    write_outcome(&mut std::io::stdout().lock(), outcome, output)?;
    Ok(exit_for(outcome))
}

/// One input per line, the default marked with `*`; or a JSON array.
fn write_devices(
    out: &mut impl Write,
    devices: &[DeviceInfo],
    format: Output,
) -> std::io::Result<()> {
    if format == Output::Json {
        return write_json(out, devices);
    }
    for device in devices {
        let marker = if device.default { '*' } else { ' ' };
        let config = match (device.sample_rate, device.channels) {
            (Some(rate), Some(channels)) => format!(", {rate} Hz, {channels} ch"),
            _ => String::new(),
        };
        writeln!(out, "{marker} {} ({}{config})", device.name, device.id)?;
    }
    Ok(())
}

/// No speech is not an error, but an adapter must not insert anything, so
/// it gets its own exit code.
fn exit_for(outcome: &Outcome) -> Exit {
    if outcome.text.is_empty() {
        Exit::NoSpeech
    } else {
        Exit::Success
    }
}

/// Writes the result. In text mode, no speech writes nothing at all.
fn write_outcome(out: &mut impl Write, outcome: &Outcome, format: Output) -> std::io::Result<()> {
    match format {
        Output::Text if outcome.text.is_empty() => Ok(()),
        Output::Text => writeln!(out, "{}", outcome.text),
        Output::Json => write_json(out, outcome),
    }
}

/// `value` as one line of JSON.
fn write_json(out: &mut impl Write, value: &(impl Serialize + ?Sized)) -> std::io::Result<()> {
    serde_json::to_writer(&mut *out, value)?;
    writeln!(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcribe::Timings;
    use clap::CommandFactory;

    fn outcome(text: &str) -> Outcome {
        Outcome {
            text: text.to_string(),
            language: Some("es".into()),
            language_certain: true,
            audio_secs: 2.0,
            model: "ggml-base.bin".into(),
            vad: false,
            backend: "CPU (built without GPU support)".into(),
            warnings: vec!["Silero VAD model not found; transcribing without VAD".into()],
            timings: Timings {
                load_secs: 0.1,
                transcribe_secs: 0.2,
            },
        }
    }

    fn written(outcome: &Outcome, format: Output) -> String {
        let mut out = Vec::new();
        write_outcome(&mut out, outcome, format).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn test_command_line_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn test_transcribe_defaults() {
        let cli = Cli::try_parse_from(["media-dictate", "transcribe", "clip.wav"]).unwrap();
        assert!(!cli.native_logs);
        let Command::Transcribe(args) = cli.command else {
            panic!("expected the transcribe command");
        };
        assert_eq!(args.wav, PathBuf::from("clip.wav"));
        let decode = &args.decode;
        assert_eq!(
            (decode.language.as_deref(), decode.model.as_deref()),
            (None, None)
        );
        assert!(!decode.no_vad && !decode.no_gpu);
        assert_eq!(decode.prompt, None);
        assert_eq!(decode.output, Output::Text);
        // Without the settings file, the defaults.
        let settings = Config::default().resolve(&decode.overrides());
        assert_eq!(
            (settings.language.as_str(), settings.model.as_str()),
            ("auto", "base")
        );
    }

    #[test]
    fn test_record_defaults_and_options() {
        let cli = Cli::try_parse_from(["media-dictate", "record"]).unwrap();
        let Command::Record(args) = cli.command else {
            panic!("expected the record command");
        };
        assert_eq!(
            (args.device, args.seconds, args.max_seconds),
            (None, None, None)
        );
        assert_eq!(args.decode.model, None);

        let cli = Cli::try_parse_from([
            "media-dictate",
            "record",
            "-d",
            "USB Microphone",
            "--seconds",
            "10",
            "--max-seconds",
            "30",
            "-l",
            "es",
            "--output",
            "json",
        ])
        .unwrap();
        let Command::Record(args) = cli.command else {
            panic!("expected the record command");
        };
        assert_eq!(args.device.as_deref(), Some("USB Microphone"));
        assert_eq!((args.seconds, args.max_seconds), (Some(10), Some(30)));
        // The arguments win over the settings file.
        let file = Config {
            language: Some("en".into()),
            device: Some("Built-in".into()),
            max_seconds: Some(60),
            ..Config::default()
        };
        let settings = file.resolve(&args.overrides());
        assert_eq!(settings.language, "es");
        assert_eq!(settings.device.as_deref(), Some("USB Microphone"));
        assert_eq!(settings.max_seconds, 30);
        assert_eq!(args.decode.output, Output::Json);
    }

    #[test]
    fn test_record_durations_are_bounded() {
        for bad in [
            ["--seconds", "0"],
            ["--max-seconds", "0"],
            ["--max-seconds", "601"],
        ] {
            let parsed = Cli::try_parse_from(["media-dictate", "record", bad[0], bad[1]]);
            assert!(parsed.is_err(), "{bad:?}");
        }
    }

    #[test]
    fn test_devices_list_is_public() {
        let cli =
            Cli::try_parse_from(["media-dictate", "devices", "list", "--output", "json"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Devices {
                command: DevicesCommand::List {
                    output: Output::Json
                }
            }
        ));
    }

    /// Whether the main help lists `command`.
    fn listed(command: &str) -> bool {
        let help = Cli::command().render_long_help().to_string();
        help.lines().any(|l| l.trim_start().starts_with(command))
    }

    #[test]
    fn test_the_public_commands_are_listed() {
        for command in [
            "record",
            "devices",
            "models",
            "languages",
            "doctor",
            "warm-up",
        ] {
            assert!(listed(command), "{command}");
        }
        for hidden in ["transcribe", "insert", "serve"] {
            assert!(!listed(hidden), "{hidden}");
        }
        let help = Cli::command().render_long_help().to_string();
        assert!(help.contains("config.toml"), "{help}");
    }

    #[test]
    fn test_models_commands() {
        let cli = Cli::try_parse_from(["media-dictate", "models", "list", "--verify"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Models {
                command: ModelsCommand::List {
                    verify: true,
                    output: Output::Text
                }
            }
        ));
        let cli = Cli::try_parse_from(["media-dictate", "models", "download", "small"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Models { command: ModelsCommand::Download { ref name } } if name == "small"
        ));
        assert!(Cli::try_parse_from(["media-dictate", "models", "download"]).is_err());
    }

    #[test]
    fn test_languages_go_together_or_apart() {
        let parse = |args: &[&str]| {
            let args = [&["media-dictate", "languages"], args].concat();
            match Cli::try_parse_from(args).unwrap().command {
                Command::Languages(args) => args.languages,
                other => panic!("expected the languages command, not {other:?}"),
            }
        };
        assert!(parse(&[]).is_empty());
        assert_eq!(parse(&["es", "en", "ru"]), ["es", "en", "ru"]);
        assert_eq!(parse(&["es,en,ru"]), ["es", "en", "ru"]);
    }

    #[test]
    fn test_doctor_records_only_when_asked() {
        let cli = Cli::try_parse_from(["media-dictate", "doctor"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Doctor(DoctorArgs {
                mic_test: false,
                ..
            })
        ));
        let cli = Cli::try_parse_from(["media-dictate", "doctor", "--mic-test"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Doctor(DoctorArgs { mic_test: true, .. })
        ));
    }

    #[test]
    fn test_warm_up_takes_the_model_in_the_settings_unless_told() {
        let parse = |args: &[&str]| {
            let args = [&["media-dictate", "warm-up"], args].concat();
            match Cli::try_parse_from(args).unwrap().command {
                Command::WarmUp(args) => args,
                other => panic!("expected the warm-up command, not {other:?}"),
            }
        };
        let args = parse(&[]);
        assert_eq!((args.model, args.again, args.trial), (None, false, false));
        assert_eq!(args.output, Output::Text);
        let args = parse(&["-m", "turbo", "--again", "--output", "json"]);
        assert_eq!(args.model.as_deref(), Some("turbo"));
        assert!(args.again);
        assert_eq!(args.output, Output::Json);
    }

    fn devices() -> Vec<DeviceInfo> {
        vec![
            DeviceInfo {
                name: "USB Microphone".into(),
                id: "alsa:hw:1,0".into(),
                default: true,
                sample_rate: Some(48_000),
                channels: Some(1),
            },
            DeviceInfo {
                name: "Line In".into(),
                id: "alsa:hw:0,0".into(),
                default: false,
                sample_rate: None,
                channels: None,
            },
        ]
    }

    #[test]
    fn test_devices_text_marks_the_default() {
        let mut out = Vec::new();
        write_devices(&mut out, &devices(), Output::Text).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "* USB Microphone (alsa:hw:1,0, 48000 Hz, 1 ch)\n  Line In (alsa:hw:0,0)\n"
        );
    }

    #[test]
    fn test_devices_json_is_one_array() {
        let mut out = Vec::new();
        write_devices(&mut out, &devices(), Output::Json).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.lines().count(), 1);
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value[0]["default"], true);
        assert_eq!(value[0]["sample_rate"], 48_000);
        assert_eq!(value[1]["channels"], serde_json::Value::Null);
    }

    #[test]
    fn test_insert_arguments_and_visibility() {
        let cli =
            Cli::try_parse_from(["media-dictate", "insert", "text.txt", "/tmp/1.md"]).unwrap();
        let Command::Insert(args) = cli.command else {
            panic!("expected the insert command");
        };
        assert_eq!(args.text_file, PathBuf::from("text.txt"));
        assert_eq!(args.draft, PathBuf::from("/tmp/1.md"));
    }

    #[test]
    fn test_native_logs_flag_is_global() {
        let cli =
            Cli::try_parse_from(["media-dictate", "transcribe", "a.wav", "--native-logs"]).unwrap();
        assert!(cli.native_logs);
    }

    #[test]
    fn test_unknown_model_to_download_is_invalid_input() {
        let err = models_download("huge").unwrap_err();
        assert_eq!(err.exit(), Exit::InvalidInput);
        assert!(err.to_string().contains("base, small"), "{err}");
    }

    #[test]
    fn test_text_output_is_the_text_alone() {
        assert_eq!(written(&outcome("Hola."), Output::Text), "Hola.\n");
        assert_eq!(written(&outcome(""), Output::Text), "");
    }

    #[test]
    fn test_json_output_is_one_line_with_the_warnings() {
        let json = written(&outcome(""), Output::Json);
        assert_eq!(json.lines().count(), 1);
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["text"], "");
        assert_eq!(
            value["warnings"][0],
            "Silero VAD model not found; transcribing without VAD"
        );
    }

    #[test]
    fn test_no_speech_has_its_own_exit_code() {
        assert_eq!(exit_for(&outcome("")), Exit::NoSpeech);
        assert_eq!(exit_for(&outcome("Hola.")), Exit::Success);
    }
}
