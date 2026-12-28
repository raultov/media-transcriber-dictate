//! Records from the microphone until the user stops or cancels it, telling
//! them on stderr while the microphone is open.

use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use crate::audio::capture::{CaptureError, Captured, Limits, Recorder, Source};
use crate::audio::mic::Microphone;
use crate::keys::{Command, Keys};

/// How often the wait checks whether the recording ended on its own.
const TICK: Duration = Duration::from_millis(50);

/// Less audio than this missing is no reason to doubt the text: it is what a
/// skipped block or two take.
const NOTICEABLE: Duration = Duration::from_millis(500);

/// The longest recording by default, in seconds.
pub const DEFAULT_MAX_SECONDS: u64 = 120;
/// The longest recording that can be asked for, in seconds.
pub const MAX_SECONDS: u64 = 600;

/// When the recording stops, unless it reaches its limit first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// When the user presses Enter, or stdin closes.
    Enter,
    /// After exactly this long, or sooner on Enter in a terminal.
    After(Duration),
}

/// How a recording ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Recording {
    Done(Captured),
    /// The user cancelled: the audio was discarded.
    Cancelled,
}

/// Records from the default input, or the one `device` names.
pub fn record(
    device: Option<String>,
    stop: Stop,
    limits: Limits,
) -> Result<Recording, CaptureError> {
    record_from(
        move || Microphone::open(device.as_deref()),
        stop,
        limits,
        || Keys::from_stdin(stop == Stop::Enter),
    )
}

/// Records from the source `open` gives, with the user's commands from the
/// keys `keys` gives once the source is open.
pub fn record_from<S, F>(
    open: F,
    stop: Stop,
    limits: Limits,
    keys: impl FnOnce() -> Keys,
) -> Result<Recording, CaptureError>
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
    let keys = keys();
    let format = recorder.format();
    // In raw mode a line feed does not return the cursor to the start.
    let end = if keys.interactive() { "\r\n" } else { "\n" };
    eprint!(
        "● Recording from '{}' ({} Hz, {} ch). {}.{end}",
        recorder.name(),
        format.sample_rate,
        format.channels,
        hint(stop, keys.interactive())
    );
    let command = wait(&recorder, &keys);
    // Restores the terminal before anything else is written.
    drop(keys);
    if command == Command::Cancel {
        drop(recorder);
        eprintln!("✕ Cancelled: nothing was kept.");
        return Ok(Recording::Cancelled);
    }
    let mut captured = recorder.stop()?;
    // Reaching the duration the user asked for is not a cut.
    captured.limit_reached &= planned.is_none();
    eprintln!("■ Recorded {:.1} s.", captured.duration_secs());
    Ok(Recording::Done(captured))
}

/// What ends the recording, for the status line.
fn hint(stop: Stop, interactive: bool) -> String {
    match (stop, interactive) {
        (Stop::Enter, true) => "Enter stops, Esc cancels".to_string(),
        (Stop::Enter, false) => "Enter stops".to_string(),
        (Stop::After(duration), true) => format!(
            "Stopping after {} s; Enter stops sooner, Esc cancels",
            duration.as_secs_f64()
        ),
        (Stop::After(duration), false) => {
            format!("Stopping after {} s", duration.as_secs_f64())
        }
    }
}

