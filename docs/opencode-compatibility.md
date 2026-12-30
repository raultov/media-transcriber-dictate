# OpenCode compatibility

How the OpenCode plugin (`plugins/opencode`) records, transcribes and puts
the text into the prompt, and which OpenCode versions it has been checked on.

## How a dictation runs

1. The first time the user dictates, the plugin starts `media-dictate serve`
   as its child, with no shell, and keeps it so the model stays loaded. It
   ends after 10 minutes without a dictation, and the next one starts it
   again. They talk in JSON lines: see [`serve-protocol.md`](serve-protocol.md).
2. Holding Space, a tap on it or `<leader>d` send `start`. The footer says
   `◌ opening microphone…` until the server answers `recording`, then
   `● REC 0:03`: the microphone really is open, and the user can speak. The
   server loads the model meanwhile.
3. While the user speaks, each `partial` brings the words so far. The plugin
   writes them at the cursor as described below, in place of those of the one
   before.
4. Releasing Space, another tap, Enter or `<leader>d` send `stop`; the footer
   says `transcribing…`.
5. The server answers `final` with the text, which takes the place of the words
   or, if there are none, goes in at the cursor. A toast says in which language
   it was heard, and any warnings. An empty text inserts nothing.
6. Esc takes the words out and sends `cancel`, while recording or transcribing;
   a result that still arrives is ignored.

From `start` to the text, the plugin keeps its own input mode, so Enter
never sends the draft before the dictation is in it. When OpenCode exits,
the server's stdin closes, and it closes the microphone and exits too. Two
OpenCode sessions each run their own server; under PipeWire both can record
from the same microphone at once.

Three seconds after OpenCode starts, and after `/dictate model` changes the
model, the plugin runs `media-dictate warm-up` on its own, out of the
terminal's reach, and does not wait for it. It tries the GPU with the model
once; when there is nothing to try, it ends in some 0.2 s. `media-dictate`
before 0.4.0 refuses the command, and nothing else happens.

When the model changes, the server ends before that, unless it is at work.
NVIDIA's driver keeps what a process has compiled for the GPU locked until it
ends, so what `warm-up` compiles would be of no use to a server that is already
running: it would compile it all again in the next dictation, for some 10 s.

## Space as the dictation key

`/dictate hold` (the default), `/dictate tap` and `/dictate off` choose what
Space does, and **Hold or tap Space to dictate** in the palette asks. The choice
is kept in the plugin's storage, which OpenCode shares between its windows and
sessions, and so is the model that `/dictate model` chooses: the plugin sends its
name in every `start`. The languages of `/dictate languages` are kept in the
settings of `media-dictate`, by its `languages` command, and the server reads
them in every `start`.

A terminal does not say that a key was released. The kitty keyboard protocol
can, but OpenCode only asks it to disambiguate keys (`CSI > 5 u`), so a held
Space is the same everywhere: one space, and after the system's delay the
same space again every 30 to 90 ms. `src/shared/key.ts` works from that:

| What arrives | What it is |
|---|---|
| Two repeats at most 120 ms apart, going on for 50 ms or more | Space is held: the spaces it typed so far are deleted and the dictation starts |
| No repeat for 250 ms, checked twice in a row | Released: the dictation stops |
| Spaces slower than that | Typing. Nobody taps a key 8 times a second |
| Many spaces in the same instant | A paste in a terminal without bracketed paste |

Once a hold dictates, whatever Space comes before its release is seen is one of
its repeats, however late: a busy OpenCode reads them all at once.

So with the usual 500 ms delay a hold takes a bit over half a second to
start. A tap has no such wait, and it only starts a dictation on an empty
prompt, where a leading space is of no use; if it lasts, its repeats are
ignored. In a dialog, in a completion list and in shell mode Space is never
taken. While it dictates, on the contrary, it is taken in every mode, so a
permission request that opens meanwhile gets none of its repeats.

If Space is held while the previous text is still on its way, the recording
starts as soon as that text is in the draft.

