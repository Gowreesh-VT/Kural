"""Run recordings through Kural's own engine, so report.py can compare it with the Phase 0 runs.

  cargo build --release --manifest-path engine/Cargo.toml
  swift build -c release --package-path apps/mac/Worker
  python3.11 eval/kural.py practice practice-second

The whole call is handed over at once, so the time shown is with no help from work done during the call.
With --windows the speech model is the one for Windows (ONNX, on the processor), in the Rust helper.
With --live it is the time a user would wait after a real call.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import tempfile
from pathlib import Path

import data

ROOT = data.EVAL.parent
SPEECH = ROOT / "apps/mac/Worker/.build/release/kural-worker"
FLEX = Path.home() / ".cache/muesli/models/indic-transcribe-flex-coreml-int8"
MODELS = data.EVAL / "models"
WINDOWS_FLEX = Path(os.environ.get("KURAL_WINDOWS_FLEX", MODELS / "indic-transcribe-flex-int8-pc"))
VOICES = (
    ROOT / "engine/target/release/kural-worker",
    MODELS / "sherpa-onnx-pyannote-segmentation-3-0/model.onnx",
    MODELS / "wespeaker_en_voxceleb_resnet34_LM.onnx",
)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("recordings", nargs="+", choices=(*data.PRACTICE, *data.CHOOSING, *data.FINAL))
    parser.add_argument("--threshold", default="0.5", help="for speakers; lower finds more people")
    parser.add_argument("--step", default="0.25", help="for speakers; smaller is slower")
    parser.add_argument("--windows", action="store_true", help="use the speech helper and model for Windows")
    parser.add_argument("--live", action="store_true", help="time only what is left when a call ends")
    parser.add_argument("--final", action="store_true", help="allow 5 and 6; use once, after choosing")
    args = parser.parse_args()
    data.check_final(args.recordings, args.final)
    environment = os.environ | {
        "KURAL_SPEECH": f"{VOICES[0]} speech {WINDOWS_FLEX}" if args.windows else f"{SPEECH} {FLEX}",
        "KURAL_VOICES": " ".join(map(str, (*VOICES, args.threshold, args.step))),
    }
    if args.live:
        environment["KURAL_LIVE"] = "1"
    for recording in args.recordings:
        tracks = data.tracks(recording)
        reference = data.read_reference(recording)
        with tempfile.TemporaryDirectory() as folder:  # holds a copy of the call, so it must not stay
            out = Path(folder) / "out.json"
            command: list[str | Path] = [
                ROOT / "engine/target/release/kural-cli",
                tracks["mic"],
                tracks["system"],
                f"{folder}/data",
                out,
            ]
            print(recording, subprocess.run(command, env=environment, check=True, capture_output=True, text=True).stdout.strip())
            result = json.loads(out.read_text(encoding="utf-8"))
        pieces = [
            {
                "start": line["start_ms"] / 1000,
                "end": line["end_ms"] / 1000,
                "track": "mic" if line["speaker"] == "You" else "system",
                "words": [[word, line["speaker"]] for word in line["text"].split()],
                "error": "failed" if line["failed"] else None,
            }
            for line in result["lines"]
            if reference.start * 1000 <= (line["start_ms"] + line["end_ms"]) / 2 <= reference.end * 1000
        ]
        folder_out = data.OUTPUT / recording
        folder_out.mkdir(parents=True, exist_ok=True)
        run = {
            "engine": "kural-windows" if args.windows else "kural",
            "audio_seconds": sum(p["end"] - p["start"] for p in pieces),
            "load_seconds": 0,
            "seconds": result["seconds"],
            "peak_memory_gb": 0,
            "pieces": pieces,
        }
        path = folder_out / f"run-{run['engine']}--{args.threshold}--{args.step}.json"
        path.write_text(json.dumps(run, ensure_ascii=False, indent=1), encoding="utf-8")


if __name__ == "__main__":
    main()
