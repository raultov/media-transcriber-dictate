//! The words shown while the user speaks: when to listen again, and what is
//! worth showing.
//!
//! It is all optional. A preview never delays the text that counts: it is
//! given up when the recording ends, it leaves the machine time to rest, and
//! one too slow for it stops trying. With a model that is too large for the
//! CPU there are none ([`crate::transcribe::Prepared::affords_preview`]).
//!
//! A preview hears the recording from the beginning, because the more it
//! hears the better it understands, and the better it tells the language: an
//! accent is often taken for the mother tongue at first. When that gets too
//! long, or too slow, the words up to a pause are left as they are, and the
//! next ones hear the recording from there, in the same language. On a slow
//! machine that comes so soon that it may be the wrong one. So it waits while
//! the language is in doubt, and if what comes after seems to be in another,
//! all of it is heard once more.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use media_transcriber_core::SAMPLE_RATE;

use super::words::{self, Steady};
use crate::error::DictateError;

/// Audio that is time to leave behind: Whisper takes in 30 s at once.
const LONG: usize = 25 * SAMPLE_RATE as usize;
/// And with no pause to do it at, it is done all the same.
const TOO_LONG: usize = 28 * SAMPLE_RATE as usize;
/// The least audio to leave behind: with less, the words are worse.
const ENOUGH: usize = 4 * SAMPLE_RATE as usize;
/// The least after the words left behind to tell that it is another language.
const TELLING: usize = 3 * SAMPLE_RATE as usize;
/// A preview that takes longer than this hears too much for this machine. Less
/// would show the words sooner, and worse: `small` on 8 cores gets 8 % wrong
/// with 500 ms and 6 % with this.
const SLOW: Duration = Duration::from_millis(750);
/// The same while the language is in doubt, as it is with a foreign accent:
/// the more it hears, the better it tells it.
const SLOW_IN_DOUBT: Duration = Duration::from_millis(1_100);
/// Speech enough to show, though its language is in doubt. With less, half of
/// what comes out then is in another one, and it is clear in 9 of 10 cases.
const CLEAR_SECS: f64 = 3.0;
/// Before the first preview. Sooner, there is too little speech to show, and
/// the next preview comes later for it.
const FIRST: Duration = Duration::from_secs(1);
/// The least time between two previews.
const REST: Duration = Duration::from_millis(250);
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
    /// The CPU has the rest of the user's programs to attend to.
    fn rest(&mut self, took: Duration, on_gpu: bool) -> Option<Duration> {
        self.slow = if took > TOO_SLOW { self.slow + 1 } else { 0 };
        let rest = if on_gpu { took } else { took * 2 };
        (self.slow < 2).then(|| REST.max(rest))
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
    /// Where that speech is in the audio, in samples.
    pub speech: Vec<Range<usize>>,
    /// How much audio there was, in samples.
    pub samples: usize,
    /// Whether it was the GPU that worked.
    pub on_gpu: bool,
}

impl Heard {
    /// Whether it made nothing of what was said, which happens.
    fn is_lost(&self) -> bool {
        self.text.is_empty() && !self.speech.is_empty()
    }

    /// Whether the user was speaking when the audio ended.
    fn goes_on(&self) -> bool {
        // The ends of the speech are rounded to 10 ms.
        let nearly = self.samples.saturating_sub(SAMPLE_RATE as usize / 100);
        self.speech.last().is_some_and(|last| last.end >= nearly)
    }

    /// The last pause that leaves enough audio behind.
    fn pause(&self) -> Option<usize> {
        let between = |pair: &[Range<usize>]| usize::midpoint(pair[0].end, pair[1].start);
        let mut pauses = self.speech.windows(2).map(between);
        pauses.rfind(|pause| *pause >= ENOUGH)
    }
}

/// What to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words {
    /// All of them, since the recording began.
    pub text: String,
    pub language: Option<String>,
}

