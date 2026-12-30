//! The protocol end to end, with a synthetic source and canned text.

use std::sync::Mutex;
use std::thread::JoinHandle;

use super::*;
use crate::audio::capture::Format;
use crate::audio::synthetic::{Flag, Synthetic};
use crate::audio::wav::tests::write_wav;
use crate::config::Config;
use crate::transcribe::Timings;

const FORMAT: Format = Format {
    sample_rate: 48_000,
    channels: 1,
};

/// The default settings, a job that is the text to return, and an endless
/// test signal in place of the microphone.
#[derive(Default)]
struct Fake {
    max_seconds: Option<u64>,
    preview: Option<bool>,
    /// The model is too large to show the words while they are said.
    large_model: bool,
    prepare_error: Option<fn() -> DictateError>,
    open_error: Option<fn() -> CaptureError>,
    /// Whether the last source opened is still open.
    opened: Mutex<Option<Flag>>,
}

impl Fake {
    fn microphone_open(&self) -> bool {
        self.opened
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(Flag::is_set)
    }
}

impl Platform for Fake {
    type Source = Synthetic;
    type Job = String;

    fn settings(&self, overrides: &Overrides<'_>) -> Result<Settings, DictateError> {
        let file = Config {
            max_seconds: self.max_seconds,
            preview: self.preview,
            ..Config::default()
        };
        Ok(file.resolve(overrides))
    }

    fn prepare(&self, settings: &Settings) -> Result<String, DictateError> {
        match self.prepare_error {
            Some(failure) => Err(failure()),
            None => Ok(format!("dictado en {}", settings.language)),
        }
    }

    fn affords_preview(&self, _job: &String) -> bool {
        !self.large_model
    }

    fn open(&self, _device: Option<&str>) -> Result<Synthetic, CaptureError> {
        if let Some(failure) = self.open_error {
            return Err(failure());
        }
        let source = Synthetic::new(FORMAT, Vec::new()).endless();
        *self.opened.lock().unwrap() = Some(source.open_flag());
        Ok(source)
    }
}

/// Returns the job as the text. With a gate, each transcription first waits
/// for a message on it.
struct Canned {
    gate: Option<Receiver<()>>,
    /// What each preview hears, in order. After the last one, a preview takes
    /// until it is given up.
    previews: std::slice::Iter<'static, &'static str>,
    /// The language the client said it was, before the first dictation here.
    previous_language: Option<String>,
}

impl Decoder for Canned {
    type Job = String;

    fn preload(&mut self, _job: &String, previous_language: Option<String>) {
        self.previous_language = previous_language;
    }

    fn preview(
        &mut self,
        _job: &String,
        audio: Vec<f32>,
        look: &Look,
    ) -> Result<Option<Heard>, DictateError> {
        let Some(text) = self.previews.next() else {
            while !look.cancel.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            return Ok(None);
        };
        Ok(Some(Heard {
            text: text.to_string(),
            language: Some("es".to_string()),
            certain: true,
            speech_secs: audio.len() as f64 / 16_000.0,
            samples: audio.len(),
            ..Heard::default()
        }))
    }

    fn transcribe(
        &mut self,
        job: String,
        samples: Vec<f32>,
        warnings: Vec<String>,
    ) -> Result<Outcome, DictateError> {
        if let Some(gate) = &self.gate {
            let _ = gate.recv();
        }
        Ok(Outcome {
            text: job,
            language: self.previous_language.clone(),
            language_certain: false,
            audio_secs: samples.len() as f64 / 16_000.0,
            model: "ggml-fake.bin".into(),
            vad: false,
            backend: "CPU".into(),
            warnings,
            timings: Timings {
                load_secs: 0.0,
                transcribe_secs: 0.0,
            },
        })
    }

    fn idle(&mut self) -> bool {
        false
    }
}

/// Collects what the server writes, one line at a time.
struct Lines {
    sender: Sender<String>,
    buffer: Vec<u8>,
}

