"""Whisper through MLX (Mac). usage: model_whisper.py <model folder> <ta|auto> <jobs.json>"""

from __future__ import annotations

import json
import sys
import time

import mlx.core as mx
import mlx_whisper
from mlx_whisper.transcribe import ModelHolder

from data import read_audio


def main() -> None:
    folder, language, jobs_file = sys.argv[1:]
    with open(jobs_file, encoding="utf-8") as file:
        jobs = json.load(file)
    start = time.monotonic()
    ModelHolder.get_model(folder, mx.float16)
    print(json.dumps({"load_seconds": time.monotonic() - start}), flush=True)
    for job in jobs:
        start = time.monotonic()
        audio = read_audio(job["wav"], job["start"], job["end"])
        out = mlx_whisper.transcribe(
            audio,
            path_or_hf_repo=folder,
            language=None if language == "auto" else language,
            word_timestamps=True,
            condition_on_previous_text=False,
            verbose=None,
        )
        words = [[w["word"].strip(), float(w["start"]), float(w["end"])] for s in out["segments"] for w in s.get("words", [])]
        print(json.dumps({"text": out["text"].strip(), "words": words, "seconds": time.monotonic() - start}), flush=True)


if __name__ == "__main__":
    main()
