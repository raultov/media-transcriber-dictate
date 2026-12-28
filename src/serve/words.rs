//! The words of a preview, put together with those of the ones before.

use std::ops::Range;

/// Words at the end that are shown as they were heard last. The ones before
/// have to be heard so more than once.
const LAST: usize = 5;
/// Words that may be heard, or not, by mistake. More than that is a sentence.
const FEW: usize = 4;
/// Previews in a row that may skip a sentence, as Whisper does now and then.
const SKIPS: usize = 3;

/// Whether `c` is of a script written without spaces between the words: the
/// ones of South-East Asia, Japanese and Chinese.
fn runs_on(c: char) -> bool {
    matches!(c,
        '\u{0E00}'..='\u{0EFF}'
        | '\u{1000}'..='\u{109F}'
        | '\u{1780}'..='\u{17FF}'
        | '\u{3000}'..='\u{30FF}'
        | '\u{3400}'..='\u{4DBF}'
        | '\u{4E00}'..='\u{9FFF}'
        | '\u{FF00}'..='\u{FFEF}')
}

/// `before` and then `after`, with a space where one is needed.
pub fn join(before: &str, after: &str) -> String {
    let runs_on = before.ends_with(runs_on) || after.starts_with(runs_on);
    let space = if before.is_empty() || after.is_empty() || runs_on {
        ""
    } else {
        " "
    };
    format!("{before}{space}{after}")
}

/// The words of `text` that will probably stay. One that the user is still
/// saying has only been heard in part, and 4 of 10 of those were wrong, against
/// 1 of 10 at a pause. There, what may not stay is the full stop, which
/// Whisper writes after whatever it hears.
pub fn whole(text: &str, goes_on: bool) -> &str {
    if !goes_on {
        return text.trim_end_matches(['.', '…', '。']);
    }
    let said = text.trim_end_matches(|c: char| !c.is_alphanumeric());
    match said.char_indices().next_back() {
        Some((last, c)) if runs_on(c) => &said[..last],
        _ => said.rsplit_once(' ').map_or("", |(whole, _)| whole),
    }
}

/// The words shown, kept from dancing.
///
/// The more a preview hears, the better it understands, so any word may turn
/// out to be another one. But what is hard to make out sounds one way and then
/// another, over and over, while the user is already saying something else. So
/// only the last words change at once. The ones before do when several previews
/// in a row agree, and it takes one more of them after each change. A sentence
/// that was missing comes at once, and one that is not heard any more stays for
/// a while.
#[derive(Debug, Default)]
pub struct Steady {
    shown: Vec<String>,
    /// What each preview heard, as it [`sounds`].
    heard: Vec<Vec<String>>,
    /// Changes made before the last words.
    changes: usize,
}

impl Steady {
    /// What to show once a preview has heard `text`.
    pub fn show(&mut self, text: &str) -> String {
        let new: Vec<&str> = text.split_whitespace().collect();
        let (before, heard) = (all(&self.shown), all(&new));
        let last = new.len().saturating_sub(LAST);
        let mut words: Vec<String> = Vec::with_capacity(new.len());
        for Stretch { same, a, b } in compare(&before, &heard) {
            let skipped = a.len() > b.len() + FEW && self.just_heard(&before[a.clone()]);
            let missing = b.len() > a.len() + FEW;
            if same {
                // Those before the last ones also keep their punctuation.
                let kept = b.clone().take_while(|word| *word < last).count();
                words.extend_from_slice(&self.shown[a.start..a.start + kept]);
                words.extend(new[b.start + kept..b.end].iter().map(ToString::to_string));
            } else if !skipped && (b.end > last || missing || self.agree(&heard, &b)) {
                self.changes += usize::from(b.end <= last);
                words.extend(new[b].iter().map(ToString::to_string));
            } else {
                words.extend_from_slice(&self.shown[a]);
            }
        }
        self.heard.push(heard);
        self.shown = words;
        self.shown.join(" ")
    }

    /// What stays once a preview has heard `text`, up to a pause: the words
    /// shown after that were said later.
    pub fn end(mut self, text: &str) -> String {
        let heard: Vec<&str> = text.split_whitespace().collect();
        if let Some(rest) = compare(&all(&self.shown), &all(&heard)).pop()
            && !rest.same
        {
            self.shown.truncate(rest.a.start);
        }
        self.show(text)
    }

