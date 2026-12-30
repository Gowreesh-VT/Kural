"""Compare a transcript with the reference: word errors, script and speakers."""

from __future__ import annotations

import re
import unicodedata
from dataclasses import dataclass
from difflib import SequenceMatcher
from functools import cache
from pathlib import Path

SAME_WORDS_FILE = Path(__file__).with_name("same_words.txt")


@dataclass(frozen=True)
class Word:
    text: str
    speaker: str
    line: int = 0  # reference line, used to resample whole lines


@dataclass(frozen=True)
class Op:
    """One step of the alignment. `ref` or `hyp` is empty for a missed or invented word."""

    ref: tuple[int, ...]
    hyp: tuple[int, ...]
    errors: int


def normalise(text: str) -> list[str]:
    """Lower-case NFC words, without punctuation."""
    text = unicodedata.normalize("NFC", text).lower().replace("’", "'")
    text = re.sub(r"(?<=[a-z])'(?=[a-z])", "", text)  # don't -> dont
    text = re.sub("[\u200b-\u200d\ufeff]", "", text)
    text = re.sub(r"(?<=\d)\s*%", " percent", re.sub(r"(?<=\d),(?=\d)", "", text))
    text = re.sub(r"\b0?(\d{1,2}):00\b", r"\1", text)  # 04:00 -> 4
    return "".join(c if unicodedata.category(c)[0] in "LNM" else " " for c in text).split()


_NUMBERS = {
    word: value
    for value, words in {
        0: "zero",
        1: "one ஒரு ஒன்று ஒண்ணு",
        2: "two இரண்டு ரெண்டு",
        3: "three மூன்று மூணு",
        4: "four நான்கு நாலு",
        5: "five ஐந்து அஞ்சு",
        6: "six ஆறு",
        7: "seven ஏழு",
        8: "eight எட்டு",
        9: "nine ஒன்பது ஒம்பது",
        10: "ten பத்து",
        11: "eleven பதினொன்று பதினொண்ணு",
        12: "twelve பன்னிரண்டு பன்னெண்டு",
        13: "thirteen பதிமூன்று பதிமூணு",
        14: "fourteen பதினான்கு பதினாலு",
        15: "fifteen பதினைந்து பதினஞ்சு",
        16: "sixteen பதினாறு",
        17: "seventeen பதினேழு",
        18: "eighteen பதினெட்டு",
        19: "nineteen பத்தொன்பது பத்தொம்பது",
        20: "twenty இருபது",
        30: "thirty முப்பது",
        40: "forty நாற்பது நாப்பது",
        50: "fifty ஐம்பது அம்பது",
        60: "sixty அறுபது",
        70: "seventy எழுபது",
        80: "eighty எண்பது",
        90: "ninety தொண்ணூறு",
        100: "hundred நூறு",
        1000: "thousand ஆயிரம்",
    }.items()
    for word in words.split()
}


def number(*words: str) -> int | None:
    """'forty', 'நாற்பது' and '40' give 40; 'twenty', 'five' gives 25; 'two', 'hundred' gives 200."""
    values = [int(w) if w.isascii() and w.isdigit() else _NUMBERS.get(w) for w in words]
    if len(values) == 1:
        return values[0]
    first, second = values
    if first is None or second is None:
        return None
    if second in (100, 1000) and 0 < first < 100:
        return first * second
    return first + second if first in range(20, 100, 10) and 0 < second < 10 else None


def script(word: str) -> str:
    if re.search("[\u0b80-\u0bff]", word):
        return "tamil"
    return "english" if re.search("[a-z]", word) else "other" if re.search(r"[^\W\d_]", word) else "number"


# Consonant classes. Tamil letters stand for several English sounds, so the classes are broad.
_TAMIL = {
    **dict.fromkeys("கஹ", "K"),
    **dict.fromkeys("சஜஷஸஶ", "S"),
    **dict.fromkeys("டத", "T"),
    "ப": "P",
    **dict.fromkeys("நனணஞ", "N"),
    "ங": "",
    "ம": "M",
    **dict.fromkeys("ரற", "R"),
    **dict.fromkeys("லளழ", "L"),
    "வ": "V",
}
_ENGLISH = {
    **dict.fromkeys("kgqh", "K"),
    **dict.fromkeys("szj", "S"),
    **dict.fromkeys("td", "T"),
    **dict.fromkeys("pbf", "P"),
    "n": "N",
    "m": "M",
    "r": "R",
    "l": "L",
    **dict.fromkeys("vw", "V"),
    "x": "KS",
}


def _squeeze(sounds: str) -> str:
    return re.sub(r"(.)\1+", r"\1", sounds)


