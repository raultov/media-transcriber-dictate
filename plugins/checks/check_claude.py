#!/usr/bin/env python3
"""Checks of the Claude Code plugin, driven through tmux.

Each check starts its own Claude Code in a tmux session and types into it.
Most checks give the plugin `fake_dictate.py` as its binary: it speaks the
`serve` protocol with canned answers, so errors, delays and crashes can be
staged. The `real-*` checks use the real binary, which records from a
temporary PipeWire sink and never from the microphone; those that play a clip
into it run only with `--clip`.

The session is isolated:

- throwaway home and configuration directories, with only this plugin;
- `fake_model.py` for a model, on a port of this machine, with a key that is
  not one;
- every other HTTP(S) request goes to a proxy that does not exist.

A check passes only if the draft ends as expected, the prompts that the model
got are those the check itself sent, almost always none, and no `serve`
process is left once Claude Code is gone.

    plugins/checks/check_claude.py --binary target/release/media-dictate \\
        [--clip jfk.wav --clip-text "fellow Americans"] [--installed]

Needs tmux and claude on PATH, or another Claude Code with `--claude`, and
pw-loopback and pw-play for the real checks, which are skipped without them.
Linux and macOS only.
"""

import json
import random
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

from fake_model import FakeModel
from terminal import (
    FIRST_WORDS,
    LONG_WORDS,
    PIXEL,
    RISKY,
    TEXT,
    UTF8,
    Case,
    Terminal,
    isolated_env,
    parser,
    run_checks,
    tmux,
)

ROOT = Path(__file__).resolve().parent.parent.parent
PLUGIN_DIR = ROOT / "plugins" / "claude-code"
HINT = "hold Space to dictate"
KEY = "not-a-key-but-what-the-checks-give"
# F8 for a dictation key: it types nothing, and one tap starts with a draft in
# the prompt too.
F8 = {"options": {"key": "f8"}}
TAP = {"options": {"key": "f8", "mode": "tap"}}
# The user is asked before a command runs.
ASKS = {"args": ["--permission-mode", "default"]}


class Session(Terminal):
    """One isolated Claude Code in a tmux session."""

    prefix = "ccdc"
    size = (130, 40)
    program = "claude"
    # The marketplace to install the plugin from, instead of loading this checkout.
    marketplace: Path | None = None

    def __init__(self, case: Case):
        setup = case.setup
        self.config, work, home = (case.root / d for d in ("config", "work", "home"))
        for folder in (self.config, work, home):
            folder.mkdir()
        if setup.get("real"):
            # The models, where the real binary looks for them.
            (home / ".cache").symlink_to(Path.home() / ".cache")
        # Claude Code lists them when it starts.
        for name, text in setup.get("files", {}).items():
            (work / name).write_text(text)
        self.size = setup.get("size", self.size)
        known = {
            "hasCompletedOnboarding": True,
            "customApiKeyResponses": {"approved": [KEY[-20:]], "rejected": []},
            "projects": {str(work): {"hasTrustDialogAccepted": True}},
        }
        (self.config / ".claude.json").write_text(json.dumps(known | setup.get("global", {})))
        # The plugin finds the one on PATH, and gets no options.
        options = {} if setup.get("on_path") else {"binary": case.binary} | setup.get("options", {})
        self.plugin = "media-dictate@raultov" if self.marketplace else "media-dictate@inline"
        settings = {"tui": "fullscreen", "pluginConfigs": {self.plugin: {"options": options}}}
        (self.config / "settings.json").write_text(json.dumps(settings | setup.get("settings", {})))
        self.has_f8 = options.get("key") == "f8"
        self.model = FakeModel()
        self.debug = case.root / "debug.log"
        env = isolated_env() | {
            "HOME": str(home),
            "CLAUDE_CONFIG_DIR": str(self.config),
            "ANTHROPIC_API_KEY": KEY,
            "ANTHROPIC_BASE_URL": self.model.url,
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1",
            "CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL": "1",
            "DISABLE_AUTOUPDATER": "1",
            **case.env,
        }
        command = [self.program, "--debug-file", str(self.debug), *setup.get("args", [])]
        if self.marketplace:
            install = [self.program, "plugin", "install", "media-dictate", "--marketplace", str(self.marketplace)]
            subprocess.run(install, env=env, cwd=work, check=True, capture_output=True)
        else:
            command += ["--plugin-dir", str(PLUGIN_DIR)]
        super().__init__(case, command, env, work)

    def is_ready(self, screen: str) -> bool:
        """The prompt is there, and the plugin has seen the session start."""
        loaded = self.debug.exists() and f"{self.plugin} session.start settled" in self.debug.read_text()
        return loaded and any(line.startswith("❯") for line in screen.splitlines())

    def open(self) -> None:
        self.debug.unlink(missing_ok=True)
        super().open()
        time.sleep(0.3)

    def run(self, command: str) -> None:
        """Runs a `/command`."""
        self.type(command)
        self.keys("Enter")

    def start(self, timeout: float = 10) -> None:
        """Starts dictating with a tap on F8, if that is the key, or with `/dictate`."""
        if self.has_f8:
            self.keys("F8")
        else:
            self.run("/dictate")
        self.recording(timeout)

    def box(self) -> list[str]:
        """The lines between the rules of the prompt, as they are on screen."""
        # What comes after the prompt's mark is a no-break space.
        lines = self.screen().replace("\xa0", " ").splitlines()
        rules = [i for i, line in enumerate(lines) if line.startswith("─" * 20)]
        return lines[rules[-2] + 1 : rules[-1]] if len(rules) > 1 else []

    def draft(self) -> list[str]:
        """The lines of the draft, without the prompt's mark."""
        lines = [line[2:].rstrip() for line in self.box()]
        while lines and not lines[-1]:
            lines.pop()
        return lines

    def footer(self) -> str:
        """The line under the prompt."""
        lines = self.screen().splitlines()
        rule = max((i for i, line in enumerate(lines) if line.startswith("─" * 20)), default=-1)
        return " ".join(line.strip() for line in lines[rule + 1 :] if line.strip())

    def toasts(self) -> str:
        """The messages of the plugin, at the right."""
        inside = [re.search(r"│ (.*?) *│?$", line) for line in self.screen().splitlines()]
        return " ".join(found[1] for found in inside if found)

    def told(self, what: str, timeout: float = 5) -> str:
        """Waits for a message, which may take several lines."""
        self.wait_for(lambda _: what in self.toasts(), timeout, f"the message «{what}»")
        return self.toasts()

    def answered(self, what: str, timeout: float = 5) -> None:
        """Waits for the answer of a command in the conversation, however it is cut in lines."""
        self.wait_for(lambda s: what in " ".join(s.split()), timeout, f"the answer «{what}»")

    def inserted(self, timeout: float = 10) -> str:
        """Waits for the text to be in: the message that says so may be that of the one before."""
        busy = ("opening microphone", "● REC", "transcribing", "Enter inserts")
        done = lambda s: "Text inserted" in s and not any(word in self.footer() for word in busy)
        return self.wait_for(done, timeout, "the insertion")

    def ask(self, command: str, question: str) -> str:
        """Runs a command that asks something."""
        self.run(command)
        screen = self.wait_for(lambda s: question in s, 5, f"the question «{question}»")
        time.sleep(1)  # it does not take the first keys, that may be for the prompt
        return screen

    def sent(self) -> int:
        return len(self.model.prompts())

    def send(self) -> list[str]:
        """Sends the draft, and returns what the model gets, in blocks."""
        before = self.sent()
        self.keys("Enter")
        deadline = time.time() + 10
        while self.sent() == before and time.time() < deadline:
            time.sleep(0.2)
        return self.model.prompts()[-1]

    def close(self) -> None:
        super().close()
        self.model.close()