/// Waits for the user's command, or for the recording to end on its own,
/// which counts as a stop.
fn wait(recorder: &Recorder, keys: &Keys) -> Command {
    loop {
        match keys.recv_timeout(TICK) {
            Ok(command) => return command,
            Err(RecvTimeoutError::Disconnected) => return Command::Stop,
            Err(RecvTimeoutError::Timeout) if recorder.is_finished() => return Command::Stop,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// What the user must know about the recording before using the text.
pub fn capture_warnings(captured: &Captured, max_seconds: u64) -> Vec<String> {
    let mut warnings = Vec::new();
    if let Some(why) = &captured.interrupted {
        warnings.push(format!("{why}. This is what was heard until then"));
    }
    if captured.missing >= NOTICEABLE {
        warnings.push(format!(
            "{:.1} s of audio were lost while recording: check the text",
            captured.missing.as_secs_f64()
        ));
    }
    if captured.limit_reached {
        warnings.push(format!(
            "The recording reached its {max_seconds} s limit and stopped there"
        ));
    }
    if captured.replaced_samples > 0 {
        warnings.push(format!(
            "{} invalid samples from the microphone were replaced by silence",
            captured.replaced_samples
        ));
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::capture::Format;
    use crate::audio::synthetic::Synthetic;
    use std::sync::mpsc;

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

    /// `command` arrives after 150 ms.
    fn soon(command: Command) -> Keys {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let _ = sender.send(command);
        });
        Keys::channel(receiver)
    }

    /// stdin closed: nothing can arrive any more.
    fn closed() -> Keys {
        Keys::channel(mpsc::channel().1)
    }

    fn done(recording: Recording) -> Captured {
        match recording {
            Recording::Done(captured) => captured,
            Recording::Cancelled => panic!("the recording was cancelled"),
        }
    }

    #[test]
    fn test_a_fixed_duration_gives_exactly_its_samples() {
        let source = live();
        let after = Stop::After(Duration::from_millis(300));
        let recording = record_from(move || Ok(source), after, limits(120), Keys::none).unwrap();
        let captured = done(recording);
        assert_eq!(captured.samples.len(), 4_800);
        assert!(!captured.limit_reached);
    }

    #[test]
    fn test_a_duration_past_the_limit_is_cut_and_says_so() {
        let source = live();
        let after = Stop::After(Duration::from_secs(5));
        let recording = record_from(move || Ok(source), after, limits(1), Keys::none).unwrap();
        let captured = done(recording);
        assert_eq!(captured.samples.len(), 16_000);
        assert!(captured.limit_reached);
    }

    #[test]
    fn test_enter_stops_the_recording() {
        let source = live();
        let open = source.open_flag();
        let recording = record_from(
            move || Ok(source),
            Stop::Enter,
            limits(120),
            || soon(Command::Stop),
        )
        .unwrap();
        assert!(!open.is_set());
        let captured = done(recording);
        // About 150 ms, give or take the thread scheduling.
        let len = captured.samples.len();
        assert!((1_600..=9_600).contains(&len), "{len}");
        assert!(!captured.limit_reached);
    }

    #[test]
    fn test_esc_cancels_and_closes_the_microphone() {
        let source = live();
        let open = source.open_flag();
        let recording = record_from(
            move || Ok(source),
            Stop::Enter,
            limits(120),
            || soon(Command::Cancel),
        )
        .unwrap();
        assert_eq!(recording, Recording::Cancelled);
        assert!(!open.is_set());
    }

    #[test]
    fn test_enter_stops_a_fixed_duration_sooner() {
        let source = live();
        let after = Stop::After(Duration::from_secs(30));
        let recording = record_from(
            move || Ok(source),
            after,
            limits(120),
            || soon(Command::Stop),
        )
        .unwrap();
        assert!(done(recording).samples.len() < 16_000);
    }

    #[test]
    fn test_closed_stdin_stops_at_once() {
        let source = live();
        let recording = record_from(move || Ok(source), Stop::Enter, limits(120), closed).unwrap();
        let captured = done(recording);
        assert!(captured.samples.len() < 4_800, "{}", captured.samples.len());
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
            record_from(move || Ok(source), Stop::Enter, limits(120), Keys::none).unwrap_err();
        assert!(matches!(err, CaptureError::DeviceLost(_)), "{err:?}");
    }

    #[test]
    fn test_capture_warnings() {
        let mut captured = Captured {
            samples: vec![0.0; 16],
            limit_reached: false,
            replaced_samples: 0,
            missing: Duration::from_millis(200),
            interrupted: None,
        };
        assert!(capture_warnings(&captured, 120).is_empty());
        captured.interrupted = Some("The microphone was disconnected".to_string());
        captured.missing = Duration::from_millis(1_240);
        assert_eq!(
            capture_warnings(&captured, 120),
            [
                "The microphone was disconnected. This is what was heard until then",
                "1.2 s of audio were lost while recording: check the text"
            ]
        );
        captured.interrupted = None;
        captured.missing = Duration::ZERO;
        captured.limit_reached = true;
        captured.replaced_samples = 3;
        assert_eq!(
            capture_warnings(&captured, 120),
            [
                "The recording reached its 120 s limit and stopped there",
                "3 invalid samples from the microphone were replaced by silence"
            ]
        );
    }

    #[test]
    fn test_the_hint_says_how_to_stop() {
        let ten = Stop::After(Duration::from_secs(10));
        assert_eq!(hint(Stop::Enter, true), "Enter stops, Esc cancels");
        assert_eq!(hint(Stop::Enter, false), "Enter stops");
        assert_eq!(hint(ten, false), "Stopping after 10 s");
        assert!(hint(ten, true).contains("Esc cancels"));
    }
}
