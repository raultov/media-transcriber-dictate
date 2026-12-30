//! `serve`: dictation for a client plugin, as JSON lines on stdin and
//! stdout, protocol version 1.
//!
//! The process starts idle and only opens the microphone on `start`. While
//! it records, a worker thread that owns the Whisper engine loads the model,
//! so the transcription starts as soon as the recording stops; the model
//! stays loaded between dictations.
//! If the client asks for it, the words are transcribed over and over while
//! the user speaks, only to show them.
//! Every accepted `start` ends in exactly one `final`, `cancelled` or
//! `error`. A `cancel` during the transcription discards its result. The end
//! of stdin closes the microphone and ends the process.
//!
//! So do 10 minutes without a dictation: the driver of the GPU is loaded with
//! the first model, on the CPU too, and would hold some 100 MB, and keep the
//! second GPU of a laptop awake, for as long as the client is open.
//!
//! The GPU is used once `media-dictate warm-up` found it faster ([`crate::gpu`]).
//! If nothing has run it for the model, it starts when there is no work left.
//!
//! stdout carries only protocol lines, and stderr nothing: no audio and no
//! text ever leave the process except as the `partial` and `final` the plugin
//! asked for.

use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use media_transcriber_core::{DEFAULT_IDLE_TIMEOUT, Engine, Language};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::audio::capture::{CaptureError, Limits, Listener, Recorder, Source};
use crate::audio::mic::Microphone;
use crate::audio::playback::Playback;
use crate::audio::wav;
use crate::config::{self, Overrides, Settings};
use crate::error::{DictateError, Exit};
use crate::gpu;
use crate::record::capture_warnings;
use crate::transcribe::{Outcome, Prepared};

mod live;
mod words;
use live::{Heard, Live, Look, Pace};

/// The protocol version this binary speaks.
pub const PROTOCOL: u64 = 1;
/// How often a recording is checked for having ended on its own.
const TICK: Duration = Duration::from_millis(20);
/// How long the worker waits for work before it does its own: trying the GPU,
/// and freeing a model left idle.
const IDLE_CHECK: Duration = Duration::from_secs(30);
/// How long the worker has to finish when the server ends.
const GOODBYE: Duration = Duration::from_secs(1);
/// Longest request line accepted.
const MAX_LINE: usize = 64 * 1024;

/// What the plugin asks for. Unknown fields are ignored, so a newer plugin
/// can add optional ones.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Request {
    /// Open the microphone and record. The optional settings override the
    /// user's settings file.
    Start {
        id: String,
        language: Option<String>,
        model: Option<String>,
        device: Option<String>,
        prompt: Option<String>,
        /// Send the words while they are said, as `partial`.
        #[serde(default)]
        preview: bool,
        /// The language of the last dictation that was certain of it, for a
        /// server that has just started.
        previous_language: Option<String>,
    },
    /// Stop recording and transcribe.
    Stop { id: String },
    /// Discard the recording, or the transcription in progress.
    Cancel { id: String },
}

/// What the server tells the plugin.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Event {
    Ready {
        version: &'static str,
        capabilities: [&'static str; 5],
    },
    /// The microphone is open: the user can speak.
    Recording {
        id: String,
        device: String,
        sample_rate: u32,
        channels: u16,
    },
    /// The words so far. The next one replaces it, and only the `final`
    /// counts.
    Partial {
        id: String,
        text: String,
        language: Option<String>,
    },
    /// The recording ended, on `stop` or at its limit; transcribing.
    Processing {
        id: String,
        audio_secs: f64,
        limit_reached: bool,
    },
    /// The text, empty when there was no speech.
    Final {
        id: String,
        #[serde(flatten)]
        outcome: Outcome,
    },
    Cancelled {
        id: String,
    },
    Error {
        /// `null` when the request could not be read.
        id: Option<String>,
        code: Code,
        message: String,
    },
}

/// Why a request failed, for the plugin to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Code {
    IncompatibleProtocol,
    InvalidRequest,
    /// A dictation is already recording.
    Busy,
    ModelUnavailable,
    NoDevice,
    MicDenied,
    DeviceBusy,
    DeviceLost,
    CaptureFailed,
    DecodeFailed,
    Failed,
}

