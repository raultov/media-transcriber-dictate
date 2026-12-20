# OpenCode compatibility

How the OpenCode plugin (`plugins/opencode`) puts dictated text into the
prompt, and which OpenCode versions it has been checked on.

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

While recording, the plugin pushes its own input mode, so Enter and Esc reach
it instead of submitting the draft or interrupting the session. Typing still
reaches the prompt, but `!` stays literal text there instead of switching to
shell mode. Dictation is refused in shell mode, where the draft is a command
that Enter would run.

## Checked behaviour

`plugins/opencode/scripts/check_opencode.py` drives an isolated OpenCode TUI
through tmux and checks the draft after each scenario. The TUI runs with a
throwaway configuration, data and state, a private server, and every
outgoing HTTP(S) request sent to a proxy that does not exist, so a prompt
submitted by mistake cannot reach a model. A check fails if any message was
stored in the private database.

Phase 4A uses a fixed text, «Prueba de dictado», in place of a
transcription.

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

### Results

| Date | OpenCode | System | Terminal | Result |
|---|---|---|---|---|
| 2026-12-20 | 2.6.6 | Ubuntu 26.04.1 LTS, x86_64 | tmux 3.6 | 16 of 16 checks pass, 0 messages sent |

## Known limitations

- **Collapsed pastes are expanded.** After an insertion, a `[Pasted ~N lines]`
  chip becomes its text. The content sent is the same; only the chip is
  gone. OpenCode's own `/editor` does the same. A plugin cannot see the chip,
  so this is fixed only by a draft API in OpenCode.
- **Text goes at the end**, never at the cursor.
- **Not checked yet:** image attachments in the draft (they need an image in
  the system clipboard, which the harness does not touch); whether a file
  mention still attaches the file once sent; macOS and Windows; a server on
  another machine.

## Upstream

A draft API in OpenCode, reading the draft and inserting at the cursor like
Claude Code's `$.prompt.fill`, would replace steps 1 to 6 and remove both
limitations above. It is to be proposed to the OpenCode project.
