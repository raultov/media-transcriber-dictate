//! A second consumer of media-transcriber-core gets the same text as the
//! first: `media-dictate` against the reference transcripts of
//! `media-transcriber-mcp` in `text` format, for the same samples, model and
//! settings.
//!
//! Ignored by default: it needs the corpus and goldens that the MCP's
//! `tests/build_golden_corpus.sh` and `tests/e2e_transcribe.rs` produce, the
//! model they were recorded with, and the Silero VAD model in
//! `~/.cache/media-transcriber-mcp/`. It runs with an empty `PATH`, so
//! neither ffmpeg nor yt-dlp is reachable.
//!
//! ```text
//! MT_E2E_CORPUS=/path/to/corpus MT_E2E_MODEL=/path/to/ggml-base.bin \
//!     cargo test --release --test equivalence -- --ignored
//! ```

use std::path::PathBuf;
use std::process::Command;

fn env_path(name: &str) -> PathBuf {
    std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("set {name}; see the docs of tests/equivalence.rs"))
}

/// A corpus clip, the extra arguments, and the MCP golden it must match.
/// The MCP's arguments for each golden are in its `tests/e2e_transcribe.rs`.
const CASES: [(&str, &[&str], &str); 6] = [
    ("speech_30s.wav", &["--language", "es"], "speech_text"),
    ("speech_30s.wav", &[], "speech_text_auto"),
    ("speech_15s.wav", &["--language", "es"], "short_text"),
    (
        "speech_30s.wav",
        &["--language", "es", "--no-vad"],
        "speech_text_no_vad",
    ),
    (
        "long_5min.wav",
        &["--language", "es", "--no-vad"],
        "long_text_no_vad",
    ),
    ("silence_10s.wav", &["--language", "es"], "silence_text"),
];

#[test]
#[ignore = "needs the MCP's reference corpus and a Whisper model; see the module docs"]
fn same_text_as_the_mcp() {
    let corpus = env_path("MT_E2E_CORPUS");
    let model = env_path("MT_E2E_MODEL");
    let home = env_path("HOME");
    let golden_dir = corpus
        .join("golden")
        .join(model.file_stem().expect("model file name"));
    let empty_path = tempfile::tempdir().expect("temporary directory");

    let mut mismatches = Vec::new();
    for (clip, args, golden) in CASES {
        let output = Command::new(env!("CARGO_BIN_EXE_media-dictate"))
            .env_clear()
            .env("HOME", &home)
            .env("PATH", empty_path.path())
            .arg("transcribe")
            .arg(corpus.join(clip))
            .args(["--model", model.to_str().expect("UTF-8 model path")])
            .arg("--no-gpu")
            .args(args)
            .output()
            .expect("media-dictate runs");
        let expected = std::fs::read_to_string(golden_dir.join(format!("{golden}.txt")))
            .expect("the MCP golden exists");
        let (stdout, code) = (
            String::from_utf8_lossy(&output.stdout),
            output.status.code(),
        );
        // No speech writes nothing and exits 6; speech writes the text and a
        // newline and exits 0.
        let (want_stdout, want_code) = if expected.is_empty() {
            (String::new(), Some(6))
        } else {
            (format!("{expected}\n"), Some(0))
        };
        if stdout != want_stdout || code != want_code {
            mismatches.push(format!(
                "{golden}: exit {code:?} (want {want_code:?})\n--- mcp\n{expected}\n--- dictate\n{stdout}\n--- stderr\n{}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n\n"));
}
