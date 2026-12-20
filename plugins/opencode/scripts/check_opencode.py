#!/usr/bin/env python3
"""Phase 4A checks of the OpenCode plugin, driven through tmux.

Each check starts its own OpenCode TUI in a tmux session and types into it.
The TUI is isolated:

- throwaway config, data and state directories, with only this plugin;
- a private server (`--standalone`), or a separate `opencode serve` process
  for the remote check, never the user's background service;
- no VISUAL or EDITOR unless a check sets one;
- every outgoing HTTP(S) request goes to a proxy that does not exist, so a
  prompt submitted by mistake cannot reach a model.

A check passes only if the draft ends as expected and no message was sent:
the private database must hold no session message.

    plugins/opencode/scripts/check_opencode.py --binary target/release/media-dictate

Needs tmux and opencode on PATH. Linux and macOS only.
"""

import argparse
import json
import os
import shutil
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
from pathlib import Path

PLUGIN_DIR = Path(__file__).resolve().parent.parent
WIDTH, HEIGHT = 150, 40
TEXT = "Prueba de dictado"
BLACKHOLE = "http://127.0.0.1:9"


def tmux(*args: str) -> str:
    return subprocess.run(["tmux", *args], check=True, capture_output=True, text=True).stdout


class Tui:
    """One isolated OpenCode TUI in a tmux session."""

    def __init__(self, root: Path, name: str, options: dict, visual: str | None, server: tuple[str, str] | None):
        self.root, self.name = root, name
        self.dirs = {d: root / d for d in ("config", "data", "state", "work")}
        for d in self.dirs.values():
            d.mkdir(parents=True, exist_ok=True)
        cli = {"plugins": [{"package": str(PLUGIN_DIR), "options": options}]}
        (self.dirs["config"] / "opencode").mkdir(exist_ok=True)
        (self.dirs["config"] / "opencode" / "cli.json").write_text(json.dumps(cli))
        self.env = isolated_env(self.dirs, visual)
        target = ["--standalone"]
        if server:
            url, password = server
            target = ["--server", url]
            self.env["OPENCODE_PASSWORD"] = password
        command = " ".join(
            ["env", "-i"]
            + [f"{k}={shell_quote(v)}" for k, v in self.env.items()]
            + ["opencode", *target, str(self.dirs["work"])]
        )
        tmux("kill-session", "-t", name) if session_exists(name) else None
        tmux("new-session", "-d", "-s", name, "-x", str(WIDTH), "-y", str(HEIGHT), "-c", str(self.dirs["work"]), command)
        self.wait_for(lambda s: "ctrl+p commands" in s, 40, "the TUI to start")

    def screen(self) -> str:
        return tmux("capture-pane", "-p", "-t", self.name)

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

    def dictate_start(self) -> None:
        self.keys("C-x", "d")
        self.wait_for(lambda s: "● REC" in s, 5, "the recording indicator")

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

    def messages_sent(self) -> int:
        db = self.dirs["data"] / "opencode" / "opencode.db"
        if not db.exists():
            return 0
        con = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
        try:
            return con.execute("select count(*) from session_message").fetchone()[0]
        except sqlite3.OperationalError:
            return 0
        finally:
            con.close()

    def close(self) -> None:
        if session_exists(self.name):
            tmux("kill-session", "-t", self.name)


def session_exists(name: str) -> bool:
    return subprocess.run(["tmux", "has-session", "-t", name], capture_output=True).returncode == 0


def shell_quote(value: str) -> str:
    return "'" + value.replace("'", "'\\''") + "'"


def isolated_env(dirs: dict, visual: str | None) -> dict:
    env = {
        "HOME": os.environ["HOME"],
        "PATH": os.environ["PATH"],
        "TERM": os.environ.get("TERM", "xterm-256color"),
        "LANG": os.environ.get("LANG", "C.UTF-8"),
        "XDG_CONFIG_HOME": str(dirs["config"]),
        "XDG_DATA_HOME": str(dirs["data"]),
        "XDG_STATE_HOME": str(dirs["state"]),
    }
    for var in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"):
        env[var] = BLACKHOLE
    env["NO_PROXY"] = env["no_proxy"] = "127.0.0.1,localhost,::1"
    if visual:
        env["VISUAL"] = visual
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
    t.wait_for(lambda s: "Texto insertado" in s or "No se pudo" in s, 10, "the insertion")
    return t.draft() == [TEXT], t.draft()


