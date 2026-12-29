#!/usr/bin/env python3
"""A stand-in for media-dictate in the plugin checks.

`serve` speaks protocol version 1 with canned answers, `models` lists some
models and pretends to download the others, `languages` remembers those it is
told, and `warm-up` only takes note.

FAKE_DICTATE holds a JSON object with the behaviour, all keys optional:

    text         the final text (default "Prueba de dictado")
    language     the final's language (default none), or a list with that of
                 each dictation, the last one for all that follow
    certain      whether that is beyond doubt (default true)
    old          answer as media-dictate 0.3.0, which leaves it to the client
                 whether to ask for live words, or "last-words" for 0.5.0,
                 which only sends the last ones
    gpu          the models that use the GPU
    partials     the words sent while recording, to a client that asks for
                 them (default the first ones of the text)
    every        seconds before each of those (default 0.6)
    warnings     the final's warnings
    open_delay   seconds the microphone takes to open
    delay        seconds between `processing` and `final`
    error        {"code", "message"}: the answer to every `start`
    die_after    seconds after `recording` to exit with status 3, in the
                 first server of a log only
    limit_after  seconds after `recording` to stop on its own
    late_final   send the final even after a cancel, as a slow server could
    chunked      write a few bytes at a time, CRLF line ends, and unknown
                 events between the known ones
    download     {"delay", "error"}: the seconds a model takes to download, and
                 what goes wrong
    log          a file that gets one line per server, request, download,
                 change of languages and warm-up
"""

import json
import os
import sys
import threading
import time

TEXT = "Prueba de dictado"
MODELS = {"base": 147951465, "small": 487601967, "medium": 1533763059, "large-v3-turbo-q5_0": 574041195}
INSTALLED = {"base", "large-v3-turbo-q5_0"}
LANGUAGES = {"en": "English", "es": "Spanish", "ru": "Russian", "fr": "French", "no": "Norwegian"}