# Each check: (name, function(session) -> (ok, observed)). They start from an
# empty draft in a new session.


def check_command(t: Session):
    """`/dictate` starts, Enter stops, and nothing is sent or left behind in
    the conversation."""
    t.type("/dictate")
    listed = "Dictate into the prompt" in t.screen()
    t.keys("Enter")
    how = "Enter stops · Esc cancels" in t.recording()
    t.keys("Enter")
    t.inserted()
    screen = t.screen()
    ok = listed and how and t.draft() == [TEXT] and "❯ /dictate" not in screen
    return ok, {"listed": listed, "how": how, "draft": t.draft()}


def check_hold_space(t: Session):
    """Held, Space records; released, the text goes in, with none of the
    spaces the key typed before it was known to be held."""
    hinted = HINT in t.footer()
    t.type("Revisa")
    with t.holding_space():
        t.recording()
        how = "release to stop · Esc cancels" in t.footer()
        time.sleep(0.8)
    t.inserted()
    t.type("x")
    ok = hinted and how and HINT not in t.footer() and t.draft() == [f"Revisa {TEXT}x"]
    return ok, {"draft": t.draft(), "hint_before": hinted, "how": how}


def check_hold_at_cursor(t: Session):
    t.type("Revisa hoy")
    t.keys("Left", "Left", "Left", "Left", pause=0.1)
    t.hold_and_say()
    t.inserted()
    return t.draft() == [f"Revisa {TEXT} hoy"], t.draft()


def check_hold_escape_restores(t: Session):
    """Cancelled, the draft is as it was: the space the user typed stays and
    those of the held key are gone."""
    seen = []
    for typed in ("Revisa", " "):
        t.type(typed)
        time.sleep(0.8)
        with t.holding_space():
            t.recording()
        # Another key ends the repeats of the first, also while both are down.
        t.keys("Escape", pause=0)
        t.told("Dictation cancelled")
        time.sleep(0.6)
        t.type("|")
        seen += t.draft()
        t.keys("BSpace")
    return seen == ["Revisa|", "Revisa |"], seen


def check_hold_too_short(t: Session):
    """Released before the microphone opened: cancelled, with the reason."""
    t.type("Revisa")
    with t.holding_space():
        t.wait_for(lambda s: "opening microphone" in s, 5, "the microphone opening")
    t.told("Too short")
    time.sleep(2.5)  # the microphone would be open by now
    log = t.fake_log()
    ok = t.draft() == ["Revisa"] and "● REC" not in t.screen() and log[-1] == "cancel d1"
    return ok, {"draft": t.draft(), "log": log}


def check_hold_queued(t: Session):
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


def check_hold_busy(t: Session):
    """Claude Code does nothing for a while, twice, and reads the repeats late
    and all at once: they are the same hold, and none of them is typed."""
    t.type("Revisa")
    with t.holding_space():
        t.recording()
        for _ in range(2):
            with t.stopped():
                time.sleep(0.8)
            time.sleep(0.5)
    t.inserted()
    t.type("x")
    log = [line for line in t.fake_log() if not line.startswith("serve ")]
    return t.draft() == [f"Revisa {TEXT}x"] and log == ["start d1", "stop d1"], {"draft": t.draft(), "log": log}


def check_hold_elsewhere(t: Session):
    """Held in a question or in shell mode, Space does what it does there."""
    t.ask("/dictate model", "Which model")
    with t.holding_space():
        time.sleep(1.5)
        in_question = t.screen()
    t.keys("Escape")
    t.type("!")
    t.type("ls")
    with t.holding_space():
        time.sleep(1.5)
        in_shell = t.screen()
    t.type("x")
    draft = t.draft()
    quiet = all(mark not in s for s in (in_question, in_shell) for mark in ("● REC", "opening microphone"))
    ok = quiet and draft[0].startswith("ls   ") and draft[0].endswith("x") and t.fake_log() == []
    return ok, {"draft": draft, "log": t.fake_log()}


def check_space_types(t: Session):
    """Typed or pasted, spaces are spaces, and no server ever starts."""
    t.type("a")
    t.keys("Space", pause=0.15)
    t.type("b")
    t.keys("Space", "Space", "Space", pause=0.14)
    t.type("c" + " " * 12 + "d")  # at once, as an unbracketed paste
    t.keys("C-j")
    t.paste("e" + " " * 12 + "f")
    ok = t.draft() == ["a b   c" + " " * 12 + "d", "e" + " " * 12 + "f"] and t.fake_log() == []
    return ok, {"draft": t.draft(), "log": t.fake_log()}


def check_tap_mode(t: Session):
    """A tap on an empty prompt starts, another stops; with text, Space
    types, and held it dictates too."""
    t.run("/dictate tap")
    t.answered("Tap Space to start, on an empty prompt, and again to stop")
    hinted = "tap Space to dictate" in t.footer()
    t.keys("Space")
    t.recording()
    how = "Space stops" in t.footer()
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
    ok = hinted and how and first == [TEXT] and second == [f"{TEXT} x"] and t.draft() == [f"{TEXT} x {TEXT}"]
    return ok, {"hint": hinted, "first": first, "second": second, "third": t.draft()}


def check_tap_long_press(t: Session):
    """A tap that lasts too long is one tap: it goes on recording when the
    key is released, and types nothing."""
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


