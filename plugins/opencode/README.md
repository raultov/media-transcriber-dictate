# OpenCode plugin for media-dictate

Dictate into the OpenCode prompt. The audio is transcribed on this machine by
`media-dictate`; the text lands in the draft and nothing is sent until you
press Enter.

Checked on OpenCode 2.6.6 on Ubuntu 26.04.

## Install

```bash
npx @raultov/opencode-media-dictate
```

That installs `media-dictate` if it is missing (with Homebrew, else npm),
downloads the `base` Whisper model if no model is installed, and adds this
plugin to OpenCode. It shows and asks before each step; `--yes` skips the
questions. `npx @raultov/opencode-media-dictate remove` takes the plugin out
again.

By hand:

1. Install `media-dictate`: `brew install raultov/tap/media-transcriber-dictate`
   (on Homebrew 7, first `brew trust --formula raultov/tap/media-transcriber-dictate`),
   `npm install -g @raultov/media-transcriber-dictate`, or another way from
   the [main README](https://github.com/raultov/media-transcriber-dictate#install).
2. Run `media-dictate doctor`, and `media-dictate models download base` if it
   says the model is missing.
3. `opencode plugin add @raultov/opencode-media-dictate`.

The plugin looks for `media-dictate` on PATH, then in `~/.cargo/bin` and
Homebrew's directories. Pin a version with
`@raultov/opencode-media-dictate@0.1.0`.

### Options

`opencode plugin add` gives the plugin no options. To set them, list it in
OpenCode's `cli.json` (`~/.config/opencode/cli.json`) instead, where a
terminal-only plugin also stays active against a remote server:

```json
{
  "plugins": [
    {
      "package": "@raultov/opencode-media-dictate",
      "options": { "binary": "/path/to/media-dictate", "bind": "<leader>d" }
    }
  ]
}
```

| Option | Default | Meaning |
|---|---|---|
| `binary` | found as above | The binary. Its path may not contain a space: OpenCode splits `VISUAL` on spaces |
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
npm test             # protocol, binary lookup and setup, with Node 23.6 or later
python3 scripts/check_opencode.py --binary ../../target/release/media-dictate \
    --clip clip.wav --clip-text "words said in the clip"
```

The check script drives an isolated OpenCode in tmux and needs `tmux` and
`opencode` on `PATH`; `--clip` also needs PipeWire's `pw-loopback` and
`pw-play`. `--package` checks an `npm pack` tarball instead of this
checkout, as npm would install it.
