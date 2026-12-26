//! Records audio from a source into 16 kHz mono samples.
//!
//! The source's callback only converts its samples to `f32` and pushes them
//! into a bounded queue ([`Producer`]): it never blocks, allocates or decodes.
//! A capture thread owns the source, empties the queue every [`POLL`], mixes
//! down to mono and converts to 16 kHz as the audio arrives, so stopping only
//! has to flush the last block. A full queue means lost audio, and the
//! recording fails rather than return a sentence with a gap in it.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use media_transcriber_core::SAMPLE_RATE;
use ringbuf::traits::{Consumer as _, Producer as _, Split as _};
use ringbuf::{HeapCons, HeapProd, HeapRb};

use super::resample::{ResampleError, To16k};

/// How often the capture thread empties the queue.
const POLL: Duration = Duration::from_millis(20);

/// Why a recording failed. Nothing is kept when it does.
#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("No microphone found")]
    NoDevice,
    #[error("No microphone named '{0}'; list them with `media-dictate devices list`")]
    DeviceNotFound(String),
    #[error("Access to the microphone was denied: {0}")]
    Denied(String),
    #[error("The microphone is in use by another program: {0}")]
    Busy(String),
    #[error("The microphone was disconnected or is no longer available: {0}")]
    DeviceLost(String),
    #[error("Audio was lost while recording, so nothing was kept")]
    Overrun,
    #[error("The microphone delivers a format that cannot be used: {0}")]
    Unsupported(String),
    #[error("Audio capture failed: {0}")]
    Backend(String),
    #[error(transparent)]
    Resample(#[from] ResampleError),
}

/// How a source delivers its audio: interleaved frames at a fixed rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub sample_rate: u32,
    pub channels: u16,
}

/// Bounds of one recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The recording stops on its own after this long.
    pub max_duration: Duration,
    /// Audio the queue holds while the capture thread is busy. Past it, audio
    /// is lost and the recording fails.
    pub queue: Duration,
}

impl Default for Limits {
    /// 120 s of recording, 7.68 MB of 16 kHz samples, and a 2 s queue.
    fn default() -> Self {
        Self {
            max_duration: Duration::from_secs(120),
            queue: Duration::from_secs(2),
        }
    }
}

/// A recording, ready to transcribe.
#[derive(Debug, Clone, PartialEq)]
pub struct Captured {
    /// 16 kHz mono, in `-1.0..=1.0`.
    pub samples: Vec<f32>,
    /// The recording stopped because it reached [`Limits::max_duration`].
    pub limit_reached: bool,
    /// Samples that were NaN or infinite, replaced by silence.
    pub replaced_samples: usize,
}

impl Captured {
    pub fn duration_secs(&self) -> f64 {
        self.samples.len() as f64 / f64::from(SAMPLE_RATE)
    }
}

/// What the audio callback and the capture thread share.
#[derive(Default)]
struct Shared {
    /// Samples the queue had no room for.
    lost: AtomicUsize,
    /// The first error the source reported.
    error: Mutex<Option<CaptureError>>,
}

impl Shared {
    fn check(&self) -> Result<(), CaptureError> {
        if let Some(error) = self
            .error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            return Err(error);
        }
        if self.lost.load(Ordering::Relaxed) > 0 {
            return Err(CaptureError::Overrun);
        }
        Ok(())
    }
}

/// The source's end of the queue.
pub struct Producer {
    queue: HeapProd<f32>,
    shared: Arc<Shared>,
}

impl Producer {
    /// Queues interleaved samples. Never blocks or allocates, so it can run
    /// in the audio callback; what does not fit is counted as lost.
    pub fn push(&mut self, samples: impl ExactSizeIterator<Item = f32>) {
        let len = samples.len();
        let pushed = self.queue.push_iter(samples);
        if pushed < len {
            self.shared.lost.fetch_add(len - pushed, Ordering::Relaxed);
        }
    }

    /// Where the source reports a failure, such as a device unplugged.
    pub fn errors(&self) -> ErrorSink {
        ErrorSink(Arc::clone(&self.shared))
    }
}

/// Reports a source failure to the capture thread, which ends the
/// recording with it. Only the first report counts.
#[derive(Clone)]
pub struct ErrorSink(Arc<Shared>);

impl ErrorSink {
    pub fn report(&self, error: CaptureError) {
        let mut slot = self.0.error.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(error);
        }
    }
}