def check_key_hold(t: Session):
    """F8 is held instead of Space. It types nothing, so the microphone opens
    before the key even repeats, and Space only types."""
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
    t.told("Dictation cancelled")
    with t.holding_space(key="F8"):
        t.recording()
        time.sleep(1.5)
        held = "● REC" in t.screen()
    t.inserted()
    t.type("x")
    ok = spaces and at_once and held and t.draft() == [f"Revisa {TEXT}x"]
    return ok, {"draft": t.draft(), "space_types": spaces, "at_once": at_once, "held": held}


def check_key_modifier(t: Session):
    with t.holding_space(key="C-F8"):
        t.recording()
        time.sleep(1.5)
    t.inserted()
    return t.draft() == [TEXT], t.draft()


def check_key_short(t: Session):
    """F8 pressed and released at once: it ends on its own, and what was said
    meanwhile is not lost."""
    t.keys("F8")
    t.recording()
    t.inserted(timeout=4)
    return t.draft() == [TEXT], {"draft": t.draft(), "log": t.fake_log()}


def check_key_elsewhere(t: Session):
    """In shell mode F8 says why it does not dictate, once however long it is
    held. With `/dictate off` it does nothing."""
    t.type("!")
    t.type("ls")
    with t.holding_space(key="F8"):
        t.told("does not work in shell mode")
        time.sleep(1)
    draft = t.draft()
    t.keys("C-u", "Escape")
    t.run("/dictate off")
    t.answered("/dictate still dictates")
    t.keys("F8")
    time.sleep(0.8)
    log = t.debug.read_text().count("does not work in shell mode")
    ok = log == 1 and draft == ["ls"] and t.fake_log() == [] and "● REC" not in t.screen()
    return ok, {"told": log, "draft": draft, "log": t.fake_log()}


def check_mode_off(t: Session):
    """With `/dictate off` Space only types, also after a restart, and
    `/dictate` goes on dictating."""
    t.run("/dictate off")
    t.answered("/dictate still dictates")
    t.open()
    hinted = "to dictate" in t.footer()
    t.type("a")
    with t.holding_space():
        time.sleep(1.5)
    t.type("b")
    draft = t.draft()
    ok = len(draft) == 1 and draft[0].startswith("a     ") and draft[0].endswith("b") and t.fake_log() == []
    t.keys("C-u")
    t.start()
    t.keys("Escape")
    return ok and not hinted, {"draft": draft, "hint": hinted}


def check_enter_does_not_send(t: Session):
    """While it records Enter only stops it, and the next one, that sends, is
    the user's."""
    t.type("Revisa")
    t.start()
    t.keys("Enter")
    t.inserted()
    draft, sent = t.draft(), t.sent()
    return draft == [f"Revisa {TEXT}"] and sent == 0 and t.send() == [f"Revisa {TEXT}"], {"draft": draft, "sent": sent}


def check_enter_too_soon(t: Session):
    """Nor does it send anything while the microphone opens, or while the text
    is on its way."""
    t.type("Revisa")
    t.keys("F8")
    t.wait_for(lambda s: "opening microphone" in s, 5, "the microphone opening")
    t.keys("Enter", "Enter", pause=0.1)
    t.recording()
    t.keys("Enter")
    t.wait_for(lambda s: "transcribing" in s, 5, "the transcription")
    t.keys("Enter", "Enter")
    t.inserted()
    return t.draft() == [f"Revisa {TEXT}"], t.draft()


def check_enter_with_text(t: Session):
    """Enter that comes together with other keys, which no `ui.key` tells: the
    draft is not sent either, and the dictation goes on."""
    t.type("Revisa")
    t.start()
    t.type(" ya\r")
    time.sleep(0.6)
    during = t.draft()
    still = "● REC" in t.screen()
    t.keys("F8")
    t.inserted()
    ok = still and TEXT in " ".join(t.draft()) and "Revisa" in " ".join(t.draft())
    return ok, {"during": during, "still_recording": still, "draft": t.draft(), "screen": t.toasts()}


def check_escape_cancels(t: Session):
    t.type("Revisa")
    t.start()
    t.keys("Escape")
    t.told("Dictation cancelled")
    time.sleep(1)
    return t.draft() == ["Revisa"] and "● REC" not in t.screen(), t.draft()


def check_escape_while_transcribing(t: Session):
    """Esc while the text is on its way: the late final is ignored."""
    t.type("Revisa")
    t.start()
    t.keys("Enter")
    t.wait_for(lambda s: "transcribing" in s, 5, "the transcription")
    t.keys("Escape")
    t.told("Dictation cancelled")
    time.sleep(4)  # the fake sends its final meanwhile
    log = t.fake_log()
    return t.draft() == ["Revisa"] and "cancel d1" in log, {"draft": t.draft(), "log": log}


def check_ctrl_c(t: Session):
    """Ctrl+C empties the prompt in Claude Code. While dictating it cancels
    that, and the draft stays; the next one is Claude Code's."""
    t.type("Revisa")
    t.start()
    t.wait_for(lambda s: "tiene intención" in s, 5, "the first words")
    t.keys("C-c")
    t.told("Dictation cancelled")
    time.sleep(0.5)
    after = t.draft()
    log = t.fake_log()
    time.sleep(1.5)
    t.keys("C-c")
    ok = after == ["Revisa"] and log[-1] == "cancel d1" and t.draft() == []
    return ok, {"after": after, "log": log, "then": t.draft()}


def check_undo(t: Session):
    """The key that undoes takes a whole dictation out, one at a time, and
    then goes on with what was typed."""
    t.type("Revisa")
    for _ in range(2):
        t.hold_and_say()
        t.inserted()
        time.sleep(3.5)  # let the message go
    seen = [t.draft()]
    for _ in range(3):
        t.keys("C-_")
        seen.append(t.draft())
    return seen == [[f"Revisa {TEXT} {TEXT}"], [f"Revisa {TEXT}"], ["Revisa"], []], seen


def check_multiline_accents_code(t: Session):
    lines = ["Revisa el código, ¿qué falla?", 'fn main() { println!("ñandú"); }', "→ último"]
    for i, line in enumerate(lines):
        if i:
            t.keys("C-j")
        t.type(line)
    before = t.draft()
    t.hold_and_say()
    t.inserted()
    after = t.draft()
    return before == lines and after == lines[:-1] + [f"{lines[-1]} {TEXT}"], {"before": before, "after": after}


