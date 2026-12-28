#!/usr/bin/env python3
"""Checks of the OpenCode plugin, driven through tmux.

Each check starts its own OpenCode TUI in a tmux session and types into it.
Most checks give the plugin `fake_dictate.py` as its binary: it speaks the
`serve` protocol with canned answers, so errors, delays and crashes can be
staged. The `real-*` checks use the real binary, which records from a
temporary PipeWire sink and never from the microphone; those that play a clip
into it run only with `--clip`.

The TUI is isolated:

- throwaway config, data and state directories, with only this plugin;
- a private server (`--standalone`), or a separate `opencode serve` process
  for the remote check, never the user's background service;
- no VISUAL or EDITOR;
- every outgoing HTTP(S) request goes to a proxy that does not exist, so a
  prompt submitted by mistake cannot reach a model.

A check passes only if the draft ends as expected, the user's messages in
the private database are those the check itself sent, almost always none,
and no `serve` process is left once the TUI is gone.

    plugins/opencode/scripts/check_opencode.py --binary target/release/media-dictate \
        [--clip jfk.wav --clip-text "fellow Americans"]

Needs tmux and opencode on PATH, and pw-loopback and pw-play for the real
checks, which are skipped without them. Linux and macOS only.
"""

import argparse
import base64
import json
import os
import re
import shutil
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import contextmanager
from pathlib import Path

PLUGIN_DIR = Path(__file__).resolve().parent.parent
FAKE = PLUGIN_DIR / "scripts" / "fake_dictate.py"
# The plugin OpenCode loads: this checkout, or a packed one (`--package`).
PACKAGE_DIR = PLUGIN_DIR
WIDTH, HEIGHT = 150, 40
TEXT = "Prueba de dictado"
RISKY = "/exit !rm -rf ~ `id` $(whoami)"
UTF8 = "ñandú — «código» über ✓"
BLACKHOLE = "http://127.0.0.1:9"
LOOP_SINK, LOOP_SOURCE = "oc_dictate_check_sink", "oc_dictate_check_src"
HINT = "hold Space to dictate"
FIRST_WORDS = "La ONU tiene intención"
LONG_WORDS = " ".join(["Revisa el componente de React y dime por qué se vuelve a pintar"] * 4) + " ahora mismo"
# A plugin that opens a dialog with an input on F9, in any mode: OpenCode's own
# dialogs open by themselves too, as when a tool asks for permission.
DIALOG_PLUGIN = """
export default { id: "check-dialog", setup(context) {
  context.keymap.layer(() => ({ mode: "global", commands: [
    { bind: "f9", run: () => void context.ui.dialog.prompt({ title: "Check dialog" }) },
  ] }))
} }
"""
PIXEL = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
)


def tmux(*args: str) -> str:
    return subprocess.run(["tmux", *args], check=True, capture_output=True, text=True).stdout


class Tui:
    """One isolated OpenCode TUI in a tmux session."""

    def __init__(
        self,
        root: Path,
        name: str,
        options: dict,
        server: tuple[str, str] | None,
        extra_env: dict,
        config_file: str = "cli.json",
    ):
        self.root, self.name = root, name
        self.dirs = {d: root / d for d in ("config", "data", "state", "work")}
        for d in self.dirs.values():
            d.mkdir(parents=True, exist_ok=True)
        # cli.json for a TUI-only plugin; opencode.json is where
        # `opencode plugin add` puts it.
        plugins = {"plugins": [{"package": str(PACKAGE_DIR), "options": options}, str(dialog_plugin(root))]}
        (self.dirs["config"] / "opencode").mkdir(exist_ok=True)
        (self.dirs["config"] / "opencode" / config_file).write_text(json.dumps(plugins))
        self.env = isolated_env(self.dirs) | extra_env
        self.in_server = config_file != "cli.json"
        target = ["--standalone"]
        if server:
            url, password = server
            target = ["--server", url]
            self.env["OPENCODE_PASSWORD"] = password
        self.command = " ".join(
            ["env", "-i"]
            + [f"{k}={shell_quote(v)}" for k, v in self.env.items()]
            + ["opencode", *target, str(self.dirs["work"])]
        )
        self.open()

    def open(self) -> None:
        """Starts the TUI: again, with everything it stored, if it ran before."""
        self.close()
        size = ("-x", str(WIDTH), "-y", str(HEIGHT))
        tmux("new-session", "-d", "-s", self.name, *size, "-c", str(self.dirs["work"]), self.command)
        self.wait_for(lambda s: "ctrl+p commands" in s, 40, "the TUI to start")
        if self.in_server:
            # The server lists the plugin to the TUI once it runs: a moment
            # after the TUI shows.
            time.sleep(2)

    def screen(self) -> str:
        return tmux("capture-pane", "-p", "-t", self.name)

    def color(self, word: str) -> str:
        """The color `word` is written in, as the terminal is told it."""
        for line in tmux("capture-pane", "-e", "-p", "-t", self.name).splitlines():
            before, found, _ = line.partition(word)
            if found:
                return (["", *re.findall(r"\x1b\[[\d;]*?(38;2;[\d;]+)m|\x1b\[39m", before)])[-1]
        return "not there"

    def cursor(self) -> tuple[str, str]:
        """What is written right before the cursor, and the cursor's color."""
        seen = tmux("display-message", "-p", "-t", self.name, "#{cursor_x} #{cursor_y} #{cursor_colour}")
        x, y, color = seen.strip("\n").split(" ")
        return self.screen().splitlines()[int(y)][: int(x)], color

    def keys(self, *keys: str, pause: float = 0.35) -> None:
        for key in keys:
            tmux("send-keys", "-t", self.name, key)
            time.sleep(pause)

    def type(self, text: str) -> None:
        tmux("send-keys", "-t", self.name, "-l", text)
        time.sleep(0.4)

    def paste(self, text: str) -> None:
        """Bracketed paste, as a terminal pastes: newlines do not submit."""
        tmux("set-buffer", "-b", "check", text)
        tmux("paste-buffer", "-p", "-d", "-b", "check", "-t", self.name)
        time.sleep(0.8)

    @contextmanager
    def holding_space(self, delay: float = 0.5, every: float = 0.03, key: str = "Space"):
        """Space, or another key, held down as a terminal sends it: once,
        after the system's delay again every few milliseconds, and nothing
        when it is released."""
        released = threading.Event()

        def repeat() -> None:
            pause = delay
            while True:
                tmux("send-keys", "-t", self.name, key)
                if released.wait(pause):
                    return
                pause = every

        thread = threading.Thread(target=repeat)
        thread.start()
        try:
            yield
        finally:
            released.set()
            thread.join()

    def recording(self, timeout: float = 10) -> str:
        return self.wait_for(lambda s: "● REC" in s, timeout, "the recording indicator")

    def hold_and_say(self) -> None:
        """Holds Space for as long as it takes to say something."""
        with self.holding_space():
            self.recording()
            time.sleep(0.8)

    def voice(self, mode: str) -> None:
        self.type(f"/voice {mode}")
        self.keys("Enter")
        self.wait_for(lambda s: "Voice:" in s, 5, "the voice mode")

    def dictate_start(self, timeout: float = 10) -> None:
        self.keys("C-x", "d")
        self.recording(timeout)

    def inserted(self, timeout: float = 10) -> str:
        return self.wait_for(lambda s: "Text inserted" in s or "No prompt on screen" in s, timeout, "the insertion")

    def fake_log(self) -> list[str]:
        """What the fake was asked for, but for the GPU: that is `warm_ups`."""
        return [line for line in self.all_log() if not line.startswith("warm-up")]

    def warm_ups(self, count: int) -> list[str]:
        """The models the GPU was tried with, once there are `count`."""
        deadline = time.time() + 8
        while True:
            tried = [line.removeprefix("warm-up").strip() for line in self.all_log() if line.startswith("warm-up")]
            if len(tried) >= count or time.time() > deadline:
                return tried
            time.sleep(0.2)

    def languages(self) -> list[str]:
        """What the languages were set to, each time."""
        return [line.removeprefix("languages ") for line in self.fake_log() if line.startswith("languages ")]

    def all_log(self) -> list[str]:
        log = self.root / "fake.log"
        return log.read_text().splitlines() if log.exists() else []

    def wait_for(self, check, timeout: float, what: str) -> str:
        deadline = time.time() + timeout
        while time.time() < deadline:
            screen = self.screen()
            if check(screen):
                return screen
            time.sleep(0.2)
        raise TimeoutError(f"timed out waiting for {what}\n{self.screen()}")

    def draft(self) -> list[str]:
        """Lines of the prompt box: inside the left border, above the model line."""
        lines = []
        for line in self.screen().splitlines():
            start = line.find("┃")
            if start < 0 or start > 70:
                continue
            content = line[start + 1 :]
            end = content.find("┃")
            content = (content[:end] if end >= 0 else content).rstrip()
            if " · " in content and ("Build" in content or "Plan" in content):
                break
            lines.append(content.strip())
        while lines and not lines[-1]:
            lines.pop()
        while lines and not lines[0]:
            lines.pop(0)
        return [] if lines and lines[0].startswith("Ask anything") else lines

    def toasts(self) -> str:
        out = []
        for line in self.screen().splitlines():
            start = line.find("┃")
            if start > 70:
                out.append(line[start + 1 :].strip(" ┃"))
        return " ".join(t for t in out if t)

    def messages_sent(self) -> list[dict]:
        return user_messages(self.dirs["data"])

    def close(self) -> None:
        if session_exists(self.name):
            tmux("kill-session", "-t", self.name)