/// Something that delivers audio: the microphone, or a test signal.
///
/// It is created, started and dropped on the capture thread, so it does not
/// have to be `Send`. Dropping it must stop the audio.
pub trait Source {
    fn format(&self) -> Format;
    /// What to call the source when telling the user it is recording.
    fn name(&self) -> String;
    /// Starts pushing interleaved audio to `producer`.
    fn start(&mut self, producer: Producer) -> Result<(), CaptureError>;
}

enum Control {
    Stop,
    Cancel,
    /// Hand over a copy of the last samples, this many at most.
    Tail(usize, SyncSender<Tail>),
}

/// The end of a recording that goes on.
#[derive(Debug, Clone, PartialEq)]
pub struct Tail {
    /// 16 kHz mono, in `-1.0..=1.0`.
    pub samples: Vec<f32>,
    /// Samples recorded so far.
    pub recorded: usize,
}

impl Tail {
    /// Whether there is more recording before it.
    pub fn starts_midway(&self) -> bool {
        self.samples.len() < self.recorded
    }
}

/// Hears a recording while it goes on, from any thread. Unlike the
/// [`Recorder`], it does not keep it going.
#[derive(Clone)]
pub struct Listener(Sender<Control>);

impl Listener {
    /// The last `duration` recorded; `None` once the recording ended.
    pub fn tail(&self, duration: Duration) -> Option<Tail> {
        let (reply, tail) = mpsc::sync_channel(1);
        self.0
            .send(Control::Tail(max_samples(duration), reply))
            .ok()?;
        tail.recv().ok()
    }
}

/// `None` when the recording was cancelled.
type Outcome = Result<Option<Captured>, CaptureError>;

/// What the capture thread reports once the source has started.
struct Started {
    format: Format,
    name: String,
}

/// A recording in progress, on its own thread. Dropping it cancels the
/// recording: the audio is discarded and the source is closed by the time
/// the drop returns.
pub struct Recorder {
    control: Sender<Control>,
    thread: Option<JoinHandle<Outcome>>,
    started: Started,
}

impl Recorder {
    /// Opens a source with `open` on a new capture thread and starts
    /// recording. Returns once the source has started, so the caller can
    /// tell the user to speak, or with the error that prevented it.
    pub fn start<S, F>(open: F, limits: Limits) -> Result<Self, CaptureError>
    where
        S: Source,
        F: FnOnce() -> Result<S, CaptureError> + Send + 'static,
    {
        let (control, commands) = mpsc::channel();
        let (ready, started) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new()
            .name("media-dictate-capture".to_string())
            .spawn(move || record(open, limits, ready, &commands))
            .map_err(|e| CaptureError::Backend(e.to_string()))?;
        match started.recv() {
            Ok(started) => Ok(Self {
                control,
                thread: Some(thread),
                started,
            }),
            // The thread ended without starting: its result says why.
            Err(_) => match join(thread) {
                Err(error) => Err(error),
                Ok(_) => Err(CaptureError::Backend(
                    "the capture ended before it started".to_string(),
                )),
            },
        }
    }

    pub fn format(&self) -> Format {
        self.started.format
    }

    /// The source's name.
    pub fn name(&self) -> &str {
        &self.started.name
    }

    /// Hears the recording while it goes on.
    pub fn listener(&self) -> Listener {
        Listener(self.control.clone())
    }

    /// Whether the recording ended on its own: the limit was reached or the
    /// source failed. [`Recorder::stop`] then returns at once.
    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Stops recording, closes the source and returns the audio.
    pub fn stop(mut self) -> Result<Captured, CaptureError> {
        let _ = self.control.send(Control::Stop);
        match self.thread.take().map(join) {
            Some(Ok(Some(captured))) => Ok(captured),
            Some(Err(error)) => Err(error),
            Some(Ok(None)) | None => Err(CaptureError::Backend(
                "the recording was cancelled".to_string(),
            )),
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = self.control.send(Control::Cancel);
            let _ = join(thread);
        }
    }
}

fn join(thread: JoinHandle<Outcome>) -> Outcome {
    thread.join().unwrap_or_else(|_| {
        Err(CaptureError::Backend(
            "the capture thread panicked".to_string(),
        ))
    })
}

