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
fn no_threads_to_transcribe_with_is_a_usage_error() {
    let output = dictate(&["transcribe", "/no/such.wav", "--threads", "0"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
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
fn serve_reads_the_recordings_to_play_before_it_is_ready() {
    let output = dictate(&["serve", "--play", "/no/such.wav"]);
    assert_fails(&output, 4, "Cannot read the WAV file");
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

/// Runs `media-dictate` with `home` as the home directory, so it reads the
/// settings and models there, and with stdin closed.
fn dictate_at(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_media-dictate"))
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("XDG_CONFIG_HOME")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("media-dictate runs")
}

/// A home directory holding `settings` as the user's settings file.
fn home_with_settings(settings: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().expect("temporary directory");
    let dir = home
        .path()
        .join(".config")
        .join("media-transcriber-dictate");
    std::fs::create_dir_all(&dir).expect("create the settings directory");
    std::fs::write(dir.join("config.toml"), settings).expect("write the settings");
    home
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn bad_settings_exit_4_before_the_microphone_opens() {
    let home = home_with_settings("langauge = \"es\"\n");
    let output = dictate_at(home.path(), &["record", "--seconds", "1"]);
    assert_fails(&output, 4, "config.toml");
    assert!(!stderr(&output).contains("Recording"), "{output:?}");
}

#[test]
fn a_missing_model_exits_3_before_the_microphone_opens() {
    let home = home_with_settings("model = \"small\"\n");
    let output = dictate_at(home.path(), &["record", "--seconds", "1"]);
    assert_fails(&output, 3, "media-dictate models download small");
    assert!(!stderr(&output).contains("Recording"), "{output:?}");
}

#[test]
fn warming_up_without_a_model_exits_3() {
    let home = tempfile::tempdir().expect("temporary directory");
    let output = dictate_at(home.path(), &["warm-up"]);
    assert_fails(&output, 3, "media-dictate models download base");
}

#[test]
fn a_gpu_that_is_not_to_be_used_says_why() {
    // Whatever the build and the machine: this is no model.
    let bogus = |settings: &str| {
        let home = home_with_settings(settings);
        let model = home.path().join("ggml-bogus.bin");
        std::fs::write(&model, b"not a ggml model").expect("write the bogus model");
        let args = ["warm-up", "--model", model.to_str().unwrap()];
        let output = dictate_at(home.path(), &args);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let said = bogus("");
    assert!(
        said.starts_with("CPU: ") && said.lines().count() == 1,
        "{said}"
    );
    assert_eq!(
        bogus("gpu = false\n"),
        "CPU: the settings turn the GPU off\n"
    );
}

#[test]
fn the_diagnostic_transcribe_ignores_the_settings() {
    // An invalid language in the settings would exit 4; the missing model
    // is what fails.
    let home = home_with_settings("language = \"zz9\"\n");
    let wav = home.path().join("clip.wav");
    write_wav(&wav, 16_000, 1);
    let model = home.path().join("ggml-missing.bin");
    let output = dictate_at(
        home.path(),
        &[
            "transcribe",
            wav.to_str().unwrap(),
            "--model",
            model.to_str().unwrap(),
        ],
    );
    assert_fails(&output, 3, "No Whisper model at");
}

#[test]
fn models_list_without_models_is_json_of_every_known_model() {
    let home = tempfile::tempdir().expect("temporary directory");
    let output = dictate_at(home.path(), &["models", "list", "--output", "json"]);
    assert!(output.status.success(), "{output:?}");
    let models: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("models list writes JSON");
    let names: Vec<_> = models
        .as_array()
        .expect("an array")
        .iter()
        .map(|m| (m["name"].as_str().unwrap(), m["state"].as_str().unwrap()))
        .collect();
    assert_eq!(
        names,
        [
            ("base", "missing"),
            ("small", "missing"),
            ("medium", "missing"),
            ("large-v3-turbo-q5_0", "missing"),
            ("vad", "missing")
        ]
    );
}

#[test]
fn downloading_an_unknown_model_exits_4() {
    let home = tempfile::tempdir().expect("temporary directory");
    let output = dictate_at(home.path(), &["models", "download", "huge"]);
    assert_fails(&output, 4, "Unknown model 'huge'");
}

#[test]
fn doctor_without_a_model_exits_3_with_a_json_report() {
    let home = tempfile::tempdir().expect("temporary directory");
    let output = dictate_at(home.path(), &["doctor", "--output", "json"]);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("doctor writes JSON");
    assert_eq!(report["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(report["config_found"], false);
    assert_eq!(report["model"]["wanted"], "base");
    assert!(
        report["model"]["problem"]
            .as_str()
            .unwrap()
            .contains("models download base"),
        "{report}"
    );
    assert_eq!(report["mic_test"], serde_json::Value::Null);
}