@cache
def skeletons(word: str) -> frozenset[str]:
    """Rough consonant sounds of a word: 'meeting' and 'மீட்டிங்' both give MTNK.

    English words with a 'g' that may be soft (page, get) give both readings.
    """
    if script(word) == "tamil":
        word = word.replace("ங்", "NK").replace("ஃப", "P").replace("க்ஷ", "KS")
        sounds = "".join(c if c in "NKPS" else _TAMIL.get(c, "") for c in word)
    else:
        for old, new in (
            ("tion", "sn"),
            ("sch", "sk"),
            ("tch", "s"),
            ("ch", "s"),
            ("sh", "s"),
            ("ph", "f"),
            ("th", "t"),
            ("wh", "w"),
            ("igh", "i"),
            ("ck", "k"),
            ("kn", "n"),
        ):
            word = word.replace(old, new)
        word = re.sub("ture", "ser", re.sub("ign(?=$|s$|ed$|er$|ing$)", "in", word))
        word = re.sub("c(?=[eiy])", "s", word).replace("c", "k")
        word = re.sub("(?<=[aeo])w$", "", word) if len(word) > 3 else word
        readings = {word, re.sub("g(?=[eiy])", "j", word)}
        return frozenset(_squeeze("".join(_ENGLISH.get(c, "") for c in w)) for w in readings)
    return frozenset((_squeeze(sounds),))


def load_same_words(path: Path = SAME_WORDS_FILE) -> set[frozenset[str]]:
    """Pairs that a person has confirmed are the same word."""
    pairs = set()
    for row in path.read_text(encoding="utf-8").splitlines() if path.exists() else []:
        words = [normalise(part) for part in row.split("#")[0].split("=")]
        if len(words) == 2 and all(len(w) == 1 for w in words):
            pairs.add(frozenset((words[0][0], words[1][0])))
    return pairs


def match(ref: str, hyp: str, same: set[frozenset[str]]) -> str:
    """'same', 'listed' (in same_words.txt), 'number' (forty, 40), 'script' (other script, sounds alike) or ''."""
    if ref == hyp:
        return "same"
    if frozenset((ref, hyp)) in same:
        return "listed"
    if number(ref) is not None and number(ref) == number(hyp):
        return "number"
    if {script(ref), script(hyp)} == {"tamil", "english"} and any(skeletons(ref) & skeletons(hyp)):
        return "script"
    return ""


def _is_number(pair: list[str], one: str) -> bool:
    value = number(*pair)
    return value is not None and value == number(one)


def is_near(ref: str, hyp: str) -> bool:
    """A small difference between two Tamil words, often spoken against written form: ஆனா, ஆனால். It still counts as an error."""
    return script(ref) == script(hyp) == "tamil" and (
        {ref, hyp} == {"ல", "இல்"} or SequenceMatcher(None, ref, hyp, autojunk=False).ratio() >= 0.7
    )


def align(ref: list[str], hyp: list[str], same: set[frozenset[str]]) -> list[Op]:
    """Fewest word errors. 'screen share' and 'screenshare' count as equal."""
    n, m = len(ref), len(hyp)
    cost = [[0] * (m + 1) for _ in range(n + 1)]
    back: list[list[tuple[int, int, int]]] = [[(0, 0, 0)] * (m + 1) for _ in range(n + 1)]
    for i in range(n + 1):
        for j in range(m + 1):
            if not i and not j:
                continue
            options = []
            if i and j:
                wrong = 0 if match(ref[i - 1], hyp[j - 1], same) else 1
                options.append((cost[i - 1][j - 1] + wrong, 1, 1, wrong))
            if i > 1 and j and (ref[i - 2] + ref[i - 1] == hyp[j - 1] or _is_number(ref[i - 2 : i], hyp[j - 1])):
                options.append((cost[i - 2][j - 1], 2, 1, 0))
            if i and j > 1 and (ref[i - 1] == hyp[j - 2] + hyp[j - 1] or _is_number(hyp[j - 2 : j], ref[i - 1])):
                options.append((cost[i - 1][j - 2], 1, 2, 0))
            if i:
                options.append((cost[i - 1][j] + 1, 1, 0, 1))
            if j:
                options.append((cost[i][j - 1] + 1, 0, 1, 1))
            best = min(options, key=lambda option: option[0])
            cost[i][j], back[i][j] = best[0], best[1:]
    ops, i, j = [], n, m
    while i or j:
        di, dj, wrong = back[i][j]
        ops.append(Op(tuple(range(i - di, i)), tuple(range(j - dj, j)), wrong))
        i, j = i - di, j - dj
    return ops[::-1]


def map_speakers(ref: list[Word], hyp: list[Word], ops: list[Op]) -> dict[str, str]:
    """Pair found speakers with real ones, one to one, so the most words agree."""
    counts: dict[tuple[str, str], int] = {}
    for op in ops:
        if op.ref and op.hyp:
            key = hyp[op.hyp[0]].speaker, ref[op.ref[0]].speaker
            counts[key] = counts.get(key, 0) + len(op.ref)
    found, real = sorted({k[0] for k in counts}), sorted({k[1] for k in counts})
    best: dict[int, tuple[int, dict[str, str]]] = {0: (0, {})}
    for name in found:
        step = dict(best)
        for used, (total, pairs) in best.items():
            for k, person in enumerate(real):
                if not used >> k & 1:
                    value = total + counts.get((name, person), 0)
                    if value > step.get(used | 1 << k, (-1, {}))[0]:
                        step[used | 1 << k] = value, {**pairs, name: person}
        best = step
    return max(best.values(), key=lambda item: item[0])[1]
