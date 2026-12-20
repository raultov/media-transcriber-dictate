//! Verifies and downloads the known models: the only part of this tool that
//! touches the network, and only through `curl`, when the user runs
//! `models download`.

use std::fs::File;
use std::io::{IsTerminal as _, Read as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest as _, Sha256};

use crate::error::DictateError;
use crate::models::Known;

/// What a file on disk is, compared with the model it should hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Valid,
    /// Its size differs: an interrupted download or another file.
    WrongSize(u64),
    /// The right size, but not the right bytes.
    WrongHash,
}

impl std::fmt::Display for Check {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Valid => write!(f, "verified"),
            Self::WrongSize(size) => write!(f, "wrong size, {size} bytes"),
            Self::WrongHash => write!(f, "wrong SHA-256"),
        }
    }
}

/// Compares `path` with `model`: the size, then, if `hash`, the SHA-256,
/// which reads the whole file.
pub fn check(path: &Path, model: &Known, hash: bool) -> std::io::Result<Check> {
    let size = std::fs::metadata(path)?.len();
    if size != model.size {
        return Ok(Check::WrongSize(size));
    }
    if hash && sha256_file(path)? != model.sha256 {
        return Ok(Check::WrongHash);
    }
    Ok(Check::Valid)
}

/// SHA-256 of a file, lowercase hex.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Where a model ended up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub path: PathBuf,
    /// False when a verified copy was already there.
    pub downloaded: bool,
    /// Copies found that do not match, left as they are.
    pub warnings: Vec<String>,
}

/// Makes `model` available: a verified copy in one of `dirs`, or else a
/// download with `fetch` into the first, this tool's own cache. Only that
/// one is written to; a bad copy elsewhere, such as in
/// media-transcriber-mcp's cache, is left as it is, and the new copy takes
/// precedence because its directory is searched first.
///
/// The download goes to a temporary file next to the destination, and only
/// replaces it once its size and SHA-256 match.
pub fn install(
    model: &Known,
    dirs: &[PathBuf],
    fetch: impl FnOnce(&str, &Path) -> Result<(), String>,
) -> Result<Installed, DictateError> {
    let own = dirs.first().ok_or_else(|| {
        DictateError::Download("No home directory to keep the models in".to_string())
    })?;
    let mut warnings = Vec::new();
    for dir in dirs {
        let path = dir.join(model.file);
        if !path.is_file() {
            continue;
        }
        match check(&path, model, true).map_err(|e| io_error(&path, &e))? {
            Check::Valid => {
                return Ok(Installed {
                    path,
                    downloaded: false,
                    warnings,
                });
            }
            mismatch => warnings.push(format!(
                "{} does not hold the expected model ({mismatch}); it is left as it is",
                path.display()
            )),
        }
    }

    std::fs::create_dir_all(own).map_err(|e| io_error(own, &e))?;
    let partial = Partial(own.join(format!(".{}.part-{}", model.file, std::process::id())));
    fetch(&model.url(), &partial.0).map_err(DictateError::Download)?;
    match check(&partial.0, model, true).map_err(|e| io_error(&partial.0, &e))? {
        Check::Valid => {}
        mismatch => {
            return Err(DictateError::Download(format!(
                "The download of {} is not the expected file ({mismatch}), so it was discarded",
                model.file
            )));
        }
    }
    let path = own.join(model.file);
    partial.publish(&path)?;
    Ok(Installed {
        path,
        downloaded: true,
        warnings,
    })
}

fn io_error(path: &Path, error: &std::io::Error) -> DictateError {
    DictateError::Download(format!("{}: {error}", path.display()))
}

/// A download in progress, deleted unless it is published.
struct Partial(PathBuf);