impl Write for Lines {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buffer.extend_from_slice(data);
        while let Some(end) = self.buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            let _ = self
                .sender
                .send(String::from_utf8_lossy(&line[..end]).into_owned());
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A server on its own thread, as a plugin sees it.
struct Session {
    inputs: Sender<Input>,
    lines: Receiver<String>,
    server: JoinHandle<()>,
}

impl Session {
    fn start(platform: &Arc<Fake>, decoder: Canned) -> Self {
        let (inputs_tx, inputs) = mpsc::channel();
        let (sender, lines) = mpsc::channel();
        let feedback = inputs_tx.clone();
        let platform = Arc::clone(platform);
        let server = std::thread::spawn(move || {
            let mut out = Lines {
                sender,
                buffer: Vec::new(),
            };
            run(platform, decoder, &inputs, feedback, &mut out).unwrap();
        });
        let session = Self {
            inputs: inputs_tx,
            lines,
            server,
        };
        let ready = session.next();
        assert_eq!(ready["type"], "ready", "{ready}");
        session
    }

    fn send(&self, line: &str) {
        self.inputs.send(Input::Line(line.to_string())).unwrap();
    }

    fn request(&self, kind: &str, id: &str) {
        self.send(&format!(r#"{{"v":1,"type":"{kind}","id":"{id}"}}"#));
    }

    fn next(&self) -> Value {
        let line = self
            .lines
            .recv_timeout(Duration::from_secs(10))
            .expect("an event");
        serde_json::from_str(&line).unwrap()
    }

    /// The next event, which must be of `kind` and for `id`.
    fn expect(&self, kind: &str, id: &str) -> Value {
        let event = self.next();
        assert_eq!(
            (event["type"].as_str(), event["id"].as_str()),
            (Some(kind), Some(id)),
            "{event}"
        );
        event
    }

    fn quiet_for(&self, millis: u64) {
        if let Ok(line) = self.lines.recv_timeout(Duration::from_millis(millis)) {
            panic!("unexpected event: {line}");
        }
    }

    fn close(self) {
        self.inputs.send(Input::Eof).unwrap();
        self.server.join().unwrap();
    }
}

fn plain() -> Canned {
    previewing(&[])
}

fn previewing(previews: &'static [&'static str]) -> Canned {
    Canned {
        gate: None,
        previews: previews.iter(),
        previous_language: None,
    }
}

#[test]
fn test_ready_comes_first_with_the_version() {
    let (inputs_tx, inputs) = mpsc::channel();
    let mut out = Vec::new();
    inputs_tx.send(Input::Eof).unwrap();
    run(
        Arc::new(Fake::default()),
        plain(),
        &inputs,
        inputs_tx,
        &mut out,
    )
    .unwrap();
    let ready: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(
        ready,
        serde_json::json!({
            "v": 1,
            "type": "ready",
            "version": env!("CARGO_PKG_VERSION"),
            "capabilities": ["batch", "cancel", "preview", "paced-preview", "whole-preview"]
        })
    );
}

#[test]
fn test_a_dictation_from_start_to_final() {
    let platform = Arc::new(Fake::default());
    let session = Session::start(&platform, plain());
    session.send(r#"{"v":1,"type":"start","id":"d1","language":"es","extra":"ignored"}"#);
    let recording = session.expect("recording", "d1");
    assert_eq!(recording["device"], "test signal");
    assert_eq!(
        (
            recording["sample_rate"].as_u64(),
            recording["channels"].as_u64()
        ),
        (Some(48_000), Some(1))
    );
    assert!(platform.microphone_open());
    std::thread::sleep(Duration::from_millis(200));
    session.request("stop", "d1");
    let processing = session.expect("processing", "d1");
    assert_eq!(processing["limit_reached"], false);
    assert!(
        processing["audio_secs"].as_f64().unwrap() > 0.1,
        "{processing}"
    );
    assert!(!platform.microphone_open(), "the microphone closes on stop");
    let done = session.expect("final", "d1");
    assert_eq!(done["v"], 1);
    assert_eq!(done["text"], "dictado en es");
    assert_eq!(done["model"], "ggml-fake.bin");
    assert_eq!(done["warnings"], serde_json::json!([]));
    session.close();
}

#[test]
fn test_cancel_while_recording_closes_the_microphone() {
    let platform = Arc::new(Fake::default());
    let session = Session::start(&platform, plain());
    session.request("start", "d1");
    session.expect("recording", "d1");
    session.request("cancel", "d1");
    session.expect("cancelled", "d1");
    assert!(!platform.microphone_open());
    // A late stop for it is ignored, and a new dictation starts at once.
    session.request("stop", "d1");
    session.request("start", "d2");
    session.expect("recording", "d2");
    session.request("stop", "d2");
    session.expect("processing", "d2");
    session.expect("final", "d2");
    session.close();
}

#[test]
fn test_cancel_while_transcribing_drops_the_late_result() {
    let platform = Arc::new(Fake::default());
    let (gate, waiting) = mpsc::channel();
    let session = Session::start(
        &platform,
        Canned {
            gate: Some(waiting),
            ..plain()
        },
    );
    session.request("start", "d1");
    session.expect("recording", "d1");
    session.request("stop", "d1");
    session.expect("processing", "d1");
    session.request("cancel", "d1");
    session.expect("cancelled", "d1");
    // The transcription ends after the cancel: its result is dropped.
    gate.send(()).unwrap();
    session.quiet_for(300);
    session.request("start", "d2");
    session.expect("recording", "d2");
    session.request("stop", "d2");
    session.expect("processing", "d2");
    gate.send(()).unwrap();
    session.expect("final", "d2");
    session.close();
}

const START_WITH_PREVIEW: &str = r#"{"v":1,"type":"start","id":"d1","preview":true}"#;

#[test]
fn test_the_words_are_sent_while_recording() {
    let platform = Arc::new(Fake::default());
    // The repeated one is not news.
    let session = Session::start(&platform, previewing(&["Revisa", "Revisa", "Revisa el"]));
    session.send(START_WITH_PREVIEW);
    session.expect("recording", "d1");
    let partial = session.expect("partial", "d1");
    assert_eq!(
        (&partial["text"], &partial["language"]),
        (&"Revisa".into(), &"es".into())
    );
    assert_eq!(session.expect("partial", "d1")["text"], "Revisa el");
    // The fourth preview is being made: the end of the recording gives it up.
    std::thread::sleep(Duration::from_millis(700));
    session.request("stop", "d1");
    session.expect("processing", "d1");
    assert_eq!(session.expect("final", "d1")["text"], "dictado en auto");
    session.quiet_for(300);
    session.close();
}

#[test]
fn test_a_cancel_gives_the_preview_up() {
    let platform = Arc::new(Fake::default());
    let session = Session::start(&platform, plain());
    session.send(START_WITH_PREVIEW);
    session.expect("recording", "d1");
    std::thread::sleep(Duration::from_millis(1_700));
    session.request("cancel", "d1");
    session.expect("cancelled", "d1");
    // The worker is free for the next one.
    session.request("start", "d2");
    session.expect("recording", "d2");
    session.request("stop", "d2");
    session.expect("processing", "d2");
    session.expect("final", "d2");
    session.close();
}

#[test]
fn test_no_words_are_sent_unless_they_are_wanted_and_quick() {
    let off = Fake {
        preview: Some(false),
        ..Fake::default()
    };
    let large = Fake {
        large_model: true,
        ..Fake::default()
    };
    let without = r#"{"v":1,"type":"start","id":"d1"}"#;
    for (platform, start) in [
        (Fake::default(), without),
        (off, START_WITH_PREVIEW),
        (large, START_WITH_PREVIEW),
    ] {
        let session = Session::start(&Arc::new(platform), previewing(&["Revisa"]));
        session.send(start);
        session.expect("recording", "d1");
        session.quiet_for(2_000);
        session.close();
    }
}

#[test]
fn test_a_new_server_learns_the_previous_language() {
    let platform = Arc::new(Fake::default());
    let session = Session::start(&platform, plain());
    session.send(r#"{"v":1,"type":"start","id":"d1","previous_language":"ru"}"#);
    session.expect("recording", "d1");
    session.request("stop", "d1");
    session.expect("processing", "d1");
    assert_eq!(session.expect("final", "d1")["language"], "ru");
    session.close();
}

#[test]
fn test_the_server_ends_once_it_is_of_no_use() {
    let platform = Arc::new(Fake::default());
    let session = Session::start(&platform, plain());
    session.request("start", "d1");
    session.expect("recording", "d1");
    // Not while there is a dictation.
    session.inputs.send(Input::Unused).unwrap();
    session.quiet_for(200);
    assert!(platform.microphone_open());
    session.request("stop", "d1");
    session.expect("processing", "d1");
    session.expect("final", "d1");
    session.inputs.send(Input::Unused).unwrap();
    session.server.join().unwrap();
}

#[test]
fn test_a_second_start_while_recording_is_busy() {
    let platform = Arc::new(Fake::default());
    let session = Session::start(&platform, plain());
    session.request("start", "d1");
    session.expect("recording", "d1");
    session.request("start", "d2");
    let busy = session.expect("error", "d2");
    assert_eq!(busy["code"], "BUSY");
    assert!(platform.microphone_open(), "the first recording goes on");
    session.request("stop", "d1");
    session.expect("processing", "d1");
    session.expect("final", "d1");
    session.close();
}

#[test]
fn test_the_limit_stops_the_recording_on_its_own() {
    let platform = Arc::new(Fake {
        max_seconds: Some(1),
        ..Fake::default()
    });
    let session = Session::start(&platform, plain());
    session.request("start", "d1");
    session.expect("recording", "d1");
    let processing = session.expect("processing", "d1");
    assert_eq!(processing["limit_reached"], true);
    assert_eq!(processing["audio_secs"], 1.0);
    let done = session.expect("final", "d1");
    assert_eq!(
        done["warnings"],
        serde_json::json!(["The recording reached its 1 s limit and stopped there"])
    );
    session.close();
}

#[test]
fn test_a_missing_model_fails_before_the_microphone_opens() {
    let platform = Arc::new(Fake {
        prepare_error: Some(|| DictateError::ModelMissing("Model 'small' not found".into())),
        ..Fake::default()
    });
    let session = Session::start(&platform, plain());
    session.request("start", "d1");
    let failed = session.expect("error", "d1");
    assert_eq!(failed["code"], "MODEL_UNAVAILABLE");
    assert_eq!(failed["message"], "Model 'small' not found");
    assert!(platform.opened.lock().unwrap().is_none(), "never opened");
    session.close();
}

#[test]
fn test_microphone_failures_have_their_code() {
    let platform = Arc::new(Fake {
        open_error: Some(|| CaptureError::Busy("held".into())),
        ..Fake::default()
    });
    let session = Session::start(&platform, plain());
    session.request("start", "d1");
    let failed = session.expect("error", "d1");
    assert_eq!(failed["code"], "DEVICE_BUSY");
    // The server is still there for the next try.
    session.request("start", "d2");
    assert_eq!(session.expect("error", "d2")["code"], "DEVICE_BUSY");
    session.close();
}

#[test]
fn test_each_dictation_hears_the_next_recording() {
    let dir = tempfile::tempdir().unwrap();
    let files = ["one.wav", "two.wav"].map(|name| dir.path().join(name));
    for file in &files {
        write_wav(file, 16_000, 1, &[0; 160]);
    }
    let platform = Local::playing(&files).unwrap();
    for file in &files {
        let source = platform.open(None).unwrap();
        assert_eq!(source.name(), file.display().to_string());
    }
    assert!(platform.open(None).is_err());
}

#[test]
fn test_the_end_of_stdin_closes_the_microphone() {
    let platform = Arc::new(Fake::default());
    let session = Session::start(&platform, plain());
    session.request("start", "d1");
    session.expect("recording", "d1");
    assert!(platform.microphone_open());
    session.close();
    assert!(!platform.microphone_open());
}

#[test]
fn test_bad_requests_get_an_error_and_the_server_goes_on() {
    let platform = Arc::new(Fake::default());
    let session = Session::start(&platform, plain());
    session.send("not json");
    let bad = session.next();
    assert_eq!(
        (bad["code"].as_str(), bad["id"].is_null()),
        (Some("INVALID_REQUEST"), true),
        "{bad}"
    );
    session.send(r#"{"v":2,"type":"start","id":"d1"}"#);
    let newer = session.expect("error", "d1");
    assert_eq!(newer["code"], "INCOMPATIBLE_PROTOCOL");
    session.send(r#"{"v":1,"type":"rewind","id":"d2"}"#);
    assert_eq!(session.expect("error", "d2")["code"], "INVALID_REQUEST");
    session.send(r#"{"v":1,"type":"start"}"#);
    assert_eq!(session.next()["code"], "INVALID_REQUEST");
    assert!(
        platform.opened.lock().unwrap().is_none(),
        "nothing opened the microphone"
    );
    session.request("start", "d3");
    session.expect("recording", "d3");
    session.close();
}

#[test]
fn test_requests_for_unknown_ids_are_ignored() {
    let platform = Arc::new(Fake::default());
    let session = Session::start(&platform, plain());
    session.request("stop", "nope");
    session.request("cancel", "nope");
    session.quiet_for(200);
    session.close();
}

#[test]
fn test_parse() {
    assert_eq!(
        parse(r#"{"v":1,"type":"start","id":"a","model":"small"}"#),
        Ok(Request::Start {
            id: "a".into(),
            language: None,
            model: Some("small".into()),
            device: None,
            prompt: None,
            preview: false,
            previous_language: None,
        })
    );
    assert_eq!(
        parse(r#"{"type":"cancel","id":"a","v":1}"#),
        Ok(Request::Cancel { id: "a".into() })
    );
    let missing_version = parse(r#"{"type":"stop","id":"a"}"#).unwrap_err();
    assert_eq!(missing_version.code, Code::IncompatibleProtocol);
    assert_eq!(missing_version.id.as_deref(), Some("a"));
    let long = format!(r#"{{"v":1,"type":"stop","id":"{}"}}"#, "x".repeat(MAX_LINE));
    assert_eq!(parse(&long).unwrap_err().code, Code::InvalidRequest);
}

#[test]
fn test_errors_map_to_codes() {
    let cases = [
        (
            DictateError::Capture(CaptureError::NoDevice),
            Code::NoDevice,
        ),
        (
            DictateError::Capture(CaptureError::DeviceNotFound("x".into())),
            Code::NoDevice,
        ),
        (
            DictateError::Capture(CaptureError::Denied("x".into())),
            Code::MicDenied,
        ),
        (
            DictateError::Capture(CaptureError::DeviceLost("x".into())),
            Code::DeviceLost,
        ),
        (
            DictateError::Capture(CaptureError::Backend("x".into())),
            Code::CaptureFailed,
        ),
        (
            DictateError::ModelMissing("x".into()),
            Code::ModelUnavailable,
        ),
        (DictateError::InvalidInput("x".into()), Code::InvalidRequest),
        (
            DictateError::Core(media_transcriber_core::Error::Inference("x".into())),
            Code::DecodeFailed,
        ),
        (DictateError::Download("x".into()), Code::Failed),
    ];
    for (failure, code) in cases {
        assert_eq!(code_for(&failure), code, "{failure:?}");
    }
}

#[test]
fn test_lines_are_read_whatever_their_ending_and_encoding() {
    let (inputs_tx, inputs) = mpsc::channel();
    let input = b"{\"a\":1}\r\n\n  \n\xff\xfe\n{\"b\":\"\xc3\xb1\"}".as_slice();
    read_lines(input, &inputs_tx);
    let lines: Vec<String> = inputs
        .try_iter()
        .map(|input| match input {
            Input::Line(line) => line,
            Input::Eof => "EOF".to_string(),
            _ => panic!("no transcription here"),
        })
        .collect();
    assert_eq!(
        lines,
        ["{\"a\":1}", "\u{fffd}\u{fffd}", "{\"b\":\"ñ\"}", "EOF"]
    );
}
