---
name: setup
description: Install, update or repair media-dictate, the program on this machine that dictation needs, with its model and your languages
disable-model-invocation: true
allowed-tools:
  - Bash(media-dictate --version)
  - Bash(media-dictate doctor)
  - Bash(media-dictate models list)
  - Bash(media-dictate languages)
  - Bash(claude --version)
---

# Set up dictation

This plugin records and transcribes with `media-dictate`, a program that runs
on this machine. Get it working, or find out why it does not. Take the steps in
order and leave out what is done already. Before each command that installs,
downloads or changes something, show it to the user and ask.

## 1. The program

Run `media-dictate --version`. If it is not on PATH, look for it where the
plugin does, and use its full path from here on: `~/.cargo/bin`,
`/opt/homebrew/bin`, `/usr/local/bin`, `/home/linuxbrew/.linuxbrew/bin` and
`~/.local/bin`; on Windows, `%USERPROFILE%\.cargo\bin\media-dictate.exe`.

If it is nowhere, install it with the first of these that this machine allows:

- **Windows**: `powershell -ExecutionPolicy Bypass -c "irm https://github.com/raultov/media-transcriber-dictate/releases/latest/download/media-transcriber-dictate-installer.ps1 | iex"`.
  Not with npm, which leaves a `.cmd`: the plugin needs the `.exe`.
- **Homebrew**: `brew install raultov/tap/media-transcriber-dictate`. If
  `brew trust --help` works, which is Homebrew 7 or later, first
  `brew trust --formula raultov/tap/media-transcriber-dictate`.
- **npm**: `npm install -g @raultov/media-transcriber-dictate`, under that
  scope and no other. If npm warns of an install script that it was not allowed
  to run, leave it: the program downloads itself the first time it runs.
- **Anything else**: `curl --proto '=https' --tlsv1.2 -LsSf https://github.com/raultov/media-transcriber-dictate/releases/latest/download/media-transcriber-dictate-installer.sh | sh`

With a version before 0.6.0 the words do not show while the user speaks. Offer
to update it in the way it was installed: `brew update && brew upgrade media-transcriber-dictate`,
`npm install -g @raultov/media-transcriber-dictate@latest`, or the installer
again.

If it has to stay where it is neither on PATH nor in one of those directories,
its full path goes in the option **media-dictate program** of the plugin, in
`/config`.

## 2. The model and the microphone

Run `media-dictate doctor`. It says what is missing and what to do about it:

- **The Whisper model**: offer `media-dictate models download base`, which is
  141 MiB and the fastest. `/dictate model` changes it later.
- **The VAD model**: offer `media-dictate models download vad`, which is
  0.8 MiB and cuts the silence out.
- **The backend**: if the GPU has not been tried yet, leave it: the plugin does
  that on its own.
- **The input**: on macOS the terminal app needs access to the microphone, in
  System Settings → Privacy & Security → Microphone. Over SSH or in a container
  there is no microphone to record from.

`media-dictate doctor --mic-test` records 3 s and measures the level. Run it
only if dictations come out empty and the user agrees, and have them speak
meanwhile.

## 3. The languages

Run `media-dictate languages`. If it answers `any language`, none are named, and
1 in 10 dictations may come out in the wrong one. Ask the user which ones they
dictate in and which is their mother tongue, and run it with their codes, the
mother tongue first: `media-dictate languages es en ru`.

## 4. Claude Code

- **Its own voice mode** uses Space too, and sends the audio to Anthropic. If
  `voice.enabled` is `true` in the user's `settings.json`, in
  `$CLAUDE_CONFIG_DIR` or `~/.claude`, ask them to run `/voice off`.
- **If the user has no `/dictate`**, the part of the plugin that runs inside
  Claude Code has not loaded. It needs Claude Code 2.1.352 or later: see
  `claude --version`. Then run `claude plugin test` in an empty directory.
  `no hooks module to load` means that nothing keeps it out, and that it should
  be there once Claude Code is closed and opened again. Any other answer says
  what does, such as a policy of the user's organization: tell them, and leave
  that as it is.

## 5. What to say at the end

Run `media-dictate doctor` once more. Say what you installed and changed, any
`PROBLEM` that is left, and how to dictate: hold Space, wait for `● REC` under
the prompt, speak, and release it. The text goes in the prompt, and nothing is
sent until they press Enter. `/dictate` starts without the key; `/dictate tap`,
`/dictate model` and `/dictate languages` change how it works. You cannot see
whether they have it: ask them to tell you if typing `/dictate` offers nothing.
