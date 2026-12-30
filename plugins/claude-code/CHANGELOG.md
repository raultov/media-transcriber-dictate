# Changelog

All notable changes to the `media-dictate` plugin for Claude Code are documented
here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and the plugin uses [Semantic Versioning](https://semver.org/), apart from the
`media-dictate` binary it runs.

## [0.1.3] - 2026-12-30

### Fixed

- Typing while you dictate, on a very busy computer, no key is lost or written
  twice when several are pressed just as the words change.

## [0.1.2] - 2026-12-30

### Fixed

- The conversation says when a model you downloaded with `/dictate model` is
  ready, and goes on saying it. The message that did was gone at once, because
  Claude Code loads the plugin again with the new model.

## [0.1.1] - 2026-12-30

### Fixed

- Claude Code no longer warns, when the plugin is installed, that
  `/media-dictate:setup` can run `claude --version` without asking: now it asks.

## [0.1.0] - 2026-12-29

### Added

- **Hold Space to dictate** into the Claude Code prompt, transcribed on this
  machine by `media-dictate`. The words appear in the prompt as you say them,
  and nothing is sent until you press Enter. It works with any way of signing in.
- `/dictate` starts without the key, and changes how: `hold`, `tap`, `off`,
  `model` and `languages`.
- F8, or another function key, can dictate instead of Space.
- `/media-dictate:setup` has Claude install `media-dictate`, its model and your
  languages, or find out why dictation does not work.
