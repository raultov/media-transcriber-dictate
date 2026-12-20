# OpenCode plugin for media-dictate

Dictate into the OpenCode prompt. The audio is transcribed on this machine by
`media-dictate`; the text lands in the draft and nothing is sent until you
press Enter.

> **Proof of concept (phase 4A).** There is no microphone yet: stopping
> inserts the fixed text «Prueba de dictado». It validates the keys, the
> recording mode and the insertion into the draft. Not published.

## Install from a checkout

Build `media-dictate` (`cargo build --release` in the repository root), then
add the plugin to OpenCode's `cli.json` (`~/.config/opencode/cli.json`), so it
runs in your terminal even against a remote server:

```json
{
  "plugins": [
    {
      "package": "/path/to/media-transcriber-dictate/plugins/opencode",
      "options": {
        "binary": "/path/to/target/release/media-dictate",
        "bind": "<leader>d"
      }
    }
  ]
}
```

`binary` defaults to `media-dictate` on `PATH`, and `bind` to `<leader>d`.
Neither path may contain a space: OpenCode splits `VISUAL` on spaces.

## Use

| Key | Action |
|---|---|
| `<leader>d` (`Ctrl+X`, `D`), palette **Dictar**, or `/dictate` on an empty prompt | Start recording |
| `<leader>d` or Enter while recording | Stop and insert at the end of the draft |
| Esc while recording | Cancel |

The prompt footer shows `● REC 0:03` while recording. Dictation is refused in
shell mode. How the text gets into the draft, the checked scenarios and the
known limitations are in [`docs/opencode-compatibility.md`](../../docs/opencode-compatibility.md).

## Development

```bash
bun install
bun run typecheck
python3 scripts/check_opencode.py --binary ../../target/release/media-dictate
```

The check script drives an isolated OpenCode in tmux and needs `tmux` and
`opencode` on `PATH`.
