"""eval/.venv/bin/python -m unittest discover eval    (needs the packages in .venv)"""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

try:
    import numpy as np

    from voices import LOUD, compare, is_clean, match_person, speech_level
except ImportError as error:
    raise unittest.SkipTest("run with eval/.venv/bin/python") from error


class Voices(unittest.TestCase):
    def test_steady_noise_is_not_speech(self) -> None:
        self.assertEqual(speech_level([0] * 100), LOUD)
        self.assertGreater(speech_level([400] * 90 + [3000] * 10), 1200)
        self.assertLess(speech_level([400] * 90 + [3000] * 10), 3000)

    def test_match(self) -> None:
        self.assertEqual(match_person({"a": 0.75, "b": 0.6}, 0.7, 0.1, 0.8), "a")
        self.assertIsNone(match_person({"a": 0.75, "b": 0.7}, 0.7, 0.1, 0.8))  # too close
        self.assertIsNone(match_person({"a": 0.75}, 0.7, 0.1, 0.8))  # only one saved
        self.assertIsNone(match_person({}, 0.7, 0.1, 0.8))

    def test_clean(self) -> None:
        voice = np.random.default_rng(1).normal(0, 0.1, 4 * 16000).astype(np.float32)
        gap = voice.copy()
        gap[1000:3000] = 0
        self.assertTrue(is_clean(voice, [0] * 200, True))
        self.assertFalse(is_clean(voice[:30000], [0] * 200, True))  # too short
        self.assertFalse(is_clean(voice, [0] * 190 + [500] * 10, True))  # other person talking
        self.assertFalse(is_clean(voice * 0.001, [0] * 200, True))  # too quiet
        self.assertFalse(is_clean(gap, [0] * 200, True))
        self.assertTrue(is_clean(gap, [0] * 200, False))  # call apps send zeros between words

    def test_strangers(self) -> None:
        a, b = np.array([1.0, 0.0]), np.array([0.0, 1.0])
        got = compare({("1", "a"): a, ("1", "b"): b, ("2", "a"): a, ("2", "b"): b}, 0.7, 0.1, 0.8)
        self.assertEqual((got["right"], got["wrong"], got["stranger named"], got["stranger unnamed"]), (4, 0, 0, 4))


if __name__ == "__main__":
    unittest.main()
