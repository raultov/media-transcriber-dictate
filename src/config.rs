//! The user's settings file. Only the user's own file is read, never one
//! in the working directory or a project, which a repository could plant.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::DictateError;
use crate::models;
use crate::record::{DEFAULT_MAX_SECONDS, MAX_SECONDS};
use crate::transcribe::Request;

/// The model when neither the command line nor the file names one.
pub const DEFAULT_MODEL: &str = "base";
/// The language when neither the command line nor the file sets one.
pub const DEFAULT_LANGUAGE: &str = "auto";

/// Settings the user can fix in the file. Command-line arguments override
/// them; what neither sets takes its default.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Spoken language: an ISO-639 code, `auto`, or several codes separated
    /// by commas to detect it among them.
    pub language: Option<String>,
    /// A model name, or the absolute path to a GGML file.
    pub model: Option<String>,
    /// The input to record from, by name or id.
    pub device: Option<String>,
    /// The longest recording, in seconds.
    pub max_seconds: Option<u64>,
    /// Vocabulary hint: jargon and proper nouns.
    pub prompt: Option<String>,
    /// Cut the silence out with Silero VAD when it is installed.
    pub vad: Option<bool>,
    /// Decode on the GPU when the binary has a GPU backend.
    pub gpu: Option<bool>,
    /// Show the words while they are said, where the client can.
    pub preview: Option<bool>,
}

/// What the command line sets. `None` and `false` leave the setting to the
/// file, and then to its default.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Overrides<'a> {
    pub language: Option<&'a str>,
    pub model: Option<&'a str>,
    pub prompt: Option<&'a str>,
    pub device: Option<&'a str>,
    pub max_seconds: Option<u64>,
    /// `--no-vad`: off, whatever the file says.
    pub no_vad: bool,
    /// `--no-gpu`: off, whatever the file says.
    pub no_gpu: bool,
}

/// Every setting, resolved: the command line, then the file, then the
/// defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub language: String,
    pub model: String,
    pub prompt: Option<String>,
    /// `None` for the system's default input.
    pub device: Option<String>,
    pub max_seconds: u64,
    pub vad: bool,
    pub gpu: bool,
    pub preview: bool,
}

impl Config {
    pub fn resolve(&self, overrides: &Overrides<'_>) -> Settings {
        let pick = |cli: Option<&str>, file: &Option<String>| {
            cli.map(str::to_string).or_else(|| file.clone())
        };
        Settings {
            language: pick(overrides.language, &self.language)
                .unwrap_or_else(|| DEFAULT_LANGUAGE.to_string()),
            model: pick(overrides.model, &self.model).unwrap_or_else(|| DEFAULT_MODEL.to_string()),
            prompt: pick(overrides.prompt, &self.prompt),
            device: pick(overrides.device, &self.device),
            max_seconds: overrides
                .max_seconds
                .or(self.max_seconds)
                .unwrap_or(DEFAULT_MAX_SECONDS),
            vad: !overrides.no_vad && self.vad.unwrap_or(true),
            gpu: !overrides.no_gpu && self.gpu.unwrap_or(true),
            preview: self.preview.unwrap_or(true),
        }
    }
}

impl Settings {
    /// What to ask the transcription for.
    pub fn request(&self) -> Request<'_> {
        Request {
            language: &self.language,
            model: &self.model,
            vad: self.vad,
            prompt: self.prompt.as_deref(),
            no_gpu: !self.gpu,
        }
    }
}

/// The settings file and what it holds.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Loaded {
    /// `None` when there is no home directory to look in.
    pub path: Option<PathBuf>,
    pub found: bool,
    pub config: Config,
}

/// `$XDG_CONFIG_HOME/media-transcriber-dictate/config.toml`, or the same
/// under `~/.config`, on every platform.
pub fn path() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".config")))
        .map(|dir| dir.join("media-transcriber-dictate").join("config.toml"))
}

/// Writes the `language` setting in the user's file, which is created if there
/// is none, and leaves the rest of it as it is. Returns where that is.
pub fn save_language(loaded: &Loaded, language: &str) -> Result<PathBuf, DictateError> {
    let Some(path) = loaded.path.clone() else {
        let reason = "There is no home directory to keep the settings in".to_string();
        return Err(DictateError::InvalidInput(reason));
    };
    let old = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        read => read.map_err(|e| invalid(&path, &e.to_string()))?,
    };
    let new = with_language(&old, language);
    if parse(&new)
        .ok()
        .and_then(|config| config.language)
        .as_deref()
        != Some(language)
    {
        let reason = format!("write language = \"{language}\" there by hand");
        return Err(invalid(&path, &reason));
    }
    let failed = |e: std::io::Error| {
        DictateError::InvalidInput(format!("Cannot write {}: {e}", path.display()))
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    // In place, so a link to a file kept elsewhere goes on being one.
    std::fs::write(&path, new).map_err(failed)?;
    Ok(path)
}

