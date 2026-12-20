//! Finds the model files on this machine. Nothing is downloaded.
//!
//! A model is given by name, looked up in the dictation tool's cache and
//! then, read-only, in the one `media-transcriber-mcp` downloads to, or by
//! an explicit path. The working directory is never searched, so a
//! repository cannot plant weights that get loaded.

use std::path::{Path, PathBuf};

use crate::error::DictateError;

/// Whisper models known by name: the names (aliases after the first) and
/// the GGML file `media-transcriber-mcp` downloads them as.
const KNOWN_MODELS: [(&[&str], &str); 4] = [
    (&["base"], "ggml-base.bin"),
    (&["small"], "ggml-small.bin"),
    (&["medium"], "ggml-medium.bin"),
    (
        &["large-v3-turbo-q5_0", "large-v3-turbo", "turbo"],
        "ggml-large-v3-turbo-q5_0.bin",
    ),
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

/// The GGML file for a model `name`, if it is a known one.
fn known_file(name: &str) -> Option<&'static str> {
    let name = name.trim().to_ascii_lowercase();
    KNOWN_MODELS
        .iter()
        .find(|(names, _)| names.contains(&name.as_str()))
        .map(|(_, file)| *file)
}

fn known_names() -> String {
    KNOWN_MODELS
        .iter()
        .map(|(names, _)| names[0])
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether `spec` names a file rather than a model.
fn is_path(spec: &str) -> bool {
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
            known_names()
        ))
    })?;
    find(file, dirs).ok_or_else(|| {
        DictateError::ModelMissing(format!(
            "Model '{spec}' ({file}) not found in {}. Download it with media-transcriber-mcp, or pass its path with --model",
            describe(dirs)
        ))
    })
}

/// The Silero VAD model, if it is in one of `dirs`.
pub fn find_vad(dirs: &[PathBuf]) -> Option<PathBuf> {
    find(VAD_FILE, dirs)
}

fn find(file: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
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
    fn test_search_dirs_end_with_the_mcp_cache() {
        if let Some(last) = search_dirs().last() {
            assert!(last.ends_with(".cache/media-transcriber-mcp"), "{last:?}");
        }
    }
}
