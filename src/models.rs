//! Finds the model files on this machine. Nothing is downloaded here: only
//! `models download` does, through [`crate::install`].
//!
//! A model is given by name, looked up in the dictation tool's cache and
//! then, read-only, in the one `media-transcriber-mcp` downloads to, or by
//! an explicit path. The working directory is never searched, so a
//! repository cannot plant weights that get loaded.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::DictateError;
use crate::install::{self, Check};

/// What a model is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Whisper,
    /// Silero voice activity detection, which cuts the silence out.
    Vad,
}

/// A model this tool knows: the names it goes by, the file
/// `media-transcriber-mcp` downloads it as, and what that file must be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Known {
    /// The first is the one shown; the others are aliases.
    pub names: &'static [&'static str],
    pub file: &'static str,
    pub kind: Kind,
    /// Size in bytes.
    pub size: u64,
    /// SHA-256 of the file, lowercase hex.
    pub sha256: &'static str,
    /// Hugging Face repository and the commit the file is downloaded from,
    /// so the URL always serves the same bytes.
    pub repo: &'static str,
    pub revision: &'static str,
}

impl Known {
    pub fn name(&self) -> &'static str {
        self.names[0]
    }

    pub fn url(&self) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repo, self.revision, self.file
        )
    }
}

const WHISPER_REPO: &str = "ggerganov/whisper.cpp";
const WHISPER_REVISION: &str = "5359861c739e955e79d9a303bcbc70fb988958b1";

const fn whisper(
    names: &'static [&'static str],
    file: &'static str,
    size: u64,
    sha256: &'static str,
) -> Known {
    Known {
        names,
        file,
        kind: Kind::Whisper,
        size,
        sha256,
        repo: WHISPER_REPO,
        revision: WHISPER_REVISION,
    }
}

/// Every known model. Sizes and hashes are those Hugging Face reports for
/// the pinned commits.
pub const CATALOG: [Known; 5] = [
    whisper(
        &["base"],
        "ggml-base.bin",
        147_951_465,
        "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
    ),
    whisper(
        &["small"],
        "ggml-small.bin",
        487_601_967,
        "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
    ),
    whisper(
        &["medium"],
        "ggml-medium.bin",
        1_533_763_059,
        "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208",
    ),
    whisper(
        &["large-v3-turbo-q5_0", "large-v3-turbo", "turbo"],
        "ggml-large-v3-turbo-q5_0.bin",
        574_041_195,
        "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    ),
    Known {
        names: &["vad", "silero"],
        file: VAD_FILE,
        kind: Kind::Vad,
        size: 885_098,
        sha256: "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987",
        repo: "ggml-org/whisper-vad",
        revision: "9ffd54a1e1ee413ddf265af9913beaf518d1639b",
    },
];

/// The Silero VAD model `media-transcriber-mcp` downloads.
const VAD_FILE: &str = "ggml-silero-v6.2.0.bin";

/// Directories searched for models by name, in order: this tool's cache,
/// then `media-transcriber-mcp`'s. Both live under the home directory on
/// every platform.
pub fn search_dirs() -> Vec<PathBuf> {
    std::env::home_dir()
        .map(|home| {
            let cache = home.join(".cache");
            vec![
                cache.join("media-transcriber-dictate"),
                cache.join("media-transcriber-mcp"),
            ]
        })
        .unwrap_or_default()
}

/// The known model called `name`, of any kind.
pub fn known(name: &str) -> Option<&'static Known> {
    let name = name.trim().to_ascii_lowercase();
    CATALOG.iter().find(|m| m.names.contains(&name.as_str()))
}

/// The GGML file for a Whisper model `name`, if it is a known one.
fn known_file(name: &str) -> Option<&'static str> {
    known(name)
        .filter(|m| m.kind == Kind::Whisper)
        .map(|m| m.file)
}