The `key` option changes Space for a function key, with or without
modifiers. It types nothing, so there is nothing to tell apart: the first
press starts, on any draft, and the key may take 1.2 s to repeat before it
counts as released. In shell mode it says why it does not dictate. Keys that
type are refused, and so are letters with Ctrl or Alt: with the modifier
released first, the letter's repeats would go into the draft.

## How the text reaches the prompt

OpenCode's plugin API has no call to write into the prompt draft, and its
HTTP API only has `POST /api/session/{id}/prompt`, which **sends** the
message, so the plugin never uses it. What the plugin context does give is
the renderer, and `renderer.currentFocusedEditor` is the text editor the
prompt is made of, the same one the keyboard types into:

1. When a dictation starts, the plugin keeps that editor, unless a dialog has
   the focus.
2. When the text arrives, `src/draft.ts` calls its `insertText`, with a space
   on either side where the text would touch a word.
3. If that prompt is gone, because the user went to another session
   meanwhile, the text goes into the prompt on screen.

OpenCode sees it as typed text. What was checked in 2.6.7, by sending the
draft with no model reachable and reading the stored message:

| Behaviour | Consequence |
|---|---|
| The text goes in at the cursor, also in the middle of the draft | The user can dictate a fix where it is needed |
| Collapsed pastes and attached images stay as they are, and are sent whole | Nothing in the draft is lost |
| It works under a dialog and with the terminal out of focus | The user does not have to wait looking at the prompt |
| It submits nothing, even if the text starts with `/` or `!` | Insertion cannot send a message or run a command |

### The words while they are said

They change until the text is final, and what the user does with the draft
meanwhile must survive that. Each time, `LiveText` (`src/draft.ts`) undoes the
last insertion and makes a new one, so only the last leaves a trace in the
history: one undo takes the whole dictation out. An OpenTUI mark on the words
dims them, and says where they are if the user edits something else.

| What the user does while speaking | What happens |
|---|---|
| Nothing | The cursor goes ahead of the words, in the color of errors, red in most themes |
| Moves the cursor | It stays where the user put it |
| Types somewhere else | It stays. From then on the words are replaced where they are, and undoing takes more steps |
| Changes the words | They stay as the user left them, also when the final text comes, and a toast says so |
| Deletes them all | They do not come back until the final text, which goes in at the cursor |
| Selects something in the draft | The words wait until nothing is selected, or they would replace it |
| Goes to another session | They go on in the prompt on screen, as the final text. The draft of the other session keeps those it had |

If the server fails or dies, the words that are there stay.

Up to version 0.1.1 the plugin used the external editor instead: it ran
`prompt.editor` with `VISUAL=media-dictate insert <file>`. That only wrote at
the end of the draft, expanded collapsed pastes and made the screen blink.

## Using it

Hold Space, wait for `● REC`, speak and release it. With `/dictate tap`, a tap
on an empty prompt starts and another stops. `<leader>d` (`Ctrl+X`, `D`),
the palette entry **Dictate** and, on an empty prompt, `/dictate` also start;
`<leader>d` or Enter stop. Esc cancels, and leaves the draft as it was.

`/dictate` takes Enter twice: a command that takes words after it is only
completed by the first one.

While dictating, the plugin pushes its own input mode, so Enter and Esc reach
it instead of submitting the draft or interrupting the session. Typing still
reaches the prompt, but `!` stays literal text there instead of switching to
shell mode. Dictation is refused in shell mode, where the draft is a command
that Enter would run.

Errors from the server show as a toast: a missing model, with the command that
installs it; a microphone that is busy, denied or lost; a server that died,
which the next dictation starts again. They leave the draft as it was, or with
the words heard until then.

A server before 0.6.0 only sends the last words, which are of no use in the
draft. With one, the plugin replaces the whole `prompt.footer` with them, in the
same line, and gives it back when the dictation ends. Only what fits is shown,
from the end.

## Checked behaviour

`plugins/checks/check_opencode.py` drives an isolated OpenCode TUI
through tmux and checks the draft after each scenario. The TUI runs with a
throwaway configuration, data and state, a private server, and every
outgoing HTTP(S) request sent to a proxy that does not exist, so a prompt
submitted by mistake cannot reach a model. A check fails if the private
database holds any message the check did not send itself, or if a `serve`
process is left once the TUI is gone.

