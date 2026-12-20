//! A test signal behind the [`Source`] interface, so the capture pipeline is
//! tested without a microphone.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::capture::{CaptureError, Format, Producer, Source};

/// Delivery speed relative to real time: fast tests, while the queue still
/// drains between blocks as it does with a microphone.
const SPEEDUP: f64 = 10.0;
/// Frames per block, as a sound card delivers about every 10 ms at 48 kHz.
const BLOCK_FRAMES: usize = 480;
/// How often an endless source catches up with the clock.
const ENDLESS_TICK: Duration = Duration::from_millis(5);

/// After how many blocks the source fails, and with what.
type Failure = (usize, fn() -> CaptureError);

/// A flag shared with the source.
#[derive(Clone, Default)]
pub struct Flag(Arc<AtomicBool>);

impl Flag {
    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    fn set(&self, value: bool) {
        self.0.store(value, Ordering::SeqCst);
    }
}

/// Delivers a fixed signal, interleaved, in blocks paced like a device.
pub struct Synthetic {
    feed: Feed,
    refuse_start: bool,
    open: Flag,
    feeder: Option<JoinHandle<()>>,
}

/// What the feeder thread delivers, and how.
#[derive(Clone)]
struct Feed {
    format: Format,
    samples: Arc<Vec<f32>>,
    block_samples: usize,
    fail_after: Option<Failure>,
    endless: bool,
    done: Flag,
    stop: Flag,
}

impl Synthetic {
    pub fn new(format: Format, samples: Vec<f32>) -> Self {
        Self {
            feed: Feed {
                format,
                samples: Arc::new(samples),
                block_samples: BLOCK_FRAMES * usize::from(format.channels.max(1)),
                fail_after: None,
                endless: false,
                done: Flag::default(),
                stop: Flag::default(),
            },
            refuse_start: false,
            open: Flag::default(),
            feeder: None,
        }
    }

    /// Blocks of `samples` samples, which need not be whole frames.
    pub fn blocks_of(mut self, samples: usize) -> Self {
        self.feed.block_samples = samples.max(1);
        self
    }

    /// Reports `error` after `blocks` blocks and delivers nothing more.
    pub fn failing_after(mut self, blocks: usize, error: fn() -> CaptureError) -> Self {
        self.feed.fail_after = Some((blocks, error));
        self
    }

    /// Fails to start, as a microphone the system denies access to.
    pub fn refusing_to_start(mut self) -> Self {
        self.refuse_start = true;
        self
    }

    /// After the signal, keeps delivering silence until it is dropped, as
    /// many frames as the clock says, like a microphone.
    pub fn endless(mut self) -> Self {
        self.feed.endless = true;
        self
    }

    /// Set once the whole signal has been delivered.
    pub fn done(&self) -> Flag {
        self.feed.done.clone()
    }

    /// Set while the source is started and not dropped.
    pub fn open_flag(&self) -> Flag {
        self.open.clone()
    }
}

impl Feed {
    /// How long `samples` interleaved samples take to deliver, at
    /// [`SPEEDUP`] times real time.
    fn pace(&self, samples: usize) -> Duration {
        let frames = samples as f64 / f64::from(self.format.channels.max(1));
        Duration::from_secs_f64(frames / f64::from(self.format.sample_rate.max(1)) / SPEEDUP)
    }

    fn run(&self, mut producer: Producer) {
        let errors = producer.errors();
        for (i, block) in self.samples.chunks(self.block_samples).enumerate() {
            if self.stop.is_set() {
                return;
            }
            if let Some((after, error)) = self.fail_after
                && i == after
            {
                errors.report(error());
                return;
            }
            producer.push(block.iter().copied());
            std::thread::sleep(self.pace(block.len()));
        }
        self.done.set(true);
        if self.endless {
            self.run_endless(&mut producer);
        }
    }

    /// Silence in real time, paced by the clock rather than by sleeps,
    /// which overshoot on a busy machine. When stopped, it first delivers
    /// what was due up to then.
    fn run_endless(&self, producer: &mut Producer) {
        let channels = usize::from(self.format.channels.max(1));
        let rate = f64::from(self.format.sample_rate.max(1));
        let started = Instant::now();
        let mut delivered = 0;
        loop {
            let due = (started.elapsed().as_secs_f64() * rate) as usize;
            let frames = due.saturating_sub(delivered);
            producer.push(std::iter::repeat_n(0.0, frames * channels));
            delivered += frames;
            if self.stop.is_set() {
                return;
            }
            std::thread::sleep(ENDLESS_TICK);
        }
    }
}

impl Source for Synthetic {
    fn format(&self) -> Format {
        self.feed.format
    }

    fn name(&self) -> String {
        "test signal".to_string()
    }

    fn start(&mut self, producer: Producer) -> Result<(), CaptureError> {
        if self.refuse_start {
            return Err(CaptureError::Denied("refused by the test".to_string()));
        }
        let feed = self.feed.clone();
        self.open.set(true);
        self.feeder = Some(std::thread::spawn(move || feed.run(producer)));
        Ok(())
    }
}

impl Drop for Synthetic {
    fn drop(&mut self) {
        self.feed.stop.set(true);
        if let Some(feeder) = self.feeder.take() {
            let _ = feeder.join();
        }
        self.open.set(false);
    }
}
