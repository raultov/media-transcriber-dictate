//! The words shown while the user speaks: when to listen again, and what is
//! worth showing.
//!
//! It is all optional. A preview never delays the text that counts: it is
//! given up when the recording ends, it rests twice as long as it works, and
//! a machine too slow for it stops trying. With a model that is too large for
//! the CPU there are none ([`crate::transcribe::Prepared::affords_preview`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::error::DictateError;

/// How much of the recording a preview hears: its end.
pub const HEARS: Duration = Duration::from_secs(8);
/// Speech enough to show, though its language is in doubt. With less, half of
/// what comes out then is in another one, and it is clear in 9 of 10 cases.
const CLEAR_SECS: f64 = 3.0;
/// Speech enough to stop detecting its language, which may take half of the
/// time and cannot be given up half way.
const SETTLED_SECS: f64 = 2.0;
/// Before the first preview. Sooner, there is too little speech to show, and
/// the next preview comes later for it.
const FIRST: Duration = Duration::from_millis(1_500);
/// The least time between two previews.
const REST: Duration = Duration::from_millis(500);
/// A preview that takes longer comes too late to be of use.
const TOO_SLOW: Duration = Duration::from_millis(1_500);

/// Whether this machine is fast enough, learnt from each preview.
#[derive(Debug, Default)]
pub struct Pace {
    /// Previews in a row that took too long.
    slow: u8,
}

impl Pace {
    /// A new dictation. A machine that was too slow gets one more try: it may
    /// have been busy.
    pub fn restart(&mut self) {
        self.slow = self.slow.min(1);
    }

    /// How long to rest after a preview that took `took`; `None` for good.
    fn rest(&mut self, took: Duration) -> Option<Duration> {
        self.slow = if took > TOO_SLOW { self.slow + 1 } else { 0 };
        (self.slow < 2).then(|| REST.max(took * 2))
    }
}

/// What a preview heard.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Heard {
    /// Empty when there was no speech.
    pub text: String,
    pub language: Option<String>,
    /// Whether the language is beyond doubt.
    pub certain: bool,
    /// Seconds of speech it was made from.
    pub speech_secs: f64,
}

/// The previews of one recording. Dropping it gives up the one being made.
#[derive(Debug)]
pub struct Live {
    cancel: Arc<AtomicBool>,
    /// When to listen again; `None` while a preview is being made, and once
    /// there will be no more.
    next: Option<Instant>,
    /// The language, once it is beyond doubt.
    language: Option<String>,
    /// The text last shown.
    shown: String,
}

/// What a preview needs to know.
pub struct Look {
    /// Set when it is no longer wanted.
    pub cancel: Arc<AtomicBool>,
    /// The language, when there is no need to detect it.
    pub language: Option<String>,
}

impl Live {
    pub fn new(now: Instant) -> Self {
        Self {
            cancel: Arc::default(),
            next: Some(now + FIRST),
            language: None,
            shown: String::new(),
        }
    }

    /// The preview to make now, if it is time for one. The next one waits
    /// until [`Live::heard`].
    pub fn due(&mut self, now: Instant) -> Option<Look> {
        self.next.take_if(|next| now >= *next)?;
        Some(Look {
            cancel: Arc::clone(&self.cancel),
            language: self.language.clone(),
        })
    }