def check_shell_mode_refused(t: Session):
    t.type("!")
    t.type("ls -la")
    t.keys("F8")
    t.told("does not work in shell mode")
    time.sleep(0.5)
    ok = "● REC" not in t.screen() and t.draft() == ["ls -la"] and t.fake_log() == []
    return ok, {"draft": t.draft(), "toast": t.toasts()}


def check_bang_while_recording(t: Session):
    """The prompt goes to shell mode while it records: the text would be a
    command, so it is not inserted."""
    t.start()
    t.type("!")
    t.type("ls")
    t.keys("F8")
    screen = t.wait_for(lambda s: "shell mode now" in t.toasts() or "Text inserted" in s, 10, "the outcome")
    time.sleep(0.5)
    box = [line.rstrip() for line in t.box()]
    ok = box == ["! ls"] if "Text inserted" not in screen else box == [f"❯ !ls {TEXT}"]
    return ok, {"box": box, "toast": t.toasts()}


def check_file_mention(t: Session):
    t.type("Lee @notas")
    t.wait_for(lambda s: "notas.md" in s, 5, "the file completion")
    t.keys("Tab")
    before = t.draft()
    t.hold_and_say()
    t.inserted()
    after = t.draft()
    ok = before == ["Lee @notas.md"] and after == [f"Lee @notas.md {TEXT}"]
    return ok, {"before": before, "after": after}


def check_slash_start(t: Session):
    t.type("/foo bar")
    t.keys("Escape")  # hides the completion
    t.start()
    t.keys("Enter")
    t.inserted()
    return t.draft() == [f"/foo bar {TEXT}"], t.draft()


def check_collapsed_paste_kept(t: Session):
    """A collapsed paste stays collapsed, and is sent whole with the text."""
    lines = "\n".join(f"línea {i} del registro" for i in range(1, 41))
    t.paste(lines)
    before = t.draft()
    t.hold_and_say()
    t.inserted()
    after = t.draft()
    sent = "\n".join(t.send())
    ok = len(before) == 1 and before[0].startswith("[Pasted text #1") and after == [f"{before[0]} {TEXT}"]
    return ok and lines in sent and sent.endswith(TEXT), {"before": before, "after": after, "sent_tail": sent[-60:]}


def check_image_kept(t: Session):
    """An attached image is still attached once the text is inserted."""
    image = t.work / "pixel.png"
    image.write_bytes(PIXEL)
    t.paste(str(image))
    before = t.draft()
    t.hold_and_say()
    t.inserted()
    after = t.draft()
    sent = t.send()
    ok = before == ["[Image #1]"] and after == [f"[Image #1] {TEXT}"] and "<image>" in sent
    return ok, {"before": before, "after": after, "sent": sent}


def check_risky_text(t: Session):
    """A transcription that looks like a command stays text in the draft."""
    t.start()
    t.keys("Enter")
    t.inserted()
    time.sleep(0.5)
    box = [line.rstrip() for line in t.box()]
    return box == [f"❯ {RISKY}"], box


def check_chunked_utf8(t: Session):
    """Events in 3-byte pieces with CRLF and unknown events between them."""
    t.start()
    t.keys("Enter")
    t.inserted()
    return t.draft() == [UTF8], t.draft()


def check_no_speech(t: Session):
    t.type("Revisa")
    t.start()
    t.keys("Enter")
    t.told("No speech detected")
    return t.draft() == ["Revisa"], {"draft": t.draft(), "toast": t.toasts()}


def check_model_missing(t: Session):
    """The server refuses before the microphone opens: no REC, a message."""
    t.type("Revisa")
    t.keys("F8")
    t.told("media-dictate models download small")
    ok = "● REC" not in t.screen() and t.draft() == ["Revisa"]
    return ok, {"draft": t.draft(), "toast": t.toasts()}


def check_missing_binary(t: Session):
    t.type("Revisa")
    t.keys("F8")
    t.told("/nonexistent/media-dictate was not found: change it in /config")
    return t.draft() == ["Revisa"] and "● REC" not in t.screen(), {"draft": t.draft(), "toast": t.toasts()}


def check_not_installed(t: Session):
    """No options and none on PATH: it says what sees to it, which is there."""
    t.run("/dictate")
    t.told("/media-dictate:setup sees to it")
    t.type("/media-dictate:se")
    return "media-dictate:setup" in t.wait_for(lambda s: "setup" in s, 5, "the skill"), t.toasts()


def check_server_dies(t: Session):
    """The server dies while recording: reported, and the next dictation
    starts a new one."""
    t.type("Revisa")
    t.start()
    t.told("media-dictate stopped (exited with 3); nothing was inserted")
    t.start()
    t.keys("Enter")
    t.inserted()
    servers = sum(line.startswith("serve ") for line in t.fake_log())
    return t.draft() == [f"Revisa {TEXT}"] and servers == 2, {"draft": t.draft(), "servers": servers}


def check_limit_reached(t: Session):
    """The server stops at its limit on its own; the text still arrives."""
    t.type("Revisa")
    t.start()
    t.told("Recording limit reached")
    t.inserted()
    return t.draft() == [f"Revisa {TEXT}"], t.draft()


def check_server_reused(t: Session):
    """Two dictations, one server: the model would stay loaded. Not even
    `/clear`, which starts another conversation, ends it."""
    t.hold_and_say()
    t.inserted()
    t.keys("C-u")
    t.run("/clear")
    time.sleep(3)
    t.hold_and_say()
    t.inserted()
    log = t.fake_log()
    servers = sum(line.startswith("serve ") for line in log)
    return t.draft() == [TEXT] and servers == 1 and "start d2" in log, {"draft": t.draft(), "log": log}


def asked(t: Session) -> bool:
    """Whether Claude is waiting for its permission."""
    return "Do you want to proceed?" in t.screen() and not (t.work / "made-by-the-check").exists()


def hold_until_asked(t: Session, draft: str) -> list[str]:
    """Claude asks for a permission while Space is held, with a draft. The
    question leaves the keyboard to the prompt until the draft is sent or put
    aside, but the prompt takes nothing from a plugin. Returns the draft once
    the final text is ready."""
    t.run("permission, but later")
    time.sleep(0.5)
    t.type(draft)
    with t.holding_space():
        t.recording()
        t.wait_for(lambda _: asked(t), 10, "the question")
        time.sleep(1)
    t.wait_for(lambda s: "Enter inserts the text · Esc cancels" in s, 5, "the text to be ready")
    return t.draft()


