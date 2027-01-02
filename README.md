# media-transcriber-dictate

Dictation for terminal coding agents, transcribed on this machine. You speak,
the text appears in your prompt, and nothing is sent until you press Enter.
The audio never leaves the computer: it is decoded locally with
[media-transcriber-core](https://github.com/raultov/media-transcriber-core),
the same Whisper engine as
[media-transcriber-mcp](https://github.com/raultov/media-transcriber-mcp).

> **Status: early.** Checked on Ubuntu 26.04 with OpenCode 2.7.0 and Claude Code
> 2.1.358. With OpenCode, also by hand on a MacBook Air M1, and on Windows and
> Ubuntu with a Ryzen 7.

## Why

Claude Code's own dictation (`/voice`) streams the audio to Anthropic's
servers, and only works when you sign in with a claude.ai account: not with
an API key, Amazon Bedrock, Google Cloud or Microsoft Foundry. This tool
works with any of them, offline.

## Install

Two pieces: `media-dictate`, the binary that records and transcribes, and the
plugin for [OpenCode](#opencode-in-one-command) or
[Claude Code](#claude-code-in-one-command) that drives it. Every method below
installs the same pre-compiled binary, published on each
[GitHub Release](https://github.com/raultov/media-transcriber-dictate/releases);
a Rust toolchain is only needed for the Cargo and source routes. The npm
package of the binary is a small wrapper whose `postinstall` fetches it for
your platform from GitHub Releases. The plugins are TypeScript only: the
OpenCode one is another npm package, and Claude Code installs its own from this
repository.

> ⚠️ **Always use the scoped npm names** `@raultov/media-transcriber-dictate`
> and `@raultov/opencode-media-dictate`: scoped names cannot be squatted by a
> third party.

### OpenCode in one command

```bash
npx @raultov/opencode-media-dictate
```

It installs `media-dictate` if it is missing (with Homebrew, trusting the
formula first on Homebrew 7, else npm; on Windows, with its PowerShell
installer),
downloads the `base` Whisper model if no model is installed, asks which
languages you dictate in, and adds the
plugin to OpenCode with `opencode plugin add`. It shows and asks before each
step; `--yes` skips the questions, and `npx @raultov/opencode-media-dictate
remove` takes the plugin out again. Then hold Space in OpenCode to dictate.

### Claude Code in one command

```bash
claude plugin install media-dictate --marketplace raultov/media-transcriber-dictate
```

Then type `/media-dictate:setup` in Claude Code. It installs `media-dictate` if
it is missing, downloads the `base` Whisper model if no model is installed, and
asks which languages you dictate in. It shows and asks before each step. Then
hold Space to dictate. If you have Claude Code's own voice mode on, turn it off
with `/voice off`: it uses Space too.

When it installs the plugin, Claude Code warns that a hook may approve or rewrite
every tool call. It says so of every plugin with code of its own, without looking
at the code; [this one has no such hook](plugins/claude-code/README.md#what-it-can-do-on-your-machine).

### Your languages

**If you dictate in more than one language, or in one that is not your mother
tongue, [name them](#languages)**, whichever way you install it. Otherwise 1 in
10 dictations may come out in another one when you change, and more in some
languages.

### One-prompt install (any AI agent)

Paste this into your coding agent (OpenCode, Claude Code, Codex CLI, ...):

```
Install media-dictate, local dictation for terminal coding agents, on this machine.

1. Install the binary with the first method that works on this OS:
   - Homebrew available (macOS/Linux): brew trust --formula raultov/tap/media-transcriber-dictate (Homebrew 7 and later; skip if `brew trust` does not exist), then brew install raultov/tap/media-transcriber-dictate
   - Windows: powershell -ExecutionPolicy Bypass -c "irm https://github.com/raultov/media-transcriber-dictate/releases/latest/download/media-transcriber-dictate-installer.ps1 | iex"
   - Node.js >= 14 available (macOS/Linux): npm install -g @raultov/media-transcriber-dictate
   - macOS/Linux fallback: curl --proto '=https' --tlsv1.2 -LsSf https://github.com/raultov/media-transcriber-dictate/releases/latest/download/media-transcriber-dictate-installer.sh | sh
   Verify with: media-dictate --version (add the install directory to PATH if it is not found).
2. Run media-dictate doctor. If it says the model is missing, run: media-dictate models download base
3. If OpenCode is installed, run: opencode plugin add @raultov/opencode-media-dictate
   If Claude Code 2.1.352 or later is installed, run: claude plugin install media-dictate --marketplace raultov/media-transcriber-dictate
4. Ask me which languages I dictate in and which one is my mother tongue, and run media-dictate languages with their codes, my mother tongue first, such as: media-dictate languages es en ru
5. Report what you installed, and tell me to open OpenCode or Claude Code again and hold Space to dictate.
```

### macOS

**1. Homebrew**, Apple Silicon and Intel:

```bash
brew trust --formula raultov/tap/media-transcriber-dictate   # once, on Homebrew 7 and later
brew install raultov/tap/media-transcriber-dictate
```

Homebrew 7 only loads formulae from taps you trust; `brew trust raultov/tap`
trusts the whole tap instead.

**2. npm / npx** (Node.js >= 14):

```bash
npm install -g @raultov/media-transcriber-dictate   # installs the `media-dictate` command
npx -y @raultov/media-transcriber-dictate doctor    # ...or run it once, nothing to install
```

**3. Shell installer**, into `~/.cargo/bin`:

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/raultov/media-transcriber-dictate/releases/latest/download/media-transcriber-dictate-installer.sh | sh
```

**4. Cargo**: `cargo install media-transcriber-dictate --locked`.

**5. Manual download**: the `aarch64-apple-darwin` or `x86_64-apple-darwin`
`.tar.xz` archive from the
[Releases](https://github.com/raultov/media-transcriber-dictate/releases)
page.

The first recording asks for access to the microphone for your terminal
app (System Settings → Privacy & Security → Microphone).

### Linux

**1. npm / npx** (Node.js >= 14):

```bash
npm install -g @raultov/media-transcriber-dictate
```

**2. Shell installer**, into `~/.cargo/bin`:

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/raultov/media-transcriber-dictate/releases/latest/download/media-transcriber-dictate-installer.sh | sh
```

**3. Homebrew (Linuxbrew)**: `brew trust --formula raultov/tap/media-transcriber-dictate`
on Homebrew 7 and later, then `brew install raultov/tap/media-transcriber-dictate`.

**4. Cargo**, which needs the ALSA headers to build (`sudo apt install
libasound2-dev` on Debian and Ubuntu, `sudo dnf install alsa-lib-devel` on
Fedora): `cargo install media-transcriber-dictate --locked`.

**5. Manual download**: the `x86_64-unknown-linux-gnu` or
`aarch64-unknown-linux-gnu` `.tar.xz` archive from the
[Releases](https://github.com/raultov/media-transcriber-dictate/releases)
page.

The binaries need a CPU with AVX2 on x86_64 (Intel Haswell, AMD Excavator,
and later), or ARMv8.2 with `fp16` and `dotprod` on arm64 (Raspberry Pi 5,
AWS Graviton2, and later); on an older one, install with Cargo. They also need
glibc >= 2.35 (Ubuntu 22.04+, Debian 12+, Fedora 36+) and
the ALSA library, which every desktop distribution ships; PipeWire and
PulseAudio work through it.

### Windows

**1. PowerShell installer**, into `%USERPROFILE%\.cargo\bin`:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/raultov/media-transcriber-dictate/releases/latest/download/media-transcriber-dictate-installer.ps1 | iex"
```

**2. npm / npx** (Node.js >= 14): `npm install -g @raultov/media-transcriber-dictate`.

**3. Cargo**, with two variables without which whisper.cpp is built without
optimizing, and is some 15 times slower:

```powershell
$env:CMAKE_C_FLAGS_RELEASE = "/MD /O2 /Ob2 /DNDEBUG"
$env:CMAKE_CXX_FLAGS_RELEASE = "/MD /O2 /Ob2 /DNDEBUG /EHsc /utf-8"
cargo install media-transcriber-dictate --locked
```

**4. Manual download**: the `x86_64-pc-windows-msvc` `.zip` archive from the
[Releases](https://github.com/raultov/media-transcriber-dictate/releases)
page.

For the plugins, use the PowerShell installer or Cargo: they start the `.exe`
without a shell, and npm only leaves a `.cmd` on your PATH.

### From source

```bash
git clone https://github.com/raultov/media-transcriber-dictate && cd media-transcriber-dictate
cargo install --path . --locked
```

### Then

```bash
media-dictate doctor                  # is this machine ready to dictate?
media-dictate models download base    # unless media-transcriber-mcp has it already
media-dictate languages es en ru      # those you dictate in, your mother tongue first
media-dictate record                  # speak; Enter stops, Esc cancels
```

### Update

```bash
brew update && brew upgrade media-transcriber-dictate            # Homebrew
npm install -g @raultov/media-transcriber-dictate@latest         # npm
opencode plugin update @raultov/opencode-media-dictate           # the OpenCode plugin
claude plugin update media-dictate@raultov                       # the Claude Code plugin
```

With the shell or PowerShell installer, or Cargo, run the install command
again. The OpenCode plugin's README says
[what to do](plugins/opencode/README.md#update) if OpenCode answers that the
plugin is not configured.

## Dictate

```bash
media-dictate record                          # language detected, model `base`
media-dictate record -l es,en,ru              # detected among these three, the first your mother tongue
media-dictate record -l en -m small --output json
media-dictate record -d "USB Microphone" --seconds 10
media-dictate devices list                    # `*` marks the system's default input
```

`record` records from the default input, or the one `--device` names by its
name or id as `devices list` shows them, and writes the text to stdout. In
a terminal, Enter stops and transcribes, and Esc or Ctrl+C cancel; when
stdin is not a terminal, a line or the end of stdin stops. It also stops
after `--seconds`, or at `--max-seconds` (120 by default, 600 at most),
which is reported as a warning before the text. While it records, stderr
says which input is open. The terminal is always restored, also when the
recording is killed with `SIGTERM`, `SIGHUP` or `SIGINT`, which cancel it.

The audio only lives in memory, converted to 16 kHz mono as it arrives, and
is dropped after the transcription: no audio file is written. Nor is it in the
reports that Linux systems make of a program that crashes. A bad option or a
missing model fails before the microphone opens. If half a second of audio or
more is lost while recording, or the input fails, what was heard is transcribed,
and a warning says so.

On Linux the default input is ALSA's `default`, which PipeWire or
PulseAudio route to the input chosen in the system settings. If that input
disappears while recording, PipeWire moves the recording to another input
without reporting it, so the recording goes on from there.

## Languages

By default the language is detected in each recording, among the 100 or so that
Whisper knows. If you dictate in a few, name them once, **your mother tongue
first**, and no other is considered:

```bash
media-dictate languages es en ru     # by code, or by name: spanish english russian
media-dictate languages              # those there are now
media-dictate languages any          # back to any language
```

It counts from the next dictation on, in every program. In OpenCode and in
Claude Code, `/dictate languages` does the same.

Your mother tongue goes first because your accent sounds like it. Whisper may
take another language for it, above all in the first dictation after a change,
and then it writes a translation. How often it takes one language for another:

| You speak | `base`, any language | `base`, named | `small`, any language | `small`, named |
|---|---|---|---|---|
| Another language, after your own | 11 % | 1 % | 11 % | 1 % |
| Your own, after another | 6 % | 4 % | 4 % | 2 % |
| The same as the time before | 2 % | 1 % | 1 % | 1 % |

They are 1 817 pieces of 2 s of speech or more: 15 people whose mother tongue is
Spanish, Arabic, Hindi, Korean, Chinese or Vietnamese reading English, and
speakers of those languages. In pieces of 1.5 s it is harder: with the languages
named, up to 10 % with `base` and 7 % with `small`.

A language that has others close to it gains the most, and an accent makes it
harder. Six people who grew up with Spanish spoke 192 sentences of Russian:
`base` took 26 % of them for another language, such as Slovak or Ukrainian. With
the three languages named, right after a dictation in Spanish, that is 8 %, and
4 % with `large-v3-turbo-q5_0`. A very strong accent is too much for any model:
they took 4 of 10 sentences by a seventh one for another language.

The words shown while you speak may start in another language, and change to
yours once you have said a little more.

The command writes the `language` line of the [settings file](#settings), which
it creates if there is none:

```toml
language = "es,en,ru"
```

`serve`, which the plugins use, also leans towards the language of the
last dictation that left no doubt. Each recording is written in one language:
change it between recordings, not in the middle of one. English terms in a
Spanish sentence are fine.

The recordings are from [L2-ARCTIC](https://psi.engr.tamu.edu/l2-arctic-corpus/)
(CC BY-NC 4.0), [FLEURS](https://huggingface.co/datasets/google/fleurs) and
[MInDS-14](https://huggingface.co/datasets/PolyAI/minds14) (CC BY 4.0), and the
Russian with an accent from public videos. None is in this repository.

## Models

```bash
media-dictate models list              # where each model is; `*` marks the one in use
media-dictate models list --verify     # also checks every SHA-256
media-dictate models download small    # base, small, medium, large-v3-turbo-q5_0, vad
```

`base` is the default. In OpenCode and in Claude Code, `/dictate model` changes
it; elsewhere, the `model` [setting](#settings) does. What to expect of each:

| Model | Wait after you stop | Wrong words in Spanish | in English | in Russian |
|---|---|---|---|---|
| `base` | 0.3 s | 11 % | 9 % | 19 % |
| `small` | 0.8 s | 7 % | 6 % | 9 % |
| `large-v3-turbo-q5_0` | 5 s | 4 % | 4 % | 3 % |

The wait is the median of six recordings of 4 to 13 s on a Ryzen 9 7950X,
without the [GPU](#gpu) and with `language = "es,en,ru"`. With 8 of its 16
cores, the last one takes 8 s and the others about the same. The mistakes are
over 12 to 60 sentences of
[FLEURS](https://huggingface.co/datasets/google/fleurs) for each model and
language. `medium` was not measured.

Models are given by name or by path. Names are looked up in
`~/.cache/media-transcriber-dictate/` and then, read-only, in
`~/.cache/media-transcriber-mcp/`, where media-transcriber-mcp downloads
them; the working directory is never searched. Silero VAD (`vad`) cuts the
silence out when it is installed; `--no-vad` turns it off.

`models download` is the only command that uses the network, and only
through `curl`. If a copy with the right SHA-256 is already installed,
media-transcriber-mcp's included, it downloads nothing. Otherwise it
fetches the file from a fixed Hugging Face commit into this tool's cache,
through a temporary file that only takes the model's name once its size and
SHA-256 match. It never writes to media-transcriber-mcp's cache.

## GPU

The binaries transcribe on the GPU where it is faster than the CPU: with Vulkan
on Linux and Windows (NVIDIA, AMD and Intel), and with Metal on Apple Silicon.
The driver of the graphics card is all they need, and without one they use the
CPU. The wait after you stop, with the same six recordings:

| Model | Ryzen 9 7950X | GeForce RTX 4060 Ti |
|---|---|---|
| `base` | 0.3 s | 0.2 s |
| `small` | 0.8 s | 0.25 s |
| `large-v3-turbo-q5_0` | 5 s | 0.3 s |

A GPU can also be slower, such as a small one that draws the desktop at the same
time, and some drivers fail. So each model is tried on it once, in a process
of its own, before any dictation uses it. If the GPU fails, it is tried again
after a day, or after a month if it crashed or got the words wrong, and with
each new version. `models download` does it, and so do the plugins. By hand:

```bash
media-dictate warm-up                  # with the model in the settings
media-dictate warm-up -m turbo         # with another one
media-dictate warm-up --again          # after changing the driver, for instance
```

It transcribes 11 s of speech on each and keeps the faster one. So far, with
`base`:

| Machine | GPU | CPU | Used |
|---|---|---|---|
| Ryzen 9 7950X, GeForce RTX 4060 Ti, Ubuntu | 0.09 s | 0.33 s | GPU |
| Ryzen 7, integrated Radeon 680M, Ubuntu | 0.24 s | 0.40 s | GPU |
| The same one, Windows | 0.63 s | 0.48 s | CPU |
| MacBook Air M1 | 0.31 s | 0.32 s | GPU |

It also warms the GPU up: the first time, the driver takes 5 to 10 s to compile
what it needs, which the first dictation would wait for. After that, nothing
has to be ready beforehand: the model is loaded while you speak. Only NVIDIA's
driver does it again, once for each model, for a second window that dictates
while the first is still open: what one process has compiled, no other can read
until it ends.

`media-dictate doctor` says whether the GPU is used, and why. If it fails during
a dictation, or something else has its memory, such as a local LLM, the CPU
transcribes it and a message says so. Once there is room again, the next dictation
goes back to the GPU. `gpu = false` in the settings turns the GPU off.

`cargo install` builds for the CPU only, unless you add `--features vulkan`,
`metal` or `cuda`, which need the SDK of each to build. It also uses whisper.cpp
as it is published, without our patches: while other programs take the CPU up,
such as a build, a text that takes 1 s may then take half a minute.

## Settings

`~/.config/media-transcriber-dictate/config.toml`, or the same under
`$XDG_CONFIG_HOME`, on every platform. Arguments override it; what neither
sets takes its default. No other settings file is read, so a repository
cannot change how you dictate.

```toml
language = "es,en,ru"          # your mother tongue first; or "es", or "auto"
model = "small"                # or an absolute path to a GGML file
device = "USB Microphone"      # name or id from `devices list`
max_seconds = 120
prompt = "Kafka, PostgreSQL, Kubernetes"   # vocabulary hint
vad = true
gpu = true
preview = true                 # the words while you speak, in OpenCode and Claude Code
```

An unknown setting or a bad value is an error that names the file.

## Doctor

`media-dictate doctor` shows the version, the backend, the settings file,
and the model, VAD model and input the settings select, with what to do
about anything missing. `--mic-test` also records 3 s and measures the
level; nothing is recorded without it. It exits 3 when the model is
missing and 7 when there is no input, so a script can check.

## Output and exit codes

stdout only carries the result: the text, or one line of JSON with
`--output json`; the JSON of a transcription holds the text, its language and
whether it was beyond doubt, the duration, the model, the effective backend,
the warnings and the timings. Status and warnings go to stderr. whisper.cpp's own
diagnostics are silenced; `--native-logs` keeps them on stderr.

| Code | Meaning |
|---|---|
| 0 | Done: text written |
| 1 | Other failure, such as a failed download |
| 2 | Command-line usage error |
| 3 | The Whisper model is missing or cannot be loaded |
| 4 | Invalid audio, option or setting |
| 5 | Decoding failed |
| 6 | No speech: nothing written, nothing to insert |
| 7 | The microphone could not record |
| 8 | Cancelled: nothing written |

## Diagnostic: transcribe a WAV file

```bash
media-dictate transcribe clip.wav --language es
media-dictate transcribe clip.wav --language en --output json
```

The file must be 16 kHz mono 16-bit PCM; anything else is refused with the
ffmpeg command that converts it. The text is the one media-transcriber-mcp
returns for the same audio; a dictation's may differ in a word, because `base`
and `small` take a shortcut when it lasts under 25 s. `transcribe` ignores the settings file, so
its result only depends on its arguments; it is hidden from `--help` and is
not a stable interface.

## OpenCode

```bash
opencode plugin add @raultov/opencode-media-dictate   # or: npx @raultov/opencode-media-dictate
```

With the plugin ([`plugins/opencode`](plugins/opencode)), hold Space in
OpenCode's prompt, speak once the footer shows `● REC`, and release it. The
words appear in the prompt as you say them, and when you stop, the final text
takes their place; nothing is sent. `/dictate tap` changes it to one tap to start
and another to stop, and `/dictate off` leaves only the shortcut, `<leader>d`. The
plugin's [`key` option](plugins/opencode/README.md#options) changes Space for a
function key. Esc cancels. The plugin runs `media-dictate serve`, which keeps
the model loaded between dictations and speaks the JSON-lines protocol in
[`docs/serve-protocol.md`](docs/serve-protocol.md).
[`docs/opencode-compatibility.md`](docs/opencode-compatibility.md) explains
the mechanism, the checked OpenCode versions and the known limitations.

## Claude Code

```bash
claude plugin install media-dictate --marketplace raultov/media-transcriber-dictate
```

The plugin ([`plugins/claude-code`](plugins/claude-code)) does the same in Claude
Code's prompt, with any way of signing in: hold Space, speak once the line under
the prompt shows `● REC`, and release it. `/dictate` starts without the key, and
`/dictate tap`, `off`, `model` and `languages` change how it works. It needs
Claude Code 2.1.352 or later.
[`docs/claude-code-compatibility.md`](docs/claude-code-compatibility.md)
explains the mechanism, the checked versions and the known limitations.

## Development

The quality gates are `make check`: formatting, clippy with `-D warnings`,
tests, docs, duplication at 0 % and a publish dry-run.

`tests/equivalence.rs` checks that `media-dictate` writes exactly the text
media-transcriber-mcp returns for the same audio, model and settings, with
neither ffmpeg nor yt-dlp on `PATH`. It is ignored by default because it
needs the MCP's reference corpus and a model:

```bash
MT_E2E_CORPUS=../e2e-corpus MT_E2E_MODEL=~/.cache/media-transcriber-mcp/ggml-base.bin \
    cargo test --release --test equivalence -- --ignored
```

`voice-bench/` dictates your own recordings, with the real `serve` and as fast as
you said them. It tells how a change, a model or another computer does with your
voice and your accent. Git ignores the recordings, and they never leave your
machine:

```bash
python3 voice-bench/record.py              # shows phrases in Spanish, English and Russian to read aloud
python3 voice-bench/record.py --free ru    # or say anything, and correct what it heard
python3 voice-bench/record.py --voice voice-bench/voice/ana    # somebody else's voice; run.py takes it too
python3 voice-bench/run.py --binary target/release/media-dictate --models base,small
make voices FEATURES=vulkan                # this build with every voice, on base, small and turbo
```

It fails if a text, or the last words shown before it in three tries, are in
another language, and if more words are wrong than the first time it ran, or than
the last time it ran with `--keep`. A folder of somebody else has the languages
they speak in a file `languages`, the mother tongue first; for yours, your
settings count.

`voice-bench/busy.py` times any recording on the CPU while other programs take it
up. The workflow *Busy CPU*, started by hand, runs it on Linux, macOS and Windows:

```bash
python3 voice-bench/busy.py --binary target/release/media-dictate recording.wav
```

Locally this repository usually sits in a `media-transcriber/` Cargo
workspace next to media-transcriber-core; see `AGENTS.md`.

## Releasing

The binary and the plugins are released apart:

- **`vX.Y.Z`** runs `release.yml`. It checks the tag against `Cargo.toml` and
  a dated `CHANGELOG.md` section (`preflight`), runs `make check` (`gates`),
  then builds with [dist](https://github.com/axodotdev/cargo-dist) the
  archives and the shell, PowerShell, npm and Homebrew installers for macOS,
  Linux and Windows, publishes the GitHub Release,
  `@raultov/media-transcriber-dictate` to npm and
  `media-transcriber-dictate.rb` to `raultov/homebrew-tap`. It needs the
  `NPM_TOKEN` and `HOMEBREW_TAP_TOKEN` repository secrets. crates.io is
  published by hand: `cargo publish`.
- **`opencode-vX.Y.Z`** runs `release-opencode.yml`: it checks the tag against
  `plugins/opencode/package.json` and its `CHANGELOG.md`, typechecks, tests
  and publishes `@raultov/opencode-media-dictate` to npm with provenance.
- **`claude-code-vX.Y.Z`** runs `release-claude-code.yml`: it checks the tag
  against `plugins/claude-code/.claude-plugin/plugin.json` and its
  `CHANGELOG.md`, and tests. Users get that version once
  `.claude-plugin/marketplace.json` names the tag on `main`.

## License

MIT