    /// A preview ended after `took`. Returns what to show, when it is new.
    /// One that fails is the last: the transcription will say why.
    pub fn heard(
        &mut self,
        preview: Result<Option<Heard>, DictateError>,
        took: Duration,
        pace: &mut Pace,
        now: Instant,
    ) -> Option<Heard> {
        let heard = preview.ok()?;
        self.next = pace.rest(took).map(|rest| now + rest);
        let heard = heard?;
        if heard.certain && heard.speech_secs >= SETTLED_SECS {
            self.language.clone_from(&heard.language);
        }
        let clear = heard.certain || heard.speech_secs >= CLEAR_SECS;
        if !clear || heard.text.is_empty() || heard.text == self.shown {
            return None;
        }
        self.shown.clone_from(&heard.text);
        Some(heard)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// `text` without its first word when the audio starts in the middle of the
/// recording, and so perhaps in the middle of that word.
pub fn from_a_whole_word(text: String, starts_midway: bool) -> String {
    match text.split_once(' ') {
        Some((_, rest)) if starts_midway => {
            format!("…{}", rest.trim_start_matches([' ', '.', '…', ',']))
        }
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUICK: Duration = Duration::from_millis(400);
    const SLOW: Duration = Duration::from_secs(2);

    fn heard(text: &str, certain: bool, speech_secs: f64) -> Heard {
        Heard {
            text: text.to_string(),
            language: Some("es".to_string()),
            certain,
            speech_secs,
        }
    }

    /// What is shown of `heard`, by a preview that took `took`.
    fn show(live: &mut Live, pace: &mut Pace, heard: Heard, took: Duration) -> Option<String> {
        live.heard(Ok(Some(heard)), took, pace, Instant::now())
            .map(|heard| heard.text)
    }

    #[test]
    fn test_one_preview_at_a_time_with_a_rest_in_between() {
        let (start, mut pace) = (Instant::now(), Pace::default());
        let mut live = Live::new(start);
        assert!(live.due(start).is_none(), "nothing has been said yet");
        let now = start + FIRST;
        assert!(live.due(now).is_some());
        assert!(live.due(now + SLOW).is_none(), "one is being made");
        assert_eq!(live.heard(Ok(None), QUICK, &mut pace, now), None);
        assert!(live.due(now + QUICK).is_none(), "it rests");
        assert!(live.due(now + QUICK * 2).is_some());
        // However quick it is, it does not listen all the time.
        live.heard(Ok(None), Duration::from_millis(10), &mut pace, now);
        assert!(live.due(now + REST / 2).is_none());
        assert!(live.due(now + REST).is_some());
    }

    #[test]
    fn test_a_slow_machine_gets_two_tries_and_then_one_per_dictation() {
        let (now, mut pace) = (Instant::now(), Pace::default());
        let later = now + Duration::from_secs(3_600);
        let mut live = Live::new(now);
        live.heard(Ok(None), SLOW, &mut pace, now);
        assert!(live.due(later).is_some());
        live.heard(Ok(None), SLOW, &mut pace, now);
        assert!(live.due(later).is_none());

        pace.restart();
        let mut live = Live::new(now);
        assert!(live.due(later).is_some());
        live.heard(Ok(None), SLOW, &mut pace, now);
        assert!(live.due(later).is_none());

        // It was busy, and no longer is.
        pace.restart();
        let mut live = Live::new(now);
        for took in [QUICK, SLOW, QUICK, SLOW] {
            live.heard(Ok(None), took, &mut pace, now);
            assert!(live.due(later).is_some());
        }
    }

    #[test]
    fn test_a_failed_preview_is_the_last() {
        let (now, mut pace) = (Instant::now(), Pace::default());
        let mut live = Live::new(now);
        assert!(live.due(now + FIRST).is_some());
        let failure = Err(DictateError::ModelMissing("gone".into()));
        assert_eq!(live.heard(failure, QUICK, &mut pace, now), None);
        assert!(live.due(now + Duration::from_secs(3_600)).is_none());
    }

    #[test]
    fn test_only_new_and_clear_words_are_shown() {
        let mut pace = Pace::default();
        let mut live = Live::new(Instant::now());
        let mut shown = |heard| show(&mut live, &mut pace, heard, QUICK);
        assert_eq!(shown(heard("لعنوا", false, 0.8)), None);
        assert_eq!(shown(heard("", true, 0.0)), None);
        assert_eq!(shown(heard("Revisa", true, 0.8)).as_deref(), Some("Revisa"));
        assert_eq!(shown(heard("Revisa", true, 1.2)), None);
        assert_eq!(shown(heard("Review the", false, 2.9)), None);
        let more = heard("Revisa el código", false, 3.0);
        assert_eq!(shown(more).as_deref(), Some("Revisa el código"));
    }

    #[test]
    fn test_the_language_is_settled_once_there_is_enough_speech() {
        let (now, mut pace) = (Instant::now(), Pace::default());
        let mut live = Live::new(now);
        for (certain, speech_secs, language) in [
            (true, 1.0, None),
            (false, 5.0, None),
            (true, 2.0, Some("es")),
        ] {
            show(
                &mut live,
                &mut pace,
                heard("Revisa", certain, speech_secs),
                QUICK,
            );
            let look = live.due(now + SLOW * 10).unwrap();
            assert_eq!(look.language.as_deref(), language, "{speech_secs} s");
        }
    }

    #[test]
    fn test_dropping_the_previews_gives_up_the_one_being_made() {
        let now = Instant::now();
        let mut live = Live::new(now);
        let look = live.due(now + FIRST).unwrap();
        assert!(!look.cancel.load(Ordering::Relaxed));
        drop(live);
        assert!(look.cancel.load(Ordering::Relaxed));
    }

    #[test]
    fn test_a_word_cut_in_half_is_left_out() {
        let cut = |text: &str, midway| from_a_whole_word(text.to_string(), midway);
        assert_eq!(cut("nción de completar", true), "…de completar");
        assert_eq!(cut("… выслеживают добычу", true), "…выслеживают добычу");
        assert_eq!(cut("tarde ... pero llega", true), "…pero llega");
        assert_eq!(cut("La ONU tiene", false), "La ONU tiene");
        assert_eq!(cut("中文没有空格", true), "中文没有空格");
        assert_eq!(cut("", true), "");
    }
}