fn error(id: Option<String>, code: Code, message: impl Into<String>) -> Event {
    Event::Error {
        id,
        code,
        message: message.into(),
    }
}

fn error_for(id: String, failure: &DictateError) -> Event {
    error(Some(id), code_for(failure), failure.to_string())
}

fn code_for(failure: &DictateError) -> Code {
    if let DictateError::Capture(capture) = failure {
        return match capture {
            CaptureError::NoDevice | CaptureError::DeviceNotFound(_) => Code::NoDevice,
            CaptureError::Denied(_) => Code::MicDenied,
            CaptureError::Busy(_) => Code::DeviceBusy,
            CaptureError::DeviceLost(_) => Code::DeviceLost,
            _ => Code::CaptureFailed,
        };
    }
    match failure.exit() {
        Exit::ModelUnavailable => Code::ModelUnavailable,
        Exit::InvalidInput => Code::InvalidRequest,
        Exit::InferenceFailed => Code::DecodeFailed,
        _ => Code::Failed,
    }
}

/// Why a request line cannot be served.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Refusal {
    id: Option<String>,
    code: Code,
    message: String,
}

impl Refusal {
    fn new(id: Option<String>, code: Code, message: impl Into<String>) -> Self {
        Self {
            id,
            code,
            message: message.into(),
        }
    }
}

/// A request line, or why it cannot be served.
fn parse(line: &str) -> Result<Request, Refusal> {
    if line.len() > MAX_LINE {
        return Err(Refusal::new(
            None,
            Code::InvalidRequest,
            "The request is too long",
        ));
    }
    let value: Value = serde_json::from_str(line).map_err(|e| {
        Refusal::new(
            None,
            Code::InvalidRequest,
            format!("Not a JSON request: {e}"),
        )
    })?;
    let id = value.get("id").and_then(Value::as_str).map(str::to_string);
    match value.get("v").and_then(Value::as_u64) {
        Some(PROTOCOL) => {}
        other => {
            let asked = other.map_or_else(|| "none".to_string(), |v| v.to_string());
            return Err(Refusal::new(
                id,
                Code::IncompatibleProtocol,
                format!("Protocol version {asked} is not supported; this is version {PROTOCOL}"),
            ));
        }
    }
    serde_json::from_value(value).map_err(|e| Refusal::new(id, Code::InvalidRequest, e.to_string()))
}

/// Where the settings and the audio come from: the user's settings file and
/// the microphone, or test doubles.
pub trait Platform: Send + Sync + 'static {
    type Source: Source;
    /// What the decoder needs for one transcription.
    type Job: Clone + Send + 'static;
    fn settings(&self, overrides: &Overrides<'_>) -> Result<Settings, DictateError>;
    /// Checks the settings and finds the models, before the microphone
    /// opens.
    fn prepare(&self, settings: &Settings) -> Result<Self::Job, DictateError>;
    /// Whether `job` is quick enough to show the words while they are said.
    fn affords_preview(&self, job: &Self::Job) -> bool;
    fn open(&self, device: Option<&str>) -> Result<Self::Source, CaptureError>;
}

/// Turns recordings into text, on the worker thread.
pub trait Decoder: Send + 'static {
    type Job: Send + 'static;
    /// Gets ready for `job` while its audio is recorded. `previous_language`
    /// is only of use before the first job.
    fn preload(&mut self, job: &Self::Job, previous_language: Option<String>);
    /// The words in `audio`, a part of the recording. `None` when they are no
    /// longer wanted.
    fn preview(
        &mut self,
        job: &Self::Job,
        audio: Vec<f32>,
        look: &Look,
    ) -> Result<Option<Heard>, DictateError>;
    fn transcribe(
        &mut self,
        job: Self::Job,
        samples: Vec<f32>,
        warnings: Vec<String>,
    ) -> Result<Outcome, DictateError>;
    /// There is no work. Returns whether it freed the model, which has been
    /// idle for too long.
    fn idle(&mut self) -> bool;
}

/// The user's settings file and the microphone.
#[derive(Default)]
struct Local {
    /// What each dictation hears instead of the microphone, in order.
    recordings: Option<Mutex<VecDeque<Playback>>>,
}

