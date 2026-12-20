# media-transcriber-dictate

Dictation for terminal coding agents, transcribed on this machine. You speak,
the text appears in your prompt, and nothing is sent until you press Enter.
The audio never leaves the computer: it is decoded locally with
[media-transcriber-core](https://github.com/raultov/media-transcriber-core),
the same Whisper engine as
[media-transcriber-mcp](https://github.com/raultov/media-transcriber-mcp).

> **Status: in development.** `media-dictate` records from the microphone
> and writes what was said, in a terminal or for another program, and the
> OpenCode plugin in [`plugins/opencode`](plugins/opencode) dictates into the
> prompt. Checked on Ubuntu 26.04; not published yet. OpenCode comes first;
> Claude Code follows with the same binary.

## Why

Claude Code's own dictation (`/voice`) streams the audio to Anthropic's
servers, and only works when you sign in with a claude.ai account: not with
an API key, Amazon Bedrock, Google Cloud or Microsoft Foundry. This tool
works with any of them, offline.

## Install

```bash
cargo install --path . --locked     # installs `media-dictate`
```

On Linux, building needs the ALSA headers: `sudo apt install libasound2-dev`
on Debian and Ubuntu, `sudo dnf install alsa-lib-devel` on Fedora. macOS and
Windows need nothing extra.

```bash
media-dictate doctor                  # is this machine ready to dictate?
media-dictate models download base    # unless media-transcriber-mcp has it already
media-dictate record --language es    # speak; Enter stops, Esc cancels
```

## Dictate

```bash
media-dictate record                          # language detected, model `base`
media-dictate record -l en -m small --output json
media-dictate record -d "USB Microphone" --seconds 10
media-dictate devices list                    # `*` marks the system's default input
```

`record` records from the default input, or the one `--device` names by its
name or id as `devices list` shows them, and writes the text to stdout. In
a terminal, Enter stops and transcribes, and Esc or Ctrl+C cancel; when
stdin is not a terminal, a line or the end of stdin stops. It also stops
after `--seconds`, or at `--max-seconds` (120 by default, 600 at most),
which is reported as a warning before the text. While it records, stderr
says which input is open. The terminal is always restored, also when the
recording is killed with `SIGTERM`, `SIGHUP` or `SIGINT`, which cancel it.

The audio only lives in memory, converted to 16 kHz mono as it arrives, and
is dropped after the transcription: no audio file is written. A bad option
or a missing model fails before the microphone opens. If audio is lost or
the input fails while recording, nothing is kept.

On Linux the default input is ALSA's `default`, which PipeWire or
PulseAudio route to the input chosen in the system settings. If that input
disappears while recording, PipeWire moves the recording to another input
without reporting it, so the recording goes on from there.

## Models

```bash
media-dictate models list              # where each model is; `*` marks the one in use
media-dictate models list --verify     # also checks every SHA-256
media-dictate models download small    # base, small, medium, large-v3-turbo-q5_0, vad
```

Models are given by name or by path. Names are looked up in
`~/.cache/media-transcriber-dictate/` and then, read-only, in
`~/.cache/media-transcriber-mcp/`, where media-transcriber-mcp downloads
them; the working directory is never searched. Silero VAD (`vad`) cuts the
silence out when it is installed; `--no-vad` turns it off.

`models download` is the only command that uses the network, and only
through `curl`. If a copy with the right SHA-256 is already installed,
media-transcriber-mcp's included, it downloads nothing. Otherwise it
fetches the file from a fixed Hugging Face commit into this tool's cache,
through a temporary file that only takes the model's name once its size and
SHA-256 match. It never writes to media-transcriber-mcp's cache.

## Settings

`~/.config/media-transcriber-dictate/config.toml`, or the same under
`$XDG_CONFIG_HOME`, on every platform. Arguments override it; what neither
sets takes its default. No other settings file is read, so a repository
cannot change how you dictate.

```toml
language = "es"                # or "auto"
model = "small"                # or an absolute path to a GGML file
device = "USB Microphone"      # name or id from `devices list`
max_seconds = 120
prompt = "Kafka, PostgreSQL, Kubernetes"   # vocabulary hint
vad = true
gpu = true
```

An unknown setting or a bad value is an error that names the file.

## Doctor

`media-dictate doctor` shows the version, the backend, the settings file,
and the model, VAD model and input the settings select, with what to do
about anything missing. `--mic-test` also records 3 s and measures the
level; nothing is recorded without it. It exits 3 when the model is
missing and 7 when there is no input, so a script can check.

## Output and exit codes

stdout only carries the result: the text, or one line of JSON with
`--output json`; the JSON of a transcription holds the text, the language
asked for, the duration, the model, the effective backend, the warnings and
the timings. Status and warnings go to stderr. whisper.cpp's own
diagnostics are silenced; `--native-logs` keeps them on stderr.

| Code | Meaning |
|---|---|
| 0 | Done: text written |
| 1 | Other failure, such as a failed download |
| 2 | Command-line usage error |
| 3 | The Whisper model is missing or cannot be loaded |
| 4 | Invalid audio, option or setting |
| 5 | Decoding failed |
| 6 | No speech: nothing written, nothing to insert |
| 7 | The microphone could not record, or audio was lost while it did |
| 8 | Cancelled: nothing written |

## Diagnostic: transcribe a WAV file

```bash
media-dictate transcribe clip.wav --language es
media-dictate transcribe clip.wav --language en --output json
```

The file must be 16 kHz mono 16-bit PCM; anything else is refused with the
ffmpeg command that converts it. `transcribe` ignores the settings file, so
its result only depends on its arguments; it is hidden from `--help` and is
not a stable interface.

## OpenCode

[`plugins/opencode`](plugins/opencode) adds `<leader>d` to OpenCode: start
recording, stop with `<leader>d` or Enter, cancel with Esc. The footer shows
`● REC` once the microphone is open. The text is appended to the draft
through OpenCode's external editor, with `media-dictate insert` standing in
for the editor, so nothing is sent. The plugin runs `media-dictate serve`,
which keeps the model loaded between dictations and speaks the JSON-lines
protocol in [`docs/serve-protocol.md`](docs/serve-protocol.md).
[`docs/opencode-compatibility.md`](docs/opencode-compatibility.md) explains
the mechanism, the checked OpenCode versions and the known limitations.

## Development

The quality gates are `make check`: formatting, clippy with `-D warnings`,
tests, docs, duplication at 0 % and a publish dry-run.

`tests/equivalence.rs` checks that `media-dictate` writes exactly the text
media-transcriber-mcp returns for the same audio, model and settings, with
neither ffmpeg nor yt-dlp on `PATH`. It is ignored by default because it
needs the MCP's reference corpus and a model:

```bash
MT_E2E_CORPUS=../e2e-corpus MT_E2E_MODEL=~/.cache/media-transcriber-mcp/ggml-base.bin \
    cargo test --release --test equivalence -- --ignored
```

Locally this repository usually sits in a `media-transcriber/` Cargo
workspace next to media-transcriber-core; see `AGENTS.md`.

## License

MIT