/// The previews of one recording. Dropping it gives up the one being made.
#[derive(Debug)]
pub struct Live {
    cancel: Arc<AtomicBool>,
    /// When to listen again; `None` while a preview is being made, and once
    /// there will be no more.
    next: Option<Instant>,
    /// The language it was last heard in.
    language: Option<String>,
    /// Whether that is no longer in question.
    settled: bool,
    /// Whether all of it is being heard once more, to settle it.
    again: bool,
    /// Where the next preview starts to hear the recording, in samples.
    from: usize,
    /// Where it stops, to leave behind what is before.
    upto: Option<usize>,
    /// The words before `from`.
    behind: String,
    /// The ones after.
    ahead: Steady,
    /// The text last shown.
    shown: String,
}

/// What a preview needs to know.
pub struct Look {
    /// Set when it is no longer wanted.
    pub cancel: Arc<AtomicBool>,
    /// The language to lean towards: that of the preview before.
    pub language: Option<String>,
    /// The least audio to detect it in. Less is in `language`.
    pub detect_from: usize,
    /// The samples of the recording to hear, or those there are.
    pub samples: Range<usize>,
}

impl Live {
    pub fn new(now: Instant) -> Self {
        Self {
            cancel: Arc::default(),
            next: Some(now + FIRST),
            language: None,
            settled: false,
            again: false,
            from: 0,
            upto: None,
            behind: String::new(),
            ahead: Steady::default(),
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
            detect_from: self.detect_from(),
            samples: self.from..self.upto.unwrap_or(usize::MAX),
        })
    }

    /// The words left behind may be in the wrong language as long as there is
    /// room to hear them again.
    fn detect_from(&self) -> usize {
        if self.settled || self.from + TELLING > LONG {
            usize::MAX
        } else if self.behind.is_empty() {
            0
        } else {
            TELLING
        }
    }

    /// A preview ended after `took`. Returns what to show, when it is new.
    /// One that fails is the last: the transcription will say why.
    pub fn heard(
        &mut self,
        preview: Result<Option<Heard>, DictateError>,
        took: Duration,
        pace: &mut Pace,
        now: Instant,
    ) -> Option<Words> {
        let heard = preview.ok()?;
        let on_gpu = heard.as_ref().is_some_and(|heard| heard.on_gpu);
        // Hearing all of it once more says nothing of the machine.
        let took = if self.again { took.min(TOO_SLOW) } else { took };
        self.next = pace.rest(took, on_gpu).map(|rest| now + rest);
        let upto = self.upto.take();
        let heard = heard?;
        let differs = heard.language.is_some() && heard.language != self.language;
        let after = !self.behind.is_empty();
        if differs && after {
            self.hear_again(&heard, now);
            return None;
        }
        if heard.is_lost() {
            return None;
        }
        let told = after && heard.certain && heard.samples >= TELLING;
        self.settled |= self.again || told;
        self.again = false;
        if differs {
            // No word of the ones shown is among the new ones.
            self.ahead = Steady::default();
            self.language.clone_from(&heard.language);
        }
        if let Some(upto) = upto {
            // The words said since are missing: they come with the next one.
            self.leave_behind(&heard.text, upto);
            self.next = self.next.map(|_| now);
            return None;
        }
        let clear = heard.certain || heard.speech_secs >= CLEAR_SECS;
        let new = words::whole(&heard.text, heard.goes_on());
        let text = (clear && !new.is_empty())
            .then(|| words::join(&self.behind, &self.ahead.show(new)))
            .filter(|text| *text != self.shown);
        let slow = if heard.certain { SLOW } else { SLOW_IN_DOUBT };
        if heard.samples >= LONG || (took > slow && heard.samples >= ENOUGH) {
            self.hear_less(&heard);
        }
        let text = text?;
        self.shown.clone_from(&text);
        Some(Words {
            text,
            language: heard.language,
        })
    }

    /// The words left behind may be in the wrong language, as the ones after
    /// are in another. The next preview hears it all, and what it says stays. If
    /// that is too much for one, they are left as they are.
    fn hear_again(&mut self, heard: &Heard, now: Instant) {
        if self.from + heard.samples > LONG {
            self.settled = true;
            return;
        }
        self.again = true;
        self.from = 0;
        self.behind.clear();
        self.ahead = Steady::default();
        self.next = self.next.map(|_| now);
    }

    /// Leaves behind what was heard, if the user was silent when it ended. If
    /// not, the next preview does, with what is before the last pause.
    fn hear_less(&mut self, heard: &Heard) {
        let pause = heard.pause();
        if !heard.goes_on() || (pause.is_none() && heard.samples >= TOO_LONG) {
            self.leave_behind(&heard.text, self.from + heard.samples);
        } else {
            self.upto = pause.map(|pause| self.from + pause);
        }
    }

    /// `text` is what was said up to there, and stays so.
    fn leave_behind(&mut self, text: &str, upto: usize) {
        let words = std::mem::take(&mut self.ahead).end(text);
        self.behind = words::join(&self.behind, &words);
        self.from = upto;
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUICK: Duration = Duration::from_millis(400);
    const SLOW: Duration = Duration::from_secs(2);
    const SEC: usize = SAMPLE_RATE as usize;

    /// That many seconds of speech, and then a pause.
    fn heard(text: &str, certain: bool, speech_secs: f64) -> Heard {
        let end = (speech_secs * SEC as f64) as usize;
        Heard {
            text: text.to_string(),
            language: Some("es".to_string()),
            certain,
            speech_secs,
            speech: vec![0..end / 2, end / 2..end],
            samples: end + SEC / 2,
            on_gpu: false,
        }
    }

    fn in_russian(heard: Heard) -> Heard {
        Heard {
            language: Some("ru".to_string()),
            ..heard
        }
    }

    /// Speech from the beginning to the end of `secs`, but for a pause of a
    /// second around each of `pauses`.
    fn going_on(text: &str, secs: usize, pauses: &[usize]) -> Heard {
        let mut speech = Vec::new();
        let mut from = 0;
        for pause in pauses {
            speech.push(from..pause * SEC - SEC / 2);
            from = pause * SEC + SEC / 2;
        }
        speech.push(from..secs * SEC);
        Heard {
            speech,
            samples: secs * SEC,
            ..heard(text, true, secs as f64)
        }
    }

    /// Previews without anything to wait for in between.
    struct Previews {
        live: Live,
        pace: Pace,
        now: Instant,
    }

    impl Previews {
        fn new() -> Self {
            let now = Instant::now();
            Self {
                live: Live::new(now),
                pace: Pace::default(),
                now,
            }
        }

        /// The seconds of the recording that the next preview hears: from and
        /// up to.
        fn wanted(&mut self) -> (usize, Option<usize>) {
            self.now += Duration::from_secs(60);
            let samples = self.live.due(self.now).unwrap().samples;
            let end = (samples.end < usize::MAX).then_some(samples.end / SEC);
            (samples.start / SEC, end)
        }

        fn show(&mut self, heard: Heard, took: Duration) -> Option<String> {
            let shown = self
                .live
                .heard(Ok(Some(heard)), took, &mut self.pace, self.now);
            shown.map(|words| words.text)
        }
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
        // On the GPU it can listen for half of the time.
        let on_gpu = Heard {
            on_gpu: true,
            ..heard("Revisa", true, 1.0)
        };
        live.heard(Ok(Some(on_gpu)), QUICK, &mut pace, now);
        assert!(live.due(now + QUICK / 2).is_none());
        assert!(live.due(now + QUICK).is_some());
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
        let mut previews = Previews::new();
        let mut shown = |heard| previews.show(heard, QUICK);
        assert_eq!(shown(heard("لعنوا", false, 0.8)), None);
        assert_eq!(shown(heard("", true, 0.0)), None);
        assert_eq!(shown(heard("Revisa", true, 0.8)).as_deref(), Some("Revisa"));
        assert_eq!(shown(heard("Revisa", true, 1.2)), None);
        assert_eq!(shown(heard("Review the", false, 2.9)), None);
        let more = heard("Revisa el código.", false, 3.0);
        assert_eq!(shown(more).as_deref(), Some("Revisa el código"));
        // The last word is still being said.
        let more = going_on("Revisa el código de.", 4, &[]);
        assert_eq!(shown(more), None);
        let more = going_on("Revisa el código de este fich", 5, &[]);
        assert_eq!(shown(more).as_deref(), Some("Revisa el código de este"));
    }

    #[test]
    fn test_what_was_said_long_ago_is_left_behind_at_a_pause() {
        let mut previews = Previews::new();
        assert_eq!(previews.wanted(), (0, None));
        previews.show(going_on("Uno. Dos y tres", 24, &[2, 20]), QUICK);
        assert_eq!(previews.wanted(), (0, None));
        let told = "Uno. Dos y tres cuatro cinco seis siete ocho";
        let shown = previews.show(going_on(&format!("{told} nue"), 26, &[2, 20]), QUICK);
        assert_eq!(shown.as_deref(), Some(told));
        // Its words up to the last pause are heard on their own, and stay.
        assert_eq!(previews.wanted(), (0, Some(20)));
        assert_eq!(previews.show(heard("Uno. Dos.", true, 19.5), QUICK), None);
        assert!(previews.live.due(previews.now).is_some(), "and at once");
        // The others come with the next preview, and only once.
        let rest = "Y tres cuatro cinco seis siete ocho nueve";
        let shown = previews.show(going_on(&format!("{rest} di"), 8, &[]), QUICK);
        assert_eq!(shown, Some(format!("Uno. Dos. {rest}")));
        assert_eq!(previews.wanted(), (20, None));
    }

    #[test]
    fn test_everything_is_left_behind_when_nobody_speaks() {
        let mut previews = Previews::new();
        let shown = previews.show(heard("Uno y dos.", true, 25.0), QUICK);
        assert_eq!(shown.as_deref(), Some("Uno y dos"));
        assert_eq!(previews.wanted(), (25, None));
        // Silence shows nothing new, and takes nothing away.
        assert_eq!(previews.show(Heard::default(), QUICK), None);
        let shown = previews.show(heard("Tres.", true, 1.0), QUICK);
        assert_eq!(shown.as_deref(), Some("Uno y dos. Tres"));
    }

    #[test]
    fn test_nothing_is_left_behind_until_it_is_understood() {
        let mut previews = Previews::new();
        previews.show(going_on("Uno y dos", 25, &[20]), QUICK);
        assert_eq!(previews.wanted(), (0, Some(20)));
        assert_eq!(previews.show(heard("", true, 20.0), QUICK), None);
        assert_eq!(previews.wanted(), (0, None));
        assert_eq!(previews.show(heard("", true, 26.0), QUICK), None);
        assert_eq!(previews.wanted(), (0, None));
        previews.show(heard("Uno y dos.", true, 26.0), QUICK);
        assert_eq!(previews.wanted(), (26, None));
    }

    #[test]
    fn test_without_pauses_it_is_done_all_the_same() {
        let mut previews = Previews::new();
        previews.show(going_on("Uno y dos", 27, &[2]), QUICK);
        assert_eq!(previews.wanted(), (0, None), "too soon for that pause");
        previews.show(going_on("Uno y dos", 28, &[2]), QUICK);
        assert_eq!(previews.wanted(), (28, None));
    }

    #[test]
    fn test_a_slow_machine_hears_less_at_once() {
        let mut previews = Previews::new();
        let took = Duration::from_millis(900);
        previews.show(going_on("Uno y dos", 3, &[2]), took);
        assert_eq!(previews.wanted(), (0, None), "there is too little");
        let in_doubt = Heard {
            certain: false,
            ..going_on("Uno. Dos y tres", 9, &[6])
        };
        previews.show(in_doubt.clone(), took);
        assert_eq!(previews.wanted(), (0, None), "it may be another language");
        previews.show(going_on("Uno. Dos y tres", 9, &[6]), took);
        assert_eq!(previews.wanted(), (0, Some(6)));

        let mut previews = Previews::new();
        previews.show(in_doubt, SLOW);
        assert_eq!(previews.wanted(), (0, Some(6)));
    }

    #[test]
    fn test_the_language_is_detected_until_words_are_left_behind() {
        let mut previews = Previews::new();
        for (heard, from) in [
            (Heard::default(), 0),
            (heard("Revisa", true, 1.0), 0),
            (heard("Revisa el código", true, 20.0), 0),
            (heard("Revisa el código.", true, 25.0), usize::MAX),
        ] {
            let last = heard.language.clone();
            previews.show(heard, QUICK);
            let look = previews.live.due(previews.now + SLOW).unwrap();
            assert_eq!((look.language, look.detect_from), (last, from));
        }
    }

    /// A slow machine, that leaves 5.5 s of Spanish behind.
    fn slowed() -> Previews {
        let mut previews = Previews::new();
        let took = Duration::from_millis(900);
        previews.show(heard("Si estás ya.", true, 5.0), took);
        assert_eq!(previews.wanted(), (5, None));
        assert_eq!(previews.live.detect_from(), TELLING);
        previews
    }

    #[test]
    fn test_what_comes_after_tells_the_language_of_the_words_left_behind() {
        let mut previews = slowed();
        // Its words are not mixed with the ones before, and may be none.
        let after = in_russian(heard("", false, 4.0));
        assert_eq!(previews.show(after, QUICK), None);
        let look = previews.live.due(previews.now).expect("at once");
        assert_eq!(look.samples, 0..usize::MAX);
        assert_eq!(
            (look.language.as_deref(), look.detect_from),
            (Some("es"), 0)
        );
        // It takes long, which is no reason to give up.
        previews.pace.slow = 1;
        let told = "Сейчас я проверяю. Она работает";
        let all = previews.show(in_russian(heard(told, false, 10.0)), SLOW);
        assert_eq!(all.as_deref(), Some(told));
        assert_eq!(previews.wanted(), (10, None));
        assert_eq!(previews.live.detect_from(), usize::MAX, "only once");
    }

    #[test]
    fn test_the_words_left_behind_stay_if_they_were_right_or_it_is_too_late() {
        let mut previews = slowed();
        // Too short to be asked.
        previews.show(heard("Funciona", true, 1.0), QUICK);
        assert_eq!(previews.live.detect_from(), TELLING);
        let shown = previews.show(heard("Funciona bien", true, 4.0), QUICK);
        assert_eq!(shown.as_deref(), Some("Si estás ya. Funciona bien"));
        assert_eq!(previews.live.detect_from(), usize::MAX);

        let mut previews = slowed();
        let late = in_russian(heard("Она работает", true, 21.0));
        assert_eq!(previews.show(late, QUICK), None);
        assert_eq!(previews.wanted(), (5, None));
        assert_eq!(previews.live.detect_from(), usize::MAX);
    }

    #[test]
    fn test_another_language_changes_all_the_words() {
        let mut previews = Previews::new();
        let taken_for_spanish = heard("Y muy fácil con OpenCode hacer una cosa así", true, 3.0);
        previews.show(taken_for_spanish, QUICK);
        let told = "И очень легко с OpenCode сделать одну такую вещь";
        let heard = in_russian(heard(told, true, 4.0));
        assert_eq!(previews.show(heard, QUICK).as_deref(), Some(told));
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
}