Most checks give the plugin `fake_dictate.py`, next to it, as its binary. It
speaks the protocol with canned answers, «Prueba de dictado» by default, so
delays, errors and crashes can be staged. It sends `Prueba` while recording, so
all of them have words that change. The `real-*` checks run the real
binary with the real models; `real-clip`, `real-hold-clip` and
`real-live-words` play a clip into a temporary PipeWire sink that the
dictation records from. A held Space
is sent as a terminal does: once, and after 500 ms every 30 ms.

| Check | Expected and observed |
|---|---|
| `empty-draft-enter` | Recording, then Enter on an empty prompt: the draft is the text |
| `toggle-appends` | `Revisa`, then `<leader>d` twice: `Revisa Prueba de dictado` |
| `enter-does-not-send` | `Revisa`, then Enter while recording: inserted, not sent |
| `escape-cancels` | Esc while recording: draft unchanged, indicator gone |
| `multiline-accents-code` | Three typed lines with accents, quotes and code: kept, text appended to the last line |
| `shell-mode-refused` | Shell mode: dictation refused with a message, command unchanged |
| `bang-while-recording` | `!ls` typed while recording: stays literal in a normal prompt |
| `file-mention` | `Lee @notas.md`: the mention is kept as text, text appended |
| `slash-start` | Draft `/foo bar`: `/foo bar Prueba de dictado` |
| `slash-command` | `/dictate` is listed, starts recording with Enter twice and leaves the prompt empty |
| `collapsed-paste-kept` | A collapsed `[Pasted ~40 lines]` stays collapsed, text after it; once sent, the message has the 40 lines and the text |
| `image-kept` | An attached `[Image 1]` stays; once sent, the message has the image and the text |
| `hold-space` | `Revisa`, Space held, released: `Revisa Prueba de dictado`, with no space of the held key left. The footer's hint goes away |
| `hold-at-cursor` | Cursor before ` hoy`: `Revisa Prueba de dictado hoy` |
| `hold-escape-restores` | Esc with Space still held: the draft is as it was, a space typed just before included |
| `hold-too-short` | Released before the microphone opened: cancelled, «Too short», draft unchanged |
| `hold-queued` | Held again while the first text is on its way: both texts, in order, one server |
| `hold-busy` | OpenCode does nothing for 0.8 s, twice, while Space is held: one dictation, and none of the late repeats is typed |
| `hold-under-dialog` | A dialog opens while Space is held: its input gets no space, and the text goes into the prompt |
| `hold-elsewhere` | Space held in the palette and in shell mode: only spaces, no server started |
| `space-types` | Spaces typed, repeated quickly and pasted, with and without bracketed paste: only spaces, no server started |
| `tap-mode` | `/dictate tap`: a tap starts, another inserts; with text, a tap types a space and a hold dictates |
| `tap-long-press` | A tap that lasts over a second is still one tap, and types nothing |
| `key-hold` | `key: "f8"`: F8 starts before it repeats and inserts when it is released; a held Space types spaces |
| `key-with-modifier` | `key: "ctrl+f8"`: the same |
| `key-short` | F8 pressed and released at once: ends on its own, and the text is inserted |
| `key-tap` | `/dictate tap` with F8: a tap starts with text in the prompt, another inserts |
| `key-elsewhere` | F8 in a dialog, in shell mode and with `/dictate off`: no server started; shell mode says why, once |
| `key-invalid` | `key: "g"`: refused with a message, and Space dictates |
| `mode-off` | `/dictate off`: a held Space types spaces; `<leader>d` still dictates |
| `mode-dialog` | The palette asks; the choice survives a restart; `/dictate nada` is refused |
| `model-dialog` | `/dictate model` lists the models; the one picked is used from the next dictation on, also after a restart. `default` goes back; `nada` is refused |
| `model-old-server` | With a server from before 0.4.0, a model too slow for the live words is used without them |
| `gpu` | The GPU is tried when OpenCode starts, which starts no server, and with the model just picked, once the server that was running has ended. The dialog says which models use it, and calls none slow |
| `previous-language` | Each `start` says the language of the last dictation that left no doubt, also to a server that has just replaced another |
| `model-download` | One that is missing is downloaded only if the user agrees; dictation goes on with the one before, and changes when the download ends |
| `model-download-fails` | The notice says why, and the model stays as it was |
| `languages-dialog` | `/dictate languages` asks for them one at a time, from those there were; Esc changes nothing. Named with the command, it does not ask; `any` goes back; `klingon` is refused |
| `languages-suggested` | The notice suggests it once two languages have been heard without a doubt, and never again, also after a restart |
| `languages-old-binary` | With `media-dictate` before 0.5.0 there is no such notice, and the command says to update it |
| `languages-option` | With the `language` option, the command says it goes before |
| `in-a-session` | The same in a session's prompt, which is not the start screen's |
| `unfocused-terminal` | The terminal loses the focus while transcribing: inserted |
| `language-shown` | The toast says «Text inserted · Russian» |
| `warnings` | What the user should know about the text shows with «Text inserted» |
| `live-words` | The words sent while recording are in the draft, dimmed and with the cursor ahead in another color; the final text takes their place, in the color of the rest, and the cursor has its own again. One undo leaves the draft as it was |
| `live-words-cancelled` | Esc takes them out of the middle of the draft, and the cursor is where it was; the next dictation starts without them |
| `live-words-typing` | What is typed after them stays there, and the cursor with it |
| `live-words-edited` | Once two letters of them are deleted, no other words come, and the final text does not replace them; a toast says so |
| `live-words-kept` | The server exits while recording: the words stay, as any other text |
| `live-words-below` | With `media-dictate` 0.5.0, the words take the footer, in one line that does not move the screen; of a long text, the last ones. They are never in the draft, and are gone once the text is |
| `missing-binary` | Wrong `binary` option: error toast, draft unchanged |
| `under-dialog` | A dialog opens while recording: the text goes into the prompt, not into the dialog |
| `remote-server` | TUI connected with `--server` to `opencode serve` in another process: inserted; the plugin and the binary run on the client |
| `opencode-json` | The plugin in `opencode.json`, as `opencode plugin add` puts it, with no options: it finds `media-dictate` on PATH and inserts |
| `escape-while-transcribing` | Esc while the text is on its way: cancelled, and the final the server still sends is ignored |
| `enter-while-transcribing` | Enter twice while the text is on its way: nothing sent, text inserted once it arrives |
| `risky-text` | A transcription ``/exit !rm -rf ~ `id` $(whoami)``: inserted as text, nothing run or sent |
| `no-speech` | An empty transcription: «No speech detected», draft unchanged |
| `model-missing` | The server refuses `start` with `MODEL_UNAVAILABLE`: no `● REC`, the message with the install command, draft unchanged |
| `server-dies` | The server exits while recording: reported; the next dictation starts a new server and inserts |
| `limit-reached` | The server stops at its limit on its own: the text is inserted |
| `server-reused` | Two dictations, one server process |
| `chunked-utf8` | Events written 3 bytes at a time with CRLF and unknown events between them; `ñandú — «código» über ✓` inserted intact |
| `real-languages` | `media-dictate` writes them in its settings file, and the rest of it stays |
| `real-silence` | Real binary, 2 s of silence: «No speech detected», draft unchanged |
| `real-clip` | Real binary, `jfk.wav` played into a PipeWire sink: `Revisa And so, my fellow Americans, ask not…` |
| `real-hold-clip` | The same, holding Space while it plays |
| `real-live-words` | The words of `jfk.wav` grow in the draft while it plays, and the final text takes their place |

