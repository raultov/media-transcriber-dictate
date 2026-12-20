//! Placeholder: reserves the crate name until the first usable release.

use std::process::ExitCode;

fn main() -> ExitCode {
    eprintln!(
        "media-transcriber-dictate {} is a placeholder and does nothing yet; \
         see https://crates.io/crates/media-transcriber-dictate",
        env!("CARGO_PKG_VERSION")
    );
    ExitCode::FAILURE
}
