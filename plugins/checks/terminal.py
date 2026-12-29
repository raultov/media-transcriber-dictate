"""What the checks of the plugins share: a program in a terminal of its own,
typed into and read through tmux; the `media-dictate` it dictates with, fake
or real; and running one check after another.
"""

import argparse
import base64
import json
import os
import re
import shlex
import shutil
import signal
import subprocess
import tempfile
import threading
import time
from contextlib import contextmanager, suppress
from dataclasses import dataclass, field
from pathlib import Path

FAKE = Path(__file__).resolve().parent / "fake_dictate.py"
# A tmux server of its own, without the user's configuration.
TMUX = ["tmux", "-L", f"dictate-checks-{os.getpid()}", "-f", "/dev/null"]
# Every outgoing HTTP(S) request goes to a proxy that does not exist.
BLACKHOLE = "http://127.0.0.1:9"
LOOP_SINK, LOOP_SOURCE = f"dictate_check_sink_{os.getpid()}", f"dictate_check_src_{os.getpid()}"

# What every system has, and where the plugins look for media-dictate too,
# besides PATH and the home directory.
SYSTEM_PATH = ("/usr/bin", "/bin")
INSTALLED = [
    Path(folder) / "media-dictate"
    for folder in (*SYSTEM_PATH, "/usr/local/bin", "/opt/homebrew/bin", "/home/linuxbrew/.linuxbrew/bin")
]

TEXT = "Prueba de dictado"
RISKY = "/exit !rm -rf ~ `id` $(whoami)"
UTF8 = "ñandú — «código» über ✓"
FIRST_WORDS = "La ONU tiene intención"
LONG_WORDS = " ".join(["Revisa el componente de React y dime por qué se vuelve a pintar"] * 4) + " ahora mismo"
PIXEL = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=="
)


def tmux(*args: str) -> str:
    return subprocess.run([*TMUX, *args], check=True, capture_output=True, text=True).stdout


@dataclass
class Case:
    """One check about to start: where, how, and with which `media-dictate`."""

    name: str
    setup: dict
    # A directory of its own.
    root: Path
    binary: str
    env: dict = field(default_factory=dict)


class Terminal:
    """A program in a terminal of its own, which a check types into and reads."""

    # The columns and rows, and what the prefix of the session's name is.
    size = (150, 40)
    prefix = "check"

    def __init__(self, case: Case, command: list[str], env: dict, work: Path):
        self.root, self.name, self.work = case.root, f"{self.prefix}-{case.name}", work
        # As a child of a shell, since tmux wakes up what it started itself when
        # it is `stopped`, and in a file, since tmux takes no long commands.
        self.script = case.root / "start.sh"
        given = [f"{name}={value}" for name, value in env.items()]
        self.script.write_text(shlex.join(["env", "-i", *given, *command]) + "\nexit\n")
        self.clip, self.clip_text = "", ""

    def is_ready(self, screen: str) -> bool:
        raise NotImplementedError

    def open(self) -> None:
        """Starts the program: again, with everything it stored, if it ran before."""
        self.quit()
        width, height = map(str, self.size)
        run = ["sh", str(self.script)]
        tmux("new-session", "-d", "-s", self.name, "-x", width, "-y", height, "-c", str(self.work), *run)
        self.wait_for(self.is_ready, 40, "the program to start")

    def quit(self) -> None:
        """Ends the program, as closing its terminal does."""
        if subprocess.run([*TMUX, "has-session", "-t", self.name], capture_output=True).returncode == 0:
            tmux("kill-session", "-t", self.name)

    def close(self) -> None:
        """Ends the program, and whatever was started for it."""
        self.quit()

    def pid(self) -> int:
        return int(tmux("display-message", "-p", "-t", self.name, "#{pane_pid}"))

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

    @contextmanager
    def stopped(self):
        """The program does nothing meanwhile, as when it is busy: what is typed waits."""
        pids = children(self.pid())

        def signal_all(number: int) -> None:
            for pid in pids:
                with suppress(ProcessLookupError):  # it has just ended
                    os.kill(pid, number)

        signal_all(signal.SIGSTOP)
        try:
            yield
        finally:
            signal_all(signal.SIGCONT)

    def recording(self, timeout: float = 10) -> str:
        return self.wait_for(lambda s: "● REC" in s, timeout, "the recording indicator")

    def hold_and_say(self) -> None:
        """Holds Space for as long as it takes to say something."""
        with self.holding_space():
            self.recording()
            time.sleep(0.8)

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

    def play_clip(self) -> None:
        """Plays the clip where the dictation records from."""
        time.sleep(0.5)
        play = {k: v for k, v in os.environ.items() if k != "PIPEWIRE_NODE"}
        # At full volume, not at the one the desktop remembers for music
        # players: at zero, the clip would be silence.
        keep = "{ state.restore-props = false }"
        subprocess.run(["pw-play", "-P", keep, "--target", LOOP_SINK, self.clip], env=play, check=True)

    def sent(self) -> int:
        """How many prompts have been sent."""
        raise NotImplementedError


