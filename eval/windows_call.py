"""Runs a made-up call between two of Windows' own voices through all of Kural's engine.

GitHub runs it on a real Windows, to see that the transcript is right and the voices are told apart.

    python windows_call.py <kural-cli> <kural-worker> <speech model folder> <voice models folder>
"""

import json
import os
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

from windows_speech import MOST_ERRORS, SENTENCES, errors, plain_wav, speak, words


def save(path: Path, sound: bytes) -> None:
    with wave.open(str(path), "wb") as file:
        file.setparams((1, 2, 16000, 0, "NONE", ""))
        file.writeframes(sound)


def main() -> None:
    cli, worker, speech, voices = sys.argv[1:]
    environment = os.environ | {
        "KURAL_SPEECH": f"{worker} speech {speech}",
        "KURAL_VOICES": f"{worker} {voices}/parts.onnx {voices}/voice.onnx 0.5 0.25",
    }
    with tempfile.TemporaryDirectory() as name:
        folder = Path(name)
        clips, count = speak(folder, two_voices=True)
        call = b""
        for clip in clips:
            plain_wav(clip)
            call += clip.read_bytes()[44:] + bytes(32000)  # then a second of silence
        save(folder / "call.wav", call)
        save(folder / "mic.wav", bytes(len(call)))
        command: list[str | Path] = [cli, folder / "mic.wav", folder / "call.wav", folder / "data", folder / "out.json"]
        print(subprocess.run(command, env=environment, check=True, capture_output=True, text=True).stdout.strip())
        lines = json.loads((folder / "out.json").read_text(encoding="utf-8"))["lines"]
    for line in lines:
        print(f"  {line['speaker']}: {line['text']}")
    said, heard = (words(" ".join(x)) for x in (SENTENCES, [line["text"] for line in lines]))
    wrong = errors(said, heard) / len(said)
    speakers = {line["speaker"] for line in lines}
    print(f"{wrong:.1%} of words wrong, {len(speakers)} speakers, {count} voices on this Windows")
    if wrong > MOST_ERRORS or len(speakers) != min(count, 2):
        sys.exit("The transcript of the call isn't right.")


if __name__ == "__main__":
    main()
