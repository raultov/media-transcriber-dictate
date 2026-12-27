//! `languages`: those the user dictates in, their mother tongue first. They
//! live in the settings file; this saves finding and editing it.

use std::io::Write;
use std::path::PathBuf;

use media_transcriber_core::Language;
use serde::Serialize;

use crate::config::DEFAULT_LANGUAGE;
use crate::error::DictateError;

/// A language Whisper knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Known {
    pub code: &'static str,
    /// In English.
    pub name: String,
}

/// What `languages` writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    /// The codes in the settings, the mother tongue first; none for any.
    pub languages: Vec<String>,
    /// The settings file, `null` without a home directory.
    pub config: Option<PathBuf>,
    pub known: Vec<Known>,
}

impl Report {
    /// `setting` is the `language` in the settings.
    pub fn new(setting: &str, config: Option<PathBuf>) -> Self {
        let codes = setting.split(',').map(|code| code.trim().to_lowercase());
        Self {
            languages: codes.filter(|code| code != DEFAULT_LANGUAGE).collect(),
            config,
            known: known().collect(),
        }
    }
}

fn known() -> impl Iterator<Item = Known> {
    Language::known().map(|(code, name)| Known {
        code,
        name: capitalized(name),
    })
}

/// `haitian creole` as `Haitian Creole`.
fn capitalized(name: &str) -> String {
    let words = name.split(' ').map(|word| {
        let mut letters = word.chars();
        let first = letters.next().map(char::to_uppercase);
        first.into_iter().flatten().chain(letters).collect()
    });
    words.collect::<Vec<String>>().join(" ")
}

/// The `language` setting for what the user asked for: codes or names, or
/// `any`.
pub fn setting(asked: &[String]) -> Result<String, DictateError> {
    if let [only] = asked
        && ["any", DEFAULT_LANGUAGE].contains(&only.to_lowercase().as_str())
    {
        return Ok(DEFAULT_LANGUAGE.to_string());
    }
    let mut codes: Vec<&str> = Vec::new();
    for asked in asked {
        let wanted = asked.trim().to_lowercase();
        let (code, _) = Language::known()
            .find(|(code, name)| [*code, *name].contains(&wanted.as_str()))
            .ok_or_else(|| {
                DictateError::InvalidInput(format!(
                    "Unknown language '{asked}': use its code or its name in English, such as es \
                     or spanish, or 'any' alone"
                ))
            })?;
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    Ok(codes.join(","))
}

/// One language per line.
pub fn write_text(out: &mut impl Write, report: &Report) -> std::io::Result<()> {
    if report.languages.is_empty() {
        return writeln!(out, "any language");
    }
    for (i, code) in report.languages.iter().enumerate() {
        let known = report.known.iter().find(|known| known.code == code);
        let name = known.map_or("", |known| known.name.as_str());
        let mother_tongue = if i == 0 && report.languages.len() > 1 {
            ", your mother tongue"
        } else {
            ""
        };
        writeln!(out, "{code:<3} {name}{mother_tongue}")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting_for(asked: &[&str]) -> Result<String, DictateError> {
        let asked: Vec<String> = asked.iter().map(ToString::to_string).collect();
        setting(&asked)
    }

    fn text(setting: &str) -> String {
        let mut out = Vec::new();
        write_text(&mut out, &Report::new(setting, None)).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn test_languages_are_given_by_code_or_name_and_keep_their_order() {
        assert_eq!(setting_for(&["es", "EN", "Russian"]).unwrap(), "es,en,ru");
        assert_eq!(setting_for(&["ru", "es", "ru"]).unwrap(), "ru,es");
        assert_eq!(setting_for(&["Haitian Creole"]).unwrap(), "ht");
        for any in ["any", "auto", "ANY"] {
            assert_eq!(setting_for(&[any]).unwrap(), "auto");
        }
    }

    #[test]
    fn test_a_language_whisper_does_not_know_is_invalid_input() {
        for asked in [&["es", "klingon"][..], &["es", "auto"], &["es", ""]] {
            let err = setting_for(asked).unwrap_err();
            assert_eq!(err.exit(), crate::error::Exit::InvalidInput, "{asked:?}");
        }
        let err = setting_for(&["es", "klingon"]).unwrap_err();
        assert!(err.to_string().contains("'klingon'"), "{err}");
    }

    #[test]
    fn test_the_text_says_which_one_is_the_mother_tongue() {
        assert_eq!(
            text("es, en,RU"),
            "es  Spanish, your mother tongue\nen  English\nru  Russian\n"
        );
        assert_eq!(text("es"), "es  Spanish\n");
        assert_eq!(text("auto"), "any language\n");
    }

    #[test]
    fn test_the_json_has_the_codes_and_every_language() {
        let report = Report::new("es,en", Some("/home/me/config.toml".into()));
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["languages"], serde_json::json!(["es", "en"]));
        assert_eq!(json["config"], "/home/me/config.toml");
        let known = json["known"].as_array().unwrap();
        assert!(known.contains(&serde_json::json!({ "code": "ru", "name": "Russian" })));
        let any = Report::new("auto", None);
        assert!(any.languages.is_empty());
    }
}
