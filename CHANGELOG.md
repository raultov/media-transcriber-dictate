# Changelog

All notable changes to this crate are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.0.0/) and the crate uses
[Semantic Versioning](https://semver.org/).

## [0.1.0] - unreleased

### Added

- OpenCode plugin (`plugins/opencode`, proof of concept): `<leader>d`,
  the palette or `/dictate` start recording; `<leader>d` or Enter stop, Esc
  cancels; a fixed text is appended to the draft without sending it. Refused
  in shell mode. `scripts/check_opencode.py` checks 16 scenarios in an
  isolated OpenCode through tmux.
- Hidden `insert <text file> <draft>` command: stands in for the editor a
  client opens with `VISUAL`, appending the text to the draft byte for byte
  and deleting the text file.

- `media-dictate` binary. Its only command so far is a hidden diagnostic,
  `transcribe <wav>`, which transcribes a 16 kHz mono 16-bit WAV file with
  media-transcriber-core and writes the text or one JSON object to stdout.
  It gets the same text as media-transcriber-mcp for the same audio, model
  and settings, without network, ffmpeg or yt-dlp.
- Models by name from the dictation cache or, read-only, from
  media-transcriber-mcp's, or by path. Nothing is downloaded and the working
  directory is never searched.
- Stable exit codes, including `6` for audio without speech.
- whisper.cpp's own diagnostics are kept off stderr (media-transcriber-core
  0.1.1); `--native-logs` shows them.

## [0.0.1] - 2026-12-20

Placeholder reserving the crate name.