    /// Whether the last previews also heard those `words` there: between the
    /// same two, or at the beginning.
    fn agree(&self, heard: &[String], words: &Range<usize>) -> bool {
        let there = &heard[words.start.saturating_sub(1)..heard.len().min(words.end + 1)];
        let heard_so = |preview: &Vec<String>| {
            if words.start == 0 {
                preview.starts_with(there)
            } else {
                preview.windows(there.len()).any(|words| words == there)
            }
        };
        let needed = 1 + self.changes;
        self.heard.len() >= needed && self.heard.iter().rev().take(needed).all(heard_so)
    }

    /// Whether one of the last previews heard most of those `words`.
    fn just_heard(&self, words: &[String]) -> bool {
        let most = |preview: &Vec<String>| {
            let heard = words.iter().filter(|word| preview.contains(word));
            heard.count() * 2 > words.len()
        };
        self.heard.iter().rev().take(SKIPS).any(most)
    }
}

/// `word` without what makes it no other word: the case, the punctuation and
/// the dots of the Russian ё, which are optional.
fn sounds(word: &str) -> String {
    let letters = word.chars().filter(|c| c.is_alphanumeric());
    let letters = letters.flat_map(char::to_lowercase);
    letters.map(|c| if c == 'ё' { 'е' } else { c }).collect()
}

/// Each word as it [`sounds`].
fn all(words: &[impl AsRef<str>]) -> Vec<String> {
    words.iter().map(|word| sounds(word.as_ref())).collect()
}

/// Words that are the `same` in two texts, or that are not.
#[derive(Debug, PartialEq)]
struct Stretch {
    same: bool,
    a: Range<usize>,
    b: Range<usize>,
}

