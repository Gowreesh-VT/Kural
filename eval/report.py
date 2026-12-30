"""Score every run and write output/report.md (private: it quotes the transcripts).

python3.11 eval/report.py
"""

from __future__ import annotations

import json
import random
from collections import Counter
from dataclasses import dataclass, field

import data
from text import Op, Word, align, is_near, load_same_words, map_speakers, match, normalise, script


@dataclass
class Score:
    """Counts for each reference line, so whole lines can be resampled."""

    words: Counter[int] = field(default_factory=Counter)
    errors: Counter[int] = field(default_factory=Counter)
    near: int = 0  # errors that are a small difference between two Tamil words
    placed: int = 0
    wrong_speaker: int = 0
    english: int = 0
    english_kept: int = 0
    mistakes: Counter[tuple[str, str]] = field(default_factory=Counter)
    other_script: Counter[tuple[str, str]] = field(default_factory=Counter)


def score(reference: data.Reference, pieces: list[dict], same: set[frozenset[str]]) -> Score:
    """Each track is compared on its own, because people on different tracks may talk at the same time."""
    ref: list[Word] = []
    hyp: list[Word] = []
    ops: list[Op] = []
    for on_mic in (True, False):
        said_here = [
            Word(w, line.speaker, i)
            for i, line in enumerate(reference.lines)
            if (line.speaker in reference.mic) == on_mic
            for w in normalise(line.text)
        ]
        found_here = [
            Word(w, speaker)
            for piece in pieces
            if (piece["track"] == "mic") == on_mic
            for raw, speaker in piece["words"]
            for w in normalise(raw)
        ]
        for op in align([w.text for w in said_here], [w.text for w in found_here], same):
            ops.append(Op(tuple(i + len(ref) for i in op.ref), tuple(j + len(hyp) for j in op.hyp), op.errors))
        ref += said_here
        hyp += found_here
    people = map_speakers(ref, hyp, ops)
    out, line = Score(), ref[0].line
    for op in ops:
        if op.ref:
            line = ref[op.ref[0]].line
            out.words[line] += len(op.ref)
        out.errors[line] += op.errors
        said, got = " ".join(ref[i].text for i in op.ref), " ".join(hyp[j].text for j in op.hyp)
        if op.errors:
            out.near += is_near(said, got)
            out.mistakes[said or "(nothing)", got or "(missed)"] += 1
        elif said != got and match(said, got, same) == "script":
            out.other_script[said, got] += 1
        if op.ref and op.hyp:
            out.placed += len(op.ref)
            if people.get(hyp[op.hyp[0]].speaker) != ref[op.ref[0]].speaker:
                out.wrong_speaker += len(op.ref)
            if not op.errors and script(said) == "english":
                out.english += 1
                out.english_kept += script(got) == "english"
    return out


def error_range(scores: list[Score], rounds: int = 2000) -> tuple[float, float, float]:
    """Error rate, with a 95% range from resampling lines (bootstrap)."""
    lines = [(s.errors[i], s.words[i]) for s in scores for i in s.words]
    total = sum(w for _, w in lines)
    rng, rates = random.Random(1), []
    for _ in range(rounds):
        picked = rng.choices(lines, k=len(lines))
        rates.append(sum(e for e, _ in picked) / max(1, sum(w for _, w in picked)))
    rates.sort()
    return sum(e for e, _ in lines) / max(1, total), rates[int(rounds * 0.025)], rates[int(rounds * 0.975)]


def percent(part: float, whole: float) -> str:
    return f"{100 * part / whole:.1f}%" if whole else "-"


def gate(rate: float) -> str:
    if rate <= 0.20:
        return "20% or less: continue, if you also find the text good enough to use"
    if rate <= 0.30:
        return "20% to 30%: try a fine-tuned model or dictionary hints, then test again"
    return "over 30%: stop and reconsider"


