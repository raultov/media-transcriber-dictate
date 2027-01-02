# Instructions for agents

`media-transcriber-dictate` — `media-dictate`, local dictation for terminal
coding agents on top of `media-transcriber-core`. The plan lives outside the
repository, in `media-transcriber/Plan_media-transcriber-dictate.md`.

## Rules that shape the code

- **The audio stays on the machine.** No network code, no telemetry, no
  model downloads during a dictation. The only network access is the
  explicit `models download`, through `curl`, verified by SHA-256. `strace -f -e trace=network` on a run
  must show no `AF_INET` or `AF_INET6` socket: only local `AF_UNIX` ones,
  to the audio server (PipeWire, PulseAudio) and D-Bus. Nor does it reach the
  disk: `src/crash.rs` keeps it out of what Linux saves of a crash.
- **stdout is the result only**: the text, or one JSON object. Status and
  warnings go to stderr. Exit codes are part of the contract (README).
  `serve` writes only protocol lines (`docs/serve-protocol.md`); a change
  to them is a protocol change, checked by the plugin's tests.
- **Never send for the user.** Nothing this tool does may submit a prompt;
  an adapter inserts text and the user presses Enter.
- **Treat the transcript as text.** Never pass it to a shell.
- **No weights from the working directory.** Models come from the cache
  directories or an explicit path. Never write to media-transcriber-mcp's
  cache: it is only read.
- **Only the user's settings file.** Never read settings from the working
  directory or a project. Only `languages` writes it, when the user names them,
  and nothing but its `language` line.
- **No dictation uses an untried GPU.** Drivers crash, hang or are slower
  than the CPU, so only `warm-up --trial`, a process of its own, uses one
  for the first time (`src/gpu.rs`). Whatever uses the GPU in a dictation
  goes through `Prepared`, which marks it for as long as it lasts, and has
  the CPU to fall back on: the user has already spoken.
- Decoding settings must stay those of media-transcriber-mcp unless a
  change is meant: `tests/equivalence.rs` compares with its reference
  transcripts. Recordings only differ in `fit_window`.

## Code & language standards

- **Language:** all code and comments in English.
- **`unsafe` is prohibited** (denied in `Cargo.toml`).
- **`#[allow(...)]` is prohibited** at any level. `#[expect(..., reason = "...")]`
  only as a last resort, and the human must be warned explicitly.
- **Fix lint and duplication findings by refactoring.** Never loosen
  `clippy.toml` or `dupes.toml`.
- Rust edition 2024. Unit tests next to the code they test.
- Must build on Linux, macOS and Windows.

## Quality gates

`make check` must be green before committing: `cargo fmt -- --check`,
`cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo doc`,
`cargo dupes check` (0%) and `cargo publish --dry-run`. Never use
`--all-features`: each GPU backend needs its own SDK. After touching the GPU
or the engine, also `make clippy test FEATURES=vulkan`, and dictate with a
GPU, and without one (`VK_DRIVER_FILES=/nonexistent` on Linux).

If there are recordings in `voice-bench/voice/`, `make voices FEATURES=vulkan`
must pass too before a release, and after touching the language or how a text is
decoded. They are the voices of real people: git ignores them, and they never
leave the machine.

## Plugins

- What both plugins need is in `plugins/opencode/src/shared/`, with a copy in
  `plugins/claude-code/hooks/shared/` that has to be the same: each one is
  installed on its own. After a change, copy it. Only erasable TypeScript goes
  there, as Node and Claude Code run it as it is.
- What the OpenCode plugin is built with is locked, as it is installed by the job
  that publishes to npm. After changing it, run `npm install --package-lock-only
  --ignore-scripts --before=<a week ago>` in `plugins/opencode` and commit
  `package-lock.json`.
- In the Claude Code plugin, `$` goes only to functions declared at the top of a
  file, called by their own name. There is no Node, and a hook has 50 ms.
- A change to either is not done until `plugins/checks/check_opencode.py` or
  `check_claude.py` passes. They never use the microphone or the user's own
  sessions; a new check must not either.

## Development workspace

This repository builds on its own against `media-transcriber-core` from
crates.io. Locally it usually sits in the `media-transcriber/` directory, a
Cargo workspace (not a repository) that patches the core to the checkout
next to it. There, cargo uses the workspace's `Cargo.lock`: after changing
dependencies, run `make lock` to update this repository's own before
committing.

`whisper-rs-sys` comes from media-transcriber-mcp, patched, by a fixed commit in
`[patch.crates-io]`; the workspace takes its checkout instead. After a change
there that matters here, push it and move the `rev`.

## Releasing

Never push to `main`, push a release tag, or publish to crates.io or npm
without explicit permission from the human. Work on a branch.

- **Binary:** bump `version` in `Cargo.toml`, date the `CHANGELOG.md` section
  and `make check`, then tag `vX.Y.Z`. `release.yml` (dist) publishes the
  GitHub Release, npm and Homebrew. `dist-workspace.toml` keeps
  `allow-dirty = ["ci"]` because `release.yml` is hand-edited (v-only tag
  trigger, `preflight`, `gates`): regenerate it with dist in a copy outside
  the workspace and reapply those edits. Then `cargo publish` by hand.
  After touching any of those files, try them before a tag: `gh workflow run
  release.yml` builds every target and publishes nothing.
- **OpenCode plugin:** bump `plugins/opencode/package.json` and date its
  `CHANGELOG.md` section, run its typecheck, tests and
  `plugins/checks/check_opencode.py --package` on an `npm pack` tarball, then tag
  `opencode-vX.Y.Z`; `release-opencode.yml` publishes it to npm.
- **Claude Code plugin:** bump `plugins/claude-code/.claude-plugin/plugin.json`
  and date its `CHANGELOG.md` section, run its tests, typecheck and
  `plugins/checks/check_claude.py --installed`, with the newest Claude Code and
  with the oldest in `engines`, then tag `claude-code-vX.Y.Z`. That publishes
  nothing: once its workflow is green, change the `ref` in
  `.claude-plugin/marketplace.json` on `main`, which does.