/// The names of the known models of `kind`, for messages.
pub fn known_names(kind: Kind) -> String {
    CATALOG
        .iter()
        .filter(|m| m.kind == kind)
        .map(Known::name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether `spec` names a file rather than a model.
pub fn is_path(spec: &str) -> bool {
    spec.contains(['/', '\\']) || spec.ends_with(".bin")
}

/// Resolves `--model`: a known name searched in `dirs`, or a file path.
pub fn resolve_model(spec: &str, dirs: &[PathBuf]) -> Result<PathBuf, DictateError> {
    if is_path(spec) {
        let path = PathBuf::from(spec);
        return if path.is_file() {
            Ok(path)
        } else {
            Err(DictateError::ModelMissing(format!(
                "No Whisper model at {path:?}"
            )))
        };
    }
    let file = known_file(spec).ok_or_else(|| {
        DictateError::InvalidInput(format!(
            "Unknown model '{spec}': use {} or a path to a GGML file",
            known_names(Kind::Whisper)
        ))
    })?;
    find(file, dirs).ok_or_else(|| {
        DictateError::ModelMissing(format!(
            "Model '{spec}' ({file}) not found in {}. Download it with `media-dictate models download {}`, or pass its path with --model",
            describe(dirs),
            spec.trim().to_ascii_lowercase()
        ))
    })
}

/// The Silero VAD model, if it is in one of `dirs`.
pub fn find_vad(dirs: &[PathBuf]) -> Option<PathBuf> {
    find(VAD_FILE, dirs)
}

/// The first of `dirs` holding `file`.
pub fn find(file: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter().map(|dir| dir.join(file)).find(|p| p.is_file())
}

fn describe(dirs: &[PathBuf]) -> String {
    if dirs.is_empty() {
        return "any cache directory (no home directory found)".to_string();
    }
    dirs.iter()
        .map(|d| d.display().to_string())
        .collect::<Vec<_>>()
        .join(" or ")
}

/// What is installed of a known model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Missing,
    /// The size matches; the content was not hashed.
    Installed,
    /// The SHA-256 matches.
    Verified,
    /// The size or the SHA-256 differs.
    Corrupt,
    Unreadable,
}

/// A known model and the copy the tool would use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Status {
    pub name: &'static str,
    pub file: &'static str,
    pub kind: Kind,
    pub size: u64,
    pub state: State,
    /// The copy the tool would load: the first of the search directories
    /// that holds the file. `null` when none does.
    pub path: Option<PathBuf>,
    /// Whether that copy is in another tool's cache, which is only read.
    pub shared: bool,
    /// Whether dictations with it use the GPU. `null` until it is tried.
    pub gpu: Option<bool>,
}

/// Every known model and what `dirs` hold of it; the first of `dirs` is
/// this tool's own cache. `verify` hashes every copy found.
pub fn statuses(dirs: &[PathBuf], verify: bool) -> Vec<Status> {
    CATALOG
        .iter()
        .map(|model| {
            let found = dirs.iter().position(|dir| dir.join(model.file).is_file());
            let path = found.map(|index| dirs[index].join(model.file));
            let state = path.as_ref().map_or(State::Missing, |path| {
                match install::check(path, model, verify) {
                    Ok(Check::Valid) if verify => State::Verified,
                    Ok(Check::Valid) => State::Installed,
                    Ok(_) => State::Corrupt,
                    Err(_) => State::Unreadable,
                }
            });
            Status {
                name: model.name(),
                file: model.file,
                kind: model.kind,
                size: model.size,
                state,
                path,
                shared: found.is_some_and(|index| index > 0),
                gpu: None,
            }
        })
        .collect()
}

/// A size in MiB, with a decimal below 10.
pub fn size_label(bytes: u64) -> String {
    let mib = bytes as f64 / f64::from(1 << 20);
    if mib < 10.0 {
        format!("{mib:.1} MiB")
    } else {
        format!("{mib:.0} MiB")
    }
}

/// One model per line; `*` marks the one called `selected`.
pub fn write_list(
    out: &mut impl Write,
    statuses: &[Status],
    selected: &str,
) -> std::io::Result<()> {
    let selected = known(selected).map(Known::name);
    for status in statuses {
        let marker = if Some(status.name) == selected {
            '*'
        } else {
            ' '
        };
        let state = serde_json::to_value(status.state)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        let place = match (&status.path, status.shared) {
            (None, _) => format!("media-dictate models download {}", status.name),
            (Some(path), false) => path.display().to_string(),
            (Some(path), true) => {
                format!("{} (media-transcriber-mcp's, read only)", path.display())
            }
        };
        let gpu = if status.gpu == Some(true) {
            ", on the GPU"
        } else {
            ""
        };
        writeln!(
            out,
            "{marker} {:<20} {:>9}  {state:<10} {place}{gpu}",
            status.name,
            size_label(status.size)
        )?;
    }
    Ok(())
}

/// The width of the encoder of `small`.
const SMALL_WIDTH: u32 = 768;

/// Whether the Whisper model at `path` is larger than `small`, going by the
/// width of its encoder. `false` when the file does not say.
pub fn is_larger_than_small(path: &Path) -> bool {
    // The file starts with "ggml" as a number, the size of the vocabulary,
    // and the length and width of the encoder.
    let mut header = [[0; 4]; 4];
    let read =
        std::fs::File::open(path).and_then(|mut file| file.read_exact(header.as_flattened_mut()));
    read.is_ok() && header[0] == *b"lmgg" && u32::from_le_bytes(header[3]) > SMALL_WIDTH
}