/// The capture thread.
fn record<S, F>(
    open: F,
    limits: Limits,
    ready: SyncSender<Started>,
    commands: &Receiver<Control>,
) -> Outcome
where
    S: Source,
    F: FnOnce() -> Result<S, CaptureError>,
{
    let mut source = open()?;
    let format = source.format();
    let mut pipeline = Pipeline::new(format, max_samples(limits.max_duration))?;
    let shared = Arc::new(Shared::default());
    let (queue, mut drain) = HeapRb::<f32>::new(queue_capacity(format, limits.queue)).split();
    source.start(Producer {
        queue,
        shared: Arc::clone(&shared),
    })?;
    // The starter may have gone; the recording then ends on Cancel below.
    let _ = ready.send(Started {
        format,
        name: source.name(),
    });
    drop(ready);

    let mut block = vec![0.0; queue_capacity(format, POLL * 4)];
    loop {
        let command = match commands.recv_timeout(POLL) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Control::Cancel),
        };
        match command {
            Some(Control::Cancel) => return Ok(None),
            Some(Control::Stop) => {
                // Stop the source first, so no audio arrives after the drain.
                drop(source);
                shared.check()?;
                pipeline.drain(&mut drain, &mut block)?;
                return pipeline.finish().map(Some);
            }
            Some(Control::Tail(samples, reply)) => {
                shared.check()?;
                pipeline.drain(&mut drain, &mut block)?;
                // Whoever asked may have gone.
                let _ = reply.send(pipeline.tail(samples));
            }
            None => {
                shared.check()?;
                pipeline.drain(&mut drain, &mut block)?;
                if pipeline.reached_limit() {
                    drop(source);
                    return pipeline.finish().map(Some);
                }
            }
        }
    }
}

fn max_samples(max_duration: Duration) -> usize {
    (max_duration.as_secs_f64() * f64::from(SAMPLE_RATE)).round() as usize
}

/// Samples of `format` audio in `duration`, at least one frame.
fn queue_capacity(format: Format, duration: Duration) -> usize {
    let frames = (duration.as_secs_f64() * f64::from(format.sample_rate)).ceil() as usize;
    frames.max(1) * usize::from(format.channels.max(1))
}

/// Interleaved source audio in, 16 kHz mono out.
struct Pipeline {
    channels: usize,
    resampler: To16k,
    /// Samples of a frame split across two blocks.
    carry: Vec<f32>,
    mono: Vec<f32>,
    out: Vec<f32>,
    max_samples: usize,
    replaced_samples: usize,
}

impl Pipeline {
    fn new(format: Format, max_samples: usize) -> Result<Self, CaptureError> {
        if format.sample_rate == 0 || format.channels == 0 {
            return Err(CaptureError::Unsupported(format!(
                "{} Hz, {} channel(s)",
                format.sample_rate, format.channels
            )));
        }
        Ok(Self {
            channels: usize::from(format.channels),
            resampler: To16k::new(format.sample_rate)?,
            carry: Vec::new(),
            mono: Vec::new(),
            out: Vec::with_capacity(max_samples.min(SAMPLE_RATE as usize * 30)),
            max_samples,
            replaced_samples: 0,
        })
    }

    /// Empties the queue into the pipeline.
    fn drain(&mut self, queue: &mut HeapCons<f32>, block: &mut [f32]) -> Result<(), ResampleError> {
        loop {
            let popped = queue.pop_slice(block);
            if popped == 0 {
                return Ok(());
            }
            self.push(&block[..popped])?;
        }
    }

    fn push(&mut self, interleaved: &[f32]) -> Result<(), ResampleError> {
        if self.reached_limit() {
            return Ok(());
        }
        self.carry.extend_from_slice(interleaved);
        let whole = self.carry.len() - self.carry.len() % self.channels;
        self.mono.clear();
        self.replaced_samples += downmix(&self.carry[..whole], self.channels, &mut self.mono);
        self.carry.drain(..whole);
        self.resampler.push(&self.mono, &mut self.out)
    }

    fn reached_limit(&self) -> bool {
        self.out.len() >= self.max_samples
    }

    /// A copy of the last `samples` recorded.
    fn tail(&self, samples: usize) -> Tail {
        let end = &self.out[self.out.len().saturating_sub(samples)..];
        Tail {
            samples: end.iter().map(|sample| sample.clamp(-1.0, 1.0)).collect(),
            recorded: self.out.len(),
        }
    }

    fn finish(self) -> Result<Captured, CaptureError> {
        let limit_reached = self.reached_limit();
        let mut samples = self.out;
        if !limit_reached {
            self.resampler.finish(&mut samples)?;
        }
        samples.truncate(self.max_samples);
        for sample in &mut samples {
            *sample = sample.clamp(-1.0, 1.0);
        }
        Ok(Captured {
            samples,
            limit_reached,
            replaced_samples: self.replaced_samples,
        })
    }
}