/// Goes through `a` and `b` in stretches, with as many words in common as
/// there can be.
fn compare(a: &[String], b: &[String]) -> Vec<Stretch> {
    // How many there can be from each word of `a` and each of `b` on.
    let mut common = vec![vec![0_usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i][j] = if a[i] == b[j] {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let mut stretches: Vec<Stretch> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        let same = i < a.len() && j < b.len() && a[i] == b[j];
        let from_a = same || j == b.len() || (i < a.len() && common[i + 1][j] >= common[i][j + 1]);
        let (next_i, next_j) = (i + usize::from(from_a), j + usize::from(same || !from_a));
        match stretches.last_mut() {
            Some(last) if last.same == same => (last.a.end, last.b.end) = (next_i, next_j),
            _ => stretches.push(Stretch {
                same,
                a: i..next_i,
                b: j..next_j,
            }),
        }
        (i, j) = (next_i, next_j);
    }
    stretches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_the_last_words_change_at_once() {
        let mut steady = Steady::default();
        for text in [
            "Ola",
            "Hola buenos",
            "Hola. Buenas tardes",
            "Hola, buenas tardes. Le",
            "Hola",
        ] {
            assert_eq!(steady.show(text), text);
        }
    }

    #[test]
    fn test_the_ones_before_change_when_previews_agree() {
        let mut steady = Steady::default();
        let mut shown = |text| steady.show(text);
        shown("Le mire la llamo porque tengo un");
        // Heard otherwise once, and then as at first.
        assert_eq!(
            shown("Leí mi llamo porque tengo un problema"),
            "Le mire la llamo porque tengo un problema"
        );
        shown("Le mire la llamo porque tengo un problema");
        // Twice in a row, and not with the same words around.
        assert_eq!(
            shown("Le miré llamo porque tengo un problema y"),
            "Le mire la llamo porque tengo un problema y"
        );
        assert_eq!(
            shown("Le miré llamo porque tengo un problema y me"),
            "Le miré llamo porque tengo un problema y me"
        );
        // After a change, it takes one more.
        let told = "Le llamo porque tengo un problema y me gustaría";
        let kept = "Le miré llamo porque tengo un problema y me gustaría";
        assert_eq!([shown(told), shown(told)], [kept, kept]);
        assert_eq!(shown(told), told);
    }

    #[test]
    fn test_a_sentence_that_was_heard_does_not_go_away_at_once() {
        let whole = "Hola, buenos días. Tengo un problema con la tarjeta. Le llamo por eso";
        for skipped in [
            "Tengo un problema con la tarjeta. Le llamo por eso",
            "Hola, buenos días. Le llamo por eso",
            "Hola, buenos días.",
            "un problema con",
        ] {
            let mut steady = Steady::default();
            steady.show(whole);
            assert_eq!(steady.show(skipped), whole, "{skipped}");
            assert_eq!(steady.show(whole), whole, "{skipped}");
        }
        // Not heard any more, it was a mistake.
        let mut steady = Steady::default();
        steady.show("Hola. Gracias por ver el vídeo hasta el final");
        for _ in 0..SKIPS {
            let shown = steady.show("Hola. Tengo un problema");
            assert_eq!(shown, "Hola. Gracias por ver el vídeo hasta el final");
        }
        let shown = steady.show("Hola. Tengo un problema");
        assert_eq!(shown, "Hola. Tengo un problema");
    }

    #[test]
    fn test_a_sentence_that_was_missing_comes_at_once() {
        let mut steady = Steady::default();
        steady.show("Hola. Tengo un problema con la tarjeta, y le llamo");
        let whole = "Hola. Soy María, la del tercero. Tengo un problema con la tarjeta, y le llamo";
        assert_eq!(steady.show(whole), whole);
    }

    #[test]
    fn test_the_ones_before_keep_their_punctuation() {
        let mut steady = Steady::default();
        steady.show("Hola buenos días. Le llamo por");
        assert_eq!(
            steady.show("Hola, buenos días, le llamo por un problema con"),
            "Hola buenos días. Le llamo por un problema con"
        );
    }

    #[test]
    fn test_what_was_said_after_a_pause_is_not_left_behind_with_the_rest() {
        let shown = |text| {
            let mut steady = Steady::default();
            steady.show(text);
            steady
        };
        let steady = shown("Uno dos tres cuatro cinco seis siete ocho nueve diez once doce");
        assert_eq!(
            steady.end("Una dos tres cuatro cinco seis."),
            "Uno dos tres cuatro cinco seis."
        );
        // The last word before the pause was another one.
        let steady = shown("Uno dos tres cuatro cinco seis siete ocho nueve diez once doce");
        assert_eq!(
            steady.end("Uno dos tres cuatro seis."),
            "Uno dos tres cuatro seis."
        );
        assert_eq!(shown("Uno dos").end("Uno dos tres."), "Uno dos tres.");
        assert_eq!(Steady::default().end("Uno."), "Uno.");
    }

    #[test]
    fn test_compare_finds_what_is_the_same() {
        let list = |text: &str| -> Vec<String> { text.split(' ').map(sounds).collect() };
        let stretch = |same, a, b| Stretch { same, a, b };
        assert_eq!(
            compare(&list("a b c d"), &list("a x y c d e")),
            [
                stretch(true, 0..1, 0..1),
                stretch(false, 1..2, 1..3),
                stretch(true, 2..4, 3..5),
                stretch(false, 4..4, 5..6),
            ]
        );
        assert_eq!(compare(&[], &list("a")), [stretch(false, 0..0, 0..1)]);
        assert_eq!(compare(&[], &[]), []);
        assert_eq!(sounds("«Código».»"), "código");
        assert_eq!(sounds("Ещё"), sounds("еще,"));
    }

    #[test]
    fn test_join_adds_a_space_only_where_there_is_one() {
        for (before, after, expected) in [
            ("", "Revisa", "Revisa"),
            ("Revisa", "", "Revisa"),
            ("Revisa.", "Y luego", "Revisa. Y luego"),
            ("Привет,", "мир", "Привет, мир"),
            ("안녕하세요", "여러분", "안녕하세요 여러분"),
            ("你好。", "世界", "你好。世界"),
            ("สวัสดี", "ครับ", "สวัสดีครับ"),
        ] {
            assert_eq!(join(before, after), expected);
        }
    }

    #[test]
    fn test_a_word_that_is_being_said_is_left_out() {
        for (text, expected) in [
            ("Revisa el compo.", "Revisa el"),
            ("Revisa, por favor, el...", "Revisa, por favor,"),
            ("¿Revisas el có", "¿Revisas el"),
            ("Revisa", ""),
            ("", ""),
            ("...", ""),
            ("中文没有空", "中文没有"),
            ("中文没有。", "中文没"),
        ] {
            assert_eq!(whole(text, true), expected, "{text}");
        }
    }

    #[test]
    fn test_at_a_pause_all_the_words_are_whole() {
        for (text, expected) in [
            ("Revisa el código.", "Revisa el código"),
            ("Revisa el...", "Revisa el"),
            ("Revisa el…", "Revisa el"),
            ("¿Revisas el código?", "¿Revisas el código?"),
            ("中文没有空格。", "中文没有空格"),
            ("", ""),
        ] {
            assert_eq!(whole(text, false), expected, "{text}");
        }
    }
}
