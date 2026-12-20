# media-transcriber-dictate

Dictation for terminal coding agents, transcribed on this machine. You speak,
the text appears in your prompt, and nothing is sent until you press Enter.
The audio never leaves the computer: it is decoded locally with
[media-transcriber-core](https://github.com/raultov/media-transcriber-core),
the same Whisper engine as
[media-transcriber-mcp](https://github.com/raultov/media-transcriber-mcp).

> **Status: in development.** Microphone capture is not there yet. The
> binary, `media-dictate`, can transcribe a WAV file, as a diagnostic, and
> the OpenCode plugin in [`plugins/opencode`](plugins/opencode) inserts a
> fixed text into the prompt, as a proof of concept. OpenCode comes first;
> Claude Code follows with the same binary.

## Why

Claude Code's own dictation (`/voice`) streams the audio to Anthropic's
servers, and only works when you sign in with a claude.ai account: not with
an API key, Amazon Bedrock, Google Cloud or Microsoft Foundry. This tool
works with any of them, offline.

## Diagnostic: transcribe a WAV file

```bash
cargo install --path . --locked     # installs `media-dictate`
media-dictate transcribe clip.wav --language es
media-dictate transcribe clip.wav --language en --output json
```

The file must be 16 kHz mono 16-bit PCM; anything else is refused with the
ffmpeg command that converts it. `transcribe` is hidden from `--help` and is
not a stable interface.

Models are given by name (`base`, the default, `small`, `medium`,
`large-v3-turbo-q5_0`) or by path. Names are looked up in
`~/.cache/media-transcriber-dictate/` and then, read-only, in
`~/.cache/media-transcriber-mcp/`, where media-transcriber-mcp downloads
them. Nothing is downloaded, and the working directory is never searched.
Silero VAD is used when `ggml-silero-v6.2.0.bin` is in one of those
directories; `--no-vad` turns it off.

stdout only carries the result, the text or one JSON object, and stderr the
warnings. whisper.cpp's own diagnostics are silenced; `--native-logs` keeps
them on stderr. Exit codes:

| Code | Meaning |
|---|---|
| 0 | Text written |
| 1 | Other failure |
| 2 | Command-line usage error |
| 3 | The Whisper model is missing or cannot be loaded |
| 4 | Invalid audio or option |
| 5 | Decoding failed |
| 6 | No speech: nothing written, nothing to insert |

## OpenCode

[`plugins/opencode`](plugins/opencode) adds `<leader>d` to OpenCode: start
recording, stop with `<leader>d` or Enter, cancel with Esc. The text is
appended to the draft through OpenCode's external editor, with
`media-dictate insert` standing in for the editor, so nothing is sent.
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
