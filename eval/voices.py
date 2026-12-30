"""Voice matching: save a voice from one recording, then try to recognise it in another (PRD 11.6).

  eval/.venv/bin/python eval/voices.py 1 2 3 4
Use the same name for the same person in every reference. Writes output/voices.md (private: it has names).
For one recording, --halves treats its two halves as two calls.
"""

from __future__ import annotations

import argparse
from collections import defaultdict

import numpy as np
import sherpa_onnx

import data
from speakers import VOICES

LOUD = 32768 * 10 ** (-45 / 20)  # -45 dBFS, for a 20 ms frame
QUIET = 10 ** (-50 / 20)
Session = tuple[str, str]  # recording (or half), person


def speech_level(levels: list[int]) -> float:
    """PRD 11.6 says -45 dBFS, but steady noise on the mic is louder than that. So also need 10 dB above the noise."""
    return max(LOUD, sorted(levels)[len(levels) // 20] * 10 ** (10 / 20)) if levels else LOUD


def is_clean(clip: np.ndarray, other_levels: list[int], is_mic: bool, loud: float = LOUD) -> bool:
    """The rules in PRD 11.6: long and loud enough, with the other track silent."""
    if len(clip) < 3 * data.RATE or float(np.sqrt(np.mean(clip**2))) <= QUIET:
        return False
    if other_levels and sum(v > loud for v in other_levels) / len(other_levels) > 0.02:
        return False
    if is_mic:
        edges = np.flatnonzero(np.diff(np.concatenate(([0], (clip == 0).astype(int), [0]))))
        if len(edges) and int((edges[1::2] - edges[::2]).max()) > data.RATE // 20:
            return False
    return True


def clips(recording: str, halves: bool) -> tuple[dict[Session, list[np.ndarray]], int]:
    """Clean clips of each person, 3 to 8 seconds long, and the number rejected."""
    reference = data.read_reference(recording)
    sound = {name: (data.read_audio(str(path)), data.loudness(path)) for name, path in data.tracks(recording).items()}
    speech = {name: data.split_at_pauses(levels, reference.start, reference.end) for name, (_, levels) in sound.items()}
    found: dict[Session, list[np.ndarray]] = defaultdict(list)
    rejected = 0
    for line in reference.lines:
        spans = {
            name: [(max(a, line.start), min(b, line.end)) for a, b in pieces if min(b, line.end) - max(a, line.start) > 0.2]
            for name, pieces in speech.items()
        }
        track = "mixed" if "mixed" in sound else "mic" if line.speaker in reference.mic else "system"
        if track not in sound:
            continue
        audio, _ = sound[track]
        parts = [audio[int(a * data.RATE) : int(b * data.RATE)] for a, b in spans[track]]
        if not parts:
            continue
        clip = np.concatenate(parts)[: 8 * data.RATE]
        frames = [slice(int(a / data.FRAME), int(b / data.FRAME)) for a, b in spans[track]]
        other = [v for name, (_, levels) in sound.items() if name != track for s in frames for v in levels[s]]
        loud = max((speech_level(levels) for name, (_, levels) in sound.items() if name != track), default=LOUD)
        if is_clean(clip, other, track == "mic", loud):
            half = " (first half)" if line.start < (reference.start + reference.end) / 2 else " (second half)"
            found[recording + (half if halves else ""), line.speaker].append(clip)
        else:
            rejected += 1
    return found, rejected


def match_person(scores: dict[str, float], enough: float, margin: float, alone: float) -> str | None:
    """People compete by their best print. None means 'Speaker N'."""
    ranked = sorted(scores.items(), key=lambda item: -item[1])
    if not ranked:
        return None
    if len(ranked) == 1:
        return ranked[0][0] if ranked[0][1] >= alone else None
    return ranked[0][0] if ranked[0][1] >= enough and ranked[0][1] - ranked[1][1] >= margin else None


def compare(prints: dict[Session, np.ndarray], enough: float, margin: float, alone: float) -> dict[str, int]:
    """Try each person against the voices saved in every other call, with and without their own voice saved."""
    count = {"right": 0, "unnamed": 0, "wrong": 0, "stranger unnamed": 0, "stranger named": 0}
    for (call, person), voice in prints.items():
        for saved_call in {c for c, _ in prints} - {call}:
            scores = {p: float(voice @ v) for (c, p), v in prints.items() if c == saved_call}
            if person in scores:
                got = match_person(scores, enough, margin, alone)
                count["right" if got == person else "unnamed" if got is None else "wrong"] += 1
                del scores[person]
            if scores:
                got = match_person(scores, enough, margin, alone)
                count["stranger unnamed" if got is None else "stranger named"] += 1
    return count


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("recordings", nargs="+", choices=(*data.PRACTICE, *data.CHOOSING, *data.FINAL))
    parser.add_argument("--halves", action="store_true")
    parser.add_argument("--final", action="store_true", help="allow 5 and 6; use once, after choosing")
    args = parser.parse_args()
    data.check_final(args.recordings, args.final)
    all_clips: dict[Session, list[np.ndarray]] = {}
    rejected = 0
    for recording in args.recordings:
        found, bad = clips(recording, args.halves)
        all_clips.update(found)
        rejected += bad
    out = [
        "# Voice matching",
        "",
        "Private: this has names. Don't commit or share it.",
        "",
        f"{sum(map(len, all_clips.values()))} clean clips used, {rejected} rejected (too short, too quiet or overlapped).",
        "",
    ]
    for voice, path in VOICES.items():
        tool = sherpa_onnx.SpeakerEmbeddingExtractor(sherpa_onnx.SpeakerEmbeddingExtractorConfig(model=str(path), num_threads=4))
        prints: dict[Session, np.ndarray] = {}
        for session, sounds in all_clips.items():
            vectors = []
            for clip in sounds:
                stream = tool.create_stream()
                stream.accept_waveform(data.RATE, clip)
                stream.input_finished()
                vector = np.array(tool.compute(stream))
                vectors.append(vector / np.linalg.norm(vector))
            mean = np.mean(vectors, axis=0)
            prints[session] = mean / np.linalg.norm(mean)
        pairs = [(a, b, float(prints[a] @ prints[b])) for a in prints for b in prints if a[0] < b[0]]
        same = sorted(s for a, b, s in pairs if a[1] == b[1])
        different = sorted(s for a, b, s in pairs if a[1] != b[1])
        out += [f"## {voice}", ""]
        for title, scores in (("Same person", same), ("Different people", different)):
            out.append(f"- {title}: " + (f"{scores[0]:.2f} to {scores[-1]:.2f} ({len(scores)} pairs)" if scores else "no pairs"))
        out += [
            "",
            "| Score needed | Lead needed | Right | Left unnamed | **Wrong name** | Stranger left unnamed | **Stranger named** |",
            "|---|---|---|---|---|---|---|",
        ]
        for enough, margin in ((0.70, 0.10), (0.60, 0.10), (0.50, 0.10), (0.40, 0.10)):
            row = compare(prints, enough, margin, enough + 0.10)
            out.append(f"| {enough:.2f} | {margin:.2f} | " + " | ".join(map(str, row.values())) + " |")
        out.append("")
    data.OUTPUT.mkdir(exist_ok=True)
    target = data.OUTPUT / "voices.md"
    target.write_text("\n".join(out), encoding="utf-8")
    print(f"Wrote {target}")


if __name__ == "__main__":
    main()