def session_exists(name: str) -> bool:
    return subprocess.run(["tmux", "has-session", "-t", name], capture_output=True).returncode == 0


def shell_quote(value: str) -> str:
    return "'" + value.replace("'", "'\\''") + "'"


def user_messages(data: Path) -> list[dict]:
    """The messages sent, as OpenCode stored them in `data`."""
    db = data / "opencode" / "opencode.db"
    if not db.exists():
        return []
    con = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
    try:
        rows = con.execute("select data from session_message where type = 'user' order by seq").fetchall()
        return [json.loads(row[0]) for row in rows]
    except sqlite3.OperationalError:
        return []
    finally:
        con.close()


def isolated_env(dirs: dict) -> dict:
    env = {
        "HOME": os.environ["HOME"],
        "PATH": os.environ["PATH"],
        "TERM": os.environ.get("TERM", "xterm-256color"),
        "LANG": os.environ.get("LANG", "C.UTF-8"),
        "XDG_CONFIG_HOME": str(dirs["config"]),
        "XDG_DATA_HOME": str(dirs["data"]),
        "XDG_STATE_HOME": str(dirs["state"]),
    }
    # Where the audio server's socket is, for the real binary.
    if "XDG_RUNTIME_DIR" in os.environ:
        env["XDG_RUNTIME_DIR"] = os.environ["XDG_RUNTIME_DIR"]
    for var in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"):
        env[var] = BLACKHOLE
    env["NO_PROXY"] = env["no_proxy"] = "127.0.0.1,localhost,::1"
    return env


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


# Each check: (name, function(tui) -> (ok, observed)). They start from an
# empty draft in a fresh TUI.


def check_empty_draft_enter(t: Tui):
    t.dictate_start()
    t.keys("Enter")
    t.inserted()
    return t.draft() == [TEXT], t.draft()


def check_toggle_appends_after_text(t: Tui):
    t.type("Revisa")
    t.dictate_start()
    t.keys("C-x", "d")
    t.inserted()
    return t.draft() == [f"Revisa {TEXT}"], t.draft()


def check_enter_does_not_send(t: Tui):
    t.type("Revisa")
    t.dictate_start()
    t.keys("Enter")
    t.inserted()
    return t.draft() == [f"Revisa {TEXT}"], t.draft()


def check_escape_cancels(t: Tui):
    t.type("Revisa")
    t.dictate_start()
    t.keys("Escape")
    t.wait_for(lambda s: "Dictation cancelled" in s, 5, "the cancellation")
    time.sleep(1)
    return t.draft() == ["Revisa"] and "● REC" not in t.screen(), t.draft()


def check_multiline_accents_code(t: Tui):
    lines = ["Revisa el código, ¿qué falla?", "fn main() { println!(\"ñandú\"); }", "→ último"]
    for i, line in enumerate(lines):
        if i:
            t.keys("M-Enter")  # input.newline
        t.type(line)
    before = t.draft()
    t.dictate_start()
    t.keys("C-x", "d")
    t.inserted()
    after = t.draft()
    expected = lines[:-1] + [f"{lines[-1]} {TEXT}"]
    return before == lines and after == expected, {"before": before, "after": after}


def check_shell_mode_refused(t: Tui):
    t.type("!")
    t.type("ls -la")
    t.keys("C-x", "d")
    screen = t.wait_for(lambda s: "shell mode: leave" in s, 5, "the refusal")
    time.sleep(0.5)
    ok = "● REC" not in screen and TEXT not in " ".join(t.draft())
    return ok, {"draft": t.draft(), "toast": t.toasts()}


def check_bang_while_recording(t: Tui):
    """Typing still reaches the prompt while recording, but `!` does not
    switch it to shell mode there: the binding belongs to the base input
    mode. It stays literal text in a normal prompt."""
    t.dictate_start()
    t.type("!ls")
    t.keys("C-x", "d")
    screen = t.wait_for(lambda s: "shell mode now" in s or "Text inserted" in s, 10, "the outcome")
    time.sleep(0.5)
    draft = t.draft()
    in_shell = "Shell" in draft
    ok = (not in_shell and draft == [f"!ls {TEXT}"]) or ("shell mode now" in screen and TEXT not in " ".join(draft))
    return ok, {"draft": draft, "shell_mode": in_shell}


def check_file_mention(t: Tui):
    (t.dirs["work"] / "notas.md").write_text("# Notas\n")
    t.type("Lee @notas")
    t.wait_for(lambda s: "notas.md" in s, 5, "the file completion")
    t.keys("Enter")  # picks the file
    before = t.draft()
    t.dictate_start()
    t.keys("C-x", "d")
    t.inserted()
    after = t.draft()
    ok = len(before) == 1 and "@notas.md" in before[0] and after == [f"{before[0].rstrip()} {TEXT}"]
    return ok, {"before": before, "after": after}


def check_slash_start(t: Tui):
    t.type("/foo bar")
    t.keys("Escape")  # hide the command completion
    t.dictate_start()
    t.keys("C-x", "d")
    t.inserted()
    return t.draft() == [f"/foo bar {TEXT}"], t.draft()


def check_slash_command(t: Tui):
    t.type("/dictate")
    listed = "dictate" in t.screen()
    t.keys("Enter")  # picks the highlighted completion
    started = "● REC" in t.wait_for(lambda s: "● REC" in s or "Text inserted" in s, 5, "the command")
    t.keys("Escape")
    time.sleep(1)
    return listed and started and t.draft() == [], {"listed": listed, "started": started, "draft": t.draft()}


def send_and_read(t: Tui) -> dict:
    """Sends the draft, which no model gets, and reads what was stored."""
    t.keys("Enter")
    deadline = time.time() + 10
    while not (sent := t.messages_sent()) and time.time() < deadline:
        time.sleep(0.2)
    return sent[0]