def check_under_dialog(t: Session):
    """The text goes in with Enter, which does not send it, or before Ctrl+S
    puts it aside. Then the question can be answered."""
    waiting = hold_until_asked(t, "Revisa")
    t.keys("Enter")
    t.inserted()
    whole = t.draft()
    still = asked(t) and t.sent() == 1
    t.keys("C-s")
    time.sleep(1.5)  # the question does not take the first keys, that may be for the prompt
    t.keys("Enter")  # yes
    t.wait_for(lambda s: "Fine." in s, 10, "the end of the turn")
    done = (t.work / "made-by-the-check").exists()
    t.keys("C-s")
    ok = waiting == ["Revisa Prueba"] and still and done and whole == t.draft() == [f"Revisa {TEXT}"]
    return ok, {"waiting": waiting, "asked": still, "answered": done, "draft": t.draft()}


def check_under_dialog_cancelled(t: Session):
    """Esc cancels the dictation, whose words go, and not the question."""
    hold_until_asked(t, "Revisa")
    t.keys("Escape")
    t.told("Dictation cancelled")
    return asked(t) and t.draft() == ["Revisa"], {"asked": asked(t), "draft": t.draft()}


def check_under_dialog_begun(t: Session):
    """Held once the question is there: the spaces it typed go too."""
    t.run("permission, but later")
    time.sleep(0.5)
    t.type("Revisa")
    t.wait_for(lambda _: asked(t), 10, "the question")
    t.hold_and_say()
    t.wait_for(lambda s: "Enter inserts the text" in s, 5, "the text to be ready")
    t.type("x")  # any other key does too
    t.inserted()
    return asked(t) and t.draft() == [f"Revisax {TEXT}"], {"asked": asked(t), "draft": t.draft()}


def check_under_dialog_empty(t: Session):
    """With nothing in the prompt, the question takes the keyboard once Space
    is released, and the text goes in on its own after the answer."""
    t.run("permission, but later")
    time.sleep(0.5)
    with t.holding_space():
        t.recording()
        time.sleep(3.5)
    t.wait_for(lambda _: asked(t), 10, "the question")
    time.sleep(2)  # the final text comes meanwhile
    waiting = asked(t)
    t.keys("Enter")  # yes
    t.inserted()
    return waiting and t.draft() == [TEXT], {"waiting": waiting, "draft": t.draft()}


def check_during_a_turn(t: Session):
    """While Claude works: with the key, and with `/dictate`, that does not
    wait for the turn to end. Esc cancels the dictation, and not the turn."""
    t.run("slowly, please")
    t.wait_for(lambda s: "word word" in s, 10, "the answer to start")
    t.hold_and_say()
    t.inserted()
    first = t.draft()
    t.keys("C-u")
    t.start(timeout=3)
    t.keys("Escape")
    t.told("Dictation cancelled")
    working = "esc to interrupt" in t.screen() or "Interrupted" not in t.screen()
    t.wait_for(lambda s: "the end." in s, 15, "the end of the answer")
    return first == [TEXT] and working and t.draft() == [], {"first": first, "draft": t.draft()}


def check_live_words(t: Session):
    """What is said goes to the prompt while it is said, dimmed and with the
    cursor ahead, until the final text takes its place."""
    t.type("Revisa")
    normal = t.color("Revisa")
    with t.holding_space():
        t.wait_for(lambda s: "tiene intención" in s, 5, "the first words")
        first, dimmed, (ahead, _) = t.draft(), t.color("tiene"), t.cursor()
        t.wait_for(lambda s: "ahora mismo" in s, 5, "the last words")
        long, recording = t.draft(), "● REC" in t.screen()
    t.wait_for(lambda s: "transcribing" in s, 5, "the transcription")
    waiting = t.draft()
    t.inserted()
    final, solid = t.draft(), t.color("dictado")
    ok = (
        first == ["Revisa La ONU tiene intención"]
        and ahead.endswith("intención")
        and " ".join(long) == f"Revisa {LONG_WORDS}"
        and recording
        and waiting == long
        and final == [f"Revisa {TEXT}"]
        and normal == solid != dimmed
    )
    return ok, {"first": first, "long": long[-1:], "final": final, "colors": [normal, dimmed, solid]}


def check_live_words_cancelled(t: Session):
    """They go with the dictation, and the next one starts without them."""
    t.type("Revisa hoy")
    t.keys("Left", "Left", "Left", "Left", pause=0.1)
    t.start()
    t.wait_for(lambda s: "tiene intención" in s, 5, "the first words")
    during = t.draft()
    t.keys("Escape")
    t.told("Dictation cancelled")
    after, (ahead, _) = t.draft(), t.cursor()
    t.start()
    again = t.draft()
    t.keys("Enter")
    t.inserted()
    ok = (
        during == ["Revisa La ONU tiene intención hoy"]
        and after == again == ["Revisa hoy"]
        and ahead.endswith("Revisa")
        and t.draft() == [f"Revisa {TEXT} hoy"]
    )
    return ok, {"during": during, "after": after, "draft": t.draft()}


def check_live_words_typing(t: Session):
    """What the user types around the words meanwhile stays."""
    t.type("Revisa")
    t.start()
    t.wait_for(lambda s: "tiene intención" in s, 5, "the first words")
    t.type(" y dime")
    dimmed = t.color("tiene") != t.color("dime")
    t.wait_for(lambda s: "de completar" in s, 5, "the next words")
    during, (ahead, _) = t.draft(), t.cursor()
    t.keys("Enter")
    t.inserted()
    ok = during == ["Revisa La ONU tiene intención de completar y dime"] and ahead.endswith("y dime")
    return ok and dimmed and t.draft() == [f"Revisa {TEXT} y dime"], {"during": during, "draft": t.draft()}


def check_live_words_typing_fast(t: Session):
    """Typing as fast as anyone can while the words change all the time: no
    letter is lost, repeated or out of place."""
    t.start()
    rnd = random.Random(1)
    letters = "abcdefghijklmnopqrstuvwxyz0123456789"
    typed, start = "", time.time()
    while time.time() - start < 5:
        piece = "".join(letters[(len(typed) + i) % len(letters)] for i in range(rnd.choice([1, 1, 1, 2, 3])))
        tmux("send-keys", "-t", t.name, "-l", piece)
        typed += piece
        time.sleep(rnd.choice([0, 0, 0.003, 0.01, 0.03]))
    t.keys("Enter")
    t.inserted()
    draft = "".join(t.draft())
    # One space keeps the words apart from what goes right after them.
    return draft == f"{TEXT} {typed}", {"typed": len(typed), "draft": len(draft), "start": draft[:40]}


