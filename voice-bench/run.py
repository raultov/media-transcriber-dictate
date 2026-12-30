#!/usr/bin/env python3
"""Dictates the recordings in `voice/` with the real `media-dictate serve`, as
fast as they were said, and compares what it writes with what was said.

usage: run.py [--binary target/release/media-dictate] [--models base,small] [-v] [ru-01 ...]
       run.py --keep    the texts of this run are the ones to compare with from now on

Each recording needs its text next to it: `ru-01.wav` and `ru-01.txt`, with the
language first in the name. The ones of each language take turns, so each comes
after another language, which is the hard part. A folder in `voice/` has the
voice of somebody else, and in its file `languages` the ones they speak, such as
`ru,es,en`. Without that file, those in your settings file count.

Fails if a text, or the last words shown while it was being said, are in
another language, and if more words are wrong than in the texts kept in
`texts.json`, next to the recordings: those of the first run, or of the last
one with `--keep`. A computer writes the same every time, so any other text
comes from what has changed. The words shown depend on how busy it is, so when
they end in another language, the dictation gets two more tries.
"""

import argparse
import json
import queue
import re
import subprocess
import sys
import threading
import time
import wave
from collections import defaultdict
from dataclasses import dataclass
from pathlib import Path

VOICE = Path(__file__).resolve().parent / "voice"
# From the last word to the release of the key.
RELEASE_SECS = 0.4
# For a model to load, or a CPU to transcribe with a large one.
TIMEOUT_SECS = 180
MORE_TRIES = 2


@dataclass
class Clip:
    wav: Path

    def __post_init__(self):
        self.name = self.wav.stem
        self.language = self.name.split("-")[0]
        self.said = words(self.wav.with_suffix(".txt").read_text())
        with wave.open(str(self.wav)) as file:
            self.secs = file.getnframes() / file.getframerate()


@dataclass
class Result:
    clip: Clip
    # When each update came, in which language, and its words.
    shown: list[tuple[float, str, list[str]]]
    text: dict
    wait: float

    def astray(self) -> float:
        """The share of the updates in another language."""
        return share(sum(language != self.clip.language for _, language, _ in self.shown), len(self.shown))

    def ends_astray(self) -> bool:
        return bool(self.shown) and self.shown[-1][1] != self.clip.language

    def is_wrong(self) -> bool:
        return self.ends_astray() or self.text["language"] != self.clip.language


class Voice:
    """The recordings of somebody, and what was written of them before."""

    def __init__(self, folder: Path, wanted: tuple[str, ...]):
        self.name = "you" if folder == VOICE else folder.name
        clips = [Clip(wav) for wav in sorted(folder.glob("*.wav")) if wav.with_suffix(".txt").exists()]
        self.clips = by_turns([clip for clip in clips if clip.name.startswith(wanted)])
        languages = folder / "languages"
        self.settings = {"language": languages.read_text().strip()} if languages.exists() else {}
        self.file = folder / "texts.json"
        self.texts = json.loads(self.file.read_text()) if self.file.exists() else {}

    def compare(self, model: str, results: list["Result"], keep: bool) -> int:
        """How many more words are wrong than in the texts kept. Tells which ones have changed."""
        more = 0
        for result in results:
            clip, now = result.clip, result.text["text"]
            # A GPU does not write exactly what the CPU does.
            kept = self.texts.setdefault(f"{model}, {result.text['backend']}", {})
            was = kept.setdefault(clip.name, now)
            if was != now:
                before, after = (errors(words(text), clip.said) for text in (was, now))
                print(f"\n{clip.name}: {before} words wrong before, {after} now\n    before  {was}\n    now     {now}")
                more += after - before
            if keep:
                kept[clip.name] = now
        self.file.write_text(json.dumps(self.texts, ensure_ascii=False, indent=1, sort_keys=True) + "\n")
        return more


