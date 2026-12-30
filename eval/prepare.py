"""Convert a recording to 16 kHz WAV tracks, and make an empty reference to fill in.

python3.11 eval/prepare.py 1 ~/call.m4a               one file; its two tracks are mic and system
python3.11 eval/prepare.py 1 mic.wav system.wav       two files, mic first
python3.11 eval/prepare.py 1 --window 2:00 5:00       write references/1.txt to fill in
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

import data


def convert(source: Path, stream: int, target: Path) -> None:
    subprocess.run(
        [
            "ffmpeg",
            "-v",
            "error",
            "-n",
            "-i",
            str(source),
            "-map",
            f"0:a:{stream}",
            "-ac",
            "1",
            "-ar",
            str(data.RATE),
            "-c:a",
            "pcm_s16le",
            str(target),
        ],
        check=True,
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("recording", choices=(*data.CHOOSING, *data.FINAL))
    parser.add_argument("files", nargs="*", type=Path)
    parser.add_argument("--swap", action="store_true", help="the first track is the Mac sound, not the mic")
    parser.add_argument("--window", nargs=2, metavar=("START", "END"))
    args = parser.parse_args()
    folder = data.RECORDINGS / args.recording
    if args.files:
        if len(args.files) > 2:
            sys.exit("Give one or two files")
        sources = []
        for file in args.files:
            probe = subprocess.run(
                ["ffprobe", "-v", "error", "-select_streams", "a", "-show_entries", "stream=index", "-of", "json", str(file)],
                check=True,
                capture_output=True,
                text=True,
            )
            sources += [(file, k) for k in range(len(json.loads(probe.stdout)["streams"]))]
        if len(sources) not in (1, 2):
            sys.exit(f"Found {len(sources)} audio tracks; expected 1 or 2")
        names = ["mixed"] if len(sources) == 1 else ["system", "mic"] if args.swap else ["mic", "system"]
        folder.mkdir(parents=True, exist_ok=True)
        if any(folder.glob("*.wav")):
            sys.exit(f"{folder} already has audio. Remove it yourself first if you want to replace it.")
        for (file, stream), name in zip(sources, names, strict=True):
            convert(file, stream, folder / f"{name}.wav")
        print(f"Saved {', '.join(names)}. Listen to check that 'mic' is your voice; if not, redo with --swap.")
    if args.window:
        start, end = map(data.seconds, args.window)
        target = data.REFERENCES / f"{args.recording}.txt"
        if target.exists():
            sys.exit(f"{target} already exists")
        starts = sorted(
            (a, name)
            for name, path in data.tracks(args.recording).items()
            for a, _ in data.split_at_pauses(data.loudness(path), start, end, 0.7)
        )
        data.REFERENCES.mkdir(exist_ok=True)
        rows = [
            f"window {args.window[0]} {args.window[1]}",
            "# On the next line, write the name of the person on the mic (you). Delete the line if there is one mixed track.",
            "mic ",
            "# After each time, write the speaker's name before the colon and exactly what was said after it.",
            "# Tamil in Tamil script, English in English letters. Write spoken forms as spoken (பண்ணுங்க).",
            "# Add a line when the speaker changes. Leave noise lines empty.",
            *(f"[{data.stamp(a)}] : " for a, _ in starts),
        ]
        target.write_text("\n".join(rows) + "\n", encoding="utf-8")
        print(f"Fill in {target}")
    if not args.files and not args.window:
        parser.error("give files, --window, or both")


if __name__ == "__main__":
    main()
