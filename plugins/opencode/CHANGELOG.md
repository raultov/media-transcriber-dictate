# Changelog

All notable changes to `@raultov/opencode-media-dictate` are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and the package uses [Semantic Versioning](https://semver.org/), apart from
the `media-dictate` binary it runs.

## [0.9.0] - 2026-12-30

### Changed

- **`/dictate` does everything, and `/voice` is gone**, as in the Claude Code
  plugin: there, `/voice` is Claude Code's own voice mode. `/dictate hold`, `tap`
  and `off` choose what Space does, `/dictate model` the model, and
  `/dictate languages` the languages. What you had chosen stays.
- `/dictate` alone still starts a dictation, but Enter has to be pressed twice:
  OpenCode first completes the name of a command that takes words after it.
- The question that `/voice` asked is in the palette, as **Hold or tap Space to
  dictate**.

### Fixed

- With an NVIDIA GPU, the first dictation after choosing another model showed no
  words while you spoke, and its text could take 10 s: the server that was running
  compiled again what had just been compiled for the GPU. Now it ends first, and
  the next dictation starts another.

## [0.8.1] - 2026-12-29

### Fixed

- If OpenCode was busy for a quarter of a second or more while Space was held,
  the spaces that the key went on sending ended up in the prompt.

## [0.8.0] - 2026-12-28

### Added

- **The words appear in the prompt as you say them**, dimmed, with the cursor
  ahead of them in red, and the final text takes their place. Esc leaves the
  draft as it was, one undo takes the whole dictation out, and what you type
  meanwhile stays. It needs `media-dictate` 0.6.0; with 0.3.0 to 0.5.0, the last
  words still show in the footer.
- If `media-dictate` fails while you speak, the words heard until then stay in
  the prompt.

### Fixed

- The warnings of a dictation are shown with "Text inserted", which took their
  place at once: that the recording reached its limit, that the GPU failed and
  the CPU took over, and, with `media-dictate` 0.6.0, that some audio was lost.

## [0.7.0] - 2026-12-28

### Added

- `/voice languages`, or **Dictation languages** in the palette, names the
  languages you dictate in, your mother tongue first, so one is not taken for
  another. The first dictation after changing the language gains the most. It
  needs `media-dictate` 0.5.0, which keeps them in its settings.
- The plugin suggests it, once, when you have dictated in two languages and named
  none.
- `npx @raultov/opencode-media-dictate` asks for them.

## [0.6.0] - 2026-12-27

### Added

- With `media-dictate` 0.4.0, dictations use the GPU where it is faster than
  the CPU, and the plugin has it ready before you dictate: it runs
  `media-dictate warm-up` in the background when OpenCode starts and when you
  choose a model. With an earlier `media-dictate`, nothing changes.
- `/voice model` says which models use the GPU, and then does not call the
  larger ones slow.
- The words you say are shown while you speak with any model that is fast
  enough on this machine: `media-dictate` 0.4.0 knows which.

### Fixed

- Short dictations keep the language of the ones before also after a pause of
  10 minutes, when `media-dictate` 0.4.0 starts again.

## [0.5.0] - 2026-12-27

### Added

- `/voice model`, or **Dictation model** in the palette, chooses the Whisper
  model without leaving OpenCode, and remembers it. One that is not installed
  is downloaded if you agree. It works with `media-dictate` 0.1.0 and later.

### Fixed

- The `/voice` dialog is wide enough for its descriptions.

## [0.4.2] - 2026-12-27

### Fixed

- The notices, the footer, the commands and the `/voice` dialog are in
  English. They were in Spanish whatever the language of the system.

## [0.4.1] - 2026-12-27

### Fixed

- On Windows, `npx @raultov/opencode-media-dictate` installs `media-dictate`
  with its PowerShell installer. It used npm, which leaves no `.exe` on PATH,
  so the plugin could not find it.

## [0.4.0] - 2026-12-26

### Added

- The footer shows the last words you said while you speak, with
  `media-dictate` 0.3.0. Only to be seen: the text that goes into the prompt
  is still transcribed from the whole recording when you stop. `preview =
  false` in the settings of `media-dictate` turns them off.

## [0.3.0] - 2026-12-26

### Added

- The `key` option changes the key to hold or tap, Space by default, to a
  function key, also with modifiers: `f8`, `ctrl+f8`. It records as soon as
  the key is pressed, because it does not have to be told from typing.

### Changed

- `npx @raultov/opencode-media-dictate` ends by saying to hold Space, not to
  press Ctrl+X D.

## [0.2.0] - 2026-12-25

### Added

- Hold Space to dictate, as in Claude Code: it records while the key is held
  and inserts the text when it is released. A short press still types a
  space, and the spaces a held key types before it is told from a short press
  are taken back. Held again while a text is on its way, it records the next
  one as soon as that text is in.
- `/voice hold`, `/voice tap` and `/voice off` choose what Space does;
  `/voice` alone asks. With `tap`, one tap on an empty prompt starts and
  another stops. The choice lasts across sessions.
- The notice says in which language the text was heard, with `media-dictate`
  0.2.0.

### Changed

- The text goes in at the cursor instead of at the end of the draft, through
  the prompt's own editor instead of the external one. Collapsed pastes stay
  collapsed, the screen does not blink, and the path to `media-dictate` may
  contain spaces.

## [0.1.1] - 2026-12-21

### Fixed

- `npx @raultov/opencode-media-dictate` installs with Homebrew 7, which only
  loads formulae from trusted taps: it trusts the
  `raultov/tap/media-transcriber-dictate` formula first, and shows that in
  the command it asks about.
- The plugin's GitHub releases are no longer marked as the latest, which
  made `releases/latest/download` miss the binary's installers.

## [0.1.0] - 2026-12-20

### Added

- Dictation into the OpenCode prompt: `<leader>d`, the palette entry
  **Dictar** or `/dictate` start recording; `<leader>d` or Enter stop; Esc
  cancels, also while transcribing. The text is appended to the draft and
  nothing is sent. Refused in shell mode.
- Talks to `media-dictate serve`, protocol version 1, started on first use and
  kept for the session, so the model stays loaded. The footer shows `● REC`
  once the microphone is open. Errors show as toasts with the draft unchanged.
- Finds `media-dictate` on PATH or where its installers put it, so it works
  when OpenCode loads it from `opencode.json` without options, as
  `opencode plugin add` does. Options `binary`, `bind`, `language`, `model`
  and `device` in `cli.json`.
- `npx @raultov/opencode-media-dictate`: installs `media-dictate` with
  Homebrew or npm if it is missing, downloads a Whisper model if none is
  installed, and adds the plugin to OpenCode, asking before each step;
  `remove` takes it out again.
