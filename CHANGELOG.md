# Changelog

All notable changes to this crate are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.0.0/) and the crate uses
[Semantic Versioning](https://semver.org/).

## [0.2.0] - 2026-12-25

### Added

- `language` and `--language` take several codes, such as `es,en,ru`, to
  detect the language among them and never write in another one.
- `serve` remembers the language of the last dictation that left no doubt,
  and leans towards it unless it clearly hears another. It settles most
  dictations of a second or two, which a small model could write in a
  language nobody spoke.

### Changed

- The `language` of the JSON output and of the protocol's `final` is the one
  of the text, also when it was detected. It used to be `null` then; now it
  only is when there was no speech to detect it in.

## [0.1.0] - 2026-12-20

### Added

- Distribution with dist, as media-transcriber-mcp: archives for Linux
  (x86_64, aarch64), macOS (Apple Silicon, Intel) and Windows, shell and
  PowerShell installers, the npm package `@raultov/media-transcriber-dictate`
  and the Homebrew formula `raultov/tap/media-transcriber-dictate`, on `vX.Y.Z`
  tags, after a preflight of the tag and CHANGELOG and every quality gate.
- The OpenCode plugin is published on npm as `@raultov/opencode-media-dictate`,
  on `opencode-vX.Y.Z` tags. `opencode plugin add` installs it, and
  `npx @raultov/opencode-media-dictate` installs the binary, a model and the
  plugin in one go. It finds `media-dictate` on its own when OpenCode gives it
  no options.
- Hidden `serve` command: dictation for a client plugin, as JSON lines on
  stdin and stdout (protocol version 1, `docs/serve-protocol.md`). It opens
  the microphone only on `start`, loads the model while recording on a
  worker thread, keeps it between dictations and frees it after 10 minutes
  idle. Every start ends in one `final`, `cancelled` or `error`; a cancel
  during the transcription drops its result; the end of stdin closes the
  microphone and ends the process.
- The OpenCode plugin dictates for real through `media-dictate serve`,
  started on first use. `● REC` shows once the microphone is open; Esc also
  cancels while transcribing, and Enter does nothing until the text is in
  the draft. Errors show as toasts with the draft unchanged, and a server
  that dies is started again next time. Options `language`, `model` and
  `device`. The check script runs 27 scenarios, staged with a fake server
  or with the real binary and a clip.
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
- OpenCode plugin (`plugins/opencode`): `<leader>d`, the palette or
  `/dictate` start recording; `<leader>d` or Enter stop, Esc cancels; the
  text is appended to the draft without sending it. Refused in shell mode.
  `scripts/check_opencode.py` checks it in an isolated OpenCode through
  tmux.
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
