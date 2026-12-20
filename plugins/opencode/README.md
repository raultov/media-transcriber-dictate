# OpenCode plugin for media-dictate

Dictate into the OpenCode prompt. The audio is transcribed on this machine by
`media-dictate`; the text lands in the draft and nothing is sent until you
press Enter.

> **In development.** Checked on OpenCode 2.6.6 on Ubuntu 26.04; not
> published yet.

## Install from a checkout

Build and install `media-dictate` (`cargo install --path . --locked` in the
repository root), check it with `media-dictate doctor`, and install a model
if it says one is missing (`media-dictate models download base`). Then add
the plugin to OpenCode's `cli.json` (`~/.config/opencode/cli.json`), so it
runs in your terminal even against a remote server:

```json
{
  "plugins": [
    {
      "package": "/path/to/media-transcriber-dictate/plugins/opencode",
      "options": {
        "binary": "/path/to/media-dictate",
        "bind": "<leader>d"
      }
    }
  ]
}
```

| Option | Default | Meaning |
|---|---|---|
| `binary` | `media-dictate` on `PATH` | The binary. Its path may not contain a space: OpenCode splits `VISUAL` on spaces |
| `bind` | `<leader>d` | The key that starts and stops dictation |
| `language`, `model`, `device` | media-dictate's settings | Override `~/.config/media-transcriber-dictate/config.toml` for OpenCode only |

## Use

| Key | Action |
|---|---|
| `<leader>d` (`Ctrl+X`, `D`), palette **Dictar**, or `/dictate` on an empty prompt | Start recording |
| `<leader>d` or Enter while recording | Stop and insert at the end of the draft |
| Esc while recording or transcribing | Cancel |

The prompt footer shows `◌ abriendo micrófono…` until the microphone is
open, then `● REC 0:03`: start speaking then. While the text is on its way it
shows `transcribiendo…`, and Enter does nothing, so the draft cannot be sent
without the dictation. Dictation is refused in shell mode.

The plugin starts `media-dictate serve` the first time you dictate and keeps
it until OpenCode exits, so the model stays loaded between dictations. How
the text gets into the draft, the checked scenarios and the known limitations
are in [`docs/opencode-compatibility.md`](../../docs/opencode-compatibility.md);
the protocol is in [`docs/serve-protocol.md`](../../docs/serve-protocol.md).

## Development

```bash
bun install          # or npm install
bun run typecheck
npm test             # the protocol module, with Node 23.6 or later
python3 scripts/check_opencode.py --binary ../../target/release/media-dictate \
    --clip clip.wav --clip-text "words said in the clip"
```

The check script drives an isolated OpenCode in tmux and needs `tmux` and
`opencode` on `PATH`; `--clip` also needs PipeWire's `pw-loopback` and
`pw-play`.
