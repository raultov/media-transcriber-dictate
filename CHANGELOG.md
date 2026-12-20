# Changelog

All notable changes to this crate are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.0.0/) and the crate uses
[Semantic Versioning](https://semver.org/).

## [0.1.0] - unreleased

### Added

- `record` is public: it records from the microphone and writes the text.
  In a terminal Enter stops and Esc or Ctrl+C cancel (exit code `8`), in
  raw mode; the terminal is always restored, and `SIGTERM`, `SIGHUP` or
  `SIGINT` while recording cancel too.
- User settings in `~/.config/media-transcriber-dictate/config.toml` (or
  under `$XDG_CONFIG_HOME`): language, model, device, max_seconds, prompt,
  vad and gpu. Arguments override them. No project settings are read.
- `models list` (`--verify` checks the SHA-256) and `models download`: from
  a pinned Hugging Face commit with curl, through a temporary file
  published only when its size and SHA-256 match. A verified copy already
  installed, media-transcriber-mcp's included, is used as is; that cache is
  never written to.
- `doctor`: version, backend, settings, model, VAD and input, exiting 3 or
  7 when something is missing; `--mic-test` records 3 s to measure the
  level.
- Microphone capture with cpal: the default input or a named one, any
  sample format, rate and channel count, mixed down to mono and converted
  to 16 kHz with rubato as the audio arrives. The audio callback only
  queues samples in a bounded ring buffer; lost audio or a failing input
  discards the recording. A recording stops on Enter, after a duration or
  at a limit (120 s by default), and dropping it closes the input.
- `devices list`: the audio inputs, the default marked, as text or JSON.
- Exit code `7`: the microphone could not record, or audio was lost.
- OpenCode plugin (`plugins/opencode`, proof of concept): `<leader>d`,
  the palette or `/dictate` start recording; `<leader>d` or Enter stop, Esc
  cancels; a fixed text is appended to the draft without sending it. Refused
  in shell mode. `scripts/check_opencode.py` checks 16 scenarios in an
  isolated OpenCode through tmux.
- Hidden `insert <text file> <draft>` command: stands in for the editor a
  client opens with `VISUAL`, appending the text to the draft byte for byte
  and deleting the text file.

- `media-dictate` binary, with a hidden diagnostic, `transcribe <wav>`,
  which transcribes a 16 kHz mono 16-bit WAV file with
  media-transcriber-core and writes the text or one JSON object to stdout.
  It gets the same text as media-transcriber-mcp for the same audio, model
  and settings, without network, ffmpeg or yt-dlp.
- Models by name from the dictation cache or, read-only, from
  media-transcriber-mcp's, or by path. Nothing is downloaded while
  dictating, and the working directory is never searched.
- Stable exit codes, including `6` for audio without speech.
- whisper.cpp's own diagnostics are kept off stderr (media-transcriber-core
  0.1.1); `--native-logs` shows them.

## [0.0.1] - 2026-12-20

Placeholder reserving the crate name.
