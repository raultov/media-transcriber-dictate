# media-transcriber-dictate

This crate is a functionally empty crate that exists to reserve the crate name
of the upcoming dictation tool of the media-transcriber project. It should
not be used.

The tool will capture the microphone, transcribe locally with
`media-transcriber-core` and hand the text to the Claude Code and OpenCode
adapters, so the audio never leaves the machine. Development happens next to
[media-transcriber-mcp](https://github.com/raultov/media-transcriber-mcp);
version 0.1.0 will be its first usable release.
