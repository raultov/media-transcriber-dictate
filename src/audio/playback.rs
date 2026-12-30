//! A recording heard as if it were being said, to repeat a dictation with the
//! same words.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use media_transcriber_core::SAMPLE_RATE;

use super::capture::{CaptureError, Format, Producer, Source};

/// How often the audio catches up with the clock.
const TICK: Duration = Duration::from_millis(5);

/// Delivers 16 kHz mono samples as fast as they were said, and then silence,
/// as a microphone does when nobody speaks.
pub struct Playback {
    name: String,
    samples: Arc<[f32]>,
    stop: Arc<AtomicBool>,
    player: Option<JoinHandle<()>>,
}

impl Playback {
    pub fn new(name: String, samples: Arc<[f32]>) -> Self {
        Self {
            name,
            samples,
            stop: Arc::default(),
            player: None,
        }
    }
}

impl Source for Playback {
    fn format(&self) -> Format {
        Format {
            sample_rate: SAMPLE_RATE,
            channels: 1,
        }
    }

    fn name(&self) -> String {
        self.name.clone()
    }

    fn start(&mut self, mut producer: Producer) -> Result<(), CaptureError> {
        let (samples, stop) = (Arc::clone(&self.samples), Arc::clone(&self.stop));
        let per_second = f64::from(SAMPLE_RATE);
        self.player = Some(std::thread::spawn(move || {
            play(&samples, per_second, &mut producer, &stop);
        }));
        Ok(())
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(player) = self.player.take() {
            let _ = player.join();
        }
    }
}

/// Delivers `samples` and then silence until `stop`, as many as the clock says
/// rather than after each sleep, which takes longer on a busy machine. When
/// stopped, it first delivers what was due up to then.
pub(super) fn play(samples: &[f32], per_second: f64, producer: &mut Producer, stop: &AtomicBool) {
    let started = Instant::now();
    let mut delivered = 0;
    loop {
        let due = (started.elapsed().as_secs_f64() * per_second) as usize;
        let said = &samples[delivered.min(samples.len())..due.min(samples.len())];
        producer.push(said.iter().copied());
        producer.push(std::iter::repeat_n(0.0, due - delivered - said.len()));
        delivered = due;
        if stop.load(Ordering::SeqCst) {
            return;
        }
        std::thread::sleep(TICK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::capture::{Limits, Recorder};

    #[test]
    fn test_a_recording_is_heard_at_its_speed_and_then_there_is_silence() {
        let said: Arc<[f32]> = (1..=1_600).map(|i| i as f32 / 1_600.0).collect();
        let source = Playback::new("clip.wav".to_string(), Arc::clone(&said));
        let started = Instant::now();
        let recorder = Recorder::start(move || Ok(source), Limits::default()).unwrap();
        assert_eq!(recorder.name(), "clip.wav");
        std::thread::sleep(Duration::from_millis(250));
        let captured = recorder.stop().unwrap();
        let passed = started.elapsed();

        assert_eq!(captured.samples[..said.len()], *said);
        assert!(captured.samples[said.len()..].iter().all(|s| *s == 0.0));
        let secs = captured.duration_secs();
        assert!((0.2..=passed.as_secs_f64()).contains(&secs), "{secs} s");
    }
}
