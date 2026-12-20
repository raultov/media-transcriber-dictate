//! Records from the microphone until the user stops it, telling them on
//! stderr while the microphone is open.

use std::io::BufRead as _;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use crate::audio::capture::{CaptureError, Captured, Limits, Recorder, Source};
use crate::audio::mic::Microphone;

/// How often the wait checks whether the recording ended on its own.
const TICK: Duration = Duration::from_millis(50);

/// When the recording stops, unless it reaches its limit first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// When the user presses Enter, or stdin closes.
    Enter,
    /// After exactly this long.
    After(Duration),
}

/// Records from the default input, or the one `device` names.
pub fn record(
    device: Option<String>,
    stop: Stop,
    limits: Limits,
) -> Result<Captured, CaptureError> {
    record_from(
        move || Microphone::open(device.as_deref()),
        stop,
        limits,
        enter_pressed,
    )
}

fn record_from<S, F>(
    open: F,
    stop: Stop,
    limits: Limits,
    enter: fn() -> Receiver<()>,
) -> Result<Captured, CaptureError>
where
    S: Source,
    F: FnOnce() -> Result<S, CaptureError> + Send + 'static,
{
    // A fixed duration is a limit the recording reaches on its own, so it
    // has exactly the frames asked for.
    let planned = match stop {
        Stop::After(duration) if duration <= limits.max_duration => Some(duration),
        _ => None,
    };
    let limits = Limits {
        max_duration: planned.unwrap_or(limits.max_duration),
        ..limits
    };
    let recorder = Recorder::start(open, limits)?;
    let format = recorder.format();
    eprintln!(
        "● Recording from '{}' ({} Hz, {} ch). {}.",
        recorder.name(),
        format.sample_rate,
        format.channels,
        match stop {
            Stop::Enter => "Press Enter to stop".to_string(),
            Stop::After(duration) => format!("Stopping after {} s", duration.as_secs_f64()),
        }
    );
    // The sender is kept until the wait ends, so only Enter stops it.
    let (_keep, never) = mpsc::channel();
    let stopped = match stop {
        Stop::Enter => enter(),
        Stop::After(_) => never,
    };
    wait(&recorder, &stopped);
    let mut captured = recorder.stop()?;
    // Reaching the duration the user asked for is not a cut.
    captured.limit_reached &= planned.is_none();
    eprintln!("■ Recorded {:.1} s.", captured.duration_secs());
    Ok(captured)
}

/// Waits until `stop` fires or closes, or the recording ends on its own.
fn wait(recorder: &Recorder, stop: &Receiver<()>) {
    loop {
        match stop.recv_timeout(TICK) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) if recorder.is_finished() => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Fires when a line, or the end, is read from stdin.
fn enter_pressed() -> Receiver<()> {
    let (pressed, receiver) = mpsc::channel();
    // Left blocked on stdin if the recording ends first; the process exits
    // soon after.
    std::thread::spawn(move || {
        let _ = std::io::stdin().lock().read_line(&mut String::new());
        let _ = pressed.send(());
    });
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::capture::Format;
    use crate::audio::synthetic::Synthetic;

    fn live() -> Synthetic {
        Synthetic::new(
            Format {
                sample_rate: 48_000,
                channels: 2,
            },
            Vec::new(),
        )
        .endless()
    }

    fn limits(max_secs: u64) -> Limits {
        Limits {
            max_duration: Duration::from_secs(max_secs),
            ..Limits::default()
        }
    }

    /// Enter pressed after 150 ms.
    fn enter_soon() -> Receiver<()> {
        let (pressed, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let _ = pressed.send(());
        });
        receiver
    }

    /// stdin closed: Enter can never be pressed.
    fn enter_closed() -> Receiver<()> {
        mpsc::channel().1
    }

    #[test]
    fn test_a_fixed_duration_gives_exactly_its_samples() {
        let source = live();
        let after = Stop::After(Duration::from_millis(300));
        let captured = record_from(move || Ok(source), after, limits(120), enter_closed).unwrap();
        assert_eq!(captured.samples.len(), 4_800);
        assert!(!captured.limit_reached);
    }

    #[test]
    fn test_a_duration_past_the_limit_is_cut_and_says_so() {
        let source = live();
        let after = Stop::After(Duration::from_secs(5));
        let captured = record_from(move || Ok(source), after, limits(1), enter_closed).unwrap();
        assert_eq!(captured.samples.len(), 16_000);
        assert!(captured.limit_reached);
    }

    #[test]
    fn test_enter_stops_the_recording() {
        let source = live();
        let open = source.open_flag();
        let captured =
            record_from(move || Ok(source), Stop::Enter, limits(120), enter_soon).unwrap();
        assert!(!open.is_set());
        // About 150 ms, give or take the thread scheduling.
        let len = captured.samples.len();
        assert!((1_600..=9_600).contains(&len), "{len}");
        assert!(!captured.limit_reached);
    }

    #[test]
    fn test_closed_stdin_stops_at_once() {
        let source = live();
        let captured =
            record_from(move || Ok(source), Stop::Enter, limits(120), enter_closed).unwrap();
        assert!(captured.samples.len() < 4_800, "{}", captured.samples.len());
    }

    /// Enter is never pressed and stdin stays open.
    fn enter_never() -> Receiver<()> {
        let (pressed, receiver) = mpsc::channel();
        std::mem::forget(pressed);
        receiver
    }

    #[test]
    fn test_a_failing_microphone_ends_the_wait_with_its_error() {
        let format = Format {
            sample_rate: 48_000,
            channels: 1,
        };
        let source = Synthetic::new(format, vec![0.0; 48_000])
            .failing_after(5, || CaptureError::DeviceLost("gone".to_string()));
        let err =
            record_from(move || Ok(source), Stop::Enter, limits(120), enter_never).unwrap_err();
        assert!(matches!(err, CaptureError::DeviceLost(_)), "{err:?}");
    }
}