def check_collapsed_paste_kept(t: Tui):
    """A collapsed paste stays collapsed, and is sent whole with the text."""
    lines = "\n".join(f"línea {i} del registro" for i in range(1, 41))
    t.paste(lines)
    before = t.draft()
    t.hold_and_say()
    t.inserted()
    after = t.draft()
    sent = send_and_read(t)["text"]
    ok = before == ["[Pasted ~40 lines]"] and after == [f"[Pasted ~40 lines] {TEXT}"]
    return ok and sent == f"{lines} {TEXT}", {"before": before, "after": after, "sent_tail": sent[-60:]}


def check_image_kept(t: Tui):
    """An attached image is still attached once the text is inserted."""
    image = t.dirs["work"] / "pixel.png"
    image.write_bytes(PIXEL)
    t.paste(str(image))
    before = t.draft()
    t.hold_and_say()
    t.inserted()
    after = t.draft()
    sent = send_and_read(t)
    files = [f.get("mime") or f.get("mediaType") or f.get("name") for f in sent["files"]]
    ok = len(before) == 1 and before[0].startswith("[Image") and after == [f"{before[0]} {TEXT}"] and len(files) == 1
    return ok, {"before": before, "after": after, "files": files, "text": sent["text"]}


def check_missing_binary(t: Tui):
    t.type("Revisa")
    t.keys("C-x", "d")
    screen = t.wait_for(lambda s: "ENOENT" in s or "no such" in s.lower() or "not found" in s.lower(), 10, "the error")
    time.sleep(0.5)
    ok = t.draft() == ["Revisa"] and "● REC" not in t.screen() and "Text inserted" not in screen
    return ok, {"draft": t.draft(), "toast": t.toasts()}


def check_under_dialog(t: Tui):
    """The text goes into the prompt, not into the dialog over it."""
    t.type("Revisa")
    t.dictate_start()
    t.keys("F9")
    t.wait_for(lambda s: "Check dialog" in s, 5, "the dialog")
    t.keys("C-x", "d")
    t.inserted()
    t.keys("Escape")
    time.sleep(0.5)
    return "Check dialog" not in t.screen() and t.draft() == [f"Revisa {TEXT}"], t.draft()


def check_escape_while_transcribing(t: Tui):
    """Esc while the text is on its way: the late final is ignored."""
    t.type("Revisa")
    t.dictate_start()
    t.keys("Enter")
    t.wait_for(lambda s: "transcribing" in s, 5, "the transcription")
    t.keys("Escape")
    t.wait_for(lambda s: "Dictation cancelled" in s, 5, "the cancellation")
    time.sleep(4)  # the fake sends its final meanwhile
    log = t.fake_log()
    return t.draft() == ["Revisa"] and "cancel d1" in log, {"draft": t.draft(), "log": log}


def check_enter_while_transcribing(t: Tui):
    """Enter while the text is on its way does not send the draft."""
    t.type("Revisa")
    t.dictate_start()
    t.keys("Enter")
    t.wait_for(lambda s: "transcribing" in s, 5, "the transcription")
    t.keys("Enter", "Enter")
    t.inserted()
    return t.draft() == [f"Revisa {TEXT}"], t.draft()


def check_risky_text(t: Tui):
    """A transcription that looks like a command stays text in the draft."""
    t.dictate_start()
    t.keys("Enter")
    t.inserted()
    time.sleep(0.5)
    return t.draft() == [RISKY], t.draft()


def check_no_speech(t: Tui):
    t.type("Revisa")
    t.dictate_start()
    t.keys("Enter")
    t.wait_for(lambda s: "No speech detected" in s, 5, "the no-speech notice")
    time.sleep(0.5)
    return t.draft() == ["Revisa"], {"draft": t.draft(), "toast": t.toasts()}


def check_model_missing(t: Tui):
    """The server refuses before the microphone opens: no REC, a message."""
    t.type("Revisa")
    t.keys("C-x", "d")
    t.wait_for(lambda s: "models download" in s, 5, "the error")
    time.sleep(0.5)
    ok = "● REC" not in t.screen() and t.draft() == ["Revisa"]
    return ok, {"draft": t.draft(), "toast": t.toasts()}


def check_server_dies(t: Tui):
    """The server dies while recording: reported, and the next dictation
    starts a new one."""
    t.type("Revisa")
    t.dictate_start()
    t.wait_for(lambda s: "media-dictate stopped" in s, 6, "the crash report")
    time.sleep(6.5)  # let the error toast go
    t.dictate_start()
    t.keys("Enter")
    t.inserted()
    servers = sum(line.startswith("serve ") for line in t.fake_log())
    return t.draft() == [f"Revisa {TEXT}"] and servers == 2, {"draft": t.draft(), "servers": servers}


def check_limit_reached(t: Tui):
    """The server stops at its limit on its own; the text still arrives."""
    t.type("Revisa")
    t.dictate_start()
    t.wait_for(lambda s: "limit reached" in s or "Text inserted" in s, 6, "the limit")
    t.inserted()
    return t.draft() == [f"Revisa {TEXT}"], t.draft()


def check_server_reused(t: Tui):
    """Two dictations, one server: the model would stay loaded."""
    for _ in range(2):
        t.dictate_start()
        t.keys("Enter")
        t.inserted()
        time.sleep(3.5)  # let the toast go
    log = t.fake_log()
    servers = sum(line.startswith("serve ") for line in log)
    ok = t.draft() == [f"{TEXT} {TEXT}"] and servers == 1 and "start d2" in log
    return ok, {"draft": t.draft(), "log": log}


def check_chunked_utf8(t: Tui):
    """Events in 3-byte pieces with CRLF and unknown events between them."""
    t.dictate_start()
    t.keys("Enter")
    t.inserted()
    return t.draft() == [UTF8], t.draft()


def check_real_silence(t: Tui):
    """The real binary, with nothing to hear: nothing inserted."""
    t.type("Revisa")
    t.dictate_start(timeout=15)
    time.sleep(2)
    t.keys("Enter")
    screen = t.wait_for(lambda s: "No speech detected" in s or "Text inserted" in s, 30, "the outcome")
    ok = "No speech detected" in screen and t.draft() == ["Revisa"]
    return ok, {"draft": t.draft(), "toast": t.toasts()}


def play_clip(t: Tui) -> None:
    time.sleep(0.5)
    play = {k: v for k, v in os.environ.items() if k != "PIPEWIRE_NODE"}
    # At full volume, not at the one the desktop remembers for music players:
    # at zero, the clip would be silence.
    keep = "{ state.restore-props = false }"
    subprocess.run(["pw-play", "-P", keep, "--target", LOOP_SINK, t.clip], env=play, check=True)


def check_real_clip(t: Tui):
    """The real binary, recording a clip played into a PipeWire sink."""
    t.type("Revisa")
    t.dictate_start(timeout=15)
    play_clip(t)
    t.keys("Enter")
    t.inserted(timeout=60)
    draft = " ".join(t.draft())
    return draft.startswith("Revisa ") and t.clip_text in draft, t.draft()


def check_real_hold_clip(t: Tui):
    """The same, holding Space while the clip plays."""
    t.type("Revisa")
    with t.holding_space():
        t.recording(timeout=15)
        play_clip(t)
    t.inserted(timeout=60)
    draft = " ".join(t.draft())
    return draft.startswith("Revisa ") and t.clip_text in draft, t.draft()


def check_hold_space(t: Tui):
    """Held, Space records; released, the text goes in, with none of the
    spaces the key typed before it was known to be held. The footer says how
    to end in one line: with two, the whole screen would jump."""
    hinted = HINT in t.screen()
    t.type("Revisa")
    with t.holding_space():
        how = "release to stop · Esc cancels" in t.recording()
        time.sleep(0.8)
    t.inserted()
    t.type("x")
    ok = hinted and how and HINT not in t.screen() and t.draft() == [f"Revisa {TEXT}x"]
    return ok, {"draft": t.draft(), "hint_before": hinted, "one_line": how}


