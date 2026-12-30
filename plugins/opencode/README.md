# OpenCode plugin for media-dictate

Dictate into the OpenCode prompt. The audio is transcribed on this machine by
`media-dictate`; the words appear in the draft as you say them, and nothing is
sent until you press Enter.

Checked on OpenCode 2.6.7 on Ubuntu 26.04, and by hand on a MacBook Air M1 and
on Windows.

## Install

```bash
npx @raultov/opencode-media-dictate
```

That installs `media-dictate` if it is missing (with Homebrew, else npm; on
Windows, with its PowerShell installer),
downloads the `base` Whisper model if no model is installed, asks which
[languages](#languages) you dictate in, and adds this
plugin to OpenCode. It shows and asks before each step; `--yes` skips the
questions. `npx @raultov/opencode-media-dictate remove` takes the plugin out
again.

By hand:

1. Install `media-dictate`: `brew install raultov/tap/media-transcriber-dictate`
   (on Homebrew 7, first `brew trust --formula raultov/tap/media-transcriber-dictate`),
   `npm install -g @raultov/media-transcriber-dictate`, or another way from
   the [main README](https://github.com/raultov/media-transcriber-dictate#install).
   On Windows, with the PowerShell installer or Cargo: npm leaves no `.exe` on
   PATH, and the plugin needs it.
2. Run `media-dictate doctor`, and `media-dictate models download base` if it
   says the model is missing.
3. `media-dictate languages es en ru`, with those you dictate in, your mother
   tongue first.
4. `opencode plugin add @raultov/opencode-media-dictate`.

The plugin looks for `media-dictate` on PATH, then in `~/.cargo/bin` and
Homebrew's directories. Pin a version with
`@raultov/opencode-media-dictate@0.8.0`.

### Update

The plugin and `media-dictate` are updated apart:

```bash
brew update && brew upgrade media-transcriber-dictate   # or: npm install -g @raultov/media-transcriber-dictate@latest
opencode plugin update @raultov/opencode-media-dictate
```

Then close OpenCode and open it again. `opencode plugin check` says which
plugins have an update.

If it answers `Plugin is not configured`:

- **Run it again after a few seconds.** OpenCode loads the plugins of a folder
  the first time it is used there, and may answer before it has.
- **If you pinned a version,** `update` does not move it: change the version
  in OpenCode's configuration instead.

### Options

`opencode plugin add` gives the plugin no options. To set them, list it in
OpenCode's `cli.json` (`~/.config/opencode/cli.json`) instead, where a
terminal-only plugin also stays active against a remote server. If
`opencode.json` lists it already, take it out of there:

```json
{
  "plugins": [
    {
      "package": "@raultov/opencode-media-dictate",
      "options": { "key": "f8" }
    }
  ]
}
```

| Option | Default | Meaning |
|---|---|---|
| `binary` | found as above | The binary |
| `key` | `space` | The key to hold, or to tap with `/dictate tap`: Space or a function key, also with modifiers, such as `f8` or `ctrl+f8` |
| `bind` | `<leader>d` | A shortcut that starts and stops dictation, besides that key |
| `language`, `model`, `device` | media-dictate's settings | Override `~/.config/media-transcriber-dictate/config.toml` for OpenCode only |

## Use

**Hold Space**, wait for `● REC` in the prompt footer, speak, and release it.
The text goes in at the cursor, [while you speak](#the-words-while-you-speak),
and nothing is sent until you press Enter. A short press still types a space.

| Key | Action |
|---|---|
| Hold Space | Record while it is held; insert when it is released |
| `<leader>d` (`Ctrl+X`, `D`), palette **Dictate**, or `/dictate` and Enter twice, on an empty prompt | Start recording |
| `<leader>d` or Enter while recording | Stop and insert |
| Esc while recording or transcribing | Cancel, and leave the draft as it was |

`/dictate` also chooses what Space does, as in Claude Code, and remembers it:

| Command | Space |
|---|---|
| `/dictate hold` | Dictates while it is held. The default |
| `/dictate tap` | On an empty prompt, one tap starts and another stops, with no wait to start. With text in the prompt, hold it |
| `/dictate off` | Only types spaces |

**Hold or tap Space to dictate** in the palette asks which of them.
`/dictate model` chooses the [model](#the-model), and `/dictate languages` the
[languages](#languages) you dictate in.

A held key is told by the system's key repeat, so recording starts about
half a second after pressing it. The footer shows `◌ opening microphone…`
until the microphone is open, then `● REC 0:03`: start speaking then. While
the text is on its way it shows `transcribing…`, and Enter does nothing,
so the draft cannot be sent without the dictation. Hold Space again
meanwhile to go on with the next sentence. Dictation is refused in shell
mode.

### The words while you speak

The words appear in the prompt as you say them, dimmed, with the cursor ahead
of them in red. They are a quick look: some change as more is heard, and the one
you are saying waits until it is whole. When you stop, the whole recording is
transcribed again, and that text takes their place. In recordings of 3 to 38 s
in Spanish, English and Russian, 10 % of the words shown were not in it with
`base`, and 4 to 6 % with `small`.

- **Esc** takes them out, and leaves the draft as it was. **Ctrl+-**, which
  undoes in OpenCode, takes a whole dictation out afterwards.
- **You can go on editing** the rest of the draft meanwhile. If you change the
  words themselves, they stay as you left them.
- **If `media-dictate` fails** while you speak, those you see stay.

Without a [GPU](#the-gpu) they cost one or two CPU cores while you speak, and
turn themselves off on a machine too slow for them. To never see them, put this
in `~/.config/media-transcriber-dictate/config.toml`:

```toml
preview = false
```

They need `media-dictate` 0.6.0. Versions 0.3.0 to 0.5.0 only send the last
ones, which show in the footer.

### The model

`/dictate model`, or **Dictation model** in the palette, lists the Whisper
models and changes to the one you pick from the next dictation on. One that is
not installed is downloaded if you agree, and you can go on dictating
meanwhile. The choice is remembered on this machine, and goes before the
settings of `media-dictate`; **Default** goes back to them. `/dictate model
small` changes without asking.

On the CPU, `base` is the fastest. `small` takes about three times as long and
gets fewer words wrong: half as many in Russian. The other two are slow, so
they do not show the words while you speak. With a [GPU](#the-gpu) that is
faster, the wait is no reason to choose: `large-v3-turbo-q5_0` makes the fewest
mistakes, and takes a third of a second on an RTX 4060 Ti.
[Models](https://github.com/raultov/media-transcriber-dictate#models) in the
main README compares them.

### The GPU

Since 0.4.0, `media-dictate` transcribes on the GPU where it is faster than the
CPU, and there is nothing to set. The plugin gets it ready beforehand: a few
seconds after OpenCode starts, and when you choose a model, it has
`media-dictate` try the model on the GPU, in the background. That takes about
10 s, once for each model; until it is done, you dictate on the CPU.
`/dictate model` says which models use the GPU, and `media-dictate doctor`, why.
[GPU](https://github.com/raultov/media-transcriber-dictate#gpu) in the main
README has the rest.

### Another key than Space

The `key` option changes it, for instance to `f8`; Space then only types
spaces. A function key types nothing, so it records as soon as it is pressed,
with no half-second wait, and `/dictate tap` works with text in the prompt too.
Released at once, it still records for a bit over a second.

Pick one your terminal and desktop do not use: many terminals take F1, F10
or F11. Other keys are refused, because they would type while they are held.

### Languages

The language is detected in each dictation, and the notice says which one it
heard. If you dictate in a few, or in one that is not your mother tongue, name
them once with `/dictate languages`, or **Dictation languages** in the palette. It
asks for your mother tongue first and then for the others, and no other will be
considered:

| Command | Languages |
|---|---|
| `/dictate languages` | Asks for them, one at a time |
| `/dictate languages es en ru` | These, by code or by name in English, your mother tongue first |
| `/dictate languages any` | Any of those Whisper knows |

Without them, the first dictation after changing the language often comes out
in another one: your accent sounds like your mother tongue, and similar
languages are taken for each other, such as Russian for Ukrainian. Named, it
happens in 1 or 2 of 100.
[Languages](https://github.com/raultov/media-transcriber-dictate#languages) in
the main README has the figures.

They are kept in the settings of `media-dictate`, so they count in every program
that uses it, from the next dictation on. The plugin suggests it once, when you
have dictated in two languages and named none. It needs `media-dictate` 0.5.0;
before that, add `language = "es,en,ru"` to its settings file by hand.

The plugin starts `media-dictate serve` the first time you dictate, and the
model stays loaded between dictations. After 10 minutes without one it ends,
to free the memory, and the next dictation starts it again. How
the text gets into the draft, the checked scenarios and the known limitations
are in [`docs/opencode-compatibility.md`](../../docs/opencode-compatibility.md);
the protocol is in [`docs/serve-protocol.md`](../../docs/serve-protocol.md).

## Development

```bash
npm ci --ignore-scripts
npm run typecheck
npm test             # protocol, binary lookup, setup and the like, with Node 23.6 or later
python3 ../checks/check_opencode.py --binary ../../target/release/media-dictate \
    --clip clip.wav --clip-text "words said in the clip"
```

The check script drives an isolated OpenCode in tmux and needs `tmux` and
`opencode` on `PATH`; `--clip` also needs PipeWire's `pw-loopback` and
`pw-play`. `--package` checks an `npm pack` tarball instead of this
checkout, as npm would install it.
