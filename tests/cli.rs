//! The command line as another program sees it: exit codes, and nothing on
//! stdout unless there is a result. Needs no model.

use std::path::Path;
use std::process::{Command, Output};

fn dictate(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_media-dictate"))
        .args(args)
        .output()
        .expect("media-dictate runs")
}

/// Writes a 16-bit WAV file with the given rate and channels.
fn write_wav(path: &Path, sample_rate: u32, channels: u16) {
    let spec = hound::WavSpec {
        channels,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("create a WAV file");
    for _ in 0..1_600 {
        writer.write_sample(0_i16).expect("write a sample");
    }
    writer.finalize().expect("finish the WAV file");
}

fn assert_fails(output: &Output, code: i32, message: &str) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(message), "{stderr}");
}

#[test]
fn version() {
    let output = dictate(&["--version"]);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("media-dictate {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn no_arguments_is_a_usage_error() {
    let output = dictate(&[]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}

#[test]
fn invalid_language_exits_4_before_reading_the_file() {
    let output = dictate(&["transcribe", "/no/such.wav", "--language", "spanish"]);
    assert_fails(&output, 4, "Invalid language code 'spanish'");
}

#[test]
fn wav_in_another_format_exits_4() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let wav = dir.path().join("cd.wav");
    write_wav(&wav, 44_100, 2);
    let output = dictate(&["transcribe", wav.to_str().unwrap()]);
    assert_fails(&output, 4, "expected 16000 Hz mono 16-bit PCM");
}

#[test]
fn missing_model_exits_3() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let wav = dir.path().join("clip.wav");
    write_wav(&wav, 16_000, 1);
    let model = dir.path().join("ggml-missing.bin");
    let output = dictate(&[
        "transcribe",
        wav.to_str().unwrap(),
        "--model",
        model.to_str().unwrap(),
    ]);
    assert_fails(&output, 3, "No Whisper model at");
}

/// Lines whisper.cpp or ggml wrote, which start with their function names.
fn native_lines(output: &Output) -> usize {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter(|line| line.starts_with("whisper_") || line.starts_with("ggml_"))
        .count()
}

#[test]
fn whisper_cpp_logs_stay_off_stderr_unless_asked() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let wav = dir.path().join("clip.wav");
    write_wav(&wav, 16_000, 1);
    // A file that is not a model: whisper.cpp logs while it tries to load it.
    let model = dir.path().join("ggml-bogus.bin");
    std::fs::write(&model, b"not a ggml model").expect("write the bogus model");
    let args = [
        "transcribe",
        wav.to_str().unwrap(),
        "--model",
        model.to_str().unwrap(),
        "--no-gpu",
    ];

    let quiet = dictate(&args);
    assert_fails(&quiet, 3, "Failed to load model at");
    assert_eq!(native_lines(&quiet), 0, "{quiet:?}");

    let verbose = dictate(&[&args[..], &["--native-logs"]].concat());
    assert_eq!(verbose.status.code(), Some(3), "{verbose:?}");
    assert!(native_lines(&verbose) > 0, "{verbose:?}");
}

#[test]
fn insert_appends_to_the_draft_like_an_editor() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let (text, draft) = (dir.path().join("text.txt"), dir.path().join("1.md"));
    std::fs::write(&text, "el componente de React\n").expect("write the text");
    std::fs::write(&draft, "Revisa").expect("write the draft");
    let output = dictate(&["insert", text.to_str().unwrap(), draft.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    assert!(
        output.stdout.is_empty() && output.stderr.is_empty(),
        "{output:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&draft).expect("read the draft"),
        "Revisa el componente de React"
    );
    assert!(!text.exists(), "the dictated text must not stay on disk");
}

#[test]
fn insert_without_text_fails_and_keeps_the_draft() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let draft = dir.path().join("1.md");
    std::fs::write(&draft, "Revisa").expect("write the draft");
    let missing = dir.path().join("missing.txt");
    let output = dictate(&["insert", missing.to_str().unwrap(), draft.to_str().unwrap()]);
    assert_fails(&output, 4, "Cannot read the text to insert");
    assert_eq!(
        std::fs::read_to_string(&draft).expect("read the draft"),
        "Revisa"
    );
}

#[test]
fn unknown_model_name_exits_4() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let wav = dir.path().join("clip.wav");
    write_wav(&wav, 16_000, 1);
    let output = dictate(&["transcribe", wav.to_str().unwrap(), "--model", "huge"]);
    assert_fails(&output, 4, "Unknown model 'huge'");
}