def check_toggle_appends_after_text(t: Tui):
    t.type("Revisa")
    t.dictate_start()
    t.keys("C-x", "d")
    t.wait_for(lambda s: "Texto insertado" in s, 10, "the insertion")
    return t.draft() == [f"Revisa {TEXT}"], t.draft()


def check_enter_does_not_send(t: Tui):
    t.type("Revisa")
    t.dictate_start()
    t.keys("Enter")
    t.wait_for(lambda s: "Texto insertado" in s, 10, "the insertion")
    return t.draft() == [f"Revisa {TEXT}"], t.draft()


def check_escape_cancels(t: Tui):
    t.type("Revisa")
    t.dictate_start()
    t.keys("Escape")
    t.wait_for(lambda s: "cancelado" in s, 5, "the cancellation")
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
    t.wait_for(lambda s: "Texto insertado" in s, 10, "the insertion")
    after = t.draft()
    expected = lines[:-1] + [f"{lines[-1]} {TEXT}"]
    return before == lines and after == expected, {"before": before, "after": after}


def check_shell_mode_refused(t: Tui):
    t.type("!")
    t.type("ls -la")
    t.keys("C-x", "d")
    screen = t.wait_for(lambda s: "modo shell" in s, 5, "the refusal")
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
    screen = t.wait_for(lambda s: "modo shell" in s or "Texto insertado" in s, 10, "the outcome")
    time.sleep(0.5)
    draft = t.draft()
    in_shell = "Shell" in draft
    ok = (not in_shell and draft == [f"!ls {TEXT}"]) or ("modo shell" in screen and TEXT not in " ".join(draft))
    return ok, {"draft": draft, "shell_mode": in_shell}


def check_file_mention(t: Tui):
    (t.dirs["work"] / "notas.md").write_text("# Notas\n")
    t.type("Lee @notas")
    t.wait_for(lambda s: "notas.md" in s, 5, "the file completion")
    t.keys("Enter")  # picks the file
    before = t.draft()
    t.dictate_start()
    t.keys("C-x", "d")
    t.wait_for(lambda s: "Texto insertado" in s, 10, "the insertion")
    after = t.draft()
    ok = len(before) == 1 and "@notas.md" in before[0] and after == [f"{before[0].rstrip()} {TEXT}"]
    return ok, {"before": before, "after": after}


def check_slash_start(t: Tui):
    t.type("/foo bar")
    t.keys("Escape")  # hide the command completion
    t.dictate_start()
    t.keys("C-x", "d")
    t.wait_for(lambda s: "Texto insertado" in s, 10, "the insertion")
    return t.draft() == [f"/foo bar {TEXT}"], t.draft()


def check_slash_command(t: Tui):
    t.type("/dictate")
    listed = "dictate" in t.screen()
    t.keys("Enter")  # picks the highlighted completion
    started = "● REC" in t.wait_for(lambda s: "● REC" in s or "Texto" in s, 5, "the command")
    t.keys("Escape")
    time.sleep(1)
    return listed and started and t.draft() == [], {"listed": listed, "started": started, "draft": t.draft()}


def check_collapsed_paste_expands(t: Tui):
    """Known limitation, same as OpenCode's own /editor: the round trip
    through the editor turns a collapsed paste into its text."""
    t.paste("\n".join(f"línea {i} del registro" for i in range(1, 41)))
    before = t.draft()
    t.dictate_start()
    t.keys("C-x", "d")
    t.wait_for(lambda s: "Texto insertado" in s, 10, "the insertion")
    after = t.draft()
    expanded = before == ["[Pasted ~40 lines]"] and after[-1] == f"línea 40 del registro {TEXT}"
    return expanded, {"before": before, "after_tail": after[-2:]}


def check_visual_restored_unset(t: Tui):
    t.dictate_start()
    t.keys("C-x", "d")
    t.wait_for(lambda s: "Texto insertado" in s, 10, "the insertion")
    time.sleep(3.5)  # let the toast go
    t.keys("C-x", "e")
    screen = t.wait_for(lambda s: "VISUAL" in s or "editor" in s.lower(), 5, "the editor attempt")
    return "Set $VISUAL or $EDITOR" in screen and t.draft() == [TEXT], {"draft": t.draft(), "toast": t.toasts()}


