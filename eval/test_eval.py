"""python3.11 -m unittest discover eval"""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

import data  # noqa: E402
import report  # noqa: E402
import run  # noqa: E402
from data import Line, Reference, Turn  # noqa: E402
from text import align, is_near, load_same_words, match, normalise, skeletons  # noqa: E402


def errors(ref: str, hyp: str) -> int:
    return sum(op.errors for op in align(normalise(ref), normalise(hyp), load_same_words()))


class Words(unittest.TestCase):
    def test_other_script_counts_as_right(self) -> None:
        for english, tamil in (
            ("meeting", "மீட்டிங்"),
            ("code", "கோட்"),
            ("now", "நவ்"),
            ("report", "ரிப்போர்ட்"),
            ("review", "ரிவ்யூ"),
            ("doubt", "தாட்"),
            ("screen", "ஸ்கிரீன்"),
            ("page", "பேஜ்"),
            ("design", "டிசைன்"),
            ("feature", "ஃபீச்சர்"),
            ("you", "யூ"),
            ("get", "கெட்"),
        ):
            self.assertTrue(match(english, tamil, load_same_words()), (english, tamil, skeletons(english), skeletons(tamil)))

    def test_different_words_stay_wrong(self) -> None:
        for a, b in (("code", "court"), ("meeting", "நாளைக்கு"), ("பண்ணுங்க", "பண்ணுங்கள்"), ("page", "வேற"), ("a", "ஆமா"), ("i", "ஆ")):
            self.assertFalse(match(a, b, load_same_words()), (a, b))
        self.assertEqual(errors("இன்னைக்கு meeting", "इन्नैक मीटिंग"), 2)

    def test_errors(self) -> None:
        self.assertEqual(errors("Screen share பண்றேன்.", "screenshare பண்றேன்"), 0)
        self.assertEqual(errors("don't go", "dont go"), 0)
        self.assertEqual(errors("a b c d", "a x c"), 2)
        self.assertEqual(errors("a b", ""), 2)
        self.assertEqual(errors("a", "a b c"), 2)

    def test_numbers(self) -> None:
        for said, got in (
            ("forty minutes", "40 minutes"),
            ("ரெண்டு வாரம்", "2 வாரம்"),
            ("two hundred people", "200 people"),
            ("twenty percent", "20%"),
            ("நாலு மணிக்கு", "04:00 மணிக்கு"),
            ("25 people", "twenty five people"),
        ):
            self.assertEqual(errors(said, got), 0, (said, got))
        self.assertEqual(errors("forty", "14"), 1)
        self.assertEqual(errors("நாலு", "3"), 1)

    def test_small_tamil_differences_are_still_errors(self) -> None:
        self.assertEqual(errors("ஆனா", "ஆனால்"), 1)
        self.assertTrue(is_near("ஆனா", "ஆனால்"))
        self.assertTrue(is_near("ல", "இல்"))
        self.assertFalse(is_near("ல", ""))
        self.assertFalse(is_near("சரி", "நல்ல"))
        self.assertFalse(is_near("team", "theme"))


class Cutting(unittest.TestCase):
    def test_steady_noise_is_left_out(self) -> None:
        noise = [300 + 40 * (i % 7) for i in range(500)]
        pieces = data.split_at_pauses(noise + [4000] * 100 + noise, 0, 22)
        self.assertEqual(len(pieces), 1)
        self.assertAlmostEqual(pieces[0][0], 9.9, places=1)


class Scoring(unittest.TestCase):
    ref = Reference(0, 10, [Line(0, 5, "A", "one two three"), Line(5, 10, "B", "four five six")])

    def test_wrong_speaker(self) -> None:
        words = [["one", "x"], ["two", "x"], ["three", "y"], ["four", "y"], ["five", "y"], ["six", "y"]]
        got = report.score(self.ref, [{"track": "mixed", "words": words}], set())
        self.assertEqual((got.wrong_speaker, got.placed, sum(got.errors.values())), (1, 6, 0))

    def test_all_one_speaker(self) -> None:
        words = [[w, "x"] for w in ["one", "two", "three", "four", "five", "six"]]
        self.assertEqual(report.score(self.ref, [{"track": "mixed", "words": words}], set()).wrong_speaker, 3)

    def test_tracks_are_compared_separately(self) -> None:
        """One long mic piece that overlaps the other side's answer must not count as errors."""
        ref = Reference(
            0, 9, [Line(0, 3, "Me", "one two"), Line(3, 6, "B", "three"), Line(6, 9, "Me", "four")], frozenset({"Me"})
        )
        pieces = [
            {"track": "mic", "words": [["one", "mic"], ["two", "mic"], ["four", "mic"]]},
            {"track": "system", "words": [["three", "system-0"]]},
        ]
        got = report.score(ref, pieces, set())
        self.assertEqual((sum(got.errors.values()), got.wrong_speaker), (0, 0))

    def test_words_skip_silence(self) -> None:
        got = run.spread_words("aa bb cc dd", [(0, 2), (8, 10)])
        self.assertEqual(got, [("aa", 0.5), ("bb", 1.5), ("cc", 8.5), ("dd", 9.5)])

    def test_range_contains_rate(self) -> None:
        got = report.score(self.ref, [{"track": "mixed", "words": [["one", "x"], ["five", "x"]]}], set())
        rate, low, high = report.error_range([got])
        self.assertAlmostEqual(rate, 4 / 6)
        self.assertTrue(low <= rate <= high)


class Audio(unittest.TestCase):
    def test_split(self) -> None:
        levels = [0] * 50 + [1000] * 100 + [0] * 50 + [1000] * 100 + [0] * 50
        pieces = data.split_at_pauses(levels, 0, 7)
        self.assertEqual(len(pieces), 2)
        self.assertTrue(0.85 < pieces[0][0] < 1 and 3 < pieces[0][1] < 3.5)
        self.assertEqual(data.split_at_pauses([0] * 500, 0, 10), [])

    def test_long_speech_is_cut(self) -> None:
        pieces = data.split_at_pauses([1000 + i % 7 for i in range(5000)] + [0] * 500, 0, 110)
        self.assertGreaterEqual(len(pieces), 4)
        self.assertTrue(all(b - a <= data.MAX_PIECE for a, b in pieces))

    def test_turns(self) -> None:
        turns = [Turn(0, 2, "a"), Turn(2.5, 4, "a"), Turn(4, 5, "b"), Turn(5, 65, "a")]
        got = run.join_turns(turns, 1, 65)
        self.assertEqual((got[0], got[1]), (Turn(1, 4, "a"), Turn(4, 5, "b")))
        self.assertTrue(all(t.end - t.start <= data.MAX_PIECE for t in got))
        self.assertEqual(run.speaker_at(4.5, turns, "?"), "b")


if __name__ == "__main__":
    unittest.main()