def check_live_words_edited(t: Session):
    """Once the user changes the words, they are the user's."""
    t.type("Revisa")
    t.start()
    t.wait_for(lambda s: "tiene intención" in s, 5, "the first words")
    t.keys("BSpace", "BSpace", pause=0.1)
    mine = t.draft()
    time.sleep(1.5)  # the next words come meanwhile
    during = t.draft()
    t.keys("Enter")
    t.told("You changed the words")
    ok = mine == during == t.draft() == ["Revisa La ONU tiene intenci"]
    return ok, {"during": during, "draft": t.draft(), "toast": t.toasts()}


def check_live_words_kept(t: Session):
    """If the server dies, what was heard until then is not lost."""
    t.type("Revisa")
    normal = t.color("Revisa")
    t.start()
    t.told("stay in the prompt", timeout=8)
    ok = t.draft() == ["Revisa La ONU tiene intención"] and t.color("intención") == normal
    return ok, {"draft": t.draft(), "toast": t.toasts()}


def check_live_words_old_server(t: Session):
    """An older media-dictate only sends the last words, which are not shown."""
    t.type("Revisa")
    t.start()
    time.sleep(1.5)
    during = t.draft()
    t.keys("Enter")
    t.inserted()
    return during == ["Revisa"] and t.draft() == [f"Revisa {TEXT}"], {"during": during, "draft": t.draft()}


def check_warnings(t: Session):
    """What the user should know about the text is said with it."""
    t.hold_and_say()
    t.told("Text inserted · Spanish. 1.2 s of audio were lost while recording: check the text")
    return t.draft() == [TEXT], {"toast": t.toasts()}


def started_with(t: Session) -> str:
    """Dictates, and tells the model the server was asked for, and whether
    without live words."""
    t.hold_and_say()
    t.inserted()
    start = [line for line in t.fake_log() if line.startswith("start ")][-1].split()
    t.keys("C-u")
    return " ".join(start[2:])


def check_model_question(t: Session):
    """`/dictate model` lists the models; the one picked is used from the next
    dictation on, also after a restart, until another is."""
    before = started_with(t)
    screen = t.ask("/dictate model", "Which model")
    listed = all(text in screen for text in ("base · fastest · in use", "to download, 465 MiB", "large-v3-turbo-q5_0"))
    t.keys("4")
    t.answered("Dictation model: large-v3-turbo-q5_0")
    picked = started_with(t)
    t.open()
    restarted = started_with(t)
    t.run("/dictate model default")
    t.answered("Dictation model: base, from the settings of media-dictate")
    after = started_with(t)
    t.run("/dictate model nada")
    t.answered("There is no model nada")
    turbo = "large-v3-turbo-q5_0"
    seen = [before, picked, restarted, after]
    return listed and seen == ["", turbo, turbo, ""], {"listed": listed, "models": seen, "draft": t.draft()}


def check_model_old_server(t: Session):
    """One before 0.6.0 only sends the last words, so none are asked for."""
    seen = started_with(t)
    return seen == "no-words", {"model": seen}


def check_gpu(t: Session):
    """The GPU is seen to on its own, when Claude Code starts and with a model
    just picked, whose description does not speak of the CPU."""
    at_start = t.warm_ups(1)
    screen = t.ask("/dictate model", "Which model")
    listed = "large-v3-turbo-q5_0 · best" in screen and "slow" not in screen
    t.keys("4")
    picked = t.warm_ups(2)
    turbo = "large-v3-turbo-q5_0"
    ok = listed and at_start == [""] and picked == ["", turbo] and t.fake_log() == []
    return ok, {"listed": listed, "tried": picked, "log": t.fake_log()}


def check_model_download(t: Session):
    """One that is missing is downloaded if the user agrees, who goes on
    dictating with the one before, and is used once it is there. The
    conversation says so, and goes on saying it: it takes minutes."""
    t.ask("/dictate model small", "small is not on this machine")
    t.keys("Escape")
    declined = not any(line.startswith("download") for line in t.fake_log())
    t.ask("/dictate model small", "small is not on this machine")
    t.keys("Enter")
    t.wait_for(lambda s: "downloading small…" in s, 5, "the download")
    meanwhile = started_with(t)
    done = "small is downloaded: it is the dictation model from now on"
    t.answered(done, timeout=15)
    time.sleep(0.5)
    gone = "downloading" not in t.footer()
    after = started_with(t)
    stays = done in " ".join(t.screen().split())
    ok = declined and gone and stays and [meanwhile, after] == ["", "small"]
    return ok, {"declined": declined, "gone": gone, "stays": stays, "models": [meanwhile, after]}


def check_model_download_fails(t: Session):
    t.ask("/dictate model small", "small is not on this machine")
    t.keys("Enter")
    toast = t.told("small was not downloaded: no route to the host")
    model = started_with(t)
    return model == "", {"model": model, "toast": toast}


def check_languages(t: Session):
    """`/dictate languages` asks for them; leaving changes nothing, and named
    with the command it does not ask."""
    t.ask("/dictate languages", "Which languages do you dictate in?")
    t.keys("3")
    t.type("spanish, ru")
    t.keys("Enter")
    t.answered("Dictation languages: Spanish and Russian")
    t.ask("/dictate languages", "Spanish and Russian, as now")
    t.keys("Escape")
    kept = t.languages()
    for typed, said in (("ru en", "Russian and English"), ("en klingon", "Unknown language 'klingon'"), ("any", "languages: any")):
        t.run(f"/dictate languages {typed}")
        t.answered(said)
    ok = kept == ["es ru"] and t.languages() == ["es ru", "ru en", "any"] and t.draft() == []
    return ok, {"kept": kept, "set": t.languages(), "draft": t.draft()}


def check_languages_suggested(t: Session):
    """Once two have been heard, and never again."""
    seen = []
    for i in range(5):
        if i == 4:
            t.open()
        t.hold_and_say()
        t.inserted()
        time.sleep(1)
        seen.append("You dictate in Spanish and Russian" in t.toasts())
        t.keys("C-u")
        time.sleep(3)
    # The message lasts 10 s.
    said = t.debug.read_text().count("You dictate in Spanish")
    return seen[:3] == [False, False, True] and said == 0, {"suggested": seen, "after_restart": said}