def words(text: str) -> list[str]:
    """The words, without what makes none another: case, punctuation, and the dots of ё."""
    return re.findall(r"\w+", text.lower().replace("ё", "е"))


def errors(heard: list[str], said: list[str], so_far: bool = False) -> int:
    """Words to change, add or take away: against all that was said, or against any beginning of it."""
    row = list(range(len(said) + 1))
    for i, word in enumerate(heard, 1):
        last, row[0] = row[0], i
        for j, other in enumerate(said, 1):
            last, row[j] = row[j], min(row[j] + 1, row[j - 1] + 1, last + (word != other))
    return min(row) if so_far else row[-1]


def share(part: float, whole: float) -> float:
    return 100 * part / whole if whole else 0


class Server:
    """`media-dictate serve`, hearing the clips one after another."""

    def __init__(self, binary: str, clips: list[Clip]):
        command = [binary, "serve", "--play", *(str(clip.wav) for clip in clips)]
        self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.events: queue.Queue = queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()
        self.until("ready")

    def read(self) -> None:
        for line in self.process.stdout:
            self.events.put((time.monotonic(), json.loads(line)))
        self.events.put((time.monotonic(), {"type": "gone"}))

    def send(self, **request) -> None:
        self.process.stdin.write(json.dumps({"v": 1} | request) + "\n")
        self.process.stdin.flush()

    def until(self, wanted: str) -> tuple[float, dict]:
        """The next `wanted` event, and when it came."""
        while True:
            at, event = self.events.get(timeout=TIMEOUT_SECS)
            if event["type"] == wanted:
                return at, event
            if event["type"] in ("error", "gone"):
                sys.exit(f"media-dictate: {event.get('message', 'it ended. `serve --play` needs 0.6.1 or later')}")

    def partials(self, secs: float) -> list[tuple[float, str, list[str]]]:
        """What is shown during the next `secs`."""
        began, shown = time.monotonic(), []
        while (left := began + secs - time.monotonic()) > 0:
            try:
                at, event = self.events.get(timeout=left)
            except queue.Empty:
                break
            if event["type"] == "partial":
                shown.append((at - began, event["language"], event["text"]))
        return shown

    def dictate(self, clip: Clip, **settings) -> Result:
        self.send(type="start", id=clip.name, preview=True, **settings)
        self.until("recording")
        shown = self.partials(clip.secs + RELEASE_SECS)
        released = time.monotonic()
        self.send(type="stop", id=clip.name)
        at, text = self.until("final")
        return Result(clip, shown, text, at - released)

    def close(self) -> None:
        self.process.stdin.close()
        self.process.wait(timeout=30)


def by_turns(clips: list[Clip]) -> list[Clip]:
    """One of each language, over and over."""
    turns = defaultdict(int)
    order = []
    for clip in clips:
        turns[clip.language] += 1
        order.append((turns[clip.language], clip.language, clip))
    return [clip for _, _, clip in sorted(order, key=lambda each: each[:2])]


def tell(result: Result, verbose: bool) -> None:
    clip, text = result.clip, result.text
    if verbose:
        for at, language, heard in result.shown:
            print(f"    {at:5.1f} s  {language}  {heard}")
        print(f"    text     {text['language']}  {text['text']}")
    live = "no words shown"
    if result.shown:
        languages = [language for _, language, _ in result.shown]
        changes = [languages[0], *(b for a, b in zip(languages, languages[1:]) if a != b)]
        live = f"words from {result.shown[0][0]:.1f} s, in {' → '.join(changes)}"
    wrong = share(errors(words(text["text"]), clip.said), len(clip.said))
    mark = "WRONG" if result.is_wrong() else "ok"
    print(f"{mark:6}{clip.name:14}{clip.secs:5.1f} s  {live:42}text in {text['language']}, {wrong:3.0f} % of the words wrong")


