"""Tests for practice.py. Needs numpy, so skipped outside .venv."""

import unittest

try:
    import practice
except ImportError:
    practice = None  # type: ignore[assignment]


@unittest.skipUnless(practice, "needs numpy")
class Practice(unittest.TestCase):
    def test_tamil_in_other_scripts(self) -> None:
        self.assertEqual(practice.respell("சரி, report அனுப்புறேன்", "Geeta"), "సరి, report అనుప్పుఱేన్")
        self.assertEqual(practice.respell("முடிஞ்சதா", "Geeta"), "ముడిఞ్జదా")  # soft sounds after a vowel or nasal
        self.assertEqual(practice.respell("போச்சு", "Soumya"), "ಪೋಚ್ಚು")  # doubled letters stay hard
        self.assertEqual(practice.respell("சரி", "Vani"), "சரி")

    def test_calls(self) -> None:
        calls = practice.read_calls()
        self.assertEqual(set(calls) | {"practice-hard"}, set(practice.data.PRACTICE))
        shared = {v for v, _ in calls["practice-long"]} & {v for v, _ in calls["practice-second"]}
        self.assertEqual(shared, {"Vani", "Geeta", "Rishi", "Tara"})


if __name__ == "__main__":
    unittest.main()