impl Local {
    /// Takes the audio from these WAV files, unless there are none.
    fn playing(files: &[PathBuf]) -> Result<Self, DictateError> {
        let read = |path: &PathBuf| {
            let samples = wav::read_pcm16k_mono(path)?;
            Ok(Playback::new(path.display().to_string(), samples.into()))
        };
        let recordings = files
            .iter()
            .map(read)
            .collect::<Result<_, DictateError>>()?;
        Ok(Self {
            recordings: (!files.is_empty()).then(|| Mutex::new(recordings)),
        })
    }
}

impl Platform for Local {
    type Source = Box<dyn Source>;
    type Job = Prepared;

    fn settings(&self, overrides: &Overrides<'_>) -> Result<Settings, DictateError> {
        Ok(config::load()?.config.resolve(overrides))
    }

    fn prepare(&self, settings: &Settings) -> Result<Prepared, DictateError> {
        Prepared::new(&settings.request())
    }

    fn affords_preview(&self, job: &Prepared) -> bool {
        job.affords_preview()
    }

    fn open(&self, device: Option<&str>) -> Result<Box<dyn Source>, CaptureError> {
        let Some(recordings) = &self.recordings else {
            return Ok(Box::new(Microphone::open(device)?));
        };
        let mut recordings = recordings.lock().unwrap_or_else(PoisonError::into_inner);
        match recordings.pop_front() {
            Some(next) => Ok(Box::new(next)),
            None => Err(CaptureError::Backend(
                "every recording was dictated already".to_string(),
            )),
        }
    }
}

/// The Whisper engine, kept between dictations.
#[derive(Default)]
struct Whisper {
    /// And whether it was made for the GPU.
    engine: Option<(bool, Engine)>,
    /// The language of the last dictation that left no doubt about it.
    heard: Option<String>,
    /// Why the GPU could not load the model, to tell it with the text.
    fell_back: Option<String>,
    /// A model to try the GPU with.
    untried: Option<PathBuf>,
    /// The models this process has tried it with, whatever came of it.
    tried: HashSet<PathBuf>,
}

impl Whisper {
    /// The engine for `job`: the last one, unless that was made for the CPU
    /// and this one goes to the GPU, or the other way round.
    fn engine(&mut self, job: &Prepared) -> &mut Engine {
        let on_gpu = job.on_gpu();
        self.engine.take_if(|(was_on_gpu, _)| *was_on_gpu != on_gpu);
        let new = || (on_gpu, job.engine(Some(DEFAULT_IDLE_TIMEOUT)));
        &mut self.engine.get_or_insert_with(new).1
    }
}

impl Decoder for Whisper {
    type Job = Prepared;

    fn preload(&mut self, job: &Prepared, previous_language: Option<String>) {
        if self.heard.is_none() {
            // Only a hint: a bad one is of no use, and no harm.
            self.heard = previous_language.filter(|code| Language::detect(&[code]).is_ok());
        }
        // A failure shows again, and is reported, when transcribing.
        self.fell_back = job.load_on(self.engine(job)).unwrap_or_default();
    }

    fn preview(
        &mut self,
        job: &Prepared,
        audio: Vec<f32>,
        look: &Look,
    ) -> Result<Option<Heard>, DictateError> {
        let previous = look.language.as_ref().or(self.heard.as_ref());
        let known = look.language.as_deref();
        let known = known.filter(|_| audio.len() < look.detect_from);
        let options = job.preview_options(known, previous.map(String::as_str))?;
        let samples = audio.len();
        let engine = self.engine(job);
        let fell_back = job.load_on(engine)?;
        let preview = job.preview_on(engine, audio, &options, &look.cancel)?;
        let on_gpu = engine.gpu().uses_gpu();
        self.fell_back = self.fell_back.take().or(fell_back);
        Ok(preview.map(|preview| Heard {
            text: preview.text,
            certain: preview.language.as_ref().is_some_and(|l| l.certain),
            language: preview.language.map(|l| l.code),
            speech_secs: preview.speech_secs,
            speech: preview.speech,
            samples,
            on_gpu,
        }))
    }

