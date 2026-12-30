"""Transcribe a recording's reference window with one model, in one of two orders.

  python3.11 eval/run.py flex-mixed 1 2 3 4
  python3.11 eval/run.py flex-mixed 1 --order speakers-first --speakers reference

text-first: cut at pauses, transcribe, then give each word to a speaker by time.
speakers-first: find who spoke when, then transcribe each turn.
--speakers: 'none', 'reference' (true turns: the best result possible), or the name of a
file made by a speaker tool, output/<recording>/speakers-<name>.json = {"track": [[start, end, "id"]]}
"""

from __future__ import annotations

import argparse
import json
import sys

import data
import engines
from data import Turn


def read_turns(recording: str, source: str, reference: data.Reference, track: str) -> list[Turn]:
    if source == "none":
        return []
    if source == "reference":
        return [Turn(line.start, line.end, line.speaker) for line in reference.lines if line.speaker not in reference.mic]
    path = data.OUTPUT / recording / f"speakers-{source}.json"
    if not path.exists():
        sys.exit(f"{path} is missing. Run speakers.py first.")
    return [Turn(*row) for row in json.loads(path.read_text(encoding="utf-8")).get(track, [])]


def join_turns(turns: list[Turn], start: float, end: float) -> list[Turn]:
    """Join a speaker's neighbouring turns, then cut long ones to 28 seconds."""
    joined: list[Turn] = []
    for turn in sorted(turns, key=lambda t: t.start):
        a, b = max(turn.start, start), min(turn.end, end)
        if b - a < 0.1:
            continue
        last = joined[-1] if joined else None
        if last and last.speaker == turn.speaker and a - last.end <= 0.7 and b - last.start <= data.MAX_PIECE:
            joined[-1] = Turn(last.start, max(last.end, b), last.speaker)
        else:
            joined.append(Turn(a, b, turn.speaker))
    out = []
    for turn in joined:
        a = turn.start
        while turn.end - a > data.MAX_PIECE:
            out.append(Turn(a, a + data.MAX_PIECE, turn.speaker))
            a += data.MAX_PIECE
        out.append(Turn(a, turn.end, turn.speaker))
    return out


def speaker_at(time: float, turns: list[Turn], default: str) -> str:
    if not turns:
        return default
    return min(turns, key=lambda t: max(t.start - time, time - t.end, 0)).speaker


def spread_words(text: str, spans: list[tuple[float, float]]) -> list[tuple[str, float]]:
    """Guess each word's middle time from its length, over the parts with sound. For models without word times."""
    words = text.split()
    letters, length = sum(map(len, words)), sum(b - a for a, b in spans)
    at, out = 0.0, []
    for word in words:
        left = length * (at + len(word) / 2) / letters
        for a, b in spans:
            if left <= b - a:
                break
            left -= b - a
        out.append((word, min(a + left, b)))
        at += len(word)
    return out


def run_one(engine: str, recording: str, order: str, speakers: str, pause: float) -> None:
    reference = data.read_reference(recording)
    jobs: list[engines.Job] = []
    about: list[tuple[str, str, list[Turn]]] = []
    sound: dict[str, list[tuple[float, float]]] = {}
    for track, wav in data.tracks(recording).items():
        # The mic is one person (SPK-1). Voices on other tracks need separating.
        turns = [] if track == "mic" else read_turns(recording, speakers, reference, track)
        levels = data.loudness(wav)
        pieces = data.split_at_pauses(levels, reference.start, reference.end, pause)
        sound[str(wav)] = data.split_at_pauses(levels, reference.start, reference.end)
        if order == "speakers-first" and turns:
            spans = join_turns(turns, reference.start, reference.end)
            jobs += [engines.Job(str(wav), s.start, s.end) for s in spans]
            about += [(track, s.speaker, []) for s in spans]
        else:
            jobs += [engines.Job(str(wav), a, b) for a, b in pieces]
            about += [(track, track, turns)] * len(pieces)
    if not jobs:
        sys.exit(f"Recording {recording}: no speech found in the window")
    result = engines.run(engine, jobs)
    found: list[dict] = []
    for job, (track, speaker, turns), row in zip(jobs, about, result.rows, strict=True):
        if row.get("words"):  # the model gave word times
            timed = [(word, job.start + (a + b) / 2) for word, a, b in row["words"]]
        else:
            inside = [(max(a, job.start), min(b, job.end)) for a, b in sound[job.wav] if a < job.end and b > job.start]
            timed = spread_words(row["text"], inside or [(job.start, job.end)])
        words = [[word, speaker_at(at, turns, speaker)] for word, at in timed]
        found.append({"start": job.start, "end": job.end, "track": track, "words": words, "error": row.get("error")})
    found.sort(key=lambda p: p["start"])
    folder = data.OUTPUT / recording
    folder.mkdir(parents=True, exist_ok=True)
    name = f"{engine}--{order}--{speakers}--{pause:g}"
    (folder / f"run-{name}.json").write_text(
        json.dumps(
            {
                "engine": engine,
                "order": order,
                "speakers": speakers,
                "pause": pause,
                "audio_seconds": sum(j.end - j.start for j in jobs),
                "load_seconds": result.load_seconds,
                "seconds": sum(r["seconds"] for r in result.rows),
                "peak_memory_gb": result.peak_memory_gb,
                "pieces": found,
            },
            ensure_ascii=False,
            indent=1,
        ),
        encoding="utf-8",
    )
    failed = sum(1 for p in found if p["error"])
    print(f"{recording}: {name}, {len(jobs)} pieces, {failed} failed")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("engine", choices=engines.ENGINES)
    parser.add_argument("recordings", nargs="+", choices=(*data.PRACTICE, *data.CHOOSING, *data.FINAL))
    parser.add_argument("--order", choices=("text-first", "speakers-first"), default="text-first")
    parser.add_argument("--speakers", default="none")
    parser.add_argument("--pause", type=float, default=0.3, help="shortest pause to cut at, in seconds")
    parser.add_argument("--final", action="store_true", help="allow 5 and 6; use once, after choosing a model")
    args = parser.parse_args()
    data.check_final(args.recordings, args.final)
    if args.order == "speakers-first" and args.speakers == "none":
        sys.exit("speakers-first needs --speakers")
    for recording in args.recordings:
        run_one(args.engine, recording, args.order, args.speakers, args.pause)


if __name__ == "__main__":
    main()