def sum_up(results: list[Result]) -> None:
    print(f"\n{'':10}{'live words in another language':>32}{'live words wrong':>18}{'text in another':>17}{'words wrong':>13}{'wait':>8}")
    by_language = defaultdict(list)
    for result in results:
        by_language[result.clip.language].append(result)
    for language, own in sorted(by_language.items()):
        shown = [(result.clip.said, words(heard)) for result in own for _, _, heard in result.shown]
        live = share(sum(errors(heard, said, so_far=True) for said, heard in shown), sum(len(heard) for _, heard in shown))
        text = share(
            sum(errors(words(result.text["text"]), result.clip.said) for result in own),
            sum(len(result.clip.said) for result in own),
        )
        astray = sum(result.astray() for result in own) / len(own)
        ends = sum(result.ends_astray() for result in own)
        elsewhere = sum(result.text["language"] != language for result in own)
        wait = sorted(result.wait for result in own)[len(own) // 2]
        until_the_end = f"{astray:.0f} %, {ends} of {len(own)} to the end"
        print(f"{language:10}{until_the_end:>32}{live:>16.0f} %{f'{elsewhere} of {len(own)}':>17}{text:>11.0f} %{wait:>6.1f} s")
    # More than one, if the GPU was given up halfway.
    print(f"on {', '.join(sorted({result.text['backend'] for result in results}))}")


def dictate(clips: list[Clip], asked: argparse.Namespace, **settings) -> list[Result]:
    server = Server(asked.binary, clips)
    results = []
    for clip in clips:
        results.append(server.dictate(clip, **settings))
        tell(results[-1], asked.verbose)
    server.close()
    return results


def bench(voice: Voice, model: str, asked: argparse.Namespace) -> list[str]:
    """Dictates it all with a model. Returns what is wrong."""
    print(f"\n### {voice.name}, {model}, {sum(clip.secs for clip in voice.clips) / 60:.1f} minutes\n")
    settings = {"model": model} | voice.settings
    results = dictate(voice.clips, asked, **settings)
    for i in range(len(results)):
        for _ in range(MORE_TRIES):
            if results[i].ends_astray():
                # After the same one: the language of the last dictation counts.
                print("\nAgain")
                results[i] = dictate(voice.clips[max(i - 1, 0) : i + 1], asked, **settings)[-1]
    sum_up(results)
    wrong = [f"{result.clip.name} is in another language" for result in results if result.is_wrong()]
    if (more := voice.compare(model, results, asked.keep)) > 0 and not asked.keep:
        wrong.append(f"{more} more words wrong than before")
    return [f"{voice.name}, {model}: {what}" for what in wrong]


def main() -> int:
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("clips", nargs="*", help="the names of some recordings, or how they begin; all by default")
    args.add_argument("--binary", default="media-dictate")
    args.add_argument("--models", default="small", help="one or several, separated by commas")
    args.add_argument("--voice", type=Path, help="the folder of one voice; by default, all those in voice/")
    args.add_argument("--keep", action="store_true", help="compare with the texts of this run from now on")
    args.add_argument("-v", "--verbose", action="store_true", help="all that is shown while each one is being said")
    asked = args.parse_args()
    folders = [asked.voice.resolve()] if asked.voice else [VOICE, *sorted(VOICE.glob("*/"))]
    voices = [voice for folder in folders if (voice := Voice(folder, tuple(asked.clips) or ("",))).clips]
    if not voices:
        sys.exit(f"No recordings with their text in {asked.voice or VOICE}: make some with record.py")
    wrong = []
    for model in asked.models.split(","):
        # As the plugins do: a dictation does not use a GPU that has not been tried.
        subprocess.run([asked.binary, "warm-up", "--model", model], capture_output=True)
        for voice in voices:
            wrong += bench(voice, model, asked)
    print("\nFAILED\n  " + "\n  ".join(wrong) if wrong else "\nAll in its language, and no more words wrong than before")
    return min(len(wrong), 1)


if __name__ == "__main__":
    sys.exit(main())
