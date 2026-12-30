"""Speech models. Each runs as its own process, so its time and memory can be measured."""

from __future__ import annotations

import json
import re
import subprocess
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path

from data import EVAL

MODELS = EVAL / "models"  # ignored by git
RUNNER = EVAL / "flex-mac/.build/release/flex-runner"
MUESLI = Path.home() / ".cache/muesli/models"


@dataclass(frozen=True)
class Job:
    wav: str
    start: float
    end: float


@dataclass(frozen=True)
class Result:
    rows: list[dict]  # one per job: text, seconds and maybe error
    load_seconds: float
    seconds: float
    peak_memory_gb: float


def _bodhan(name: str, script: str) -> list[str]:
    folder = f"indic-transcribe-{name}-coreml-int8"
    root = next((p for p in (MODELS / folder, MUESLI / folder) if p.exists()), None)
    if root is None:
        raise SystemExit(f"The {name} model isn't downloaded. It should be in {MODELS / folder}")
    if not RUNNER.exists():
        raise SystemExit("Build the runner first: swift build -c release --package-path eval/flex-mac")
    return [str(RUNNER), name, str(root), script]


def _python(script: str, folder: str, *options: str) -> list[str]:
    python = EVAL / ".venv/bin/python"
    if not (MODELS / folder).exists():
        raise SystemExit(f"{folder} isn't downloaded. Run download.py first.")
    return [str(python), str(EVAL / script), str(MODELS / folder), *options]


ENGINES = {
    "flex-mixed": lambda: _bodhan("flex", "mixed"),
    "flex-native": lambda: _bodhan("flex", "native"),
    "flex-romanized": lambda: _bodhan("flex", "romanized"),  # Tamil in English letters
    "core": lambda: _bodhan("core", "native"),
    "flex-onnx": lambda: _python("model_flex_onnx.py", "indic-transcribe-flex-int8-onnx"),
    "whisper-turbo": lambda: _python("model_whisper.py", "whisper-large-v3-turbo", "ta"),
    "whisper-turbo-auto": lambda: _python("model_whisper.py", "whisper-large-v3-turbo", "auto"),
}


def run(engine: str, jobs: list[Job]) -> Result:
    """The command gets a jobs file, prints a load_seconds row, then one JSON row per job."""
    with tempfile.NamedTemporaryFile("w", suffix=".json") as file:
        json.dump([vars(job) for job in jobs], file)
        file.flush()
        start = time.monotonic()
        done = subprocess.run(["/usr/bin/time", "-l", *ENGINES[engine](), file.name], capture_output=True, text=True)
        took = time.monotonic() - start
    if done.returncode:
        raise SystemExit(f"{engine} failed:\n{done.stderr[-1500:]}")
    first, *rows = [json.loads(line) for line in done.stdout.splitlines()]
    if len(rows) != len(jobs):
        raise SystemExit(f"{engine} returned {len(rows)} results for {len(jobs)} pieces")
    peaks = re.findall(r"(\d+)\s+(?:maximum resident set size|peak memory footprint)", done.stderr)
    return Result(rows, first["load_seconds"], took, max(map(int, peaks), default=0) / 1e9)
