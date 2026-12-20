//! Command line: arguments, output and exit codes.
//!
//! stdout only ever carries the result, text or JSON, so another program
//! can read it; status and warnings go to stderr.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::draft;
use crate::error::{DictateError, Exit};
use crate::transcribe::{self, Outcome, Request};

#[derive(Parser, Debug)]
#[command(
    name = "media-dictate",
    version,
    about = "Dictation for terminal coding agents, transcribed on this machine",
    arg_required_else_help = true,
    after_help = "Dictation from the microphone is not available yet."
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
    /// Transcribe a 16 kHz mono 16-bit WAV file. A diagnostic: not a stable
    /// interface.
    #[command(hide = true)]
    Transcribe(TranscribeArgs),
    /// Append the text in TEXT_FILE to the prompt draft in DRAFT, standing in
    /// for the editor a client opens with `VISUAL`. Used by the client
    /// plugins: not a stable interface.
    #[command(hide = true)]
    Insert(InsertArgs),
}

#[derive(Args, Debug)]
pub struct InsertArgs {
    /// File holding the text to insert; deleted once it is inserted
    pub text_file: PathBuf,
    /// The draft, as the client hands it to its editor
    pub draft: PathBuf,
}

#[derive(Args, Debug)]
pub struct TranscribeArgs {
    /// 16 kHz mono 16-bit PCM WAV file
    pub wav: PathBuf,
    /// Spoken language: an ISO-639 code such as `es` or `en`, or `auto` to
    /// detect it
    #[arg(short, long, default_value = "auto")]
    pub language: String,
    /// Whisper model: base, small, medium or large-v3-turbo-q5_0, or the path
    /// to a GGML file
    #[arg(short, long, default_value = "base")]
    pub model: String,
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

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// The text alone, nothing when there was no speech
    Text,
    /// One JSON object with the text, the model, the backend, the warnings
    /// and the timings
    Json,
}

pub fn run(cli: Cli) -> ExitCode {
    // whisper.cpp writes dozens of lines per run, which a tool in the
    // user's terminal must not show.
    if !cli.native_logs {
        media_transcriber_core::silence_native_logs();
    }
    let result = match cli.command {
        Command::Transcribe(args) => transcribe_command(&args),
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

fn transcribe_command(args: &TranscribeArgs) -> Result<Exit, DictateError> {
    let request = Request {
        language: &args.language,
        model: &args.model,
        vad: !args.no_vad,
        prompt: args.prompt.as_deref(),
        no_gpu: args.no_gpu,
    };
    let outcome = transcribe::transcribe_file(&args.wav, &request)?;
    for warning in &outcome.warnings {
        eprintln!("warning: {warning}");
    }
    write_outcome(&mut std::io::stdout().lock(), &outcome, args.output)?;
    Ok(exit_for(&outcome))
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
        Output::Json => {
            serde_json::to_writer(&mut *out, outcome)?;
            writeln!(out)
        }
    }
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
        assert_eq!(args.language, "auto");
        assert_eq!(args.model, "base");
        assert!(!args.no_vad && !args.no_gpu);
        assert_eq!(args.prompt, None);
        assert_eq!(args.output, Output::Text);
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
        let help = Cli::command().render_long_help().to_string();
        assert!(
            !help.lines().any(|l| l.trim_start().starts_with("insert")),
            "{help}"
        );
    }

    #[test]
    fn test_native_logs_flag_is_global() {
        let cli =
            Cli::try_parse_from(["media-dictate", "transcribe", "a.wav", "--native-logs"]).unwrap();
        assert!(cli.native_logs);
    }

    #[test]
    fn test_transcribe_is_hidden_from_the_help() {
        let help = Cli::command().render_long_help().to_string();
        let listed = help
            .lines()
            .any(|line| line.trim_start().starts_with("transcribe"));
        assert!(!listed, "{help}");
        assert!(help.contains("not available yet"), "{help}");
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