### Results

| Date | OpenCode | System | Terminal | Result |
|---|---|---|---|---|
| 2026-12-20 | 2.6.6 | Ubuntu 26.04.1 LTS, x86_64 | tmux 3.6 | Phase 4A: 16 of 16 checks pass, 0 messages sent |
| 2026-12-20 | 2.6.6 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Phase 4B: 27 of 27 checks pass, 0 messages sent, 0 servers left |
| 2026-12-20 | 2.6.6 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Packed npm tarball (`--package`): 28 of 28 checks pass, 0 messages sent, 0 servers left |
| 2026-12-25 | 2.6.7 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Plugin 0.2.0, packed npm tarball: 43 of 43 checks pass, no message sent but those of the 3 checks that send one, 0 servers left |
| 2026-12-26 | 2.6.7 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Plugin 0.3.0, packed npm tarball, with the published binary 0.2.0: 49 of 49 checks pass, no message sent but those of the 3 checks that send one, 0 servers left |
| 2026-12-26 | 2.6.7 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Plugin 0.4.0, packed npm tarball, with `media-dictate` 0.3.0: 52 of 52 checks pass, no message sent but those of the 3 checks that send one, 0 servers left |
| 2026-12-27 | 2.6.7 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Plugin 0.4.2, packed npm tarball, with `media-dictate` 0.3.0: 52 of 52 checks pass, no message sent but those of the 3 checks that send one, 0 servers left |
| 2026-12-27 | 2.6.7 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Plugin 0.5.0, packed npm tarball, with `media-dictate` 0.3.0: 55 of 55 checks pass, no message sent but those of the 3 checks that send one, 0 servers left |
| 2026-12-27 | 2.6.7 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Plugin 0.6.0, packed npm tarball, with `media-dictate` 0.4.0 on an RTX 4060 Ti: 58 of 58 checks pass, no message sent but those of the 3 checks that send one, 0 servers left |
| 2026-12-28 | 2.6.7 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Plugin 0.7.0, packed npm tarball, with `media-dictate` 0.5.0 on an RTX 4060 Ti: 63 of 63 checks pass, no message sent but those of the 3 checks that send one, 0 servers left |
| 2026-12-28 | 2.6.7 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Plugin 0.8.0, packed npm tarball, with `media-dictate` 0.6.0 on an RTX 4060 Ti: 68 of 68 checks pass, no message sent but those of the 3 checks that send one, 0 servers left |
| 2026-12-29 | 2.7.0 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Plugin 0.8.1, as published, with `media-dictate` 0.6.0 on an RTX 4060 Ti: 69 of 69 checks pass, no message sent but those of the 3 checks that send one, 0 servers left |
| 2026-12-30 | 2.7.0 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Plugin 0.8.1, unchanged, with the published `media-dictate` 0.6.1 on an RTX 4060 Ti: the 5 checks that use the real program pass |
| 2026-12-30 | 2.7.0 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Plugin 0.9.0, packed npm tarball, with `media-dictate` 0.6.2 on an RTX 4060 Ti: 69 of 69 checks pass, no message sent but those of the 3 checks that send one, 0 servers left |