/// `text`, a settings file, with `language` in it, in the line that has it
/// already or in a new one.
fn with_language(text: &str, language: &str) -> String {
    let setting = format!("language = \"{language}\"");
    let mut new = String::with_capacity(text.len() + setting.len() + 2);
    let mut written = false;
    for line in text.split_inclusive('\n') {
        match value_of(line, "language") {
            Some(value) if !written => {
                written = true;
                new.push_str(&setting);
                new.push_str(after_string(value));
            }
            _ => new.push_str(line),
        }
    }
    if !written {
        if !new.is_empty() && !new.ends_with('\n') {
            new.push('\n');
        }
        new.push_str(&setting);
        new.push('\n');
    }
    new
}

/// What follows `key =` in `line`, if that is what the line sets.
fn value_of<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let rest = line.trim_start().strip_prefix(key)?;
    Some(rest.trim_start().strip_prefix('=')?.trim_start())
}

/// What follows the string `value` starts with: a comment, and the end of the
/// line. Only the latter if there is no string.
fn after_string(value: &str) -> &str {
    let quote = value.chars().next().filter(|c| ['"', '\''].contains(c));
    let end = quote.and_then(|quote| value[1..].find(quote));
    let end = end.map_or(value.trim_end().len(), |end| end + 2);
    &value[end..]
}

/// The user's settings; the defaults when there is no file.
pub fn load() -> Result<Loaded, DictateError> {
    load_from(path())
}

fn load_from(path: Option<PathBuf>) -> Result<Loaded, DictateError> {
    let Some(path) = path else {
        return Ok(Loaded::default());
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Loaded {
                path: Some(path),
                ..Loaded::default()
            });
        }
        Err(e) => return Err(invalid(&path, &e.to_string())),
    };
    let config = parse(&text).map_err(|e| invalid(&path, &e))?;
    Ok(Loaded {
        path: Some(path),
        found: true,
        config,
    })
}

fn invalid(path: &Path, reason: &str) -> DictateError {
    DictateError::InvalidInput(format!("Invalid settings in {}: {reason}", path.display()))
}

