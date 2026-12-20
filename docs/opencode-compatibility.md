# OpenCode compatibility

How the OpenCode plugin (`plugins/opencode`) records, transcribes and puts
the text into the prompt, and which OpenCode versions it has been checked on.

## How a dictation runs

1. The first time the user dictates, the plugin starts `media-dictate serve`
   as its child, with no shell, and keeps it for the session so the model
   stays loaded. They talk in JSON lines: see
   [`serve-protocol.md`](serve-protocol.md).
2. `<leader>d` sends `start`. The footer says `◌ abriendo micrófono…` until
   the server answers `recording`, then `● REC 0:03`: the microphone really
   is open, and the user can speak. The server loads the model meanwhile.
3. Enter or `<leader>d` send `stop`; the footer says `transcribiendo…`.
4. The server answers `final` with the text, which the plugin appends to the
   draft as described below. An empty text inserts nothing.
5. Esc sends `cancel`, while recording or transcribing; a result that still
   arrives is ignored.

From `start` to the text, the plugin keeps its own input mode, so Enter
never sends the draft before the dictation is in it. When OpenCode exits,
the server's stdin closes, and it closes the microphone and exits too. Two
OpenCode sessions each run their own server; under PipeWire both can record
from the same microphone at once.

## How the text reaches the prompt

OpenCode gives plugins no way to write into the prompt draft. Its HTTP API
only has `POST /api/session/{id}/prompt`, which **sends** the message, so the
plugin never uses it. What it uses instead is the external editor:

1. The plugin sets `VISUAL` to `media-dictate insert <text file>` in its own
   process, for the length of one command.
2. It runs the built-in command `prompt.editor` with `keymap.dispatch`.
3. OpenCode writes the whole draft to a temporary `.md` file, runs `VISUAL`
   with that file as the last argument, and suspends its screen meanwhile.
4. `media-dictate insert` appends the text to the draft, separated by a space
   unless the draft ends in whitespace, and deletes the text file.
5. On exit status 0, OpenCode puts the file back as the draft. Nothing is
   sent: the user reviews the text and presses Enter.
6. The plugin restores `VISUAL` once the text file is gone, or after 5 s if
   the editor never ran.

What OpenCode 2.6.6 does in `prompt.editor`, read from its binary:

| Behaviour | Consequence |
|---|---|
| Reads `VISUAL`, then `EDITOR`, on every call | The plugin can set it just before the command |
| Splits the value on spaces and runs it without a shell | The text never goes in the arguments, and neither path may contain a space; the plugin refuses with a message otherwise (an issue for Windows profiles with spaces) |
| Keeps the draft unless the editor exits with status 0, and ignores an empty file | Every failure of `media-dictate insert` leaves the draft untouched |
| Replaces the draft with the file and submits nothing | Insertion cannot send a message |
| Suspends its screen while the editor runs | The screen blinks once per insertion |
| Does not pass the cursor position | The text always goes at the end of the draft |

## Using it

`<leader>d` (`Ctrl+X`, `D`) starts recording and the prompt footer shows
`● REC 0:03 · Intro para · Esc cancela`. `<leader>d` again, or Enter, stops
and inserts; Esc cancels. The same action is in the command palette as
**Dictar** and, on an empty prompt, as `/dictate`.

While dictating, the plugin pushes its own input mode, so Enter and Esc reach
it instead of submitting the draft or interrupting the session. Typing still
reaches the prompt, but `!` stays literal text there instead of switching to
shell mode. Dictation is refused in shell mode, where the draft is a command
that Enter would run.

Errors from the server show as a toast and leave the draft as it was: a
missing model, with the command that installs it; a microphone that is
busy, denied or lost; a server that died, which the next dictation starts
again.

## Checked behaviour

`plugins/opencode/scripts/check_opencode.py` drives an isolated OpenCode TUI
through tmux and checks the draft after each scenario. The TUI runs with a
throwaway configuration, data and state, a private server, and every
outgoing HTTP(S) request sent to a proxy that does not exist, so a prompt
submitted by mistake cannot reach a model. A check fails if any message was
stored in the private database, or if a `serve` process is left once the
TUI is gone.

