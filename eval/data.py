"""Private files: recordings, references and outputs. All three folders are ignored by git."""

from __future__ import annotations

import re
import sys
import warnings
import wave
from dataclasses import dataclass
from pathlib import Path
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    import numpy as np

with warnings.catch_warnings():
    warnings.simplefilter("ignore", DeprecationWarning)
    import audioop  # in the standard library up to Python 3.12

EVAL = Path(__file__).parent
RECORDINGS, REFERENCES, OUTPUT = EVAL / "recordings", EVAL / "references", EVAL / "output"
CHOOSING, FINAL = ("1", "2", "3", "4"), ("5", "6")
PRACTICE = ("practice", "practice-long", "practice-hard", "practice-second")  # computer voices, see practice.py
RATE = 16000
FRAME = 0.02
MAX_PIECE = 28.0  # Indic-Transcribe accepts at most 30 seconds


@dataclass(frozen=True)
class Turn:
    start: float
    end: float
    speaker: str


@dataclass(frozen=True)
class Line:
    start: float
    end: float
    speaker: str
    text: str


@dataclass(frozen=True)
class Reference:
    start: float
    end: float
    lines: list[Line]
    mic: frozenset[str] = frozenset()  # people recorded by the mic; empty for a mixed recording


def seconds(stamp: str) -> float:
    total = 0.0
    for part in stamp.split(":"):
        total = total * 60 + float(part)
    return total


def stamp(value: float) -> str:
    return f"{int(value // 60)}:{value % 60:04.1f}"


def read_reference(recording: str) -> Reference:
    """Format: a 'window 2:00 5:00' row, a 'mic Name' row (who is on the mic track), then rows like '[2:03.5] Name: words'."""
    path = REFERENCES / f"{recording}.txt"
    if not path.exists():
        sys.exit(
            f"No reference for recording {recording}. Make one with: python3.11 eval/prepare.py {recording} --window START END"
        )
    window: tuple[float, float] | None = None
    rows: list[tuple[float, str, str]] = []
    mic: frozenset[str] = frozenset()
    for number, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        row = raw.strip()
        if not row or row.startswith("#"):
            continue
        if found := re.fullmatch(r"window\s+([\d:.]+)\s+([\d:.]+)", row):
            window = seconds(found[1]), seconds(found[2])
        elif found := re.fullmatch(r"mic\s+([^\[]+)", row):
            mic = frozenset(name.strip() for name in found[1].split(","))
        elif found := re.fullmatch(r"\[([\d:.]+)\]\s*([^:]*?)\s*:\s*(.*)", row):
            if found[2] and found[3]:
                rows.append((seconds(found[1]), found[2], found[3]))
            elif found[2] or found[3]:
                sys.exit(f"{path.name} line {number}: a name and words are both needed (leave both empty for noise)")
        else:
            sys.exit(f"{path.name} line {number}: expected '[minutes:seconds] Name: words'")
    if not window or not rows:
        sys.exit(f"{path.name}: needs a 'window start end' row and at least one filled line")
    if not mic and (RECORDINGS / recording / "mic.wav").exists():
        sys.exit(f"{path.name}: add a 'mic Name' row, with the name of the person on the mic track")
    if unknown := mic - {row[1] for row in rows}:
        sys.exit(f"{path.name}: {', '.join(sorted(unknown))} is in the mic row but in no line")
    rows.sort(key=lambda r: r[0])
    if rows[0][0] < window[0] - 0.5 or rows[-1][0] >= window[1]:
        sys.exit(f"{path.name}: some lines start outside the window")
    ends = [r[0] for r in rows[1:]] + [window[1]]
    return Reference(*window, [Line(r[0], end, r[1], r[2]) for r, end in zip(rows, ends, strict=True)], mic)


def tracks(recording: str) -> dict[str, Path]:
    folder = RECORDINGS / recording
    found = {name: folder / f"{name}.wav" for name in ("mic", "system", "mixed") if (folder / f"{name}.wav").exists()}
    if not found:
        sys.exit(f"No mic.wav, system.wav or mixed.wav in {folder}. Run prepare.py first.")
    return found


def check_final(recordings: list[str], allowed: bool) -> None:
    if set(recordings) & set(FINAL) and not allowed:
        sys.exit("Recordings 5 and 6 are for the final check only. Add --final once a model is chosen.")


def read_audio(path: str, start: float = 0, end: float | None = None) -> np.ndarray:
    """Samples from -1 to 1. Needs numpy, so only the scripts that run in .venv use it."""
    import numpy

    with wave.open(path) as audio:
        first = int(start * RATE)
        last = audio.getnframes() if end is None else min(int(end * RATE), audio.getnframes())
        audio.setpos(first)
        return numpy.frombuffer(audio.readframes(last - first), dtype=numpy.int16).astype(numpy.float32) / 32768


def loudness(path: Path) -> list[int]:
    """Loudness of each 20 ms frame."""
    with wave.open(str(path)) as audio:
        if (audio.getframerate(), audio.getnchannels(), audio.getsampwidth()) != (RATE, 1, 2):
            sys.exit(f"{path} must be 16 kHz, mono, 16-bit. Use prepare.py.")
        step, levels = int(RATE * FRAME), []
        while data := audio.readframes(step):
            levels.append(audioop.rms(data, 2))
    return levels


def split_at_pauses(levels: list[int], start: float, end: float, pause: float = 0.3) -> list[tuple[float, float]]:
    """Speech pieces of at most 28 seconds, cut at pauses. Silence is left out."""
    first, last = int(start / FRAME), min(len(levels), int(end / FRAME))
    part = levels[first:last]
    if not part:
        return []
    ranked = sorted(part)
    floor, top = ranked[len(ranked) // 20], ranked[len(ranked) * 95 // 100]
    # Above steady noise by 6 dB, or it gets cut into pieces and the model invents words. 20 is about -64 dBFS.
    threshold = max(floor + (top - floor) * 0.06, floor * 2, 20)
    gap = max(1, round(pause / FRAME))
    spans: list[list[int]] = []
    for i, level in enumerate(part):
        if level > threshold:
            if spans and i - spans[-1][1] <= gap:
                spans[-1][1] = i + 1
            else:
                spans.append([i, i + 1])
    pieces: list[tuple[float, float]] = []
    longest = int(MAX_PIECE / FRAME) - 15
    for a, b in (s for s in spans if s[1] - s[0] >= 5):  # ignore clicks under 0.1 s
        while b - a > longest:  # no pause: cut at the quietest frame of the last 8 seconds
            cut = min(range(a + longest - 400, a + longest), key=lambda k: part[k])
            pieces.append(((first + a) * FRAME, (first + cut) * FRAME))
            a = cut
        pieces.append(((first + a) * FRAME, (first + b) * FRAME))
    # Keep a little sound on both sides, without running into the neighbour
    out = []
    for i, (left, right) in enumerate(pieces):
        before = pieces[i - 1][1] if i else start
        after = pieces[i + 1][0] if i + 1 < len(pieces) else end
        out.append((max(left - 0.1, (left + before) / 2, start), min(right + 0.16, (right + after) / 2, end)))
    return out
