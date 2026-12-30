"""Indic-Transcribe Flex, INT8 ONNX, on the CPU: the build meant for Windows.

usage: model_flex_onnx.py <model folder> <jobs.json>
"""

from __future__ import annotations

import json
import sys
import time
from pathlib import Path

import numpy as np
import onnxruntime as ort

from data import EVAL, RATE, read_audio

# <|startofcontext|><|startoftranscript|><|emo:undefined|><|ta|><|ta|><|pnc|><|itn|>... = Tamil, mixed script
PROMPT = [7, 4, 18, 185, 185, 5, 8, 11, 13, 15]
END, SPECIAL, MOST_TOKENS = 3, 1152, 256
# The window and mel filters come with the Core model and are the same for Flex.
FRONTEND = EVAL / "models/indic-transcribe-core-coreml-int8/native-assets/frontend.bin"


def features(audio: np.ndarray, window: np.ndarray, filters: np.ndarray) -> np.ndarray:
    """Log-mel features, normalised per band. Same steps as Muesli's BodhanFrontend (MIT)."""
    if len(audio) < RATE:
        left = (RATE - len(audio)) // 2
        audio = np.pad(audio, (left, RATE - len(audio) - left))
    count = len(audio) // 160 + 1
    sharp = np.append(audio[:1], audio[1:] - 0.97 * audio[:-1])
    padded = np.pad(sharp, 256, mode="reflect")
    frames = np.stack([padded[k * 160 + 56 : k * 160 + 456] for k in range(count)]) * window
    power = np.abs(np.fft.rfft(np.pad(frames, ((0, 0), (56, 56))), 512)) ** 2
    mel = np.log(filters @ power.T + 2.0**-24)
    mel -= mel.mean(axis=1, keepdims=True)
    return (mel / (mel.std(axis=1, ddof=1, keepdims=True) + 1e-5)).astype(np.float32)


def main() -> None:
    folder, jobs_file = Path(sys.argv[1]) / "model", sys.argv[2]
    jobs = json.loads(Path(jobs_file).read_text(encoding="utf-8"))
    start = time.monotonic()
    options = ort.SessionOptions()
    options.intra_op_num_threads = 4
    encoder, decoder = (
        ort.InferenceSession(str(folder / f"{n}.onnx"), options, providers=["CPUExecutionProvider"])
        for n in ("encoder", "decoder")
    )
    pieces = json.loads((folder / "bodhan_vocab.json").read_text(encoding="utf-8"))
    constants = np.fromfile(FRONTEND, dtype="<f4")
    window, filters = constants[:400], constants[400:].reshape(128, 257)
    print(json.dumps({"load_seconds": time.monotonic() - start}), flush=True)
    for job in jobs:
        start = time.monotonic()
        mel = features(read_audio(job["wav"], job["start"], job["end"]), window, filters)
        hidden = encoder.run(["hidden_states"], {"feats": mel[None]})[0]
        ids = list(PROMPT)
        row: dict[str, str] = {}
        for _ in range(MOST_TOKENS):
            logits = decoder.run(["logits"], {"input_ids": np.array([ids], dtype=np.int64), "encoder_hidden_states": hidden})[0]
            token = int(np.argmax(logits.reshape(-1, logits.shape[-1])[-1]))
            if token == END:
                break
            ids.append(token)
        else:
            row["error"] = "Reached the token limit"
        text = "".join(pieces[t] for t in ids[len(PROMPT) :] if t >= SPECIAL).replace("▁", " ").strip()
        print(json.dumps({"text": "" if row else text, "seconds": time.monotonic() - start, **row}), flush=True)


if __name__ == "__main__":
    main()
