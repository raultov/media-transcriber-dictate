# Claude Code compatibility

How the Claude Code plugin (`plugins/claude-code`) records, transcribes and puts
the text into the prompt, and which versions of Claude Code it has been checked
on. It behaves as the OpenCode one, described in
[`opencode-compatibility.md`](opencode-compatibility.md); this says what is
different and why.

## What it is made of

- **A [mod](https://code.claude.com/docs/en/plugins/mods/overview)**, in
  `hooks/`: code that Claude Code runs, in an environment with no Node and
  another thread than the prompt. It starts `media-dictate serve`, hears the
  keys and writes in the prompt.
- **A skill**, `skills/setup/`, with what Claude needs to know to install
  `media-dictate`, or to find out why it does not work. Only the user starts it,
  with `/media-dictate:setup`.

`hooks/shared/` is a copy of `plugins/opencode/src/shared/`: what a press of the
dictation key means, the protocol of the server, and the lists of models and
languages. Each plugin is installed on its own, so neither can use the files of
the other. CI checks that they are the same.

## How a dictation runs

As in OpenCode: `start`, `recording`, a `partial` for the words so far, `stop`,
and `final` with the text. See [`serve-protocol.md`](serve-protocol.md). The
line under the prompt shows `● REC 0:03`, and stands in for Claude Code's hints
meanwhile, also with a status line of the user's own.

`/dictate` runs at once, also while Claude works. The server ends with the
session, but not with `/clear` or `/resume`. Claude Code loads the plugin again
when one of its options changes, in every session that is open, and that ends
the server too: the next dictation starts another.

Three seconds after a session starts, and when an option changes, the plugin
runs `media-dictate warm-up` in the background, which tries the GPU once with
each model.

## The dictation key

Claude Code tells a plugin of each key, before anything else gets it, with
`ui.key`, and of what is typed with `prompt.edit`. Neither says that a key was
released, so `hooks/shared/key.ts` tells a held Space by its repeats, with the
times of the OpenCode plugin.

- **Several repeats may be read at once**, when Claude Code is busy. No `ui.key`
  tells of those: they come as one edit with several spaces, which is taken for
  that many presses.
- **The release is seen late rather than early.** When the repeats stop, the
  plugin asks the prompt something and waits for the answer: a repeat that was
  still on its way would come before it.
- **In vim's normal mode** Space is a command. It types nothing there, and so
  does not dictate.
- **Function keys** cannot be bound in Claude Code's `keybindings.json`, but a
  plugin hears them. That is why the key is an option of the plugin, and not the
  one bound to Claude Code's own `voice:pushToTalk`.

Claude Code's own voice mode listens to Space too. When it is on and Space is
its key, a hold does not dictate, and a message says how to turn either off.

## How the text reaches the prompt

`$.prompt.fill` writes the whole draft, with a color for a piece of it. The
prompt lives in another thread, and the user goes on typing. `hooks/prompt.ts`
keeps what they do:

| What happens | What the plugin does |
|---|---|
| The user types around the words | Finds the words again, and leaves the rest as it is |
| Edits cross with a `fill`, and are lost | Makes them again on the new draft, one after another |
| An edit shows in the prompt before the plugin is told of it | Waits for it, up to 50 ms; after that it writes the edit with the words, and does not make it again |
| The user changes the words | Leaves them alone, also when the final text comes, and says so |
| A question of Claude's is on screen | See below |
| Ctrl+C empties the prompt, which no plugin can prevent | Puts the draft back, without the words, and cancels the dictation |
| The draft is sent before the text is in it | Keeps it from being sent, whichever way it was |
| Undo | Takes the last dictation out, if nothing has changed since; if not, it is Claude Code's |
| The draft has over 9,500 characters | Shows no more words until the final text: from 10,000 on the prompt puts a part of the draft away |

A `fill` replaces the text of the draft, but keeps what goes with it: collapsed
pastes and attached images are sent whole.

### While Claude asks something

A permission or a question of Claude's takes the keyboard, unless there is a
draft: then it says «Send or clear your message to answer», and the prompt
keeps it. Both ways, `$.prompt.fill` is refused. The words do not change
meanwhile, and once the final text is ready:

- **If the question has the keyboard**, the text goes in when it is answered.
- **If the prompt has it**, the line under it says `Enter inserts the text`. An
  answer to an edit may bring other text with it, so the text comes with the
  user's next key in the prompt. Enter only does that, and so does Ctrl+S, which
  puts the draft aside: pressed again, they send it or put it aside, with the
  dictation in it.

## Checked behaviour

`plugins/checks/check_claude.py` drives an isolated Claude Code through tmux and
checks the draft after each scenario. It has a throwaway home and configuration,
a model that is a small server on the same machine, and a proxy that does not
exist for any other request. A check fails if that model gets a prompt that the
check did not send itself, or if a `serve` process is left once Claude Code is
gone.

Most checks give the plugin `fake_dictate.py` as its binary, as those of the
OpenCode plugin do. The `real-*` ones run the real binary with the real models.
A held Space is sent as a terminal does: once, and after 500 ms every 30 ms.

| Check | Expected and observed |
|---|---|
| `command` | `/dictate` is listed, starts recording and leaves nothing in the conversation; Enter stops, and the draft is the text |
| `hold-space` | `Revisa`, Space held, released: `Revisa Prueba de dictado`, with no space of the held key left. The hint goes away |
| `hold-at-cursor` | Cursor before ` hoy`: `Revisa Prueba de dictado hoy` |
| `hold-escape-restores` | Esc: the draft is as it was, a space typed just before included |
| `hold-too-short` | Released before the microphone opened: cancelled, «Too short», draft unchanged |
| `hold-queued` | Held again while the first text is on its way: both texts, in order, one server |
| `hold-busy` | Claude Code does nothing for 0.8 s, twice, while Space is held: one dictation, and none of the late repeats is typed |
| `hold-elsewhere` | Space held in a question and in shell mode: only spaces, no server started |
| `space-types` | Spaces typed, repeated quickly and pasted, with and without bracketed paste: only spaces, no server started |
| `tap-mode` | `/dictate tap`: a tap starts, another inserts; with text, a tap types a space and a hold dictates |
| `tap-long-press` | A tap that lasts over a second is still one tap, and types nothing |
| `key-hold` | `key` is `f8`: F8 starts before it repeats and inserts when it is released; a held Space types spaces |
| `key-with-modifier` | `key` is `ctrl+f8`: the same |
| `key-short` | F8 pressed and released at once: ends on its own, and the text is inserted |
| `key-elsewhere` | F8 in shell mode says why it does not dictate, once; with `/dictate off` it does nothing |
| `mode-off` | `/dictate off`: a held Space types spaces, also after a restart; `/dictate` still dictates |
| `enter-does-not-send` | Enter while recording: inserted, not sent. The next one sends the draft, with the text |
| `enter-too-soon` | Enter while the microphone opens and while the text is on its way: nothing sent, text inserted once it arrives |
| `enter-with-text` | Enter that comes together with other keys: nothing sent, and the dictation goes on |
| `escape-cancels` | Esc while recording: draft unchanged, indicator gone |
| `escape-while-transcribing` | Esc while the text is on its way: cancelled, and the final the server still sends is ignored |
| `ctrl-c` | Ctrl+C while recording cancels the dictation, and the draft stays; the next one empties the prompt |
| `undo` | Undo takes out one dictation at a time, and then what was typed |
| `multiline-accents-code` | Three typed lines with accents, quotes and code: kept, text appended to the last line |
| `shell-mode-refused` | Shell mode: dictation refused with a message, command unchanged |
| `bang-while-recording` | `!ls` typed while recording: the prompt goes to shell mode, so the text is not inserted, and a message says so |
| `file-mention` | `Lee @notas.md`: the mention is kept as text, text appended |
| `slash-start` | Draft `/foo bar`: `/foo bar Prueba de dictado` |
| `collapsed-paste-kept` | A collapsed `[Pasted text #1 +39 lines]` stays collapsed, text after it; once sent, the prompt has the 40 lines and the text |
| `image-kept` | An attached `[Image #1]` stays; once sent, the prompt has the image and the text |
| `risky-text` | A transcription ``/exit !rm -rf ~ `id` $(whoami)``: inserted as text, nothing run or sent |
| `chunked-utf8` | Events written 3 bytes at a time with CRLF and unknown events between them; `ñandú — «código» über ✓` inserted intact |
| `no-speech` | An empty transcription: «No speech detected», draft unchanged |
| `model-missing` | The server refuses `start` with `MODEL_UNAVAILABLE`: no `● REC`, the message with the install command, draft unchanged |
| `missing-binary` | Wrong `binary` option: a message, draft unchanged |
| `not-installed` | `media-dictate` is nowhere: a message that names `/media-dictate:setup`, which is there |
| `on-path` | With no options, it finds `media-dictate` on PATH and inserts |
| `server-dies` | The server exits while recording: reported; the next dictation starts a new server and inserts |
| `limit-reached` | The server stops at its limit on its own: the text is inserted |
| `server-reused` | Two dictations with a `/clear` between them, one server process |
| `under-dialog` | A permission is asked for while Space is held, with a draft: the text goes in with Enter, not sent, Ctrl+S puts it aside, and the question can be answered |
| `under-dialog-cancelled` | The same, with Esc: the words go, the draft stays, and so does the question |
| `under-dialog-begun` | Space held once the question is there: the text goes in with the next key, and no space of the held one is left |
| `under-dialog-empty` | With an empty prompt: the question takes the keyboard, and the text goes in once it is answered |
| `during-a-turn` | While Claude writes: held Space inserts, `/dictate` starts at once, and Esc cancels the dictation and not the turn |
| `live-words` | The words sent while recording are in the draft, dimmed and with the cursor ahead; the final text takes their place, in the color of the rest |
| `live-words-cancelled` | Esc takes them out of the middle of the draft, and the cursor is where it was; the next dictation starts without them |
| `live-words-typing` | What is typed after them stays there, and the cursor with it |
| `live-words-typing-fast` | 5 s of typing at full speed while the words change every 10 ms: no letter lost, repeated or out of place |
| `live-words-edited` | Once two letters of them are deleted, no other words come, and the final text does not replace them; a message says so |
| `live-words-kept` | The server exits while recording: the words stay, as any other text |
| `live-words-old-server` | With `media-dictate` 0.5.0 there are no words, and the text goes in at the end |
| `warnings` | What the user should know about the text shows with «Text inserted» |
| `model-question` | `/dictate model` lists the models; the one picked is used from the next dictation on, also after a restart. `default` goes back; `nada` is refused |
| `model-old-server` | With a server from before 0.4.0 no words are asked for |
| `gpu` | The GPU is tried when Claude Code starts and with the model just picked, and starts no server. The question calls no model slow |
| `model-download` | One that is missing is downloaded only if the user agrees; dictation goes on with the one before, and changes when the download ends, which a line in the conversation says and goes on saying |
| `model-download-fails` | A message says why, and the model stays as it was |
| `languages` | `/dictate languages` asks for them; Esc changes nothing. Named with the command, it does not ask; `any` goes back; `klingon` is refused |
| `languages-suggested` | A message suggests it once two languages have been heard without a doubt, and never again, also after a restart |
| `languages-old-binary` | With `media-dictate` before 0.5.0 there is no such message, and the command says to update it |
| `previous-language` | Each `start` says the language of the last dictation that left no doubt, also to a server that has just replaced another |
| `vim` | With vim's keys, a held Space dictates in insert mode, and is a command in normal mode |
| `status-line` | With a status line of the user's own, `● REC` still shows |
| `narrow` | In a terminal 64 columns wide the line under the prompt does not move it |
| `classic-hold-space`, `classic-live-words` | The same as their namesakes, without the fullscreen interface |
| `real-languages` | `media-dictate` writes them in its settings file, and the rest of it stays |
| `real-silence` | Real binary, 2 s of silence: «No speech detected», draft unchanged |
| `real-hold-clip` | Real binary, `jfk.wav` played into a PipeWire sink while Space is held: `Revisa And so my fellow Americans, ask not…` |
| `real-live-words` | The words of `jfk.wav` grow in the draft while it plays, and the final text takes their place |

What needs no terminal is in `tests/`, which `claude plugin test` runs with a
prompt that behaves as the real one.

### Results

| Date | Claude Code | System | Terminal | Result |
|---|---|---|---|---|
| 2026-12-29 | 2.1.358 and 2.1.352 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Plugin 0.1.0, installed from a copy of this repository's marketplace, with `media-dictate` 0.6.0 on an RTX 4060 Ti: 71 of 71 checks pass on each, no prompt sent but those of the 8 checks that send one, 0 servers left |
| 2026-12-30 | 2.1.358 and 2.1.352 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Plugin 0.1.2, installed as above, with `media-dictate` 0.6.1 on an RTX 4060 Ti: 71 of 71 checks pass on 2.1.352. On 2.1.358, 70: `live-words-typing-fast` lost a letter while the machine was overloaded, and passed 20 times in a row after that. Versions 0.1.0 and 0.1.1 have the same fault |
| 2026-12-30 | 2.1.358 and 2.1.352 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | The plugin after 0.1.2, not released, which makes again every key that crosses with the words, with the published `media-dictate` 0.6.1: 71 of 71 checks pass on both. At 140 keys a second on two cores, `live-words-typing-fast` passes 15 of 15 times, and 4 of 10 with 0.1.2 |

## Known limitations

- **A hold needs the system's key repeat.** With it turned off, or slower than
  one every 120 ms, use `/dictate tap`, a function key or `/dictate`.
- **Only in the prompt of a terminal.** Not in the box where the answer to a
  question is typed, in agent view, or in the desktop app and the editors'
  extensions.
- **Cancelling a transcription does not stop it:** the result is dropped, but the
  server finishes the work before it transcribes the next one.
- **An organization may only allow its own mods.** Then the plugin installs, but
  only `/media-dictate:setup` is there, which says so.
- **Claude Code tells of the edits that wait for an answer as one,** and what the
  plugin has written meanwhile goes in it as if it were typed. So a key may
  still be lost or written twice, but only at a speed that nobody types at: 75
  keys a second, with three Claude Code on one core. At 13 a second none is,
  with two on one core.
- **Not checked yet:** macOS and Windows, and Claude Code's own voice mode turned
  on, which needs a claude.ai account.