def check_languages_old_binary(t: Session):
    """One before 0.5.0 has no such command: it says so only when asked."""
    for _ in range(2):
        started_with(t)
    time.sleep(1)
    quiet = "You dictate in" not in t.toasts()
    t.run("/dictate languages es ru")
    t.answered("The languages need media-dictate 0.5.0 or later: update it")
    return quiet, {"quiet": quiet}


def check_previous_language(t: Session):
    """The server learns the language of the last dictation, also one that has
    just started: it ends when it is not used for a while."""
    seen = [started_with(t), started_with(t)]
    server = next(line.split()[1] for line in t.fake_log() if line.startswith("serve "))
    subprocess.run(["kill", server], check=True)
    time.sleep(0.5)
    seen.append(started_with(t))
    started = sum(line.startswith("serve ") for line in t.fake_log())
    return seen == ["", "after=ru", "after=ru"] and started == 2, {"asked": seen, "servers": started}


def check_vim(t: Session):
    """With vim's keys, Space dictates in INSERT and is a command in NORMAL."""
    t.type("Revisa")
    t.hold_and_say()
    t.inserted()
    inserted = t.draft()
    t.keys("Escape", "0")
    with t.holding_space():
        time.sleep(1.5)
    normal = "● REC" not in t.screen() and len([line for line in t.fake_log() if line.startswith("start")]) == 1
    draft = t.draft()
    ok = inserted == draft == [f"Revisa {TEXT}"] and normal
    return ok, {"inserted": inserted, "normal": normal, "draft": draft}


def check_status_line(t: Session):
    """The user's own status line hides Claude Code's hints, and not that it
    is recording."""
    with t.holding_space():
        t.recording()
        footer = t.footer()
        time.sleep(0.5)
    t.inserted()
    return "my own line" in footer and "● REC" in footer and t.draft() == [TEXT], {"footer": footer}


def check_narrow(t: Session):
    """In a narrow terminal the line under the prompt is still one line."""
    before = t.screen().splitlines()
    with t.holding_space():
        t.recording()
        during = t.screen().splitlines()
        time.sleep(0.5)
    t.inserted()
    rows = [max(i for i, line in enumerate(s) if line.startswith("─" * 20)) for s in (before, during)]
    ok = rows[0] == rows[1] and t.draft() == [TEXT]
    return ok, {"rows": rows, "footer": during[rows[1] + 1 :][:3], "draft": t.draft()}


def check_real_languages(t: Session):
    """The real binary keeps them in its settings, where the rest stays."""
    settings = t.root / "home" / ".config" / "media-transcriber-dictate" / "config.toml"
    settings.parent.mkdir(parents=True)
    settings.write_text("# Mine\nvad = true\n")
    t.run("/dictate languages spanish en")
    t.answered("Dictation languages: Spanish and English")
    kept = settings.read_text()
    return kept == '# Mine\nvad = true\nlanguage = "es,en"\n', {"settings": kept}


def check_real_silence(t: Session):
    """The real binary, with nothing to hear: nothing inserted."""
    t.type("Revisa")
    t.start(timeout=15)
    time.sleep(2)
    t.keys("Enter")
    screen = t.wait_for(lambda s: "No speech detected" in s or "Text inserted" in s, 30, "the outcome")
    return "No speech detected" in screen and t.draft() == ["Revisa"], {"draft": t.draft(), "toast": t.toasts()}


def check_real_hold_clip(t: Session):
    """The real binary, recording a clip while Space is held."""
    t.type("Revisa")
    with t.holding_space():
        t.recording(timeout=15)
        t.play_clip()
    t.inserted(timeout=60)
    draft = " ".join(t.draft())
    return draft.startswith("Revisa ") and t.clip_text in draft, t.draft()


def check_real_live_words(t: Session):
    """The words of the clip go to the prompt while it plays, with the real
    binary, and the final text takes their place."""
    t.type("Revisa")
    t.start(timeout=15)
    playing = threading.Thread(target=t.play_clip)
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


def words_so_far(count: int) -> list[str]:
    """What a server would send while someone says a long sentence, and again."""
    words = LONG_WORDS.split()[:27]
    return [" ".join(words[: i % len(words) + 1]) for i in range(count)]


LOST = "1.2 s of audio were lost while recording: check the text"
MISSING_MODEL = "Model 'small' not found: media-dictate models download small"