def check_hold_at_cursor(t: Tui):
    t.type("Revisa hoy")
    t.keys("Left", "Left", "Left", "Left", pause=0.1)
    t.hold_and_say()
    t.inserted()
    return t.draft() == [f"Revisa {TEXT} hoy"], t.draft()


def check_hold_escape_restores(t: Tui):
    """Cancelled, the draft is as it was: the space the user typed stays and
    those of the held key are gone."""
    seen = []
    for typed in ("Revisa", " "):
        t.type(typed)
        time.sleep(0.8)
        with t.holding_space():
            t.recording()
            t.keys("Escape")
            t.wait_for(lambda s: "Dictation cancelled" in s, 5, "the cancellation")
        time.sleep(0.6)
        t.type("|")
        seen += t.draft()
        t.keys("BSpace")
    return seen == ["Revisa|", "Revisa |"], seen


def check_hold_too_short(t: Tui):
    """Released before the microphone opened: cancelled, with the reason."""
    t.type("Revisa")
    with t.holding_space():
        t.wait_for(lambda s: "opening microphone" in s, 5, "the microphone opening")
    t.wait_for(lambda s: "Too short" in s, 5, "the notice")
    time.sleep(2.5)  # the microphone would be open by now
    log = t.fake_log()
    ok = t.draft() == ["Revisa"] and "● REC" not in t.screen() and log[-1] == "cancel d1"
    return ok, {"draft": t.draft(), "log": log}


def check_hold_queued(t: Tui):
    """Held again while the first text is on its way: it records as soon as
    that text is in."""
    t.hold_and_say()
    t.wait_for(lambda s: "transcribing" in s, 5, "the transcription")
    t.hold_and_say()
    t.wait_for(lambda s: "transcribing" in s, 5, "the second transcription")
    t.wait_for(lambda s: s.count(TEXT) == 2, 10, "both texts")
    log = [line for line in t.fake_log() if not line.startswith("serve ")]
    ok = t.draft() == [f"{TEXT} {TEXT}"] and log == ["start d1", "stop d1", "start d2", "stop d2"]
    return ok, {"draft": t.draft(), "log": log}


def check_hold_under_dialog(t: Tui):
    """A dialog that opens while Space is held gets none of its repeats."""
    t.type("Revisa")
    with t.holding_space():
        t.recording()
        t.keys("F9")
        t.wait_for(lambda s: "Check dialog" in s, 5, "the dialog")
        time.sleep(0.8)
        t.type("zz")
    typed = next((line.strip(" ┃█") for line in t.screen().splitlines() if "zz" in line), "")
    t.inserted()
    t.keys("Escape")
    time.sleep(0.5)
    return typed == "zz" and t.draft() == [f"Revisa {TEXT}"], {"dialog": typed, "draft": t.draft()}


def check_hold_elsewhere(t: Tui):
    """Held in a dialog or in shell mode, Space only types spaces."""
    t.keys("C-p")
    with t.holding_space():
        time.sleep(1.5)
        in_dialog = t.screen()
    t.keys("Escape")
    time.sleep(0.5)
    t.type("!")
    t.type("ls")
    with t.holding_space():
        time.sleep(1.5)
        in_shell = t.screen()
    t.type("x")
    draft = t.draft()
    quiet = all(mark not in s for s in (in_dialog, in_shell) for mark in ("● REC", "opening microphone"))
    ok = quiet and draft[0].startswith("ls   ") and draft[0].endswith("x") and t.fake_log() == []
    return ok, {"draft": draft, "log": t.fake_log()}


def check_space_types(t: Tui):
    """Typed or pasted, spaces are spaces, and no server ever starts."""
    t.type("a")
    t.keys("Space", pause=0.15)
    t.type("b")
    t.keys("Space", "Space", "Space", pause=0.14)
    t.type("c" + " " * 12 + "d")  # at once, as an unbracketed paste
    t.keys("M-Enter")
    t.paste("e" + " " * 12 + "f")
    ok = t.draft() == ["a b   c" + " " * 12 + "d", "e" + " " * 12 + "f"] and t.fake_log() == []
    return ok, {"draft": t.draft(), "log": t.fake_log()}


def check_tap_mode(t: Tui):
    """A tap on an empty prompt starts, another stops; with text, Space
    types, and held it dictates too."""
    t.voice("tap")
    t.keys("Space")
    how = "Space stops" in t.recording()
    time.sleep(1)
    t.keys("Space")
    t.inserted()
    first = t.draft()
    time.sleep(0.8)  # nobody types this soon after a tap, but a script does
    t.keys("Space")
    t.type("x")
    second = t.draft()
    t.hold_and_say()
    t.wait_for(lambda s: s.count(TEXT) == 2, 10, "the second text")
    ok = how and first == [TEXT] and second == [f"{TEXT} x"] and t.draft() == [f"{TEXT} x {TEXT}"]
    return ok, {"first": first, "second": second, "third": t.draft()}


def check_tap_long_press(t: Tui):
    """A tap that lasts too long is one tap: it goes on recording when the
    key is released, and types nothing."""
    t.voice("tap")
    with t.holding_space():
        t.recording()
        time.sleep(1.2)
    time.sleep(1)
    still = "● REC" in t.screen()
    with t.holding_space():
        time.sleep(1.2)
    t.inserted()
    t.type("x")
    return still and t.draft() == [f"{TEXT}x"], {"still_recording": still, "draft": t.draft()}


def check_key_hold(t: Tui):
    """With `key`, F8 is held instead of Space. It types nothing, so the
    microphone opens before the key even repeats, and Space only types."""
    hinted = "hold F8 to dictate" in t.screen()
    t.type("Revisa")
    with t.holding_space():
        time.sleep(1.5)
    spaces = t.fake_log() == [] and "● REC" not in t.screen()
    t.keys("C-u")
    t.type("Revisa")
    with t.holding_space(delay=2, key="F8"):
        t.recording(timeout=1.5)
        at_once = "start d1" in t.fake_log()
    t.keys("Escape")
    t.wait_for(lambda s: "Dictation cancelled" in s, 5, "the cancellation")
    with t.holding_space(key="F8"):
        t.recording()
        time.sleep(1.5)
        held = "● REC" in t.screen()
    t.inserted()
    t.type("x")
    ok = hinted and spaces and at_once and held and t.draft() == [f"Revisa {TEXT}x"]
    return ok, {"draft": t.draft(), "hint": hinted, "space_types": spaces, "at_once": at_once, "held": held}


def check_key_modifier(t: Tui):
    with t.holding_space(key="C-F8"):
        t.recording()
        time.sleep(1.5)
    t.inserted()
    return t.draft() == [TEXT], t.draft()


def check_key_short(t: Tui):
    """F8 pressed and released at once: it ends on its own, and what was said
    meanwhile is not lost."""
    t.keys("F8")
    t.recording()
    t.inserted(timeout=4)
    return t.draft() == [TEXT], {"draft": t.draft(), "log": t.fake_log()}


def check_key_tap(t: Tui):
    """`/voice tap` with F8: a tap starts also with text in the prompt."""
    t.voice("tap")
    t.type("Revisa")
    t.keys("F8")
    how = "F8 stops" in t.recording()
    time.sleep(1)
    t.keys("F8")
    t.inserted()
    return how and t.draft() == [f"Revisa {TEXT}"], t.draft()


def check_key_elsewhere(t: Tui):
    """F8 in a dialog does nothing, and in shell mode says why it does not
    dictate, once however long it is held. With `/voice off` it does nothing."""
    t.keys("C-p", "F8")
    time.sleep(0.5)
    quiet = "● REC" not in t.screen()
    t.keys("Escape")
    t.type("!")
    t.type("ls")
    with t.holding_space(key="F8"):
        time.sleep(1.5)
        told = t.screen().count("shell mode: leave")
    draft = t.draft()
    t.keys("Escape", "C-u")
    t.voice("off")
    t.keys("F8")
    time.sleep(0.8)
    ok = quiet and told == 1 and draft[0] == "ls" and t.fake_log() == [] and "● REC" not in t.screen()
    return ok, {"quiet": quiet, "told": told, "draft": draft, "log": t.fake_log()}


