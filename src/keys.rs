//! How the user stops or cancels a recording: keys when stdin is a
//! terminal, a line when it is not.
//!
//! While the terminal is in raw mode, a termination signal (`SIGTERM`,
//! `SIGHUP`, `SIGINT`) cancels like Esc, so the terminal is restored on the
//! way out; at any other time it keeps its default action.

use std::io::{BufRead as _, IsTerminal as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal;

/// How often the key reader checks whether it should stop.
const POLL: Duration = Duration::from_millis(50);

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Keep the audio and transcribe it.
    Stop,
    /// Discard the audio.
    Cancel,
}

/// The user's commands, from wherever they come.
pub struct Keys {
    commands: Receiver<Command>,
    /// Keeps the channel open when nothing sends on it.
    _idle: Option<Sender<Command>>,
    /// Restores the terminal when dropped.
    raw: Option<RawTerminal>,
}

impl Keys {
    /// Keys in the terminal when stdin is one: Enter stops, Esc and Ctrl+C
    /// cancel. Otherwise, when `lines` is true, a line or the end of stdin
    /// stops; when it is false, stdin is not read, and only the recording's
    /// own end stops it.
    pub fn from_stdin(lines: bool) -> Self {
        if std::io::stdin().is_terminal()
            && let Some(keys) = Self::terminal()
        {
            return keys;
        }
        if lines { Self::lines() } else { Self::none() }
    }

    /// Nothing ever arrives.
    pub fn none() -> Self {
        let (idle, commands) = mpsc::channel();
        Self {
            commands,
            _idle: Some(idle),
            raw: None,
        }
    }

    /// Commands from `commands`, for tests.
    #[cfg(test)]
    pub fn channel(commands: Receiver<Command>) -> Self {
        Self {
            commands,
            _idle: None,
            raw: None,
        }
    }

    /// Whether the keys come from the terminal, so Esc can cancel.
    pub fn interactive(&self) -> bool {
        self.raw.is_some()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<Command, RecvTimeoutError> {
        self.commands.recv_timeout(timeout)
    }

    /// `None` when the terminal cannot be put in raw mode.
    fn terminal() -> Option<Self> {
        signals::catch();
        if terminal::enable_raw_mode().is_err() {
            signals::release();
            return None;
        }
        let (sender, commands) = mpsc::channel();
        let done = Arc::new(AtomicBool::new(false));
        let reader = {
            let done = Arc::clone(&done);
            std::thread::spawn(move || read_keys(&sender, &done))
        };
        Some(Self {
            commands,
            _idle: None,
            raw: Some(RawTerminal {
                done,
                reader: Some(reader),
            }),
        })
    }

    fn lines() -> Self {
        let (sender, commands) = mpsc::channel();
        // Left blocked on stdin if the recording ends first; the process
        // exits soon after.
        std::thread::spawn(move || {
            let _ = std::io::stdin().lock().read_line(&mut String::new());
            let _ = sender.send(Command::Stop);
        });
        Self {
            commands,
            _idle: None,
            raw: None,
        }
    }
}

/// The terminal in raw mode, with a thread reading its keys. Dropping it
/// stops the thread and restores the terminal, also when unwinding from a
/// panic.
struct RawTerminal {
    done: Arc<AtomicBool>,
    reader: Option<JoinHandle<()>>,
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        let _ = terminal::disable_raw_mode();
        signals::release();
    }
}

/// Sends the first command the keys or a termination signal give, then
/// returns; also returns when `done` is set or the terminal fails.
fn read_keys(sender: &Sender<Command>, done: &AtomicBool) {
    while !done.load(Ordering::SeqCst) {
        if signals::received() {
            let _ = sender.send(Command::Cancel);
            return;
        }
        match event::poll(POLL) {
            Ok(false) => {}
            Ok(true) => {
                if let Ok(Event::Key(key)) = event::read()
                    && let Some(command) = command_for(&key)
                {
                    let _ = sender.send(command);
                    return;
                }
            }
            Err(_) => return,
        }
    }
}

