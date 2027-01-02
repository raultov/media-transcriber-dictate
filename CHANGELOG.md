# Changelog

All notable changes to this crate are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.0.0/) and the crate uses
[Semantic Versioning](https://semver.org/).

## [0.6.5] - 2027-01-02

### Fixed

- **What you say is no longer lost when the memory of the GPU runs out while you
  speak**, because a local LLM or a game takes it. `media-dictate` died, and the
  text with it. Now the CPU transcribes it. It did not even start with the GPU
  full to the last 10 MiB, and now it does.
- **Dictations go back to the GPU once there is room for the model.** After
  something else took its memory, they stayed on the CPU until 10 minutes went by
  without any, however much was free: with `large-v3-turbo-q5_0`, a sentence went
  on taking 9 to 13 s instead of 0.3.
- **A GPU whose memory is taken while it is tried is tried again after a day.**
  The CPU did the work then, but its time passed for that of the GPU. If it was
  the longer one, the GPU was not used until the next version.
- **A crash leaves no audio behind.** Most Linux systems save the memory of a
  program that crashes, and Ubuntu may send it to its servers. That of
  `media-dictate` is now kept out.

## [0.6.4] - 2027-01-01

### Changed

- **A GPU that crashes or gets the words wrong is tried again after a month**,
  and not after a day: that may freeze the desktop it draws for a moment, and
  only another driver helps. After changing the driver, `media-dictate warm-up
  --again` tries it at once. One without enough free memory, or that took too
  long, is still tried again after a day, as something else may have caused it.
- `media-dictate transcribe` takes some 40 % less time with files of under 25 s,
  as dictations already did, and as media-transcriber-mcp does now. A few words
  may differ, but the text is as good.

### Fixed

- **A GPU that takes the desktop or the whole computer down when it is tried was
  tried again each time** OpenCode or Claude Code was opened, as nothing was left
  written of it. Now it is tried only once more, an hour later at least, and then
  each month.

## [0.6.3] - 2027-01-01

### Fixed

- **On the CPU, a dictation no longer takes forever while other programs use
  it**, such as a build. The threads of whisper.cpp wait for each other thousands
  of times, and they kept their processors meanwhile, even from the one they
  waited for. This is how long 9 s of speech take with `base` on 8 cores:

  | Processors taken up | 0.6.2 | Now |
  |---|---|---|
  | None | 0.3 s | 0.3 s |
  | 12 of 16 | 15 to over 40 s | 1 s |
  | 16 of 16 | 8 to 14 s | 1.5 s |
  | 16 of 16, by a build | 9 to over 30 s | 2 s |

  Windows was the worst: with the 4 processors of a GitHub runner taken, 11 s of
  speech took almost 3 minutes, and now 7 s. The words shown while you speak keep
  coming too: with 12 of 16 taken, each time took 6 s, so there were none, and now
  takes 0.5 s. The text does not change. What `cargo install` builds from crates.io
  does not have this, as it uses whisper.cpp as it is published.
- **A GPU that failed was not tried again after a day**, as it should, if you
  opened OpenCode or Claude Code meanwhile: that started the day over. So a
  failure for lack of memory, for instance, left you on the CPU until the next
  version.

### Added

- `transcribe --threads`, hidden, and `voice-bench/busy.py`, in the repository, to
  measure that on any machine.

## [0.6.2] - 2026-12-30

### Fixed

- **The first dictation with a model on the GPU showed no words while you
  spoke**: the driver was still compiling what they need. `warm-up` compiles that
  too now. With `large-v3-turbo-q5_0` on a GeForce RTX 4060 Ti it takes 5 s more,
  in the background.
- The text of a dictation started right as `warm-up` ended could take 10 s, as
  the driver compiled everything again. NVIDIA's keeps what a process compiles
  locked until it ends, and now `warm-up` waits for that before any dictation
  uses the GPU.
- `warm-up` gave a good GPU up for a day, and left dictations to the CPU, when
  something else kept the machine so busy that compiling took over two minutes.
  Now it gives as long to each part.
- **On a slower computer, an accent could still leave the words shown while you
  speak in another language to the end.** To keep up, it leaves the first ones as
  they are after a few seconds, and the language with them. Now it waits a little
  longer while that is in doubt, and if what you say next sounds like another
  one, it hears it all once more. In 41 dictations of 20 to 29 s of Russian by
  people who grew up with Spanish, with `small` on 8 cores, the last words shown
  were in another language in 8, and now in 4. Nothing changes in your mother
  tongue.

## [0.6.1] - 2026-12-30

### Added

- `serve --play <WAV>...`, hidden: each dictation hears the next recording
  instead of the microphone. `voice-bench/`, in the repository, uses it to tell
  how a change, a model or another computer does with your own voice.

### Changed

- With the languages named and your mother tongue first, the text is less often
  in another language because of your accent: what the model takes for a relative
  of one of your languages, such as Slovak for Russian, counts for it. In 192
  sentences of Russian by six people who grew up with Spanish, after a dictation
  in Spanish, that goes from 12 % to 8 % with `base`, from 15 % to 10 % with
  `small`, and from 6 % to 4 % with `large-v3-turbo-q5_0`.

### Fixed

- **With an accent, the words shown while you speak often went on in another
  language to the end**, even when the text was right. An accent sounds like the
  mother tongue, above all at the beginning, and `serve` stopped listening for
  the language after 2 s of speech. Now it goes on until it leaves the first
  words behind, and if the language changes, so do all the words shown. In 70
  sentences of Russian by people who grew up with Spanish, after a dictation in
  Spanish, the last words shown were in another language in 36 % with `small`,
  and now in 9 %; in 27 % and 6 % with `base`; and in 21 % and 4 % with
  `large-v3-turbo-q5_0`.

## [0.6.0] - 2026-12-28

### Added

- **`serve` sends all the words said so far**, not only those of the last 8
  seconds, so a client can write them where the text will go. `ready` lists it
  as `whole-preview`. In 68 recordings of 3 to 38 s in Spanish, English and
  Russian, 10 % of the words sent with `base` were not in the final text, and
  with `small`, 4 % on the GPU and 6 % on the CPU.

### Changed

- A word that is still being said is not sent until it is whole: 4 of 10 of
  those were wrong. And only the last five change at once: the ones before wait
  until it is heard so again, or they would dance while you speak.
- The first words are sent after 1 s instead of 1.5, and then up to three times
  per second where the GPU is fast. The CPU still rests twice as long as it
  works.

### Fixed

- **A recording is no longer thrown away because the machine was busy for a
  moment.** On a Mac, 6 of 19 dictations ended as soon as they began, with
  "Audio was lost while recording, so nothing was kept": macOS had skipped the
  first hundredth of a second. Now it goes on, and only when half a second or
  more is missing does a warning say so, with the text.
- A microphone that is disconnected while you speak does not take what you said
  with it either: it is transcribed, with a warning.

## [0.5.0] - 2026-12-28

### Added

- `media-dictate languages es en ru` names the languages you dictate in, by code
  or by name, and saves them in the settings; without arguments it shows them,
  and `any` goes back to detecting every language.

### Changed

- **The first language in the settings is your mother tongue**, and a dictation
  in another one is no longer taken for it because of your accent. In 624 pieces
  of English read by 15 people with six mother tongues, right after their own
  language, `base` and `small` were wrong in 10 %, and now in 1 %. If yours is
  not the first one in `language = "…"`, move it there.
- In under a second of speech, such as "yes" or "go on", a dictation goes on in
  the language of the one before unless it hears another one very clearly:
  `base` was wrong in 17 % of 0.6 s pieces, and now in 9 %.
- A dictation whose language is in doubt does not show its words until there
  are 3 s of speech, instead of 1.5: half of them were in another language.

### Fixed

- **`small` shows the words while they are said also on an average CPU.** Each
  look at them encoded the audio three times, two of them to detect the
  language. It took 1.5 to 2.4 s on 8 cores of a Ryzen 9 7950X, and the words
  turn themselves off where it takes over 1.5. Now it takes 0.3 to 0.7 s.
- **The text is there in half the time when its language is detected**, for the
  same reason: on that computer without the GPU, 0.3 s with `base` instead of
  0.6, 0.8 s with `small` instead of 1.9, and 5 s with `large-v3-turbo-q5_0`
  instead of 9.5. Built with Cargo, the last one takes as long as before, and
  the others gain half of it.

## [0.4.0] - 2026-12-27

### Added

- **Dictations are transcribed on the GPU where it is faster**: with Vulkan on
  Linux and Windows, and Metal on Apple Silicon. On an RTX 4060 Ti,
  `large-v3-turbo-q5_0` takes 0.35 s instead of the 10 s of a Ryzen 9 7950X,
  and `base` 0.14 s instead of 0.6. There is nothing else to install, and
  without a usable GPU the same binary works on the CPU, as before.
- `media-dictate warm-up` tries the GPU with a model and remembers whether to
  use it. Some GPUs are slower than the CPU, and some drivers fail, so none is
  used before that. It runs in a process of its own, once for each model and
  version, and leaves the GPU's programs compiled, for which the first
  dictation would wait 5 to 10 s. `models download` runs it, and so does
  `serve` when it has nothing else to do.
- `doctor` says whether the GPU is used, and why, and `models list`, with
  which models.
- The JSON output and the protocol's `final` have `language_certain`: whether
  the language was beyond doubt.
- `start` takes `previous_language`, for a server that has just started, and
  `ready` lists `paced-preview`: see `docs/serve-protocol.md`.

### Changed

- **`serve` ends after 10 minutes without a dictation**, instead of only
  freeing the model. It kept some 100 MB, and would keep the second GPU of a
  laptop awake. The client starts another one for the next dictation.
- `serve` does not send the words while they are said with `medium` or
  `large-v3-turbo-q5_0` on the CPU, also when the settings choose the model:
  they delayed the text for seconds. On the GPU it does.
- If the GPU fails during a dictation, or something else has its memory, the
  CPU transcribes it, and a warning says so.

## [0.3.0] - 2026-12-26

### Added

- `serve` sends the words while they are said, as `partial` events, to a
  client that asks for them with `preview: true` in the `start`. They are only
  to be shown: the recording is still transcribed as a whole when it ends. It
  never uses more than four threads, rests twice as long as it works, is given
  up when the recording ends, and turns itself off on a machine too slow for
  it. `preview = false` in the settings turns it off for good.

### Changed

- **`base` and `small` transcribe recordings of under 25 s in about half the
  time**, just as well: they hear as much as the recording lasts, plus 5 s,
  and 14 s at least, instead of 30 s. Over 178 sentences of 10 s on average,
  `base` gets 12.9 % of the words wrong either way, in 344 ms instead of 610.
  If the text repeats itself, the recording is transcribed again as before.
  The larger models do not change, because they would repeat themselves often.
- **The Linux arm64 binary is almost four times faster, and needs ARMv8.2**
  with `fp16` and `dotprod` (Raspberry Pi 5, AWS Graviton2 and later). On an
  older CPU, such as a Raspberry Pi 4, install with Cargo.

### Fixed

- **The Windows binary was some 15 times slower than it should.** whisper.cpp
  was built without optimizing, because the `cmake` crate drops `/O2` with the
  Visual Studio generator. On a 4-core GitHub runner, 11 seconds of speech
  took 49 s, and take 3.2 s now. The release now fails if any binary is built
  without it.

## [0.2.0] - 2026-12-25

### Added

- `language` and `--language` take several codes, such as `es,en,ru`, to
  detect the language among them and never write in another one.
- `serve` remembers the language of the last dictation that left no doubt,
  and leans towards it unless it clearly hears another. It settles most
  dictations of a second or two, which a small model could write in a
  language nobody spoke.

### Changed

- The `language` of the JSON output and of the protocol's `final` is the one
  of the text, also when it was detected. It used to be `null` then; now it
  only is when there was no speech to detect it in.

## [0.1.0] - 2026-12-20

### Added

- Distribution with dist, as media-transcriber-mcp: archives for Linux
  (x86_64, aarch64), macOS (Apple Silicon, Intel) and Windows, shell and
  PowerShell installers, the npm package `@raultov/media-transcriber-dictate`
  and the Homebrew formula `raultov/tap/media-transcriber-dictate`, on `vX.Y.Z`
  tags, after a preflight of the tag and CHANGELOG and every quality gate.
- The OpenCode plugin is published on npm as `@raultov/opencode-media-dictate`,
  on `opencode-vX.Y.Z` tags. `opencode plugin add` installs it, and
  `npx @raultov/opencode-media-dictate` installs the binary, a model and the
  plugin in one go. It finds `media-dictate` on its own when OpenCode gives it
  no options.
- Hidden `serve` command: dictation for a client plugin, as JSON lines on
  stdin and stdout (protocol version 1, `docs/serve-protocol.md`). It opens
  the microphone only on `start`, loads the model while recording on a
  worker thread, keeps it between dictations and frees it after 10 minutes
  idle. Every start ends in one `final`, `cancelled` or `error`; a cancel
  during the transcription drops its result; the end of stdin closes the
  microphone and ends the process.
- The OpenCode plugin dictates for real through `media-dictate serve`,
  started on first use. `● REC` shows once the microphone is open; Esc also
  cancels while transcribing, and Enter does nothing until the text is in
  the draft. Errors show as toasts with the draft unchanged, and a server
  that dies is started again next time. Options `language`, `model` and
  `device`. The check script runs 27 scenarios, staged with a fake server
  or with the real binary and a clip.
- `record` is public: it records from the microphone and writes the text.
  In a terminal Enter stops and Esc or Ctrl+C cancel (exit code `8`), in
  raw mode; the terminal is always restored, and `SIGTERM`, `SIGHUP` or
  `SIGINT` while recording cancel too.
- User settings in `~/.config/media-transcriber-dictate/config.toml` (or
  under `$XDG_CONFIG_HOME`): language, model, device, max_seconds, prompt,
  vad and gpu. Arguments override them. No project settings are read.
- `models list` (`--verify` checks the SHA-256) and `models download`: from
  a pinned Hugging Face commit with curl, through a temporary file
  published only when its size and SHA-256 match. A verified copy already
  installed, media-transcriber-mcp's included, is used as is; that cache is
  never written to.
- `doctor`: version, backend, settings, model, VAD and input, exiting 3 or
  7 when something is missing; `--mic-test` records 3 s to measure the
  level.
- Microphone capture with cpal: the default input or a named one, any
  sample format, rate and channel count, mixed down to mono and converted
  to 16 kHz with rubato as the audio arrives. The audio callback only
  queues samples in a bounded ring buffer; lost audio or a failing input
  discards the recording. A recording stops on Enter, after a duration or
  at a limit (120 s by default), and dropping it closes the input.
- `devices list`: the audio inputs, the default marked, as text or JSON.
- Exit code `7`: the microphone could not record, or audio was lost.
- OpenCode plugin (`plugins/opencode`): `<leader>d`, the palette or
  `/dictate` start recording; `<leader>d` or Enter stop, Esc cancels; the
  text is appended to the draft without sending it. Refused in shell mode.
  `scripts/check_opencode.py` checks it in an isolated OpenCode through
  tmux.
- Hidden `insert <text file> <draft>` command: stands in for the editor a
  client opens with `VISUAL`, appending the text to the draft byte for byte
  and deleting the text file.

- `media-dictate` binary, with a hidden diagnostic, `transcribe <wav>`,
  which transcribes a 16 kHz mono 16-bit WAV file with
  media-transcriber-core and writes the text or one JSON object to stdout.
  It gets the same text as media-transcriber-mcp for the same audio, model
  and settings, without network, ffmpeg or yt-dlp.
- Models by name from the dictation cache or, read-only, from
  media-transcriber-mcp's, or by path. Nothing is downloaded while
  dictating, and the working directory is never searched.
- Stable exit codes, including `6` for audio without speech.
- whisper.cpp's own diagnostics are kept off stderr (media-transcriber-core
  0.1.1); `--native-logs` shows them.

## [0.0.1] - 2026-12-20

Placeholder reserving the crate name.