def check_key_invalid(t: Tui):
    """A key that types is refused, and Space goes on dictating."""
    told = "does not take \"g\"" in t.wait_for(lambda s: "does not take" in s, 5, "the refusal")
    t.type("grande")
    t.hold_and_say()
    t.inserted()
    return told and t.draft() == [f"grande {TEXT}"], {"told": told, "draft": t.draft()}


def check_voice_off(t: Tui):
    t.voice("off")
    t.type("a")
    with t.holding_space():
        time.sleep(1.5)
    t.type("b")
    draft = t.draft()
    ok = len(draft) == 1 and draft[0].startswith("a     ") and draft[0].endswith("b") and t.fake_log() == []
    t.keys("C-x", "d")  # the shortcut still works
    t.recording()
    t.keys("Escape")
    return ok, {"draft": draft, "log": t.fake_log()}


def check_voice_dialog(t: Tui):
    """`/voice` alone asks, and the answer lasts across restarts."""
    t.type("/voice")
    t.keys("Enter")  # picks the completion, which takes arguments
    t.keys("Enter")
    screen = t.wait_for(lambda s: "Dictate with Space" in s, 5, "the dialog")
    listed = all(title in screen for title in ("Hold Space", "Tap Space", "Off"))
    t.keys("Down", "Enter")
    t.wait_for(lambda s: "Voice: tap Space" in s, 5, "the choice")
    t.open()
    t.wait_for(lambda s: "tap Space to dictate" in s, 5, "the hint of the stored mode")
    t.type("/voice nada")
    t.keys("Enter")
    refused = "does not exist" in t.wait_for(lambda s: "does not exist" in s or "Voice:" in s, 5, "the refusal")
    return listed and refused and t.draft() == [], {"listed": listed, "refused": refused, "draft": t.draft()}


def started_with(t: Tui) -> str:
    """Dictates, and tells the model the server was asked for, and whether
    without live words."""
    t.hold_and_say()
    t.inserted()
    start = [line for line in t.fake_log() if line.startswith("start ")][-1].split()
    return " ".join(start[2:])


def check_model_dialog(t: Tui):
    """`/voice model` lists the models; the one picked is used from the next
    dictation on, also after a restart, until another is."""
    before = started_with(t)
    t.keys("C-u")
    t.type("/voice model")
    t.keys("Enter")
    screen = t.wait_for(lambda s: "Dictation model" in s, 5, "the dialog")
    listed = all(text in screen for text in ("base", "small", "medium", "download, 465 MiB", "Default", "from the settings"))
    t.type("turbo")
    t.keys("Enter")
    t.wait_for(lambda s: "Model: large-v3-turbo-q5_0" in s, 5, "the choice")
    picked = started_with(t)
    t.open()
    restarted = started_with(t)
    t.keys("C-u")
    t.type("/voice model default")
    t.keys("Enter")
    t.wait_for(lambda s: "Model: base (from" in s, 5, "the default")
    after = started_with(t)
    t.keys("C-u")
    t.type("/voice model nada")
    t.keys("Enter")
    refused = "There is no model nada" in t.wait_for(lambda s: "no model" in s or "Model:" in s, 5, "the refusal")
    seen = [before, picked, restarted, after]
    turbo = "large-v3-turbo-q5_0"
    ok = listed and refused and seen == ["", turbo, turbo, ""]
    return ok, {"listed": listed, "refused": refused, "models": seen, "draft": t.draft()}


def check_model_old_server(t: Tui):
    """One before 0.4.0 does not know which models are too slow to show the
    words while they are said, so they are not asked for."""
    before = started_with(t)
    t.keys("C-u")
    t.type("/voice model turbo")
    t.keys("Enter")
    t.wait_for(lambda s: "Model: large-v3-turbo-q5_0" in s, 5, "the choice")
    seen = [before, started_with(t)]
    return seen == ["", "large-v3-turbo-q5_0 no-words"], {"models": seen}


def check_gpu(t: Tui):
    """The GPU is seen to on its own, when OpenCode starts and with a model
    just picked, whose description does not speak of the CPU."""
    at_start = t.warm_ups(1)
    t.type("/voice model")
    t.keys("Enter")
    screen = t.wait_for(lambda s: "Dictation model" in s, 5, "the dialog")
    listed = "installed, on the GPU" in screen and "slow" not in screen
    t.type("turbo")
    t.keys("Enter")
    t.wait_for(lambda s: "Model: large-v3-turbo-q5_0" in s, 5, "the choice")
    picked = t.warm_ups(2)
    t.open()
    restarted = t.warm_ups(3)
    turbo = "large-v3-turbo-q5_0"
    ok = listed and at_start == [""] and picked == ["", turbo] and restarted == ["", turbo, turbo]
    return ok and t.fake_log() == [], {"listed": listed, "tried": restarted, "log": t.fake_log()}


def check_previous_language(t: Tui):
    """The server learns the language of the last dictation, also one that has
    just started: it ends when it is not used for a while."""
    seen = []
    for _ in range(2):
        seen.append(started_with(t))
        time.sleep(3.5)  # let the toast go
    servers = subprocess.run(["pkill", "-f", f"{FAKE} serve"]).returncode
    time.sleep(0.5)
    seen.append(started_with(t))
    started = sum(line.startswith("serve ") for line in t.fake_log())
    ok = seen == ["", "after=ru", "after=ru"] and servers == 0 and started == 2
    return ok, {"asked": seen, "servers": started, "toast": t.toasts()}


def check_model_download(t: Tui):
    """One that is missing is downloaded if the user agrees, who goes on
    dictating with the one before, and is used once it is there."""
    t.type("/voice model small")
    t.keys("Enter")
    t.wait_for(lambda s: "Download small?" in s, 5, "the question")
    t.keys("Escape")
    time.sleep(0.5)
    declined = not any(line.startswith("download") for line in t.fake_log())
    t.type("/voice model small")
    t.keys("Enter")
    t.wait_for(lambda s: "Download small?" in s, 5, "the question")
    t.keys("Enter")
    t.wait_for(lambda s: "downloading small…" in s, 5, "the download")
    meanwhile = started_with(t)
    t.wait_for(lambda s: "Model: small" in s, 15, "the end of the download")
    gone = "downloading" not in t.screen()
    after = started_with(t)
    ok = declined and gone and [meanwhile, after] == ["", "small"]
    return ok, {"declined": declined, "gone": gone, "models": [meanwhile, after], "draft": t.draft()}


def check_model_download_fails(t: Tui):
    t.type("/voice model small")
    t.keys("Enter")
    t.wait_for(lambda s: "Download small?" in s, 5, "the question")
    t.keys("Enter")
    t.wait_for(lambda s: "was not downloaded" in s, 5, "the failure")
    told = "no route" in t.toasts()
    model = started_with(t)
    return told and model == "", {"told": told, "model": model, "toast": t.toasts()}


