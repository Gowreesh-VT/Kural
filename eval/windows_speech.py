"""Checks the speech helper on a real Windows PC. GitHub runs it after each change to the helper.

Windows' own voice reads the sentences, so no recording is needed. It speaks only English, so this
shows whether PCs hear as well as Macs, not how good the Tamil is.

    python windows_speech.py <helper> <model folder>...
"""

import json
import os
import re
import subprocess
import sys
import tempfile
import time
import wave
from difflib import SequenceMatcher
from pathlib import Path

SENTENCES = [
    "Good morning everyone, let us start with the project update.",
    "I finished the login page yesterday, but the database migration is still pending.",
    "Can you share your screen and show us the new design?",
    "We should test the payment page before the release on Friday.",
    "The server was slow last night, so I restarted it twice.",
    "Please send me the document after this meeting.",
    "I think we need two more days to fix the remaining bugs.",
    "Who is going to write the report for the college project?",
    "The team in Chennai will join the call at four in the afternoon.",
    "Let us move the review to Monday because Tuesday is a holiday.",
    "My internet connection is not good today, so I will turn off the video.",
    "Thank you all, and see you tomorrow at the same time.",
]
MOST_ERRORS = 0.05

SPEAK = """
Add-Type -AssemblyName System.Speech
$voice = New-Object System.Speech.Synthesis.SpeechSynthesizer
$format = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, 'Sixteen', 'Mono')
$i = 0
foreach ($line in Get-Content -Encoding UTF8 lines.txt) {
    $voice.SetOutputToWaveFile((Join-Path $PWD "$i.wav"), $format)
    $voice.Speak($line)
    $i++
}
$voice.Dispose()
"""


def words(text: str) -> list[str]:
    return re.findall(r"[^\W_]+", text.lower())


def errors(said: list[str], heard: list[str]) -> int:
    changes = SequenceMatcher(None, said, heard, autojunk=False).get_opcodes()
    return sum(max(b - a, d - c) for kind, a, b, c, d in changes if kind != "equal")


def plain_wav(path: Path) -> float:
    """Leaves out the extra parts Windows writes. Returns the length in seconds."""
    with wave.open(str(path)) as file:
        sound = file.readframes(file.getnframes())
        assert (file.getframerate(), file.getnchannels(), file.getsampwidth()) == (16000, 1, 2)
    with wave.open(str(path), "wb") as file:
        file.setparams((1, 2, 16000, 0, "NONE", ""))
        file.writeframes(sound)
    return len(sound) / 32000


def check(helper: str, model: str, clips: list[Path], length: float) -> float:
    start = time.monotonic()
    with subprocess.Popen([helper, "speech", model], stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8") as program:
        assert program.stdin and program.stdout
        ready = json.loads(program.stdout.readline())
        assert ready.get("ready"), ready
        opened = time.monotonic() - start
        start, wrong, total = time.monotonic(), 0, 0
        for i, (sentence, clip) in enumerate(zip(SENTENCES, clips, strict=True)):
            request = {"id": str(i), "op": "transcribe", "path": str(clip)}
            program.stdin.write(json.dumps(request) + "\n")
            program.stdin.flush()
            reply = json.loads(program.stdout.readline())
            text = reply["segments"][0]["text"] if reply["ok"] else f"({reply['error']})"
            missed = errors(words(sentence), words(text))
            wrong, total = wrong + missed, total + len(words(sentence))
            if missed:
                print(f"  said:  {sentence}\n  heard: {text}")
        took = time.monotonic() - start
        program.stdin.close()
    print(
        f"{Path(model).name}: {wrong / total:.1%} of words wrong. Opened in {opened:.1f} s, then"
        f" {took:.1f} s for {length:.0f} s of sound ({length / took:.1f} times as fast as speech)."
    )
    return wrong / total


def main() -> None:
    helper, *models = sys.argv[1:]
    print(f"{os.cpu_count()} processor threads")
    with tempfile.TemporaryDirectory() as name:
        folder = Path(name)
        (folder / "lines.txt").write_text("\n".join(SENTENCES), encoding="utf-8")
        subprocess.run(["powershell", "-NoProfile", "-Command", SPEAK], cwd=folder, check=True)
        clips = [folder / f"{i}.wav" for i in range(len(SENTENCES))]
        length = sum(map(plain_wav, clips))
        share = [check(helper, model, clips, length) for model in models]
    if share[-1] > MOST_ERRORS:
        sys.exit("The last model hears too many words wrong.")


if __name__ == "__main__":
    main()
