#!/usr/bin/env python3
"""Records your voice for the bench. It shows a phrase, you read it aloud, and
the recording is kept with its text in `voice/`, which git ignores.

usage: record.py [es|en|ru ...]     the phrases you have not recorded yet
       record.py --free ru          whatever you say, whose text you then correct
       record.py --voice voice-bench/voice/ana ...    somebody else's voice, apart

Nothing leaves this machine. Records with `pw-record` or `arecord`, from the
system's default microphone. Elsewhere, any program that writes a 16 kHz mono
16-bit WAV will do.
"""

import argparse
import array
import readline
import shutil
import signal
import subprocess
import sys
import wave
from pathlib import Path

HERE = Path(__file__).resolve().parent
VOICE = HERE / "voice"
RATE = 16_000
RECORDERS = {
    "pw-record": ["--rate", str(RATE), "--channels", "1", "--format", "s16"],
    "arecord": ["--quiet", "--rate", str(RATE), "--channels", "1", "--format", "S16_LE"],
}
PLAYERS = ("pw-play", "aplay")
# Louder than the noise of any microphone, and quieter than any voice.
SILENCE = 300


def found(programs) -> str:
    """The first of `programs` that is here."""
    for program in programs:
        if shutil.which(program):
            return program
    sys.exit(f"None of these programs is here: {', '.join(programs)}")


def record(wav: Path) -> None:
    """Records until Enter."""
    program = found(RECORDERS)
    command = [program, *RECORDERS[program], str(wav)]
    process = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
    try:
        input("  ● REC · Enter stops ")
    finally:
        process.send_signal(signal.SIGINT)
        process.wait()


def heard(wav: Path) -> str:
    """How long a recording is, and what is wrong with it, if anything is."""
    with wave.open(str(wav)) as file:
        audio = array.array("h", file.readframes(file.getnframes()))
    loudest = max(map(abs, audio), default=0)
    quiet = ", but it is SILENT: is the microphone on?" if loudest < SILENCE else ""
    loud = ", but it is TOO LOUD: move away from the microphone" if loudest >= 32_767 else ""
    return f"{len(audio) / RATE:.1f} s{quiet}{loud}"


def take(wav: Path) -> bool:
    """Records `wav` as many times as the user wants. Returns whether to keep it."""
    draft = wav.with_suffix(".new.wav")
    try:
        while True:
            record(draft)
            answer = "p"
            while answer == "p":
                answer = input(f"  {heard(draft)} · Enter keeps it, r repeats it, p plays it, s skips it ").strip().lower()
                if answer == "p":
                    subprocess.run([found(PLAYERS), str(draft)], check=False)
            if answer == "s":
                return False
            if answer != "r":
                draft.replace(wav)
                return True
    finally:
        draft.unlink(missing_ok=True)


def ask_languages(voice: Path) -> None:
    """The ones somebody else speaks, for `run.py`. Yours are in your settings file."""
    file = voice / "languages"
    if voice.resolve() != VOICE and not file.exists():
        if answer := input("The languages you speak, first your mother tongue, such as ru,es,en: ").strip():
            file.write_text(answer + "\n")


def read_phrases(voice: Path, languages: list[str]) -> None:
    lines = (HERE / "phrases.tsv").read_text().splitlines()
    phrases = [line.split("\t") for line in lines if line]
    missing = [
        (name, text)
        for name, text in phrases
        if (not languages or name.split("-")[0] in languages) and not (voice / f"{name}.wav").exists()
    ]
    if not missing:
        print("You have recorded them all. To repeat one, delete its .wav")
    for done, (name, text) in enumerate(missing, 1):
        print(f"\n{name} ({done} of {len(missing)})\n\n  {text}\n")
        answer = input("  Enter records, s skips it, q quits ").strip().lower()
        if answer == "q":
            return
        wav = voice / f"{name}.wav"
        if answer != "s" and take(wav):
            wav.with_suffix(".txt").write_text(text + "\n")


def transcribe(wav: Path, language: str, binary: str) -> str:
    """What `media-dictate` hears with the best model installed, for a start."""
    for model in ("large-v3-turbo-q5_0", "medium", "small", "base"):
        command = [binary, "transcribe", "--language", language, "--model", model, str(wav)]
        done = subprocess.run(command, capture_output=True, text=True)
        if done.returncode == 0:
            return " ".join(done.stdout.split())
    return ""


def edited(text: str) -> str:
    """`text`, once the user has corrected it in place."""
    readline.set_startup_hook(lambda: readline.insert_text(text))
    try:
        return input("  > ").strip()
    finally:
        readline.set_startup_hook()


def speak_freely(voice: Path, language: str, binary: str) -> None:
    """Records whatever the user says, one after another."""
    while True:
        number = 1 + sum(1 for _ in voice.glob(f"{language}-free-*.wav"))
        wav = voice / f"{language}-free-{number:02d}.wav"
        print(f"\n{wav.stem}: say anything, as you would to dictate it")
        if input("  Enter records, q quits ").strip().lower() == "q":
            return
        if take(wav):
            print("  Correct what it heard, so that it says what you said:")
            wav.with_suffix(".txt").write_text(edited(transcribe(wav, language, binary)) + "\n")


def main() -> None:
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("languages", nargs="*", metavar="LANGUAGE", help="es, en or ru; all by default")
    args.add_argument("--free", metavar="LANGUAGE", help="record whatever you say in this language")
    args.add_argument("--voice", type=Path, default=VOICE, help="where the recordings go")
    args.add_argument("--binary", default="media-dictate", help="writes what it hears in --free, for you to correct")
    asked = args.parse_args()
    asked.voice.mkdir(parents=True, exist_ok=True)
    try:
        ask_languages(asked.voice)
        if asked.free:
            speak_freely(asked.voice, asked.free, asked.binary)
        else:
            read_phrases(asked.voice, asked.languages)
    except (KeyboardInterrupt, EOFError):
        print()
    print(f"\n{sum(1 for _ in asked.voice.glob('*.wav'))} recordings in {asked.voice}")


if __name__ == "__main__":
    main()