def check_user_visual_preserved(t: Tui):
    t.type("Revisa")
    t.dictate_start()
    t.keys("C-x", "d")
    t.wait_for(lambda s: "Texto insertado" in s, 10, "the insertion")
    t.keys("C-x", "e")
    t.wait_for(lambda s: "[editado]" in s, 5, "the user's editor")
    return t.draft() == [f"Revisa {TEXT} [editado]"], t.draft()


def check_missing_binary(t: Tui):
    t.type("Revisa")
    t.dictate_start()
    t.keys("C-x", "d")
    screen = t.wait_for(lambda s: "ENOENT" in s or "no such" in s.lower() or "not found" in s.lower(), 10, "the error")
    time.sleep(0.5)
    return t.draft() == ["Revisa"] and "Texto insertado" not in screen, {"draft": t.draft(), "toast": t.toasts()}


def check_palette_open(t: Tui):
    t.type("Revisa")
    t.dictate_start()
    t.keys("C-p")
    t.keys("C-x", "d")
    screen = t.wait_for(lambda s: "Texto insertado" in s or "No se pudo" in s, 10, "the outcome")
    t.keys("Escape")
    time.sleep(0.5)
    inserted = "Texto insertado" in screen
    ok = t.draft() == ([f"Revisa {TEXT}"] if inserted else ["Revisa"])
    return ok, {"inserted": inserted, "draft": t.draft()}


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
    "collapsed-paste-expands": (check_collapsed_paste_expands, {}),
    "visual-restored-unset": (check_visual_restored_unset, {}),
    "user-visual-preserved": (check_user_visual_preserved, {"visual": "fake-editor"}),
    "missing-binary": (check_missing_binary, {"binary": "/nonexistent/media-dictate"}),
    "palette-open": (check_palette_open, {}),
    "remote-server": (check_toggle_appends_after_text, {"remote": True}),
}


def fake_editor(root: Path) -> str:
    """A VISUAL that appends ' [editado]', standing for the user's own editor."""
    path = root / "fake-editor"
    path.write_text('#!/bin/sh\nprintf " [editado]" >> "$1"\n')
    path.chmod(0o755)
    return str(path)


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
            env=isolated_env(dirs, None),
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
    args = parser.parse_args()
    binary = str(args.binary.resolve())
    for tool in ("tmux", "opencode"):
        if shutil.which(tool) is None:
            print(f"{tool} not found on PATH", file=sys.stderr)
            return 2

    version = subprocess.run(["opencode", "--version"], capture_output=True, text=True).stdout.strip()
    print(f"opencode {version}, tmux {tmux('-V').strip()}, {binary}")
    root = Path(tempfile.mkdtemp(prefix="oc-dictate-check-"))
    failures = 0
    try:
        for name, (check, setup) in CHECKS.items():
            if args.only and name not in args.only:
                continue
            case = root / name
            case.mkdir()
            options = {"binary": setup.get("binary", binary)}
            visual = fake_editor(case) if setup.get("visual") == "fake-editor" else None
            server = None
            remote = None
            tui = None
            try:
                if setup.get("remote"):
                    server, remote = start_server(case)
                tui = Tui(case, f"ocdc-{name}", options, visual, remote)
                ok, observed = check(tui)
                sent = count_server_messages(case) if remote else tui.messages_sent()
                ok = ok and sent == 0
                print(f"{'PASS' if ok else 'FAIL'}  {name:<24} sent={sent}  {json.dumps(observed, ensure_ascii=False)}")
            except Exception as error:  # report and go on with the next check
                ok = False
                print(f"FAIL  {name:<24} {type(error).__name__}: {str(error).splitlines()[0]}")
            finally:
                if tui:
                    tui.close()
                if server:
                    server.terminate()
                    server.wait(timeout=10)
            failures += not ok
    finally:
        if args.keep:
            print(f"kept {root}")
        else:
            shutil.rmtree(root, ignore_errors=True)
    print(f"{failures} failure(s)")
    return 1 if failures else 0


def count_server_messages(case: Path) -> int:
    db = case / "server" / "data" / "opencode" / "opencode.db"
    if not db.exists():
        return 0
    con = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
    try:
        return con.execute("select count(*) from session_message").fetchone()[0]
    except sqlite3.OperationalError:
        return 0
    finally:
        con.close()


if __name__ == "__main__":
    sys.exit(main())