fn parse(text: &str) -> Result<Config, String> {
    let config: Config = toml::from_str(text).map_err(|e| e.message().to_string())?;
    if let Some(secs) = config.max_seconds
        && !(1..=MAX_SECONDS).contains(&secs)
    {
        return Err(format!("max_seconds must be between 1 and {MAX_SECONDS}"));
    }
    if let Some(model) = &config.model
        && models::is_path(model)
        && !Path::new(model).is_absolute()
    {
        return Err(format!(
            "model must be a name or an absolute path, not '{model}'"
        ));
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_every_setting_is_read() {
        let config = parse(
            r#"
            language = "es"
            model = "small"
            device = "USB Microphone"
            max_seconds = 60
            prompt = "Kafka, PostgreSQL"
            vad = false
            gpu = false
            preview = false
            "#,
        )
        .unwrap();
        assert_eq!(
            config,
            Config {
                language: Some("es".into()),
                model: Some("small".into()),
                device: Some("USB Microphone".into()),
                max_seconds: Some(60),
                prompt: Some("Kafka, PostgreSQL".into()),
                vad: Some(false),
                gpu: Some(false),
                preview: Some(false),
            }
        );
        assert_eq!(parse("").unwrap(), Config::default());
    }

    #[test]
    fn test_the_command_line_wins_over_the_file_and_the_file_over_the_defaults() {
        let file = Config {
            language: Some("es".into()),
            model: Some("small".into()),
            device: Some("USB Microphone".into()),
            max_seconds: Some(60),
            prompt: Some("Kafka".into()),
            vad: Some(true),
            gpu: Some(true),
            preview: Some(false),
        };
        let cli = Overrides {
            language: Some("en"),
            model: Some("turbo"),
            prompt: Some("Kubernetes"),
            device: Some("alsa:hw:1,0"),
            max_seconds: Some(30),
            no_vad: true,
            no_gpu: true,
        };
        let settings = file.resolve(&cli);
        assert_eq!(
            settings,
            Settings {
                language: "en".into(),
                model: "turbo".into(),
                prompt: Some("Kubernetes".into()),
                device: Some("alsa:hw:1,0".into()),
                max_seconds: 30,
                vad: false,
                gpu: false,
                preview: false,
            }
        );
        let settings = file.resolve(&Overrides::default());
        assert_eq!(
            (
                settings.language.as_str(),
                settings.model.as_str(),
                settings.max_seconds
            ),
            ("es", "small", 60)
        );
        assert_eq!(settings.device.as_deref(), Some("USB Microphone"));
        assert!(settings.vad && settings.gpu);
    }

    #[test]
    fn test_the_defaults() {
        let settings = Config::default().resolve(&Overrides::default());
        assert_eq!(
            settings,
            Settings {
                language: "auto".into(),
                model: "base".into(),
                prompt: None,
                device: None,
                max_seconds: 120,
                vad: true,
                gpu: true,
                preview: true,
            }
        );
        let request = settings.request();
        assert!(request.vad && !request.no_gpu);
    }

    #[test]
    fn test_the_file_can_turn_vad_and_the_gpu_off() {
        let file = Config {
            vad: Some(false),
            gpu: Some(false),
            ..Config::default()
        };
        let settings = file.resolve(&Overrides::default());
        assert!(!settings.vad && !settings.gpu);
        assert!(settings.request().no_gpu);
    }

    #[test]
    fn test_unknown_settings_are_refused() {
        let err = parse("langauge = \"es\"").unwrap_err();
        assert!(err.contains("langauge"), "{err}");
    }

    #[test]
    fn test_bad_values_are_refused() {
        assert!(parse("max_seconds = 0").is_err());
        assert!(parse("max_seconds = 601").is_err());
        assert!(parse("max_seconds = \"long\"").is_err());
        assert!(parse("vad = \"yes\"").is_err());
        let err = parse("model = \"models/ggml-base.bin\"").unwrap_err();
        assert!(err.contains("absolute"), "{err}");
    }

    #[test]
    fn test_an_absolute_model_path_is_accepted() {
        let path = std::env::temp_dir().join("ggml-base.bin");
        let text = format!("model = {:?}", path.display().to_string());
        assert_eq!(
            parse(&text).unwrap().model,
            Some(path.display().to_string())
        );
    }

    #[test]
    fn test_a_missing_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let loaded = load_from(Some(path.clone())).unwrap();
        assert_eq!(
            loaded,
            Loaded {
                path: Some(path),
                found: false,
                config: Config::default()
            }
        );
        assert_eq!(load_from(None).unwrap(), Loaded::default());
    }

    #[test]
    fn test_a_file_is_loaded_and_errors_name_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "language = \"en\"\n").unwrap();
        let loaded = load_from(Some(path.clone())).unwrap();
        assert!(loaded.found);
        assert_eq!(loaded.config.language.as_deref(), Some("en"));

        std::fs::write(&path, "language = \n").unwrap();
        let err = load_from(Some(path.clone())).unwrap_err();
        assert_eq!(err.exit(), crate::error::Exit::InvalidInput);
        assert!(
            err.to_string().contains(&path.display().to_string()),
            "{err}"
        );
    }

    #[test]
    fn test_the_language_is_written_and_the_rest_of_the_file_stays() {
        for (old, new) in [
            ("", "language = \"es,en\"\n"),
            ("vad = false", "vad = false\nlanguage = \"es,en\"\n"),
            (
                "# Mine\nlanguage = \"auto\"   # any\nmodel = \"small\"\n",
                "# Mine\nlanguage = \"es,en\"   # any\nmodel = \"small\"\n",
            ),
            (
                "language='es'\r\nvad = true\r\n",
                "language = \"es,en\"\r\nvad = true\r\n",
            ),
            (
                "# language = \"ru\"\nprompt = \"language = x\"\n",
                "# language = \"ru\"\nprompt = \"language = x\"\nlanguage = \"es,en\"\n",
            ),
        ] {
            assert_eq!(with_language(old, "es,en"), new, "{old:?}");
            assert_eq!(
                parse(new).unwrap().language.as_deref(),
                Some("es,en"),
                "{old:?}"
            );
        }
    }

    #[test]
    fn test_saving_the_language_creates_the_file_and_its_directory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("media-transcriber-dictate/config.toml");
        let missing = load_from(Some(path.clone())).unwrap();
        assert_eq!(save_language(&missing, "es,en").unwrap(), path);
        let saved = load_from(Some(path.clone())).unwrap();
        assert_eq!(saved.config.language.as_deref(), Some("es,en"));
        save_language(&saved, "auto").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "language = \"auto\"\n"
        );
    }

    #[test]
    fn test_a_file_it_cannot_change_well_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let text = "\"language\" = \"es\"\n";
        std::fs::write(&path, text).unwrap();
        let loaded = load_from(Some(path.clone())).unwrap();
        let err = save_language(&loaded, "es,en").unwrap_err();
        assert!(err.to_string().contains("by hand"), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        assert!(save_language(&Loaded::default(), "es").is_err());
    }

    #[test]
    fn test_the_file_lives_in_the_user_config_directory() {
        if let Some(path) = path() {
            assert!(
                path.ends_with("media-transcriber-dictate/config.toml"),
                "{path:?}"
            );
            assert!(path.is_absolute(), "{path:?}");
        }
    }
}
