# Claude Code plugin for media-dictate

Dictate into the Claude Code prompt. The audio is transcribed on this machine
by `media-dictate`; the words appear in the prompt as you say them, and nothing
is sent until you press Enter.

Claude Code's own `/voice` streams the audio to Anthropic, and needs a claude.ai
account. This plugin needs neither the network nor an account, so it also works
with an API key, Amazon Bedrock, Google Cloud or Microsoft Foundry.

Checked on Claude Code 2.1.352 and 2.1.358 on Ubuntu 26.04. Not tried yet on
macOS or Windows.

## Install

```bash
claude plugin install media-dictate --marketplace raultov/media-transcriber-dictate
```

It says that some options are not set yet: there is no need to. It also warns
that a hook, which it could not check, may approve or rewrite every tool call. It
says so of every plugin with code of its own, whatever the code does.
[This one has no such hook](#what-it-can-do-on-your-machine).

Then open Claude Code and type:

```
/media-dictate:setup
```

Claude looks for `media-dictate` and installs it if it is missing, downloads the
`base` Whisper model if there is none, and asks which [languages](#languages)
you dictate in. It shows each step and asks before it. If you already dictate in
OpenCode, everything is there: both use the same program, models and languages.
Only a model picked there with `/dictate model` has to be picked here too, with
the same command.

**Turn Claude Code's own voice mode off with `/voice off`** if you have it on. It
uses Space too; or give this plugin [another key](#another-key-than-space).

It needs Claude Code 2.1.352 or later (`claude --version`), in a terminal.

By hand, instead of `/media-dictate:setup`:

1. Install `media-dictate`: `brew install raultov/tap/media-transcriber-dictate`
   (on Homebrew 7, first `brew trust --formula raultov/tap/media-transcriber-dictate`),
   `npm install -g @raultov/media-transcriber-dictate`, or another way from the
   [main README](https://github.com/raultov/media-transcriber-dictate#install).
   On Windows, with the PowerShell installer or Cargo: npm leaves no `.exe` on
   PATH, and the plugin needs it.
2. Run `media-dictate doctor`, and `media-dictate models download base` if it
   says the model is missing.
3. `media-dictate languages es en ru`, with those you dictate in, your mother
   tongue first.

The plugin looks for `media-dictate` on PATH, then in `~/.cargo/bin`,
`~/.local/bin` and Homebrew's directories.

### Update

The plugin and `media-dictate` are updated apart:

```bash
claude plugin update media-dictate@raultov
brew update && brew upgrade media-transcriber-dictate   # or: npm install -g @raultov/media-transcriber-dictate@latest
```

Then close Claude Code and open it again.

### Remove

```bash
claude plugin uninstall media-dictate@raultov
```

`media-dictate` and its models stay: uninstall it with `brew uninstall
media-transcriber-dictate` or `npm uninstall -g
@raultov/media-transcriber-dictate`, and delete
`~/.cache/media-transcriber-dictate`.

### Options

They are in `/config`:

| Option | Default | Meaning |
|---|---|---|
| Dictation key (`key`) | `space` | Space or a function key, also with modifiers, such as `f8` or `ctrl+f8` |
| How the dictation key works (`mode`) | `hold` | The same as `/dictate hold`, `tap` and `off` |
| Dictation model (`model`) | from the settings | The same as `/dictate model` |
| media-dictate program (`binary`) | found as above | Its full path |

They can be given when it is installed too: `--config key=f8`.

## Use

**Hold Space**, wait for `● REC` under the prompt, speak, and release it. The
text goes in at the cursor, [while you speak](#the-words-while-you-speak), and
nothing is sent until you press Enter. A short press still types a space.

| Key | Action |
|---|---|
| Hold Space | Record while it is held; insert when it is released |
| `/dictate`, on an empty prompt | Start recording |
| Enter while recording | Stop and insert |
| Esc while recording or transcribing | Cancel, and leave the draft as it was |

`/dictate` with a word after it changes how, and remembers it:

| Command | What it does |
|---|---|
| `/dictate hold` | Space dictates while it is held. The default |
| `/dictate tap` | On an empty prompt, one tap starts and another stops, with no wait to start. With text in the prompt, hold it |
| `/dictate off` | Space only types spaces |
| `/dictate model` | Asks for the [model](#the-model) |
| `/dictate languages` | Asks for the [languages](#languages) you dictate in |

A held key is told by the system's key repeat, so recording starts about half a
second after pressing it. The line under the prompt says `◌ opening microphone…`
until the microphone is open, then `● REC 0:03`: start speaking then. While the
text is on its way it says `transcribing…`, and Enter does nothing, so the draft
cannot be sent without the dictation. Hold Space again meanwhile to go on with
the next sentence.

It works while Claude does too, to have the next prompt ready. If Claude asks for
something meanwhile, the line may say `Enter inserts the text` when you stop:
press Enter to see it in the prompt, and once more to send it, or Ctrl+S to put
it aside and answer first. In shell mode, where the draft is a command, there is
no dictation.

### The words while you speak

The words appear in the prompt as you say them, dimmed, with the cursor ahead of
them. They are a quick look: some change as more is heard, and the one you are
saying waits until it is whole. When you stop, the whole recording is
transcribed again, and that text takes their place. In recordings of 3 to 38 s
in Spanish, English and Russian, 10 % of the words shown were not in it with
`base`, and 4 to 6 % with `small`.

- **Esc** takes them out, and leaves the draft as it was. **Ctrl+Shift+-**, or
  **Ctrl+\_**, which undo in Claude Code, take a whole dictation out afterwards.
- **You can go on editing** the rest of the draft meanwhile. If you change the
  words themselves, they stay as you left them.
- **If `media-dictate` fails** while you speak, those you see stay.
- **Ctrl+C**, which empties the prompt, only cancels the dictation if there is
  one, and the draft stays.

Without a [GPU](https://github.com/raultov/media-transcriber-dictate#gpu) they
cost one or two CPU cores while you speak, and turn themselves off on a machine
too slow for them. To never see them, put this in
`~/.config/media-transcriber-dictate/config.toml`:

```toml
preview = false
```

They need `media-dictate` 0.6.0. With an older one, the text comes when you stop.

### The model

`/dictate model` lists the Whisper models and changes to the one you pick from
the next dictation on. One that is not installed is downloaded if you agree: you
can go on dictating meanwhile, and the conversation says when it is ready.
`/dictate model small` changes without asking, and `/dictate model default` goes
back to the one in the settings of `media-dictate`.

On the CPU, `base` is the fastest. `small` takes about three times as long and
gets fewer words wrong: half as many in Russian. The other two are slow, so they
do not show the words while you speak. On a GPU that is faster, the wait is no
reason to choose: `large-v3-turbo-q5_0` makes the fewest mistakes, and takes a
third of a second on an RTX 4060 Ti.
[Models](https://github.com/raultov/media-transcriber-dictate#models) in the
main README compares them.

The GPU needs no setting. A few seconds after Claude Code starts, the plugin has
`media-dictate` try the model on it, in the background, once for each model.

### Languages

The language is detected in each dictation, and the notice says which one it
heard. If you dictate in a few, or in one that is not your mother tongue, name
them once, your mother tongue first, and no other will be considered:

| Command | Languages |
|---|---|
| `/dictate languages` | Asks for them |
| `/dictate languages es en ru` | These, by code or by name in English |
| `/dictate languages any` | Any of those Whisper knows |

Without them, the first dictation after changing the language often comes out in
another one: your accent sounds like your mother tongue, and similar languages
are taken for each other, such as Russian for Ukrainian.
[Languages](https://github.com/raultov/media-transcriber-dictate#languages) in
the main README has the figures. They are kept in the settings of
`media-dictate`, so they count in every program that uses it.

### Another key than Space

Set **Dictation key** in `/config`, for instance to `f8`; Space then only types
spaces. A function key types nothing, so it records as soon as it is pressed,
with no half-second wait, and `/dictate tap` works with text in the prompt too.

Pick one your terminal and desktop do not use: many terminals take F1, F10 or
F11. Other keys are refused, because they would type while they are held.

## What it can do on your machine

A Claude Code plugin with code of its own is a
[mod](https://code.claude.com/docs/en/plugins/mods/overview), and runs with your
permissions. This one hears the keys and the edits in the prompt, writes the
dictation in it, and runs `media-dictate`, with no shell. It does not read your
conversation or Claude's answers, does not see, approve or change what Claude
runs, sends nothing anywhere, and never sends a prompt. `media-dictate` uses the
network only to download a model you ask for, from Hugging Face.

To check it, have Claude Code list all that the installed plugin hooks and calls,
with the version that `claude plugin list` shows:

```bash
claude plugin validate ~/.claude/plugins/cache/raultov/media-dictate/0.1.3
```

A plugin that saw or approved what Claude runs would have `tool.call` or
`tool.check` among its `hooks:`.

If your organization only allows its own mods, the plugin installs but there is no
dictation.

How the text gets into the draft, the checked scenarios and the known
limitations are in
[`docs/claude-code-compatibility.md`](https://github.com/raultov/media-transcriber-dictate/blob/main/docs/claude-code-compatibility.md).

## Development

```bash
claude --plugin-dir .          # also writes the types that tsc needs, in .claude-plugin/types
npx -p typescript tsc -p .
claude plugin test
claude plugin validate .
python3 ../checks/check_claude.py --binary ../../target/release/media-dictate \
    --clip clip.wav --clip-text "words said in the clip"
```

The check script drives an isolated Claude Code in tmux, with a fake model that
runs on this machine; it needs `tmux` and `claude` on `PATH`, and `--clip` also
needs PipeWire's `pw-loopback` and `pw-play`. `hooks/shared/` is a copy of
`../opencode/src/shared/`, which CI compares.