CHECKS = {
    "command": (check_command, {}),
    "hold-space": (check_hold_space, {}),
    "hold-at-cursor": (check_hold_at_cursor, {}),
    "hold-escape-restores": (check_hold_escape_restores, {}),
    "hold-too-short": (check_hold_too_short, {"fake": {"open_delay": 2}}),
    "hold-queued": (check_hold_queued, {"fake": {"delay": 2}}),
    "hold-busy": (check_hold_busy, {}),
    "hold-elsewhere": (check_hold_elsewhere, {}),
    "space-types": (check_space_types, {}),
    "tap-mode": (check_tap_mode, {}),
    "tap-long-press": (check_tap_long_press, {"options": {"mode": "tap"}}),
    "key-hold": (check_key_hold, F8),
    "key-with-modifier": (check_key_modifier, {"options": {"key": "ctrl+f8"}}),
    "key-short": (check_key_short, F8),
    "key-elsewhere": (check_key_elsewhere, F8),
    "mode-off": (check_mode_off, {}),
    "enter-does-not-send": (check_enter_does_not_send, TAP | {"sends": 1}),
    "enter-too-soon": (check_enter_too_soon, TAP | {"fake": {"open_delay": 2, "delay": 2}}),
    "enter-with-text": (check_enter_with_text, TAP),
    "escape-cancels": (check_escape_cancels, TAP),
    "escape-while-transcribing": (check_escape_while_transcribing, TAP | {"fake": {"delay": 3, "late_final": True}}),
    "ctrl-c": (check_ctrl_c, TAP | {"fake": {"partials": [FIRST_WORDS]}}),
    "undo": (check_undo, {}),
    "multiline-accents-code": (check_multiline_accents_code, {}),
    "shell-mode-refused": (check_shell_mode_refused, TAP),
    "bang-while-recording": (check_bang_while_recording, TAP | {"fake": {"partials": []}}),
    "file-mention": (check_file_mention, {"files": {"notas.md": "# Notas\n"}}),
    "slash-start": (check_slash_start, TAP),
    "collapsed-paste-kept": (check_collapsed_paste_kept, {"sends": 1}),
    "image-kept": (check_image_kept, {"sends": 1}),
    "risky-text": (check_risky_text, {"fake": {"text": RISKY}}),
    "chunked-utf8": (check_chunked_utf8, {"fake": {"text": UTF8, "chunked": True}}),
    "no-speech": (check_no_speech, TAP | {"fake": {"text": ""}}),
    "model-missing": (check_model_missing, TAP | {"fake": {"error": {"code": "MODEL_UNAVAILABLE", "message": MISSING_MODEL}}}),
    "missing-binary": (check_missing_binary, TAP | {"binary": "/nonexistent/media-dictate"}),
    "not-installed": (check_not_installed, {"options": {"binary": ""}, "absent": True}),
    "on-path": (check_hold_space, {"on_path": True}),
    "server-dies": (check_server_dies, TAP | {"fake": {"die_after": 1, "partials": []}}),
    "limit-reached": (check_limit_reached, TAP | {"fake": {"limit_after": 1.5, "delay": 1}}),
    "server-reused": (check_server_reused, {}),
    "under-dialog": (check_under_dialog, ASKS | {"sends": 1}),
    "under-dialog-cancelled": (check_under_dialog_cancelled, ASKS | {"sends": 1}),
    "under-dialog-begun": (check_under_dialog_begun, ASKS | {"sends": 1, "fake": {"partials": []}}),
    "under-dialog-empty": (check_under_dialog_empty, ASKS | {"sends": 1, "fake": {"partials": [], "delay": 2}}),
    "during-a-turn": (check_during_a_turn, ASKS | {"sends": 1}),
    "live-words": (check_live_words, {"fake": {"partials": [FIRST_WORDS, LONG_WORDS], "every": 1.2, "delay": 1.5}}),
    "live-words-cancelled": (check_live_words_cancelled, TAP | {"fake": {"partials": [FIRST_WORDS]}}),
    "live-words-typing": (
        check_live_words_typing,
        TAP | {"fake": {"partials": [FIRST_WORDS, f"{FIRST_WORDS} de completar"], "every": 1.5}},
    ),
    "live-words-typing-fast": (
        check_live_words_typing_fast,
        TAP | {"fake": {"partials": words_so_far(500), "every": 0.01}, "size": (200, 40)},
    ),
    "live-words-edited": (
        check_live_words_edited,
        TAP | {"fake": {"partials": [FIRST_WORDS, LONG_WORDS], "every": 1.2}},
    ),
    "live-words-kept": (check_live_words_kept, TAP | {"fake": {"partials": [FIRST_WORDS], "die_after": 1.5}}),
    "live-words-old-server": (
        check_live_words_old_server,
        TAP | {"fake": {"old": "last-words", "partials": [FIRST_WORDS]}},
    ),
    "warnings": (check_warnings, {"fake": {"language": "es", "warnings": [LOST]}}),
    "model-question": (check_model_question, {}),
    "model-old-server": (check_model_old_server, {"fake": {"old": True}}),
    "gpu": (check_gpu, {"fake": {"gpu": ["base"]}}),
    "model-download": (check_model_download, {"fake": {"download": {"delay": 6}}}),
    "model-download-fails": (check_model_download_fails, {"fake": {"download": {"error": "no route to the host"}}}),
    "languages": (check_languages, {}),
    "languages-suggested": (check_languages_suggested, {"fake": {"language": ["es", "es", "ru", "en"]}}),
    "languages-old-binary": (check_languages_old_binary, {"fake": {"old": True, "language": ["es", "ru"]}}),
    "previous-language": (check_previous_language, {"fake": {"language": "ru"}}),
    "vim": (check_vim, {"global": {"editorMode": "vim"}, "settings": {"editorMode": "vim"}}),
    "status-line": (check_status_line, {"settings": {"statusLine": {"type": "command", "command": "echo my own line"}}}),
    "narrow": (check_narrow, {"size": (64, 30)}),
    "classic-hold-space": (check_hold_space, {"settings": {"tui": "default"}}),
    "classic-live-words": (
        check_live_words,
        {
            "settings": {"tui": "default"},
            "fake": {"partials": [FIRST_WORDS, LONG_WORDS], "every": 1.2, "delay": 1.5},
        },
    ),
    "real-languages": (check_real_languages, {"real": True}),
    "real-silence": (check_real_silence, TAP | {"real": True}),
    "real-hold-clip": (check_real_hold_clip, {"real": True, "clip": True}),
    "real-live-words": (check_real_live_words, TAP | {"real": True, "clip": True}),
}


def release(folder: Path) -> Path:
    """The marketplace of this repository, with the plugin in this checkout for
    the release it points to. Returns its directory."""
    market, repository = folder / "market", folder / "repository"
    market.mkdir()
    (market / ".claude-plugin").mkdir()
    catalog = json.loads((ROOT / ".claude-plugin" / "marketplace.json").read_text())
    source = catalog["plugins"][0]["source"]
    listed = ["git", "ls-files", "--cached", "--others", "--exclude-standard", source["path"]]
    for name in subprocess.run(listed, cwd=ROOT, check=True, capture_output=True, text=True).stdout.splitlines():
        if (ROOT / name).exists():
            (repository / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / name, repository / name)
    git = ["git", "-c", "user.name=check", "-c", "user.email=check@example.com"]
    for step in (["init", "--quiet"], ["add", "--all"], ["commit", "--quiet", "-m", "Release"], ["tag", source["ref"]]):
        subprocess.run([*git, *step], cwd=repository, check=True)
    source["url"] = f"file://{repository}"
    (market / ".claude-plugin" / "marketplace.json").write_text(json.dumps(catalog))
    return market


def launch(case: Case) -> Session:
    session = Session(case)
    session.open()
    return session


def main() -> int:
    args = parser(__doc__)
    args.add_argument("--claude", default=Session.program, help="the Claude Code to check")
    args.add_argument(
        "--installed",
        action="store_true",
        help="install the plugin as its users do, from a copy of this repository, instead of loading the checkout",
    )
    args = args.parse_args()
    for tool in ("tmux", args.claude):
        if shutil.which(tool) is None:
            print(f"{tool} not found", file=sys.stderr)
            return 2
    Session.program = shutil.which(args.claude)
    version = subprocess.run([Session.program, "--version"], capture_output=True, text=True).stdout.strip()
    print(f"{version}, {tmux('-V').strip()}, {args.binary or 'no real media-dictate'}")
    if not args.installed:
        return 1 if run_checks(CHECKS, args, launch) else 0
    with tempfile.TemporaryDirectory(prefix="dictate-release-") as folder:
        Session.marketplace = release(Path(folder))
        return 1 if run_checks(CHECKS, args, launch) else 0


if __name__ == "__main__":
    sys.exit(main())