impl Partial {
    fn publish(self, to: &Path) -> Result<(), DictateError> {
        std::fs::rename(&self.0, to).map_err(|e| io_error(to, &e))
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        // Gone already once published.
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Downloads `url` to `dest` with `curl`, over HTTPS only, redirects
/// included. Shows curl's progress bar when stderr is a terminal.
pub fn curl(url: &str, dest: &Path) -> Result<(), String> {
    let mut command = Command::new("curl");
    command.args([
        "--location",
        "--fail",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
    ]);
    if std::io::stderr().is_terminal() {
        command.arg("--progress-bar");
    } else {
        command.args(["--silent", "--show-error"]);
    }
    let status = command
        .arg("--output")
        .arg(dest)
        .arg(url)
        .status()
        .map_err(|e| {
            format!("Cannot run curl ({e}). Install curl, or download {url} and pass its path with --model")
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("curl could not download {url} ({status})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Kind;

    const CONTENT: &[u8] = b"model weights";
    /// SHA-256 of [`CONTENT`].
    const CONTENT_SHA256: &str = "a2d42c4aa884e21216cbb8da4c7ba2fcf9b6033b2331666e666145c24caf7a38";

    fn model() -> Known {
        Known {
            names: &["test"],
            file: "ggml-test.bin",
            kind: Kind::Whisper,
            size: CONTENT.len() as u64,
            sha256: CONTENT_SHA256,
            repo: "example/models",
            revision: "0000000000000000000000000000000000000000",
        }
    }

    /// The dictation cache and the MCP's, both empty.
    fn dirs() -> (tempfile::TempDir, Vec<PathBuf>) {
        let root = tempfile::tempdir().unwrap();
        let dirs = vec![root.path().join("dictate"), root.path().join("mcp")];
        std::fs::create_dir_all(&dirs[1]).unwrap();
        (root, dirs)
    }

    fn serve(content: &'static [u8]) -> impl FnOnce(&str, &Path) -> Result<(), String> {
        move |url, dest| {
            assert!(url.ends_with("/ggml-test.bin"), "{url}");
            std::fs::write(dest, content).map_err(|e| e.to_string())
        }
    }

    fn never(_: &str, _: &Path) -> Result<(), String> {
        panic!("nothing should be downloaded")
    }

    fn files_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn test_sha256_of_a_file() {
        let (_root, dirs) = dirs();
        let path = dirs[1].join("f");
        std::fs::write(&path, CONTENT).unwrap();
        assert_eq!(sha256_file(&path).unwrap(), CONTENT_SHA256);
        std::fs::write(&path, b"").unwrap();
        assert_eq!(
            sha256_file(&path).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn test_check_compares_size_then_hash() {
        let (_root, dirs) = dirs();
        let path = dirs[1].join("f");
        std::fs::write(&path, CONTENT).unwrap();
        assert_eq!(check(&path, &model(), true).unwrap(), Check::Valid);
        std::fs::write(&path, b"model weighTs").unwrap();
        assert_eq!(check(&path, &model(), false).unwrap(), Check::Valid);
        assert_eq!(check(&path, &model(), true).unwrap(), Check::WrongHash);
        std::fs::write(&path, b"short").unwrap();
        assert_eq!(check(&path, &model(), true).unwrap(), Check::WrongSize(5));
    }

    #[test]
    fn test_downloads_into_the_own_cache() {
        let (_root, dirs) = dirs();
        let installed = install(&model(), &dirs, serve(CONTENT)).unwrap();
        assert_eq!(installed.path, dirs[0].join("ggml-test.bin"));
        assert!(installed.downloaded && installed.warnings.is_empty());
        assert_eq!(std::fs::read(&installed.path).unwrap(), CONTENT);
        assert_eq!(files_in(&dirs[0]), ["ggml-test.bin"]);
    }

    #[test]
    fn test_a_verified_copy_in_the_mcp_cache_is_used_as_is() {
        let (_root, dirs) = dirs();
        std::fs::write(dirs[1].join("ggml-test.bin"), CONTENT).unwrap();
        let installed = install(&model(), &dirs, never).unwrap();
        assert_eq!(installed.path, dirs[1].join("ggml-test.bin"));
        assert!(!installed.downloaded);
        assert!(
            !dirs[0].exists(),
            "nothing is created when nothing is downloaded"
        );
    }

    #[test]
    fn test_a_bad_shared_copy_is_left_alone_and_a_good_one_downloaded() {
        let (_root, dirs) = dirs();
        let shared = dirs[1].join("ggml-test.bin");
        std::fs::write(&shared, b"model weighTs").unwrap();
        let installed = install(&model(), &dirs, serve(CONTENT)).unwrap();
        assert_eq!(installed.path, dirs[0].join("ggml-test.bin"));
        assert_eq!(std::fs::read(&shared).unwrap(), b"model weighTs");
        assert_eq!(installed.warnings.len(), 1);
        assert!(
            installed.warnings[0].contains("wrong SHA-256"),
            "{:?}",
            installed.warnings
        );
    }

    #[test]
    fn test_a_bad_own_copy_is_replaced() {
        let (_root, dirs) = dirs();
        std::fs::create_dir_all(&dirs[0]).unwrap();
        std::fs::write(dirs[0].join("ggml-test.bin"), b"partial").unwrap();
        let installed = install(&model(), &dirs, serve(CONTENT)).unwrap();
        assert!(installed.downloaded);
        assert_eq!(std::fs::read(&installed.path).unwrap(), CONTENT);
        assert_eq!(files_in(&dirs[0]), ["ggml-test.bin"]);
    }

    #[test]
    fn test_a_bad_download_is_discarded_and_the_old_file_kept() {
        let (_root, dirs) = dirs();
        std::fs::create_dir_all(&dirs[0]).unwrap();
        std::fs::write(dirs[0].join("ggml-test.bin"), b"partial").unwrap();
        let err = install(&model(), &dirs, serve(b"model weighTs")).unwrap_err();
        assert!(err.to_string().contains("wrong SHA-256"), "{err}");
        assert_eq!(files_in(&dirs[0]), ["ggml-test.bin"]);
        assert_eq!(
            std::fs::read(dirs[0].join("ggml-test.bin")).unwrap(),
            b"partial"
        );
    }

    #[test]
    fn test_a_failed_download_leaves_no_partial_file() {
        let (_root, dirs) = dirs();
        let fail = |_: &str, dest: &Path| {
            std::fs::write(dest, b"half").unwrap();
            Err("connection reset".to_string())
        };
        let err = install(&model(), &dirs, fail).unwrap_err();
        assert_eq!(err.to_string(), "connection reset");
        assert!(files_in(&dirs[0]).is_empty());
    }

    #[test]
    fn test_no_home_directory_is_an_error() {
        let err = install(&model(), &[], never).unwrap_err();
        assert!(err.to_string().contains("No home directory"), "{err}");
    }
}