/// Averages each frame of `interleaved` into one sample appended to `out`.
/// NaN and infinite samples count as silence; returns how many there were.
fn downmix(interleaved: &[f32], channels: usize, out: &mut Vec<f32>) -> usize {
    let mut replaced = 0;
    let scale = 1.0 / channels as f32;
    for frame in interleaved.chunks_exact(channels) {
        let sum: f32 = frame
            .iter()
            .map(|&s| {
                if s.is_finite() {
                    s
                } else {
                    replaced += 1;
                    0.0
                }
            })
            .sum();
        out.push(sum * scale);
    }
    replaced
}

#[cfg(test)]
mod tests {
    use super::super::resample::tests::{rms, sine};
    use super::super::synthetic::Synthetic;
    use super::*;
    use std::time::Instant;

    /// `mono` repeated on every channel.
    fn interleave(mono: &[f32], channels: u16) -> Vec<f32> {
        mono.iter()
            .flat_map(|&s| std::iter::repeat_n(s, usize::from(channels)))
            .collect()
    }

    fn format(sample_rate: u32, channels: u16) -> Format {
        Format {
            sample_rate,
            channels,
        }
    }

    /// Records all of `source`, as fast as it can deliver it.
    fn record_all(source: Synthetic, limits: Limits) -> Result<Captured, CaptureError> {
        let done = source.done();
        let recorder = Recorder::start(move || Ok(source), limits)?;
        wait_for(|| done.is_set() || recorder.is_finished());
        recorder.stop()
    }