class Fake:
    def __init__(self, config: dict):
        self.config = config
        self.lock = threading.Lock()
        self.recording: str | None = None
        self.preview = False
        self.pending: set[str] = set()
        self.finals = 0

    def log(self, line: str) -> None:
        if path := self.config.get("log"):
            with open(path, "a") as out:
                out.write(line + "\n")

    def emit(self, **event) -> None:
        data = json.dumps({"v": 1, **event}, ensure_ascii=False)
        with self.lock:
            if not self.config.get("chunked"):
                sys.stdout.write(data + "\n")
                sys.stdout.flush()
                return
            raw = (data + "\r\n").encode()
            for i in range(0, len(raw), 3):
                sys.stdout.buffer.write(raw[i : i + 3])
                sys.stdout.buffer.flush()
                time.sleep(0.002)
            sys.stdout.buffer.write(b'{"v":1,"type":"progress","percent":50}\r\n')
            sys.stdout.buffer.flush()

    def first_server(self) -> bool:
        """Whether no server ran before this one, according to the log."""
        path = self.config.get("log")
        if not path or not os.path.exists(path):
            return True
        with open(path) as log:
            return sum(line.startswith("serve ") for line in log) <= 1

    def later(self, seconds: float, action, *args) -> None:
        timer = threading.Timer(seconds, action, args)
        timer.daemon = True
        timer.start()

    def start(self, id: str) -> None:
        if error := self.config.get("error"):
            self.emit(type="error", id=id, code=error["code"], message=error["message"])
            return
        if self.recording is not None:
            self.emit(type="error", id=id, code="BUSY", message="A dictation is already recording")
            return
        self.recording = id
        if seconds := self.config.get("open_delay"):
            self.later(seconds, self.opened, id)
        else:
            self.opened(id)

    def opened(self, id: str) -> None:
        if self.recording != id:
            return
        self.emit(type="recording", id=id, device="Fake microphone", sample_rate=48000, channels=1)
        if (seconds := self.config.get("die_after")) and self.first_server():
            self.later(seconds, os._exit, 3)
        for i, text in enumerate(self.config.get("partials", ["Prueba"]) if self.preview else []):
            self.later(self.config.get("every", 0.6) * (i + 1), self.partial, id, text)
        if seconds := self.config.get("limit_after"):
            self.later(seconds, self.finish, id, True)

    def partial(self, id: str, text: str) -> None:
        if self.recording == id:
            self.emit(type="partial", id=id, text=text, language="es")

    def finish(self, id: str, limit: bool = False) -> None:
        if self.recording != id:
            return
        self.recording = None
        self.pending.add(id)
        self.emit(type="processing", id=id, audio_secs=2.0, limit_reached=limit)
        self.later(self.config.get("delay", 0.1), self.deliver, id)

    def deliver(self, id: str) -> None:
        if id not in self.pending and not self.config.get("late_final"):
            return
        self.pending.discard(id)
        self.emit(
            type="final",
            id=id,
            text=self.config.get("text", TEXT),
            language=self.language(),
            language_certain=self.config.get("certain", True),
            audio_secs=2.0,
            model="ggml-fake.bin",
            vad=True,
            backend="CPU",
            warnings=self.config.get("warnings", []),
            timings={"load_secs": 0, "transcribe_secs": 0},
        )

    def language(self) -> str | None:
        spoken = self.config.get("language")
        if not isinstance(spoken, list):
            return spoken
        self.finals += 1
        return spoken[min(self.finals, len(spoken)) - 1]

    def cancel(self, id: str) -> None:
        if self.recording == id:
            self.recording = None
        elif id in self.pending:
            self.pending.discard(id)
        else:
            return
        self.emit(type="cancelled", id=id)

    def serve(self) -> None:
        self.log(f"serve {os.getpid()}")
        old = self.config.get("old")
        newer = {None: ["paced-preview", "whole-preview"], "last-words": ["paced-preview"]}.get(old, [])
        self.emit(type="ready", version="fake", capabilities=["batch", "cancel", "preview", *newer])
        for line in sys.stdin:
            request = json.loads(line)
            kind, id = request.get("type"), request.get("id")
            if kind == "start":
                self.preview = request.get("preview") is True
                previous = request.get("previous_language")
                told = [request.get("model"), "" if self.preview else "no-words", previous and f"after={previous}"]
                self.log(" ".join([kind, id, *filter(None, told)]))
            else:
                self.log(f"{kind} {id}")
            if kind == "start":
                self.start(id)
            elif kind == "stop":
                self.finish(id)
            elif kind == "cancel":
                self.cancel(id)
        self.log("eof")

    def noted(self, what: str) -> list[str]:
        """What the log says after `what`, line by line."""
        path = self.config.get("log")
        if not path or not os.path.exists(path):
            return []
        with open(path) as log:
            return [line.strip().removeprefix(f"{what} ") for line in log if line.startswith(f"{what} ")]

    def list_models(self, as_json: bool) -> None:
        there = INSTALLED.union(self.noted("downloaded"))
        rows = [
            {
                "name": name,
                "kind": "whisper",
                "size": size,
                "state": "installed" if name in there else "missing",
                "gpu": True if name in self.config.get("gpu", []) else None,
            }
            for name, size in MODELS.items()
        ]
        rows.append({"name": "vad", "kind": "vad", "size": 885098, "state": "installed"})
        if as_json:
            print(json.dumps(rows))
            return
        for row in rows:
            print(f"{'*' if row['name'] == 'base' else ' '} {row['name']:<20} {row['size'] >> 20:>5} MiB  {row['state']}")

    def download(self, name: str) -> None:
        how = self.config.get("download", {})
        self.log(f"download {name}")
        time.sleep(how.get("delay", 0))
        if error := how.get("error"):
            sys.exit(f"error: {error}")
        self.log(f"downloaded {name}")

    def languages(self, wanted: list[str]) -> None:
        if self.config.get("old"):
            print("error: unrecognized subcommand 'languages'", file=sys.stderr)
            sys.exit(2)
        codes = {name.lower(): code for code, name in LANGUAGES.items()}
        wanted = [codes.get(each, each) for each in wanted]
        if unknown := [code for code in wanted if code not in LANGUAGES and wanted != ["any"]]:
            print(f"error: Unknown language '{unknown[0]}'", file=sys.stderr)
            sys.exit(4)
        if wanted:
            self.log(f"languages {' '.join(wanted)}")
        chosen = (self.noted("languages") or ["any"])[-1].split()
        known = [{"code": code, "name": name} for code, name in LANGUAGES.items()]
        print(json.dumps({"languages": [] if chosen == ["any"] else chosen, "config": None, "known": known}))


def main() -> None:
    fake = Fake(json.loads(os.environ.get("FAKE_DICTATE", "{}")))
    match sys.argv[1:]:
        case ["serve"]:
            fake.serve()
        case ["models", "list", *rest] if rest in ([], ["--output", "json"]):
            fake.list_models(rest != [])
        case ["models", "download", name]:
            fake.download(name)
        case ["languages", "--output", "json", "--", *wanted]:
            fake.languages(wanted)
        case ["warm-up", *rest] if rest == [] or rest[0] == "--model":
            fake.log(" ".join(["warm-up", *rest[1:]]))
        case unexpected:
            sys.exit(f"unexpected arguments: {unexpected}")


if __name__ == "__main__":
    main()