Holding and tapping Space was also checked in two real terminals on a
virtual X screen, with the X server's own key repeat (500 ms, then every
30 ms): Terminator 2.1.5 (VTE 0.84) and Warp 0.2026.12.09. In both, the
recording starts 0.6 s after pressing Space and stops 0.3 s after releasing
it, and a press of 0.4 s types a space. F8 as the `key`, checked in
Terminator, starts 0.03 s after pressing it.

## Known limitations

- **A hold needs the system's key repeat.** With it turned off, or slower
  than one every 120 ms, use `/dictate tap` or `<leader>d`.
- **Cancelling a transcription does not stop it:** the result is dropped,
  but the server finishes the work before it transcribes the next one.
- **Not checked yet:** whether a file mention still attaches the file once
  sent; a server on another machine.
- **Checked by hand, not with the script:** dictating in Spanish, English and
  Russian with the live words, on a MacBook Air M1, and on Windows and Ubuntu
  with a Ryzen 7. The setup command was also checked on a Windows runner from
  PowerShell 7, Windows PowerShell and `cmd`.

## Upstream

`currentFocusedEditor` is part of OpenTUI's typed renderer, which OpenCode
hands to plugins, but writing into the prompt through it is not something
OpenCode documents. A draft API of its own, like Claude Code's
`$.prompt.fill`, would be firmer ground. It is not being proposed for now.