Most checks give the plugin `scripts/fake_dictate.py` as its binary. It
speaks the protocol with canned answers, «Prueba de dictado» by default, so
delays, errors and crashes can be staged, and hands `insert` to the real
binary. The `real-*` checks run the real binary with the real models;
`real-clip` plays a clip into a temporary PipeWire sink that the dictation
records from.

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
| `slash-command` | `/dictate` is listed, starts recording and leaves the prompt empty |
| `collapsed-paste-expands` | A collapsed `[Pasted ~40 lines]` comes back as its 40 lines, text appended (see below) |
| `visual-restored-unset` | Without `VISUAL`, `<leader>e` afterwards says `Set $VISUAL or $EDITOR` |
| `user-visual-preserved` | With the user's `VISUAL`, `<leader>e` afterwards opens it |
| `missing-binary` | Wrong `binary` option: error toast, draft unchanged |
| `palette-open` | Stopping with the command palette open: still inserted, draft correct |
| `remote-server` | TUI connected with `--server` to `opencode serve` in another process: inserted; the plugin, the editor and the binary run on the client |
| `opencode-json` | The plugin in `opencode.json`, as `opencode plugin add` puts it, with no options: it finds `media-dictate` on PATH and inserts |
| `escape-while-transcribing` | Esc while the text is on its way: cancelled, and the final the server still sends is ignored |
| `enter-while-transcribing` | Enter twice while the text is on its way: nothing sent, text inserted once it arrives |
| `risky-text` | A transcription ``/exit !rm -rf ~ `id` $(whoami)``: inserted as text, nothing run or sent |
| `no-speech` | An empty transcription: «No se detectó voz», draft unchanged |
| `model-missing` | The server refuses `start` with `MODEL_UNAVAILABLE`: no `● REC`, the message with the install command, draft unchanged |
| `server-dies` | The server exits while recording: reported; the next dictation starts a new server and inserts |
| `limit-reached` | The server stops at its limit on its own: the text is inserted |
| `server-reused` | Two dictations, one server process |
| `chunked-utf8` | Events written 3 bytes at a time with CRLF and unknown events between them; `ñandú — «código» über ✓` inserted intact |
| `real-silence` | Real binary, 2 s of a quiet room: «No se detectó voz», draft unchanged |
| `real-clip` | Real binary, `jfk.wav` played into a PipeWire sink: `Revisa And so, my fellow Americans, ask not…` |

### Results

| Date | OpenCode | System | Terminal | Result |
|---|---|---|---|---|
| 2026-12-20 | 2.6.6 | Ubuntu 26.04.1 LTS, x86_64 | tmux 3.6 | Phase 4A: 16 of 16 checks pass, 0 messages sent |
| 2026-12-20 | 2.6.6 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Phase 4B: 27 of 27 checks pass, 0 messages sent, 0 servers left |
| 2026-12-20 | 2.6.6 | Ubuntu 26.04.1 LTS, x86_64, PipeWire | tmux 3.6 | Packed npm tarball (`--package`): 28 of 28 checks pass, 0 messages sent, 0 servers left |

## Known limitations

- **Collapsed pastes are expanded.** After an insertion, a `[Pasted ~N lines]`
  chip becomes its text. The content sent is the same; only the chip is
  gone. OpenCode's own `/editor` does the same. A plugin cannot see the chip,
  so this is fixed only by a draft API in OpenCode.
- **Text goes at the end**, never at the cursor.
- **Cancelling a transcription does not stop it:** the result is dropped,
  but the server finishes the work before it transcribes the next one.
- **Not checked yet:** image attachments in the draft (they need an image in
  the system clipboard, which the harness does not touch); whether a file
  mention still attaches the file once sent; macOS and Windows; a server on
  another machine; a person speaking live rather than a clip.

## Upstream

A draft API in OpenCode, reading the draft and inserting at the cursor like
Claude Code's `$.prompt.fill`, would replace the editor round trip and
remove the first two limitations above. It is not being proposed for now.
