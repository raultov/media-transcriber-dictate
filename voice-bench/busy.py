#!/usr/bin/env python3
"""Times `media-dictate transcribe` on the CPU while other programs keep it busy.

usage: busy.py [--binary target/release/media-dictate] [--model base] [--threads 4] recording.wav

The threads of whisper.cpp wait for each other thousands of times in each text, and
with another program on the processor of one of them, all the others wait for it. With
12 of 16 processors taken, what takes 0.7 s took 21, until the copy of whisper.cpp that
media-transcriber-mcp keeps was patched: its `vendor/README.md` tells how. Each system
sleeps and wakes in its own way, so try this on all of them after touching it.

Fails if the text changes, or takes over --at-most times as long as on a free CPU.
"""

import argparse
import json
import os
import statistics
import subprocess
import sys


def transcribe(asked: argparse.Namespace) -> tuple[float, str]:
    """How long it takes, without loading the model, and the text."""
    command = [asked.binary, "transcribe", asked.wav, "--model", asked.model, "--no-gpu", "--output", "json"]
    if asked.threads:
        command += ["--threads", str(asked.threads)]
    try:
        done = subprocess.run(command, capture_output=True, text=True, encoding="utf-8", timeout=asked.limit)
    except subprocess.TimeoutExpired:
        return float("inf"), ""
    if done.returncode:
        sys.exit(f"media-dictate: {done.stderr}")
    outcome = json.loads(done.stdout)
    return outcome["timings"]["transcribe_secs"], outcome["text"]


def with_others(programs: int, asked: argparse.Namespace) -> tuple[list[float], set[str]]:
    """Its times, from the least to the most, and the texts, while that many programs run."""
    program, lower = "while True: pass", {}
    if asked.below and sys.platform == "win32":
        lower = {"creationflags": subprocess.BELOW_NORMAL_PRIORITY_CLASS}
    elif asked.below:
        program = f"import os; os.nice(10)\n{program}"
    others = [subprocess.Popen([sys.executable, "-c", program], **lower) for _ in range(programs)]
    try:
        tries = [transcribe(asked) for _ in range(asked.rounds)]
    finally:
        for other in others:
            other.kill()
            other.wait()
    return sorted(secs for secs, _ in tries), {text for _, text in tries if text}


def main() -> int:
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("wav", help="16 kHz mono 16-bit WAV file with speech")
    args.add_argument("--binary", default="media-dictate")
    args.add_argument("--model", default="base")
    args.add_argument("--threads", type=int, help="by default, half of the processors")
    args.add_argument("--busy", default="0,50,75,100", help="programs to run, in %% of the processors; the first is the free CPU")
    args.add_argument("--below", action="store_true", help="run them at a lower priority, to see what raising ours would give")
    args.add_argument("--rounds", type=int, default=5)
    args.add_argument("--limit", type=float, default=120, help="seconds to wait for each text")
    args.add_argument("--at-most", type=float, default=15)
    asked = args.parse_args()
    processors = len(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else os.cpu_count()
    texts, free, slow = set(), None, False
    print(f"{asked.model}, {asked.threads or 'the usual'} threads on {processors} processors")
    for share in map(int, asked.busy.split(",")):
        programs = round(processors * share / 100)
        times, heard = with_others(programs, asked)
        texts |= heard
        median = statistics.median(times)
        free = free or median
        slow |= median > free * asked.at_most
        print(f"  {programs:3} programs: median {median:6.2f} s, from {times[0]:.2f} to {times[-1]:.2f}", flush=True)
    if len(texts) > 1:
        print("The text changes:\n  " + "\n  ".join(sorted(texts)))
    if slow:
        print(f"Over {asked.at_most:g} times as long as on a free CPU")
    return int(slow or len(texts) != 1)


if __name__ == "__main__":
    sys.exit(main())