    fn wait_for(condition: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !condition() {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn test_downmix_averages_and_replaces_non_finite_samples() {
        let mut out = Vec::new();
        let replaced = downmix(&[1.0, -1.0, 0.5, 0.5, f32::NAN, 0.4], 2, &mut out);
        assert_eq!(out, [0.0, 0.5, 0.2]);
        assert_eq!(replaced, 1);
        out.clear();
        assert_eq!(downmix(&[0.1, 0.2], 1, &mut out), 0);
        assert_eq!(out, [0.1, 0.2]);
    }

    #[test]
    fn test_every_rate_and_layout_gives_16k_mono_of_the_same_length() {
        for rate in [16_000, 44_100, 48_000] {
            for channels in [1, 2] {
                let mono = sine(rate, 440.0, 0.5, 1.5);
                let source = Synthetic::new(format(rate, channels), interleave(&mono, channels));
                let captured = record_all(source, Limits::default()).unwrap();
                assert_eq!(captured.samples.len(), 24_000, "{rate} Hz, {channels} ch");
                assert!(!captured.limit_reached);
                let middle = &captured.samples[1_600..captured.samples.len() - 1_600];
                assert!(
                    (rms(middle) - 0.5 / 2_f32.sqrt()).abs() < 0.01,
                    "{rate} Hz, {channels} ch"
                );
            }
        }
    }

    #[test]
    fn test_a_frame_split_across_blocks_is_kept_whole() {
        // Blocks of 3 samples cut stereo frames in half.
        let stereo: Vec<f32> = (0..2_000).flat_map(|i| [i as f32 * 1e-4, -1.0]).collect();
        let source = Synthetic::new(format(16_000, 2), stereo).blocks_of(3);
        let captured = record_all(source, Limits::default()).unwrap();
        let expected: Vec<f32> = (0..2_000).map(|i| (i as f32 * 1e-4 - 1.0) / 2.0).collect();
        assert_eq!(captured.samples, expected);
    }

    #[test]
    fn test_non_finite_samples_become_silence() {
        let mut samples = sine(16_000, 440.0, 0.5, 0.1);
        samples[10] = f32::NAN;
        samples[20] = f32::INFINITY;
        let source = Synthetic::new(format(16_000, 1), samples);
        let captured = record_all(source, Limits::default()).unwrap();
        assert_eq!(captured.replaced_samples, 2);
        assert_eq!((captured.samples[10], captured.samples[20]), (0.0, 0.0));
        assert!(captured.samples.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn test_the_limit_ends_the_recording_on_its_own() {
        let source = Synthetic::new(format(48_000, 1), sine(48_000, 440.0, 0.5, 3.0));
        let limits = Limits {
            max_duration: Duration::from_secs(1),
            ..Limits::default()
        };
        let captured = record_all(source, limits).unwrap();
        assert_eq!(captured.samples.len(), 16_000);
        assert!(captured.limit_reached);
    }

    #[test]
    fn test_a_full_queue_fails_the_recording() {
        // A queue of 5 ms, filled at once with 2 s of audio.
        let source = Synthetic::new(format(48_000, 1), sine(48_000, 440.0, 0.5, 2.0));
        let limits = Limits {
            queue: Duration::from_millis(5),
            ..Limits::default()
        };
        let err = record_all(source, limits).unwrap_err();
        assert!(matches!(err, CaptureError::Overrun), "{err:?}");
    }

    #[test]
    fn test_a_lost_device_fails_the_recording() {
        let source = Synthetic::new(
            format(48_000, 2),
            interleave(&sine(48_000, 440.0, 0.5, 1.0), 2),
        )
        .failing_after(10, || CaptureError::DeviceLost("unplugged".to_string()));
        let err = record_all(source, Limits::default()).unwrap_err();
        assert!(
            matches!(err, CaptureError::DeviceLost(ref m) if m == "unplugged"),
            "{err:?}"
        );
    }

    #[test]
    fn test_a_source_that_cannot_open_fails_the_start() {
        let err = Recorder::start(
            || Err::<Synthetic, _>(CaptureError::NoDevice),
            Limits::default(),
        )
        .err()
        .unwrap();
        assert!(matches!(err, CaptureError::NoDevice), "{err:?}");
        let err = Recorder::start(
            || Ok(Synthetic::new(format(16_000, 1), vec![0.0; 16]).refusing_to_start()),
            Limits::default(),
        )
        .err()
        .unwrap();
        assert!(matches!(err, CaptureError::Denied(_)), "{err:?}");
    }

    #[test]
    fn test_an_unusable_format_fails_the_start() {
        let err = Recorder::start(
            || Ok(Synthetic::new(format(0, 1), Vec::new())),
            Limits::default(),
        )
        .err()
        .unwrap();
        assert!(matches!(err, CaptureError::Unsupported(_)), "{err:?}");
    }

    #[test]
    fn test_cancel_closes_the_source_and_a_new_recording_can_start() {
        let live = Synthetic::new(format(48_000, 1), Vec::new()).endless();
        let open = live.open_flag();
        let recorder = Recorder::start(move || Ok(live), Limits::default()).unwrap();
        assert!(open.is_set());
        drop(recorder);
        assert!(
            !open.is_set(),
            "the source must be closed when the drop returns"
        );

        let again = Synthetic::new(format(48_000, 1), sine(48_000, 440.0, 0.5, 0.5));
        assert_eq!(
            record_all(again, Limits::default()).unwrap().samples.len(),
            8_000
        );
    }

    #[test]
    fn test_the_tail_is_heard_while_the_recording_goes_on() {
        let mono = sine(16_000, 440.0, 0.5, 2.0);
        let source = Synthetic::new(format(16_000, 1), mono.clone());
        let done = source.done();
        let recorder = Recorder::start(move || Ok(source), Limits::default()).unwrap();
        wait_for(|| done.is_set());
        let listener = recorder.listener();
        let tail = listener.tail(Duration::from_millis(500)).unwrap();
        assert_eq!(tail.samples, mono[mono.len() - 8_000..]);
        assert_eq!(tail.recorded, mono.len());
        assert!(tail.starts_midway());
        let whole = listener.tail(Duration::from_secs(8)).unwrap();
        assert_eq!(whole.samples, mono);
        assert!(!whole.starts_midway());
        // Nothing was taken from the recording, and it does not outlive it.
        assert_eq!(recorder.stop().unwrap().samples, mono);
        assert_eq!(listener.tail(Duration::from_secs(8)), None);
    }

    #[test]
    fn test_stop_closes_the_source() {
        let live = Synthetic::new(format(44_100, 2), Vec::new()).endless();
        let open = live.open_flag();
        let recorder = Recorder::start(move || Ok(live), Limits::default()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let captured = recorder.stop().unwrap();
        assert!(!open.is_set());
        // About 100 ms of silence, give or take the thread scheduling.
        assert!(
            (1_000..=8_000).contains(&captured.samples.len()),
            "{}",
            captured.samples.len()
        );
        assert!(captured.samples.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn test_queue_capacity_and_max_samples() {
        assert_eq!(
            queue_capacity(format(48_000, 2), Duration::from_secs(2)),
            192_000
        );
        assert_eq!(queue_capacity(format(48_000, 2), Duration::ZERO), 2);
        assert_eq!(max_samples(Duration::from_secs(120)), 1_920_000);
    }
}