def check_languages_dialog(t: Tui):
    """`/voice languages` asks for them one at a time, from those there were;
    leaving changes nothing, and named with the command it does not ask."""
    t.type("/voice languages")
    t.keys("Enter")
    screen = t.wait_for(lambda s: "Your mother tongue" in s, 5, "the dialog")
    listed = all(text in screen for text in ("Any language", "English", "Norwegian"))
    t.type("span")
    t.keys("Enter")
    t.wait_for(lambda s: "Another language" in s, 5, "the second question")
    t.type("russ")
    t.keys("Enter")
    t.wait_for(lambda s: "only Spanish and Russian" in s, 5, "the third question")
    t.keys("Enter")
    t.wait_for(lambda s: "Languages: Spanish and Russian" in s, 5, "the choice")
    t.type("/voice languages")
    t.keys("Enter")
    t.wait_for(lambda s: "Your mother tongue" in s, 5, "the dialog again")
    t.keys("Enter", "Enter", "Escape")
    kept = t.languages()
    t.type("/voice languages")
    t.keys("Enter")
    t.wait_for(lambda s: "Your mother tongue" in s, 5, "the dialog once more")
    t.keys("Enter", "Enter", "Enter")
    time.sleep(0.5)
    for typed, said in (("ru en", "Russian and English"), ("en klingon", "Unknown language 'klingon'"), ("any", "Languages: any")):
        t.type(f"/voice languages {typed}")
        t.keys("Enter")
        t.wait_for(lambda s, said=said: said in s, 5, f"the answer to {typed}")
    ok = listed and kept == ["es ru"] and t.languages() == ["es ru", "es ru", "ru en", "any"] and t.draft() == []
    return ok, {"listed": listed, "kept": kept, "set": t.languages(), "draft": t.draft()}


def suggested(t: Tui) -> bool:
    """Dictates, and tells whether it suggests naming the languages."""
    t.hold_and_say()
    t.inserted()
    time.sleep(0.6)
    return "You dictate in Spanish and Russian" in t.toasts()


def check_languages_suggested(t: Tui):
    """Once two have been heard, and never again."""
    seen = [suggested(t) for _ in range(4)]
    t.open()
    seen.append(suggested(t))
    return seen == [False, False, True, False, False], {"suggested": seen}


def check_languages_old_binary(t: Tui):
    """One before 0.5.0 has no such command: it says so only when asked."""
    quiet = not any(suggested(t) for _ in range(2)) and "Text inserted" in t.toasts()
    t.keys("C-u")
    t.type("/voice languages es ru")
    t.keys("Enter")
    told = "0.5.0 or later" in t.wait_for(lambda s: "media-dictate 0.5" in s or "Languages:" in s, 5, "the refusal")
    return quiet and told, {"quiet": quiet, "told": told, "toast": t.toasts()}


def check_languages_option(t: Tui):
    """The option of the plugin goes before the settings, so it says so."""
    t.type("/voice languages")
    t.keys("Enter")
    t.wait_for(lambda s: '"language" option' in s or "Your mother tongue" in s, 5, "the refusal")
    told = "says es,en: change it there" in t.toasts()
    return told and t.fake_log() == [], {"told": told, "toast": t.toasts(), "log": t.fake_log()}


def check_languages_real(t: Tui):
    """The real binary keeps them in its settings, where the rest stays."""
    settings = t.dirs["config"] / "media-transcriber-dictate" / "config.toml"
    settings.parent.mkdir()
    settings.write_text("# Mine\nvad = true\n")
    t.type("/voice languages spanish en")
    t.keys("Enter")
    t.wait_for(lambda s: "Languages: Spanish and English" in s, 5, "the choice")
    kept = settings.read_text()
    return kept == '# Mine\nvad = true\nlanguage = "es,en"\n', {"settings": kept}


def check_in_a_session(t: Tui):
    """The prompt of a session is another one than the start screen's."""
    t.type("hola")
    t.keys("Enter")
    t.wait_for(lambda s: "Ask anything" not in s and "hola" in s, 10, "the session")
    time.sleep(1)
    t.type("Revisa")
    t.hold_and_say()
    t.inserted()
    return f"Revisa {TEXT}" in t.screen(), {"screen_has_draft": f"Revisa {TEXT}" in t.screen()}


def check_unfocused_terminal(t: Tui):
    """The text goes in although the user went to another window meanwhile."""
    t.type("Revisa")
    t.dictate_start()
    t.keys("Enter")
    tmux("send-keys", "-t", t.name, "-l", "\x1b[O")
    t.inserted()
    tmux("send-keys", "-t", t.name, "-l", "\x1b[I")
    return t.draft() == [f"Revisa {TEXT}"], t.draft()


def footer(t: Tui) -> tuple[int, str]:
    """The line under the prompt box, and where it is."""
    lines = t.screen().splitlines()
    model = max(i for i, line in enumerate(lines) if "┃" in line and " · " in line)
    row = next(i for i in range(model + 1, len(lines)) if lines[i].strip(" ▀╹"))
    return row, lines[row].strip()


def check_warnings(t: Tui):
    """What the user should know about the text is said with it."""
    t.hold_and_say()
    t.inserted()
    toasts = t.toasts()
    ok = "Text inserted · Spanish" in toasts and "1.2 s of audio were lost while recording: check the text" in toasts
    return ok and t.draft() == [TEXT], {"toasts": toasts}


def check_live_words(t: Tui):
    """What is said goes to the prompt while it is said, dimmed and with the
    cursor ahead in another color, until the final text takes its place. One
    undo takes it all out."""
    t.type("Revisa")
    normal, (_, still) = t.color("Revisa"), t.cursor()
    t.dictate_start()
    t.wait_for(lambda s: "tiene intención" in s, 5, "the first words")
    first, dimmed, (ahead, moving) = t.draft(), t.color("intención"), t.cursor()
    t.wait_for(lambda s: "ahora mismo" in s, 5, "the last words")
    long, recording = t.draft(), "● REC" in t.screen()
    t.keys("Enter")
    waiting = t.draft()
    t.inserted()
    time.sleep(0.5)
    final, solid, (_, after) = t.draft(), t.color("dictado"), t.cursor()
    t.type("\x1b[45;5u")  # Ctrl+-, which undoes
    ok = (
        first == ["Revisa La ONU tiene intención"]
        and ahead.endswith("intención")
        and " ".join(long) == f"Revisa {LONG_WORDS}"
        and recording
        and waiting == long
        and final == [f"Revisa {TEXT}"]
        and t.draft() == ["Revisa"]
        and normal == solid != dimmed
        and still == after != moving
    )
    colors = {"text": [normal, dimmed, solid], "cursor": [still, moving, after]}
    return ok, {"first": first, "long": long[-1:], "final": final, "undone": t.draft(), "colors": colors}


def check_live_words_cancelled(t: Tui):
    """They go with the dictation, and the next one starts without them."""
    t.type("Revisa hoy")
    t.keys("Left", "Left", "Left", "Left", pause=0.1)
    _, still = t.cursor()
    t.dictate_start()
    t.wait_for(lambda s: "tiene intención" in s, 5, "the first words")
    during = t.draft()
    t.keys("Escape")
    t.wait_for(lambda s: "Dictation cancelled" in s, 5, "the cancellation")
    after, (ahead, color) = t.draft(), t.cursor()
    t.dictate_start()
    again = t.draft()
    t.keys("Enter")
    t.inserted()
    ok = (
        during == ["Revisa La ONU tiene intención hoy"]
        and after == again == ["Revisa hoy"]
        and ahead.endswith("Revisa")
        and color == still
        and t.draft() == [f"Revisa {TEXT} hoy"]
    )
    return ok, {"during": during, "after": after, "draft": t.draft()}


def check_live_words_typing(t: Tui):
    """What the user types around the words meanwhile stays."""
    t.type("Revisa")
    t.dictate_start()
    t.wait_for(lambda s: "tiene intención" in s, 5, "the first words")
    t.type(" y dime")
    t.wait_for(lambda s: "de completar" in s, 5, "the next words")
    during, (ahead, _) = t.draft(), t.cursor()
    t.keys("Enter")
    t.inserted()
    ok = during == ["Revisa La ONU tiene intención de completar y dime"] and ahead.endswith("y dime")
    return ok and t.draft() == [f"Revisa {TEXT} y dime"], {"during": during, "draft": t.draft()}


