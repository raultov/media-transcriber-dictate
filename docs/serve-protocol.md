# `media-dictate serve` protocol

How a client plugin talks to `media-dictate serve`: one JSON object per line,
UTF-8, on the child's stdin and stdout. Only orders, states and text cross
it; the audio never leaves the binary. This is version 1. The OpenCode
plugin in [`plugins/opencode`](../plugins/opencode) speaks it.

## Lifetime

The client starts `media-dictate serve` the first time the user dictates,
and keeps it, so the Whisper model stays loaded between dictations. The
server answers `ready` at once. It opens the
microphone only on `start` and closes it on `stop`, on `cancel`, when a
recording fails and when its stdin closes. When its stdin closes it also
exits, so it never outlives the client. After 10 minutes without a dictation
it frees the model and, since 0.4.0, exits with code 0: the client starts a
new one for the next dictation, as after any other exit.

stdout carries only protocol lines. stderr carries no audio, prompt or
transcription; whisper.cpp's own logs are silenced.

## Messages

Every line has `"v": 1` and a `type`. Fields not listed here may be added in
version 1 and must be ignored.

Client to server:

| `type` | Fields | Meaning |
|---|---|---|
| `start` | `id`; optional `language`, `model`, `device`, `prompt`, `preview`, `previous_language` | Open the microphone and record. The first four override the user's settings file; `preview: true` asks for `partial` events; `previous_language` tells a new server the language of the last `final` with `language_certain: true` |
| `stop` | `id` | Stop recording and transcribe |
| `cancel` | `id` | Discard the recording, or the transcription in progress |

Server to client:

| `type` | Fields | Meaning |
|---|---|---|
| `ready` | `version`, `capabilities` | The server runs. Sent once, first |
| `recording` | `id`, `device`, `sample_rate`, `channels` | The microphone is open: the user can speak |
| `partial` | `id`, `text`, `language` | The words so far, while recording. The next one replaces it, and only the `final` counts |
| `processing` | `id`, `audio_secs`, `limit_reached` | The recording ended, on `stop` or at its limit; transcribing |
| `final` | `id`, `text` and the rest of `record --output json`: `language`, `language_certain`, `audio_secs`, `model`, `vad`, `backend`, `warnings`, `timings` | The text. Empty when there was no speech: insert nothing |
| `cancelled` | `id` | Discarded |
| `error` | `id` (`null` when the request could not be read), `code`, `message` | Failed |

A dictation:

```text
→ {"v":1,"type":"start","id":"d1","language":"es"}
← {"v":1,"type":"recording","id":"d1","device":"Default Audio Device","sample_rate":48000,"channels":2}
→ {"v":1,"type":"stop","id":"d1"}
← {"v":1,"type":"processing","id":"d1","audio_secs":3.2,"limit_reached":false}
← {"v":1,"type":"final","id":"d1","text":"Revisa el componente de React.","language":"es",...}
```

## Rules

- **One terminal event per accepted `start`:** exactly one `final`,
  `cancelled` or `error`. `recording` and `processing` come before it.
- **One recording at a time.** A `start` while one records gets `error`
  `BUSY` and does not touch it. A new `start` is fine while an earlier
  dictation is still transcribing.
- **`cancel` during the transcription** answers `cancelled` and drops the
  late result; the server never sends a `final` after it. A client should
  still ignore events for an id it no longer waits for.
- **`stop` and `cancel` for any other id** are duplicates or late, and get no
  answer.
- **The limit** (`max_seconds` in the settings, 120 by default) stops the
  recording on its own: `processing` with `limit_reached: true`, then the
  `final`, whose `warnings` say so.
- **What was said is kept.** When audio is lost while recording, or the
  microphone goes away after the first second, the rest is transcribed, and the
  `warnings` of the `final` say so. Servers before 0.6.0 drop the recording
  instead, with `AUDIO_OVERRUN` or `DEVICE_LOST`.
- **`partial` is only to be shown.** It comes when the `start` had
  `preview: true`, unless the settings say `preview = false`, and any number
  of times, none included. It holds all the words since the recording began, and
  any of them may be another one in the next: the more the server hears, the
  better it understands. Since 0.6.1 so may the `language`, and then all of them
  are. A word that is still being said is left out until it is whole. It makes more mistakes than the `final`, which is transcribed anew.
  The server rests between them at least as long as each one takes, and twice as
  long on the CPU; it gives up the one it is making when the recording ends, and
  stops after two in a row that took over 1.5 s.
- **What `ready` says about `partial`.** Servers before 0.3.0 ignore `preview`;
  the others list it in their `capabilities`. Those that also list
  `paced-preview`, since 0.4.0, send none with a model that is too slow for it
  on this machine, so a client can always ask; with the others it should not ask
  for `medium` or `large-v3-turbo-q5_0`, which would delay the text for seconds.
  Those that list `whole-preview`, since 0.6.0, send all the words; the others,
  those of the last 8 seconds, from `…` on when there are more before.
- **The GPU** is used once `media-dictate warm-up` has found it faster than the
  CPU with the model. If nothing has run it, the server does, in a process of
  its own, when it has been without work for 30 s after a dictation. If the GPU
  fails, or something else has its memory, the CPU transcribes the recording
  and `warnings` says so. `backend` is the one that was used.
- **A bad line** gets `error` `INVALID_REQUEST`, and another `v` gets
  `INCOMPATIBLE_PROTOCOL`, before anything opens the microphone. The server
  goes on.
- **The language** is what `language` says, in the `start` or else in the
  settings: one code, `auto`, or several codes separated by commas to detect
  it among them. Since 0.5.0 the first of them is the user's mother tongue,
  which an accent sounds like, and the others get the benefit of the doubt.
  While it detects, the server leans towards the language of
  the last dictation that left no doubt, which settles the short ones; one
  that has just started, towards `previous_language`. The `final` says the
  language of the text, or `null` if there was no speech to detect it in.
  `media-dictate languages --output json` reads the ones in the settings, and
  changes them.
- **The text is text.** A client inserts it as it is and never runs it,
  whatever it starts with.
- **If the server exits,** the client treats the dictation in progress as
  cancelled and starts a new server next time; it never resumes recording
  on its own.

## Error codes

| `code` | Meaning |
|---|---|
| `INCOMPATIBLE_PROTOCOL` | `v` is not 1 |
| `INVALID_REQUEST` | Not JSON, an unknown `type`, a missing `id`, or bad settings |
| `BUSY` | A dictation is already recording |
| `MODEL_UNAVAILABLE` | The Whisper model is missing or cannot be loaded; `message` says how to install it |
| `NO_DEVICE` | No microphone, or none with the name asked for |
| `MIC_DENIED` | The system denied access to the microphone |
| `DEVICE_BUSY` | Another program holds the microphone |
| `DEVICE_LOST` | The microphone went away as soon as it opened; nothing was kept |
| `AUDIO_OVERRUN` | Only servers before 0.6.0: audio was lost while recording; nothing was kept |
| `CAPTURE_FAILED` | Any other recording failure |
| `DECODE_FAILED` | Whisper failed |
| `FAILED` | Anything else |
