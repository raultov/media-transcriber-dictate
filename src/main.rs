//! `media-dictate`: dictation for terminal coding agents, transcribed on
//! this machine with media-transcriber-core.

mod audio;
mod cli;
mod config;
mod crash;
mod doctor;
mod draft;
mod error;
mod gpu;
mod install;
mod keys;
mod languages;
mod models;
mod record;
mod serve;
mod transcribe;

use clap::Parser;

fn main() -> std::process::ExitCode {
    crash::keep_memory_out_of_reports();
    cli::run(cli::Cli::parse())
}