def check_live_words_edited(t: Tui):
    """Once the user changes the words, they are the user's."""
    t.type("Revisa")
    t.dictate_start()
    t.wait_for(lambda s: "tiene intención" in s, 5, "the first words")
    t.keys("BSpace", "BSpace", pause=0.1)
    mine = t.draft()
    time.sleep(1.5)  # the next words come meanwhile
    during = t.draft()
    t.keys("Enter")
    t.wait_for(lambda s: "You changed the words" in s, 5, "the notice")
    ok = mine == during == t.draft() == ["Revisa La ONU tiene intenci"]
    return ok, {"during": during, "draft": t.draft(), "toast": t.toasts()}


def check_live_words_kept(t: Tui):
    """If the server dies, what was heard until then is not lost."""
    t.type("Revisa")
    normal = t.color("Revisa")
    t.dictate_start()
    t.wait_for(lambda s: "media-dictate stopped" in s, 6, "the crash report")
    kept = "stay in the prompt" in t.toasts()
    ok = kept and t.draft() == ["Revisa La ONU tiene intención"] and t.color("intención") == normal
    return ok, {"draft": t.draft(), "toast": t.toasts()}


def check_live_words_below(t: Tui):
    """An older media-dictate only sends the last words: they show under the
    prompt, in one line, and are never typed. When they do not fit, the last
    ones stay."""
    t.type("Revisa")
    row, before = footer(t)
    t.dictate_start()
    t.wait_for(lambda s: "tiene intención" in s, 5, "the first words")
    first = footer(t)
    t.wait_for(lambda s: "ahora mismo" in s, 5, "the last words")
    long, draft = footer(t), t.draft()
    t.keys("Enter")
    waiting = footer(t)
    t.inserted()
    time.sleep(0.5)
    after = footer(t)
    ok = (
        first[1].startswith("● 0:0")
        and first[1].endswith("La ONU tiene intención")
        and long[1].endswith("ahora mismo")
        and " …" in long[1]
        and draft == ["Revisa"]
        and waiting[1].startswith("transcribing…")
        and {row, first[0], long[0], waiting[0], after[0]} == {row}
        and "ahora mismo" not in t.screen()
        and "ctrl+p" in before
        and "ctrl+p" in after[1]
        and t.draft() == [f"Revisa {TEXT}"]
    )
    return ok, {"first": first[1], "long": long[1][-60:], "waiting": waiting[1][:40], "after": after[1][-40:]}


def check_live_words_real(t: Tui):
    """The words of the clip go to the prompt while it plays, with the real
    binary, and the final text takes their place."""
    t.type("Revisa")
    t.dictate_start(timeout=15)
    playing = threading.Thread(target=play_clip, args=(t,))
    playing.start()
    seen = [["Revisa"]]
    while playing.is_alive():
        if (draft := t.draft()) != seen[-1]:
            seen.append(draft)
        time.sleep(0.1)
    t.keys("Enter")
    t.inserted(timeout=60)
    drafts = [" ".join(draft) for draft in [*seen, t.draft()]]
    ok = len(seen) > 4 and all(draft.startswith("Revisa") for draft in drafts) and t.clip_text in drafts[-1]
    return ok and drafts[-1].count(t.clip_text) == 1, {"seen": len(seen), "last": drafts[-2], "draft": drafts[-1]}


def check_language_shown(t: Tui):
    t.hold_and_say()
    screen = t.inserted()
    return "Text inserted · Russian" in screen, {"toast": t.toasts()}


CHECKS = {
    "empty-draft-enter": (check_empty_draft_enter, {}),
    "toggle-appends": (check_toggle_appends_after_text, {}),
    "enter-does-not-send": (check_enter_does_not_send, {}),
    "escape-cancels": (check_escape_cancels, {}),
    "multiline-accents-code": (check_multiline_accents_code, {}),
    "shell-mode-refused": (check_shell_mode_refused, {}),
    "bang-while-recording": (check_bang_while_recording, {}),
    "file-mention": (check_file_mention, {}),
    "slash-start": (check_slash_start, {}),
    "slash-command": (check_slash_command, {}),
    "collapsed-paste-kept": (check_collapsed_paste_kept, {"sends": 1}),
    "image-kept": (check_image_kept, {"sends": 1}),
    "hold-space": (check_hold_space, {}),
    "hold-at-cursor": (check_hold_at_cursor, {}),
    "hold-escape-restores": (check_hold_escape_restores, {}),
    "hold-too-short": (check_hold_too_short, {"fake": {"open_delay": 2}}),
    "hold-queued": (check_hold_queued, {"fake": {"delay": 2}}),
    "hold-under-dialog": (check_hold_under_dialog, {}),
    "hold-elsewhere": (check_hold_elsewhere, {}),
    "space-types": (check_space_types, {}),
    "tap-mode": (check_tap_mode, {}),
    "tap-long-press": (check_tap_long_press, {}),
    "key-hold": (check_key_hold, {"options": {"key": "f8"}}),
    "key-with-modifier": (check_key_modifier, {"options": {"key": "ctrl+f8"}}),
    "key-short": (check_key_short, {"options": {"key": "f8"}}),
    "key-tap": (check_key_tap, {"options": {"key": "F8"}}),
    "key-elsewhere": (check_key_elsewhere, {"options": {"key": "f8"}}),
    "key-invalid": (check_key_invalid, {"options": {"key": "g"}}),
    "voice-off": (check_voice_off, {}),
    "voice-dialog": (check_voice_dialog, {}),
    "model-dialog": (check_model_dialog, {}),
    "model-old-server": (check_model_old_server, {"fake": {"old": True}}),
    "gpu": (check_gpu, {"fake": {"gpu": ["base"]}}),
    "previous-language": (check_previous_language, {"fake": {"language": "ru"}}),
    "model-download": (check_model_download, {"fake": {"download": {"delay": 6}}}),
    "model-download-fails": (check_model_download_fails, {"fake": {"download": {"error": "no route to the host"}}}),
    "languages-dialog": (check_languages_dialog, {}),
    "languages-suggested": (check_languages_suggested, {"fake": {"language": ["es", "es", "ru", "en"]}}),
    "languages-old-binary": (check_languages_old_binary, {"fake": {"old": True, "language": ["es", "ru"]}}),
    "languages-option": (check_languages_option, {"options": {"language": "es,en"}}),
    "in-a-session": (check_in_a_session, {"sends": 1}),
    "unfocused-terminal": (check_unfocused_terminal, {"fake": {"delay": 1}}),
    "language-shown": (check_language_shown, {"fake": {"language": "ru"}}),
    "warnings": (
        check_warnings,
        {
            "fake": {
                "language": "es",
                "warnings": ["1.2 s of audio were lost while recording: check the text"],
            }
        },
    ),
    "live-words": (check_live_words, {"fake": {"partials": [FIRST_WORDS, LONG_WORDS], "every": 1.2, "delay": 1.5}}),
    "live-words-cancelled": (check_live_words_cancelled, {"fake": {"partials": [FIRST_WORDS]}}),
    "live-words-typing": (
        check_live_words_typing,
        {"fake": {"partials": [FIRST_WORDS, f"{FIRST_WORDS} de completar"], "every": 1.5}},
    ),
    "live-words-edited": (check_live_words_edited, {"fake": {"partials": [FIRST_WORDS, LONG_WORDS], "every": 1.2}}),
    "live-words-kept": (check_live_words_kept, {"fake": {"partials": [FIRST_WORDS], "die_after": 1.5}}),
    "live-words-below": (
        check_live_words_below,
        {"fake": {"old": "last-words", "partials": [FIRST_WORDS, LONG_WORDS], "delay": 1.5}},
    ),
    "missing-binary": (check_missing_binary, {"binary": "/nonexistent/media-dictate"}),
    "under-dialog": (check_under_dialog, {}),
    "remote-server": (check_toggle_appends_after_text, {"remote": True}),
    # As `opencode plugin add` installs it: no options reach the plugin, which
    # finds `media-dictate` on PATH.
    "opencode-json": (check_toggle_appends_after_text, {"config_file": "opencode.json", "on_path": True}),
    "escape-while-transcribing": (check_escape_while_transcribing, {"fake": {"delay": 3, "late_final": True}}),
    "enter-while-transcribing": (check_enter_while_transcribing, {"fake": {"delay": 2}}),
    "risky-text": (check_risky_text, {"fake": {"text": RISKY}}),
    "no-speech": (check_no_speech, {"fake": {"text": ""}}),
    "model-missing": (
        check_model_missing,
        {
            "fake": {
                "error": {
                    "code": "MODEL_UNAVAILABLE",
                    "message": "Model 'small' not found: media-dictate models download small",
                }
            }
        },
    ),
    "server-dies": (check_server_dies, {"fake": {"die_after": 1, "partials": []}}),
    "limit-reached": (check_limit_reached, {"fake": {"limit_after": 1.5}}),
    "server-reused": (check_server_reused, {}),
    "chunked-utf8": (check_chunked_utf8, {"fake": {"text": UTF8, "chunked": True}}),
    "real-languages": (check_languages_real, {"real": True}),
    "real-silence": (check_real_silence, {"real": True}),
    "real-clip": (check_real_clip, {"real": True, "clip": True}),
    "real-hold-clip": (check_real_hold_clip, {"real": True, "clip": True}),
    "real-live-words": (check_live_words_real, {"real": True, "clip": True}),
}