/// File name of a model path, for messages and the JSON output.
pub fn file_label(path: &Path) -> String {
    media_transcriber_core::display_name(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two cache directories, the first empty, the second holding `files`.
    fn caches(files: &[&str]) -> (tempfile::TempDir, Vec<PathBuf>) {
        let root = tempfile::tempdir().unwrap();
        let dirs = vec![root.path().join("dictate"), root.path().join("mcp")];
        for dir in &dirs {
            std::fs::create_dir_all(dir).unwrap();
        }
        for file in files {
            std::fs::write(dirs[1].join(file), b"weights").unwrap();
        }
        (root, dirs)
    }

    #[test]
    fn test_known_names_and_aliases() {
        assert_eq!(known_file("base"), Some("ggml-base.bin"));
        assert_eq!(known_file(" Small "), Some("ggml-small.bin"));
        assert_eq!(known_file("turbo"), Some("ggml-large-v3-turbo-q5_0.bin"));
        assert_eq!(known_file("huge"), None);
        // The VAD model is known, but it is not a Whisper model.
        assert_eq!(known_file("vad"), None);
        assert_eq!(known("Silero").map(|m| m.file), Some(VAD_FILE));
    }

    #[test]
    fn test_catalog_is_consistent() {
        for model in &CATALOG {
            assert_eq!(model.sha256.len(), 64, "{}", model.file);
            assert!(
                model
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            );
            assert_eq!(model.revision.len(), 40, "{}", model.file);
            assert!(model.size > 0);
            assert!(model.url().starts_with("https://huggingface.co/"));
            assert!(model.url().ends_with(model.file));
            for name in model.names {
                assert_eq!(known(name), Some(model), "{name}");
            }
        }
        assert_eq!(
            known_names(Kind::Whisper),
            "base, small, medium, large-v3-turbo-q5_0"
        );
        assert_eq!(known_names(Kind::Vad), "vad");
    }

    #[test]
    fn test_urls_are_pinned_to_a_commit() {
        assert_eq!(
            known("base").unwrap().url(),
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.bin"
        );
    }

    #[test]
    fn test_name_found_in_a_later_directory() {
        let (_root, dirs) = caches(&["ggml-base.bin"]);
        assert_eq!(
            resolve_model("base", &dirs).unwrap(),
            dirs[1].join("ggml-base.bin")
        );
    }

    #[test]
    fn test_first_directory_wins() {
        let (_root, dirs) = caches(&["ggml-base.bin"]);
        std::fs::write(dirs[0].join("ggml-base.bin"), b"own copy").unwrap();
        assert_eq!(
            resolve_model("base", &dirs).unwrap(),
            dirs[0].join("ggml-base.bin")
        );
    }

    #[test]
    fn test_missing_known_model_says_where_it_looked() {
        let (_root, dirs) = caches(&[]);
        let err = resolve_model("small", &dirs).unwrap_err();
        assert!(matches!(err, DictateError::ModelMissing(_)), "{err:?}");
        let message = err.to_string();
        assert!(message.contains("ggml-small.bin"), "{message}");
        assert!(
            message.contains(&dirs[1].display().to_string()),
            "{message}"
        );
        assert!(
            message.contains("media-dictate models download small"),
            "{message}"
        );
    }

    #[test]
    fn test_unknown_name_lists_the_known_ones() {
        let err = resolve_model("huge", &[]).unwrap_err();
        assert!(matches!(err, DictateError::InvalidInput(_)), "{err:?}");
        assert_eq!(
            err.to_string(),
            "Unknown model 'huge': use base, small, medium, large-v3-turbo-q5_0 or a path to a GGML file"
        );
    }

    #[test]
    fn test_explicit_path() {
        let (_root, dirs) = caches(&["ggml-base.bin"]);
        let path = dirs[1].join("ggml-base.bin");
        assert_eq!(resolve_model(path.to_str().unwrap(), &[]).unwrap(), path);
        let missing = dirs[0].join("ggml-base.bin");
        let err = resolve_model(missing.to_str().unwrap(), &dirs).unwrap_err();
        assert!(matches!(err, DictateError::ModelMissing(_)), "{err:?}");
    }

    #[test]
    fn test_a_bare_file_name_is_a_path_not_a_cache_lookup() {
        // `ggml-base.bin` is in a cache directory, but a name ending in
        // `.bin` is a path, relative to the working directory, which does
        // not hold it.
        let (_root, dirs) = caches(&["ggml-base.bin"]);
        let err = resolve_model("ggml-base.bin", &dirs).unwrap_err();
        assert!(matches!(err, DictateError::ModelMissing(_)), "{err:?}");
    }

    #[test]
    fn test_vad_model_lookup() {
        let (_root, dirs) = caches(&[VAD_FILE]);
        assert_eq!(find_vad(&dirs), Some(dirs[1].join(VAD_FILE)));
        assert_eq!(find_vad(&dirs[..1]), None);
    }

    #[test]
    fn test_statuses_say_where_each_model_is() {
        let (_root, dirs) = caches(&["ggml-base.bin"]);
        // A copy of the right size in the own cache, which comes first.
        let vad = known("vad").unwrap();
        std::fs::write(dirs[0].join(vad.file), vec![0; vad.size as usize]).unwrap();
        let statuses = statuses(&dirs, false);
        assert_eq!(statuses.len(), CATALOG.len());
        let by_name = |name| statuses.iter().find(|s| s.name == name).unwrap();
        assert_eq!(by_name("base").state, State::Corrupt);
        assert!(by_name("base").shared);
        assert_eq!(by_name("vad").state, State::Installed);
        assert_eq!(by_name("vad").path, Some(dirs[0].join(VAD_FILE)));
        assert!(!by_name("vad").shared);
        assert_eq!(by_name("vad").kind, Kind::Vad);
        assert_eq!(by_name("medium").state, State::Missing);
        assert_eq!(by_name("medium").path, None);
        // Hashing finds the zero-filled copy is not the model.
        let verified = super::statuses(&dirs, true);
        assert_eq!(verified.last().unwrap().state, State::Corrupt);
    }

    #[test]
    fn test_the_list_marks_the_selected_model() {
        let (_root, dirs) = caches(&[]);
        let mut out = Vec::new();
        write_list(&mut out, &statuses(&dirs, false), "turbo").unwrap();
        let text = String::from_utf8(out).unwrap();
        let turbo = text
            .lines()
            .find(|l| l.contains("large-v3-turbo-q5_0"))
            .unwrap();
        assert!(turbo.starts_with('*'), "{text}");
        assert!(
            turbo.contains("547 MiB  missing    media-dictate models download large-v3-turbo-q5_0"),
            "{text}"
        );
        assert_eq!(text.lines().filter(|l| l.starts_with('*')).count(), 1);
    }

    #[test]
    fn test_the_list_says_which_models_use_the_gpu() {
        let (_root, dirs) = caches(&["ggml-base.bin", "ggml-small.bin"]);
        let mut statuses = statuses(&dirs, false);
        statuses[0].gpu = Some(true);
        statuses[1].gpu = Some(false);
        let mut out = Vec::new();
        write_list(&mut out, &statuses, "small").unwrap();
        let text = String::from_utf8(out).unwrap();
        let on_gpu: Vec<&str> = text.lines().filter(|l| l.contains("GPU")).collect();
        assert_eq!(on_gpu.len(), 1, "{text}");
        assert!(on_gpu[0].starts_with("  base"), "{text}");
    }

    #[test]
    fn test_the_size_of_a_model_is_in_its_header() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ggml-custom.bin");
        let is_larger = |header: &[u8]| {
            std::fs::write(&path, header).unwrap();
            is_larger_than_small(&path)
        };
        let header = |width: u32| {
            let numbers = [0x6767_6d6c, 51_866, 1_500, width];
            numbers.map(u32::to_le_bytes).concat()
        };
        assert!(is_larger(&header(1_280)), "large-v3-turbo");
        assert!(is_larger(&header(1_024)), "medium");
        assert!(!is_larger(&header(768)), "small");
        assert!(!is_larger(&header(512)), "base");
        assert!(!is_larger(b"not a model, whatever it is"));
        assert!(!is_larger(b"lmgg"));
        assert!(!is_larger_than_small(&dir.path().join("missing.bin")));
    }

    #[test]
    fn test_size_labels() {
        assert_eq!(size_label(885_098), "0.8 MiB");
        assert_eq!(size_label(147_951_465), "141 MiB");
        assert_eq!(size_label(1_533_763_059), "1463 MiB");
    }

    #[test]
    fn test_search_dirs_end_with_the_mcp_cache() {
        if let Some(last) = search_dirs().last() {
            assert!(last.ends_with(".cache/media-transcriber-mcp"), "{last:?}");
        }
    }
}