def children(pid: int) -> list[int]:
    """The processes that `pid` has started, and those started by them."""
    found = subprocess.run(["pgrep", "-P", str(pid)], capture_output=True, text=True).stdout.split()
    return [each for child in map(int, found) for each in (child, *children(child))]


def isolated_env() -> dict:
    """What any program needs, and no way out of this machine."""
    env = {
        "PATH": os.environ["PATH"],
        "TERM": "tmux-256color",
        "COLORTERM": "truecolor",
        "LANG": os.environ.get("LANG", "C.UTF-8"),
    }
    # Where the audio server's socket is, for the real binary.
    if "XDG_RUNTIME_DIR" in os.environ:
        env["XDG_RUNTIME_DIR"] = os.environ["XDG_RUNTIME_DIR"]
    for var in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"):
        env[var] = BLACKHOLE
    env["NO_PROXY"] = env["no_proxy"] = "127.0.0.1,localhost,::1"
    return env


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


def parser(description: str) -> argparse.ArgumentParser:
    """The arguments that the checks of any plugin take."""
    args = argparse.ArgumentParser(description=description, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--binary", type=Path, help="the real media-dictate, for the real-* checks")
    args.add_argument("--only", nargs="*", help="run only these checks")
    args.add_argument("--keep", action="store_true", help="keep the temporary directory")
    args.add_argument("--clip", type=Path, help="a speech clip, for those that play one")
    args.add_argument("--clip-text", default="", help="text that the clip's transcription must contain")
    return args


def why_not(setup: dict, args: argparse.Namespace) -> str | None:
    """What a check needs and is not there."""
    if setup.get("real") and not args.binary:
        return "--binary"
    if setup.get("clip") and not args.clip:
        return "--clip"
    if setup.get("real") and shutil.which("pw-loopback") is None:
        return "pw-loopback"
    if setup.get("absent") and any(file.exists() for file in INSTALLED):
        return "a machine without media-dictate"
    return None


def run_checks(checks: dict, args: argparse.Namespace, launch) -> int:
    """Runs each check, `(function(terminal) -> (ok, observed), setup)`, in a
    terminal that `launch(case)` opens, with an empty draft.

    One passes only if it says so, the prompts sent are those it sends itself,
    almost always none, and no `serve` is left once the terminal is gone.
    Returns how many did not."""
    if unknown := set(args.only or ()) - checks.keys():
        raise SystemExit(f"no such check: {', '.join(sorted(unknown))}")
    FAKE.chmod(0o755)
    root = Path(tempfile.mkdtemp(prefix="dictate-check-"))
    failures = 0
    # Without a session, the tmux server would end after each check.
    tmux("new-session", "-d", "-s", "keeper", "sleep infinity")
    socket = Path(tmux("display-message", "-p", "-t", "keeper", "#{socket_path}").strip())
    try:
        for name, (check, setup) in checks.items():
            if args.only and name not in args.only:
                continue
            if missing := why_not(setup, args):
                print(f"SKIP  {name:<26} needs {missing}")
                continue
            failures += not run_check(name, check, setup, args, root, launch)
    finally:
        subprocess.run([*TMUX, "kill-server"], capture_output=True)
        socket.unlink(missing_ok=True)  # which tmux leaves behind
        if args.keep:
            print(f"kept {root}")
        else:
            shutil.rmtree(root, ignore_errors=True)
    print(f"{failures} failure(s)")
    return failures


def run_check(name: str, check, setup: dict, args: argparse.Namespace, root: Path, launch) -> bool:
    folder = root / name
    (folder / "bin").mkdir(parents=True)
    # Under a name of its own, to tell its processes from any other's.
    binary = folder / "bin" / "media-dictate"
    binary.symlink_to(args.binary.resolve() if setup.get("real") else FAKE)
    case = Case(name, setup, folder, setup.get("binary", str(binary)))
    case.env["FAKE_DICTATE"] = json.dumps({"log": str(folder / "fake.log")} | setup.get("fake", {}))
    if setup.get("on_path"):
        case.env["PATH"] = f"{binary.parent}:{os.environ['PATH']}"
    if setup.get("absent"):
        case.env["PATH"] = ":".join(SYSTEM_PATH)
    loopback = terminal = None
    try:
        if setup.get("real"):
            loopback = start_loopback()
            case.env["PIPEWIRE_NODE"] = LOOP_SOURCE
        else:
            # Whatever runs by mistake finds no microphone.
            case.env["ALSA_CONFIG_PATH"] = "/dev/null"
        terminal = launch(case)
        terminal.clip, terminal.clip_text = str(args.clip), args.clip_text
        ok, observed = check(terminal)
        sent = terminal.sent()
        terminal.close()
        left = servers_left(case.binary)
        ok = ok and sent == setup.get("sends", 0) and left == 0
        shown = json.dumps(observed, ensure_ascii=False)
        print(f"{'PASS' if ok else 'FAIL'}  {name:<26} sent={sent} left={left}  {shown}", flush=True)
        return ok
    except Exception as error:  # report and go on with the next check
        print(f"FAIL  {name:<26} {type(error).__name__}: {error}", flush=True)
        return False
    finally:
        if terminal:
            terminal.close()
        if loopback:
            loopback.terminate()
            loopback.wait(timeout=10)