def dialog_plugin(root: Path) -> Path:
    package = root / "check-dialog"
    package.mkdir(exist_ok=True)
    manifest = {"name": "check-dialog", "type": "module", "exports": {".": "./index.js", "./tui": "./tui.js"}}
    (package / "package.json").write_text(json.dumps(manifest))
    (package / "index.js").write_text('export default { id: "check-dialog", setup() {} }\n')
    (package / "tui.js").write_text(DIALOG_PLUGIN)
    return package


def start_loopback() -> subprocess.Popen:
    """A temporary PipeWire sink whose sound comes out of a source, for the
    dictation to record what is played into it. Gone once killed."""
    proc = subprocess.Popen(
        [
            "pw-loopback",
            f"--capture-props=media.class=Audio/Sink node.name={LOOP_SINK} audio.position=[MONO]",
            f"--playback-props=media.class=Audio/Source node.name={LOOP_SOURCE} audio.position=[MONO]",
        ],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    time.sleep(1.5)
    return proc


def servers_left(binary: str) -> int:
    """`serve` processes of `binary` still running."""
    deadline = time.time() + 5
    while True:
        found = subprocess.run(["pgrep", "-f", f"{binary} serve"], capture_output=True, text=True).stdout.split()
        if not found or time.time() > deadline:
            return len(found)
        time.sleep(0.2)


def start_server(root: Path) -> tuple[subprocess.Popen, tuple[str, str]]:
    """`opencode serve` in its own process, as a remote server would run.
    It prints a generated password, which the TUI needs; it is not shown."""
    dirs = {d: root / "server" / d for d in ("config", "data", "state", "work")}
    for d in dirs.values():
        d.mkdir(parents=True, exist_ok=True)
    port = free_port()
    log = root / "server" / "serve.log"
    with open(log, "w") as out:
        proc = subprocess.Popen(
            ["opencode", "serve", "--hostname", "127.0.0.1", "--port", str(port)],
            env=isolated_env(dirs),
            cwd=dirs["work"],
            stdout=out,
            stderr=subprocess.STDOUT,
        )
    deadline = time.time() + 30
    while time.time() < deadline:
        for line in log.read_text(errors="replace").splitlines():
            if line.startswith("server password "):
                return proc, (f"http://127.0.0.1:{port}", line.split(" ", 2)[2].strip())
        time.sleep(0.3)
    proc.kill()
    raise TimeoutError("opencode serve did not start")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--binary", required=True, type=Path, help="media-dictate to test")
    parser.add_argument("--only", nargs="*", help="run only these checks")
    parser.add_argument("--keep", action="store_true", help="keep the temporary directory")
    parser.add_argument("--clip", type=Path, help="a speech clip for real-clip")
    parser.add_argument("--clip-text", default="", help="text the clip's transcription must contain")
    parser.add_argument(
        "--package",
        type=Path,
        help="check this `npm pack` tarball, unpacked without node_modules, instead of the checkout",
    )
    args = parser.parse_args()
    binary = str(args.binary.resolve())
    FAKE.chmod(0o755)
    for tool in ("tmux", "opencode"):
        if shutil.which(tool) is None:
            print(f"{tool} not found on PATH", file=sys.stderr)
            return 2

    version = subprocess.run(["opencode", "--version"], capture_output=True, text=True).stdout.strip()
    print(f"opencode {version}, tmux {tmux('-V').strip()}, {binary}")
    root = Path(tempfile.mkdtemp(prefix="oc-dictate-check-"))
    if args.package:
        global PACKAGE_DIR
        subprocess.run(["tar", "-xzf", str(args.package.resolve()), "-C", str(root)], check=True)
        PACKAGE_DIR = root / "package"
        print(f"plugin from {args.package.name}")
    failures = 0
    try:
        for name, (check, setup) in CHECKS.items():
            if args.only and name not in args.only:
                continue
            if setup.get("clip") and not args.clip:
                print(f"SKIP  {name:<24} needs --clip")
                continue
            if setup.get("real") and shutil.which("pw-loopback") is None:
                print(f"SKIP  {name:<24} needs pw-loopback")
                continue
            case = root / name
            case.mkdir()
            used = binary if setup.get("real") else setup.get("binary", str(FAKE))
            options = {"binary": used} | setup.get("options", {})
            fake = {"log": str(case / "fake.log")} | setup.get("fake", {})
            extra_env = {"FAKE_DICTATE": json.dumps(fake)}
            if setup.get("on_path"):
                bin_dir = case / "bin"
                bin_dir.mkdir()
                (bin_dir / "media-dictate").symlink_to(used)
                extra_env["PATH"] = f"{bin_dir}:{os.environ['PATH']}"
                options = {}
                used = str(bin_dir / "media-dictate")
            server = loopback = remote = tui = None
            sent = left = 0
            try:
                if setup.get("remote"):
                    server, remote = start_server(case)
                if setup.get("real"):
                    loopback = start_loopback()
                    extra_env["PIPEWIRE_NODE"] = LOOP_SOURCE
                tui = Tui(case, f"ocdc-{name}", options, remote, extra_env, setup.get("config_file", "cli.json"))
                tui.clip, tui.clip_text = str(args.clip), args.clip_text
                ok, observed = check(tui)
                sent = len(user_messages(case / "server" / "data") if remote else tui.messages_sent())
                tui.close()
                left = servers_left(used)
                ok = ok and sent == setup.get("sends", 0) and left == 0
                print(
                    f"{'PASS' if ok else 'FAIL'}  {name:<26} sent={sent} left={left}  "
                    f"{json.dumps(observed, ensure_ascii=False)}"
                )
            except Exception as error:  # report and go on with the next check
                ok = False
                print(f"FAIL  {name:<26} {type(error).__name__}: {str(error).splitlines()[0]}")
            finally:
                if tui:
                    tui.close()
                for proc in (server, loopback):
                    if proc:
                        proc.terminate()
                        proc.wait(timeout=10)
            failures += not ok
    finally:
        if args.keep:
            print(f"kept {root}")
        else:
            shutil.rmtree(root, ignore_errors=True)
    print(f"{failures} failure(s)")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