def main() -> None:
    same = load_same_words()
    groups: dict[str, dict[str, tuple[dict, Score]]] = {}
    for path in sorted(data.OUTPUT.glob("*/run-*.json")):
        run = json.loads(path.read_text(encoding="utf-8"))
        name = path.stem.removeprefix("run-")
        groups.setdefault(name, {})[path.parent.name] = (run, score(data.read_reference(path.parent.name), run["pieces"], same))
    if not groups:
        raise SystemExit("No runs yet. Use run.py first.")
    out = ["# Phase 0 report", "", "Private: this quotes the calls. Don't commit or share it.", ""]
    choosing: dict[str, tuple[float, float, float]] = {}
    for title, ids in (
        ("Recordings 1 to 4: choosing", data.CHOOSING),
        ("Recordings 5 and 6: final check", data.FINAL),
        *((f"Practice call '{name}' (computer voices; doesn't count)", (name,)) for name in data.PRACTICE),
    ):
        rows = []
        for name, runs in groups.items():
            used = {k: v for k, v in runs.items() if k in ids}
            if not used:
                continue
            scores = [s for _, s in used.values()]
            rate, low, high = error_range(scores)
            if ids == data.CHOOSING and len(used) == len(ids):
                choosing[name] = rate, low, high
            meta = [r for r, _ in used.values()]
            speed = sum(r["audio_seconds"] for r in meta) / max(0.001, sum(r["seconds"] for r in meta))
            rows.append(
                (
                    rate,
                    f"| {name} | {', '.join(sorted(used))} | {100 * rate:.1f}% ({100 * low:.1f}-{100 * high:.1f}) | "
                    f"{percent(sum(s.near for s in scores), sum(sum(s.words.values()) for s in scores))} | "
                    f"{percent(sum(s.wrong_speaker for s in scores), sum(s.placed for s in scores))} | "
                    f"{percent(sum(s.english_kept for s in scores), sum(s.english for s in scores))} | "
                    f"{speed:.0f}x | {max(r['load_seconds'] for r in meta):.0f} s | "
                    f"{max(r['peak_memory_gb'] for r in meta):.1f} GB | "
                    f"{sum(1 for r in meta for p in r['pieces'] if p['error'])} |",
                )
            )
        if rows:
            out += [
                f"## {title}",
                "",
                "| Run | Recordings | Word errors (95% range) | Small Tamil differences | Wrong speaker "
                "| English in English letters | Speed | Load | Peak memory | Failed pieces |",
                "|---|---|---|---|---|---|---|---|---|---|",
                *(row for _, row in sorted(rows)),
                "",
            ]
    if choosing:
        best = min(choosing, key=lambda n: choosing[n][0])
        equal = [n for n in choosing if n != best and choosing[n][1] <= choosing[best][2]]
        out += [
            "## Gate",
            "",
            f"- Lowest word errors: **{best}**, {gate(choosing[best][0])}.",
            f"- Ranges overlap, so treat as equal and take the simplest or lightest: {', '.join(equal) or 'none'}.",
        ]
        final = [v for k, v in groups[best].items() if k in data.FINAL]
        if len(final) == len(data.FINAL):
            change = error_range([s for _, s in final])[0] - choosing[best][0]
            out.append(
                f"- Final check: {100 * change:+.1f} points. "
                + ("Don't trust the choice yet; add recordings." if change > 0.05 else "Within 5 points.")
            )
        else:
            out.append("- Final check on recordings 5 and 6: not done, so Phase 0 isn't finished.")
    else:
        out += ["## Gate", "", "Not decided: no run covers all of recordings 1 to 4."]
    out += [
        "",
        "## Check these by hand",
        "",
        "'Accepted' words are in the other script and sound alike, so they count as right. "
        "If one is wrong, tell me; if a mistake is really the same word, add it to same_words.txt.",
        "",
    ]
    for name, runs in groups.items():
        out += [f"### {name}", ""]
        for title, pick in (("Mistakes", "mistakes"), ("Accepted", "other_script")):
            total: Counter[tuple[str, str]] = Counter()
            for _, s in runs.values():
                total += getattr(s, pick)
            shown = "; ".join(f"{a} → {b}" + (f" ×{n}" if n > 1 else "") for (a, b), n in total.most_common(60))
            out += [f"- {title}: {shown or 'none'}"]
        out.append("")
    target = data.OUTPUT / "report.md"
    target.write_text("\n".join(out), encoding="utf-8")
    print(f"Wrote {target}")


if __name__ == "__main__":
    main()