    fn transcribe(
        &mut self,
        job: Prepared,
        samples: Vec<f32>,
        mut warnings: Vec<String>,
    ) -> Result<Outcome, DictateError> {
        warnings.extend(self.fell_back.take());
        if let Some(model) = job.untried()
            && self.tried.insert(model.to_path_buf())
        {
            self.untried = Some(model.to_path_buf());
        }
        let mut heard = self.heard.take();
        let engine = self.engine(&job);
        let result = job.run_on(engine, samples, warnings, &mut heard);
        self.heard = heard;
        result
    }

    fn idle(&mut self) -> bool {
        if let Some(model) = self.untried.take() {
            // If it fails, dictations stay on the CPU.
            let _ = gpu::start_in_background(&model);
        }
        let freed = |(_, engine): &mut (_, Engine)| engine.evict_idle(Instant::now());
        self.engine.as_mut().and_then(freed).is_some()
    }
}

/// What the main loop waits for.
pub enum Input {
    Line(String),
    /// stdin closed: the plugin is gone.
    Eof,
    /// The worker finished a preview.
    Heard {
        id: String,
        heard: Result<Option<Heard>, DictateError>,
        took: Duration,
    },
    /// The worker finished a transcription.
    Done {
        id: String,
        result: Result<Outcome, DictateError>,
    },
    /// The worker freed the model: there was no dictation for a long time.
    Unused,
}

enum Work<J> {
    Preload {
        job: J,
        previous_language: Option<String>,
    },
    Preview {
        id: String,
        job: J,
        listener: Listener,
        look: Look,
    },
    Transcribe {
        id: String,
        job: J,
        samples: Vec<f32>,
        warnings: Vec<String>,
    },
}

/// Serves the plugin on stdin and stdout until stdin closes, or there is no
/// dictation for a long time. With `recordings`, WAV files, each dictation
/// hears the next one instead of the microphone.
pub fn serve(recordings: &[PathBuf]) -> Result<Exit, DictateError> {
    let platform = Local::playing(recordings)?;
    let (inputs_tx, inputs) = mpsc::channel();
    let reader = inputs_tx.clone();
    std::thread::spawn(move || read_lines(std::io::stdin().lock(), &reader));
    run(
        Arc::new(platform),
        Whisper::default(),
        &inputs,
        inputs_tx,
        &mut std::io::stdout().lock(),
    )?;
    Ok(Exit::Success)
}

/// Sends each line of `input` as it arrives, then the end. Invalid UTF-8 is
/// replaced, so a bad line gets an error rather than ending the server.
fn read_lines(mut input: impl BufRead, inputs: &Sender<Input>) {
    let mut line = Vec::new();
    loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let text = String::from_utf8_lossy(&line);
                let text = text.trim_end_matches(['\n', '\r']).to_string();
                if !text.trim().is_empty() && inputs.send(Input::Line(text)).is_err() {
                    return;
                }
            }
        }
    }
    let _ = inputs.send(Input::Eof);
}

/// The server: answers `inputs` on `out` until the end of the input, or until
/// it is of no use. The worker sends its results through `feedback`, into
/// `inputs`.
pub fn run<P, D>(
    platform: Arc<P>,
    decoder: D,
    inputs: &Receiver<Input>,
    feedback: Sender<Input>,
    out: &mut impl Write,
) -> std::io::Result<()>
where
    P: Platform,
    D: Decoder<Job = P::Job>,
{
    let (jobs, work) = mpsc::channel();
    let worker = std::thread::Builder::new()
        .name("media-dictate-engine".to_string())
        .spawn(move || work_on(decoder, &work, &feedback))?;
    let mut server = Server {
        platform,
        jobs,
        out,
        active: None,
        pending: HashSet::new(),
        pace: Pace::default(),
    };
    server.emit(&Event::Ready {
        version: env!("CARGO_PKG_VERSION"),
        capabilities: [
            "batch",
            "cancel",
            "preview",
            "paced-preview",
            "whole-preview",
        ],
    })?;
    loop {
        match inputs.recv_timeout(TICK) {
            Ok(Input::Line(line)) => server.on_line(&line)?,
            Ok(Input::Heard { id, heard, took }) => server.on_heard(id, heard, took)?,
            Ok(Input::Done { id, result }) => server.on_done(id, result)?,
            Ok(Input::Unused) if server.is_busy() => {}
            Ok(Input::Eof | Input::Unused) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => server.on_tick()?,
        }
    }
    // Closes the microphone, and leaves the worker without work. The process
    // had better not end while that frees the model: a driver may crash.
    drop(server);
    let ends = Instant::now() + GOODBYE;
    while !worker.is_finished() && Instant::now() < ends {
        std::thread::sleep(TICK);
    }
    Ok(())
}