/// The command a key gives, if any. Raw mode delivers Ctrl+C as a key
/// rather than a signal, so it cancels like Esc.
fn command_for(key: &KeyEvent) -> Option<Command> {
    if key.kind != KeyEventKind::Press {
        return None;
    }
    match key.code {
        KeyCode::Enter => Some(Command::Stop),
        KeyCode::Esc => Some(Command::Cancel),
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Command::Cancel)
        }
        _ => None,
    }
}

/// Termination signals turned into a flag while the terminal is raw.
#[cfg(unix)]
mod signals {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, OnceLock};

    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

    struct Flags {
        /// The signals take their default action, as when nothing catches
        /// them.
        default: Arc<AtomicBool>,
        received: Arc<AtomicBool>,
    }

    /// Registered once: signal-hook cannot give a signal its default
    /// action back, so the default is emulated whenever `default` is set.
    fn flags() -> Option<&'static Flags> {
        static FLAGS: OnceLock<Option<Flags>> = OnceLock::new();
        FLAGS
            .get_or_init(|| {
                let flags = Flags {
                    default: Arc::new(AtomicBool::new(true)),
                    received: Arc::new(AtomicBool::new(false)),
                };
                for signal in [SIGTERM, SIGHUP, SIGINT] {
                    // The default goes first, so it runs before the flag.
                    signal_hook::flag::register_conditional_default(
                        signal,
                        Arc::clone(&flags.default),
                    )
                    .ok()?;
                    signal_hook::flag::register(signal, Arc::clone(&flags.received)).ok()?;
                }
                Some(flags)
            })
            .as_ref()
    }

    /// Until [`release`], the signals only set the flag.
    pub fn catch() {
        if let Some(flags) = flags() {
            flags.received.store(false, Ordering::SeqCst);
            flags.default.store(false, Ordering::SeqCst);
        }
    }

    pub fn received() -> bool {
        flags().is_some_and(|flags| flags.received.load(Ordering::SeqCst))
    }

    /// The signals take their default action again.
    pub fn release() {
        if let Some(flags) = flags() {
            flags.default.store(true, Ordering::SeqCst);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn test_a_caught_signal_only_sets_the_flag() {
            catch();
            assert!(!received());
            signal_hook::low_level::raise(SIGTERM).unwrap();
            assert!(received(), "the process is still alive and saw the signal");
            release();
            catch();
            assert!(!received(), "each raw session starts clean");
            release();
        }
    }
}

/// Windows has no termination signals to catch: closing the console ends
/// the process with it.
#[cfg(not(unix))]
mod signals {
    pub fn catch() {}

    pub fn received() -> bool {
        false
    }

    pub fn release() {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyEventState;

    fn key(code: KeyCode, modifiers: KeyModifiers, kind: KeyEventKind) -> KeyEvent {
        KeyEvent {
            code,
            modifiers,
            kind,
            state: KeyEventState::NONE,
        }
    }

    fn press(code: KeyCode) -> KeyEvent {
        key(code, KeyModifiers::NONE, KeyEventKind::Press)
    }

    #[test]
    fn test_enter_stops_and_esc_or_ctrl_c_cancel() {
        assert_eq!(command_for(&press(KeyCode::Enter)), Some(Command::Stop));
        assert_eq!(command_for(&press(KeyCode::Esc)), Some(Command::Cancel));
        let ctrl_c = key(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL,
            KeyEventKind::Press,
        );
        assert_eq!(command_for(&ctrl_c), Some(Command::Cancel));
    }

    #[test]
    fn test_other_keys_and_releases_do_nothing() {
        assert_eq!(command_for(&press(KeyCode::Char('c'))), None);
        assert_eq!(command_for(&press(KeyCode::Char(' '))), None);
        assert_eq!(command_for(&press(KeyCode::Backspace)), None);
        // Windows reports releases too: only the press counts.
        let release = key(KeyCode::Enter, KeyModifiers::NONE, KeyEventKind::Release);
        assert_eq!(command_for(&release), None);
    }

    #[test]
    fn test_none_never_fires_and_stays_open() {
        let keys = Keys::none();
        assert!(!keys.interactive());
        assert_eq!(
            keys.recv_timeout(Duration::from_millis(10)),
            Err(RecvTimeoutError::Timeout)
        );
    }
}
