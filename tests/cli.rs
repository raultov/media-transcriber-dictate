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

#[test]
fn unknown_model_name_exits_4() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let wav = dir.path().join("clip.wav");
    write_wav(&wav, 16_000, 1);
    let output = dictate(&["transcribe", wav.to_str().unwrap(), "--model", "huge"]);
    assert_fails(&output, 4, "Unknown model 'huge'");
}