/// The worker: owns the decoder and runs its jobs in order.
fn work_on<D: Decoder>(mut decoder: D, work: &Receiver<Work<D::Job>>, done: &Sender<Input>) {
    loop {
        match work.recv_timeout(IDLE_CHECK) {
            Ok(Work::Preload {
                job,
                previous_language,
            }) => decoder.preload(&job, previous_language),
            Ok(Work::Preview {
                id,
                job,
                listener,
                look,
            }) => {
                let started = Instant::now();
                let heard = preview(&mut decoder, &job, &listener, &look);
                let took = started.elapsed();
                if done.send(Input::Heard { id, heard, took }).is_err() {
                    return;
                }
            }
            Ok(Work::Transcribe {
                id,
                job,
                samples,
                warnings,
            }) => {
                let result = decoder.transcribe(job, samples, warnings);
                if done.send(Input::Done { id, result }).is_err() {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if decoder.idle() && done.send(Input::Unused).is_err() {
                    return;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Listens to a recording, unless it ended.
fn preview<D: Decoder>(
    decoder: &mut D,
    job: &D::Job,
    listener: &Listener,
    look: &Look,
) -> Result<Option<Heard>, DictateError> {
    if look.cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    match listener.listen(look.samples.clone()) {
        Some(audio) => decoder.preview(job, audio, look),
        None => Ok(None),
    }
}

/// The recording in progress.
struct Active<J> {
    id: String,
    /// Before the recorder, so a preview is given up first.
    live: Option<Live>,
    recorder: Recorder,
    job: J,
    max_seconds: u64,
}

struct Server<'a, P: Platform, W: Write> {
    platform: Arc<P>,
    jobs: Sender<Work<P::Job>>,
    out: &'a mut W,
    active: Option<Active<P::Job>>,
    /// Transcriptions whose result is still wanted.
    pending: HashSet<String>,
    pace: Pace,
}

impl<P: Platform, W: Write> Server<'_, P, W> {
    /// Whether there is a dictation to attend to.
    fn is_busy(&self) -> bool {
        self.active.is_some() || !self.pending.is_empty()
    }

    fn emit(&mut self, event: &Event) -> std::io::Result<()> {
        #[derive(Serialize)]
        struct Line<'e> {
            v: u64,
            #[serde(flatten)]
            event: &'e Event,
        }
        serde_json::to_writer(&mut *self.out, &Line { v: PROTOCOL, event })?;
        self.out.write_all(b"\n")?;
        self.out.flush()
    }

    fn on_line(&mut self, line: &str) -> std::io::Result<()> {
        match parse(line) {
            Err(refusal) => self.emit(&error(refusal.id, refusal.code, refusal.message)),
            Ok(Request::Start {
                id,
                language,
                model,
                device,
                prompt,
                preview,
                previous_language,
            }) => {
                let overrides = Overrides {
                    language: language.as_deref(),
                    model: model.as_deref(),
                    device: device.as_deref(),
                    prompt: prompt.as_deref(),
                    ..Overrides::default()
                };
                self.on_start(id, &overrides, preview, previous_language)
            }
            Ok(Request::Stop { id }) => self.on_stop(&id),
            Ok(Request::Cancel { id }) => self.on_cancel(id),
        }
    }

    fn on_start(
        &mut self,
        id: String,
        overrides: &Overrides<'_>,
        preview: bool,
        previous_language: Option<String>,
    ) -> std::io::Result<()> {
        if self.active.is_some() {
            let message = "A dictation is already recording";
            return self.emit(&error(Some(id), Code::Busy, message));
        }
        let platform = Arc::clone(&self.platform);
        let prepared = platform
            .settings(overrides)
            .and_then(|settings| Ok((platform.prepare(&settings)?, settings)));
        let (job, settings) = match prepared {
            Ok(prepared) => prepared,
            Err(failure) => return self.emit(&error_for(id, &failure)),
        };
        let preview = preview && settings.preview && platform.affords_preview(&job);
        let _ = self.jobs.send(Work::Preload {
            job: job.clone(),
            previous_language,
        });
        let limits = Limits {
            max_duration: Duration::from_secs(settings.max_seconds),
            ..Limits::default()
        };
        let device = settings.device.clone();
        let recorder = match Recorder::start(move || platform.open(device.as_deref()), limits) {
            Ok(recorder) => recorder,
            Err(failure) => return self.emit(&error_for(id, &failure.into())),
        };
        let format = recorder.format();
        self.emit(&Event::Recording {
            id: id.clone(),
            device: recorder.name().to_string(),
            sample_rate: format.sample_rate,
            channels: format.channels,
        })?;
        self.pace.restart();
        self.active = Some(Active {
            id,
            live: preview.then(|| Live::new(Instant::now())),
            recorder,
            job,
            max_seconds: settings.max_seconds,
        });
        Ok(())
    }

    /// A stop for anything but the recording in progress is a duplicate or
    /// comes late, and is ignored.
    fn on_stop(&mut self, id: &str) -> std::io::Result<()> {
        if self.active.as_ref().is_some_and(|active| active.id == id) {
            self.finish()?;
        }
        Ok(())
    }

    fn on_cancel(&mut self, id: String) -> std::io::Result<()> {
        if self.active.as_ref().is_some_and(|active| active.id == id) {
            // Dropping the recorder closes the microphone.
            self.active = None;
        } else if !self.pending.remove(&id) {
            return Ok(());
        }
        self.emit(&Event::Cancelled { id })
    }

    fn on_heard(
        &mut self,
        id: String,
        heard: Result<Option<Heard>, DictateError>,
        took: Duration,
    ) -> std::io::Result<()> {
        let active = self.active.as_mut().filter(|active| active.id == id);
        // The recording may have ended meanwhile.
        let Some(live) = active.and_then(|active| active.live.as_mut()) else {
            return Ok(());
        };
        let Some(words) = live.heard(heard, took, &mut self.pace, Instant::now()) else {
            return Ok(());
        };
        self.emit(&Event::Partial {
            id,
            text: words.text,
            language: words.language,
        })
    }

    fn on_done(
        &mut self,
        id: String,
        result: Result<Outcome, DictateError>,
    ) -> std::io::Result<()> {
        if !self.pending.remove(&id) {
            // Cancelled meanwhile.
            return Ok(());
        }
        match result {
            Ok(outcome) => self.emit(&Event::Final { id, outcome }),
            Err(failure) => self.emit(&error_for(id, &failure)),
        }
    }

    fn on_tick(&mut self) -> std::io::Result<()> {
        let Some(active) = &mut self.active else {
            return Ok(());
        };
        if active.recorder.is_finished() {
            return self.finish();
        }
        if let Some(look) = active.live.as_mut().and_then(|l| l.due(Instant::now())) {
            // Without the worker there are no previews; the end of the
            // recording reports it.
            let _ = self.jobs.send(Work::Preview {
                id: active.id.clone(),
                job: active.job.clone(),
                listener: active.recorder.listener(),
                look,
            });
        }
        Ok(())
    }

    /// Ends the recording and hands it to the worker.
    fn finish(&mut self) -> std::io::Result<()> {
        let Some(active) = self.active.take() else {
            return Ok(());
        };
        drop(active.live);
        let captured = match active.recorder.stop() {
            Ok(captured) => captured,
            Err(failure) => return self.emit(&error_for(active.id, &failure.into())),
        };
        self.emit(&Event::Processing {
            id: active.id.clone(),
            audio_secs: captured.duration_secs(),
            limit_reached: captured.limit_reached,
        })?;
        let warnings = capture_warnings(&captured, active.max_seconds);
        let work = Work::Transcribe {
            id: active.id.clone(),
            job: active.job,
            samples: captured.samples,
            warnings,
        };
        if self.jobs.send(work).is_err() {
            let message = "The transcription worker stopped";
            return self.emit(&error(Some(active.id), Code::Failed, message));
        }
        self.pending.insert(active.id);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
