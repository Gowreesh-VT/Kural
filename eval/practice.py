"""Make practice calls with macOS voices, to check the scripts. They say nothing about real accuracy.

  eval/.venv/bin/python eval/practice.py
practice         1 minute, 3 people
practice-long    7 people, clean sound
practice-hard    the same call with noise, room echo, a phone line, Opus compression and people talking over each other
practice-second  another call: some of the same people and some new ones, for voice matching

The words are in practice_calls.txt. macOS has one Tamil voice, so the Telugu, Kannada and Hindi voices
read Tamil spelled in their own script. They have an accent, and are still computer voices.
"""

from __future__ import annotations

import re
import subprocess
import tempfile
import wave
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np

import data

BLOCKS = {"Geeta": 0x0C00, "Soumya": 0x0C80, "Lekha": 0x0900}  # where each voice's script starts in Unicode
VOICED = {"க": 0x17, "ச": 0x38, "ட": 0x21, "த": 0x26, "ப": 0x2C}  # soft sound inside a word: ga, sa, da, dha, ba
ODD = {"ழ": 0x33, "ன": 0x28}  # letters the other scripts lack: read as ள and ந
PHONE, ECHO = {"Rishi"}, {"Aman", "Geeta"}


def respell(words: str, voice: str) -> str:
    """Tamil words in the voice's own script. The Indian blocks share one layout."""
    if voice not in BLOCKS:
        return words
    out = []
    for i, letter in enumerate(words):
        if not "\u0b80" <= letter <= "\u0bff":
            out.append(letter)
            continue
        before, after = words[i - 1] if i else " ", words[i + 1] if i + 1 < len(words) else " "
        first = not "\u0b80" <= before <= "\u0bff"
        nasal = before == "்" and words[i - 2] in "ஙஞணநமன"
        soft = letter in VOICED and after != "்" and (nasal or (letter == "ச" if first else before != "்"))
        place = VOICED[letter] if soft else ODD.get(letter, ord(letter) - 0x0B80)
        if letter == "ச" and nasal:
            place = 0x1C  # ja, as in முடிஞ்சது
        out.append(chr(BLOCKS[voice] + place))
    return "".join(out)


def read_calls() -> dict[str, list[tuple[str, str]]]:
    calls: dict[str, list[tuple[str, str]]] = {}
    for row in (Path(__file__).parent / "practice_calls.txt").read_text(encoding="utf-8").splitlines():
        if row.startswith("call "):
            lines = calls[row[5:].strip()] = []
        elif row and not row.startswith("#"):
            voice, words = row.split(": ", 1)
            lines.append((voice, words))
    return calls


def speak(voice: str, words: str, clip: Path) -> np.ndarray:
    subprocess.run(
        ["say", "-v", voice, "-o", str(clip), "--file-format=WAVE", "--data-format=LEI16@16000", respell(words, voice)],
        check=True,
    )
    sound = data.read_audio(str(clip))
    loud = np.flatnonzero(np.abs(sound) > 0.005)
    if len(loud) < data.RATE // 4:
        raise SystemExit(f"The {voice} voice made no sound. Install it in System Settings.")
    return sound[loud[0] : loud[-1] + 1]


def spoil(sound: np.ndarray, voice: str, rng: np.random.Generator) -> np.ndarray:
    """A phone line or a room, at each person's own loudness."""
    if voice in PHONE:
        parts = np.fft.rfft(sound)
        pitch = np.fft.rfftfreq(len(sound), 1 / data.RATE)
        parts[(pitch < 300) | (pitch > 3400)] = 0
        sound = np.fft.irfft(parts, len(sound))
    if voice in ECHO:
        tail = np.arange(int(0.4 * data.RATE)) / data.RATE
        room = rng.normal(size=len(tail)) * np.exp(-tail / 0.06) * 0.06
        room[0] = 1
        size = len(sound) + len(room) - 1
        sound = np.fft.irfft(np.fft.rfft(sound, size) * np.fft.rfft(room, size), size)
    return sound * 10 ** (-(sum(map(ord, voice)) % 10) / 20)  # 0 to 9 dB quieter


def add_noise(sound: np.ndarray, below_speech: float, rng: np.random.Generator) -> np.ndarray:
    """Steady noise, stronger at low pitch like a fan."""
    parts = np.fft.rfft(rng.normal(size=len(sound)))
    noise = np.fft.irfft(parts / np.sqrt(np.maximum(np.fft.rfftfreq(len(sound), 1 / data.RATE), 50)), len(sound))
    speech = np.sqrt(np.mean(sound[np.abs(sound) > 0.01] ** 2))
    return sound + noise / np.sqrt(np.mean(noise**2)) * speech * 10 ** (-below_speech / 20)


def through_opus(sound: np.ndarray, folder: Path) -> np.ndarray:
    """Compress at 16 kbit/s, like a call on a weak connection."""
    raw, small, out = folder / "raw.wav", folder / "small.opus", folder / "out.wav"
    save(raw, sound)
    quiet = ["ffmpeg", "-y", "-loglevel", "error", "-i"]
    subprocess.run([*quiet, str(raw), "-c:a", "libopus", "-b:a", "16k", "-application", "voip", str(small)], check=True)
    subprocess.run([*quiet, str(small), "-ar", str(data.RATE), "-ac", "1", "-c:a", "pcm_s16le", str(out)], check=True)
    return data.read_audio(str(out))


def save(path: Path, sound: np.ndarray) -> None:
    with wave.open(str(path), "wb") as audio:
        audio.setparams((1, 2, data.RATE, 0, "NONE", ""))
        audio.writeframes((np.clip(sound, -1, 1) * 32767).astype("<i2").tobytes())


def make(name: str, lines: list[tuple[str, str]], clips: list[np.ndarray], hard: bool, folder: Path) -> None:
    rng = np.random.default_rng(1)
    me = lines[0][0]
    length = sum(map(len, clips)) + data.RATE * (len(clips) + 2)
    sound = {"mic": np.zeros(length), "system": np.zeros(length)}
    rows, at, before, last = [], 0, "", 0
    for number, ((voice, words), clip) in enumerate(zip(lines, clips, strict=True)):
        gap = 0.5
        if hard:  # every third change of speaker starts early
            gap = -0.6 if number % 3 == 2 and voice != before else 0.25
        start = max(at + int(gap * data.RATE), 0) if number else 0
        if hard:
            clip = spoil(clip, voice, rng)
        sound["mic" if voice == me else "system"][start : start + len(clip)] += clip
        rows.append(f"[{data.stamp(start / data.RATE)}] {voice}: {words}")
        at, before = start + len(clip), voice
        last = max(last, at)
    last += data.RATE // 2
    target = data.RECORDINGS / name
    target.mkdir(parents=True, exist_ok=True)
    data.REFERENCES.mkdir(exist_ok=True)
    for track, whole in sound.items():
        whole = whole[:last]
        if hard:
            whole = add_noise(whole, 15, rng)
            if track == "system":
                whole = through_opus(whole, folder)[:last]
        save(target / f"{track}.wav", whole)
    (data.REFERENCES / f"{name}.txt").write_text(
        "\n".join([f"window 0:00 {data.stamp(last / data.RATE)}", f"mic {me}", *rows]) + "\n", encoding="utf-8"
    )
    words_said = sum(len(re.findall(r"\S+", words)) for _, words in lines)
    print(f"{name}: {last / data.RATE:.0f} seconds, {len(set(v for v, _ in lines))} people, {words_said} words")


def main() -> None:
    with tempfile.TemporaryDirectory() as temporary:
        folder = Path(temporary)
        for name, lines in read_calls().items():
            files = [folder / f"{name}-{number}.wav" for number in range(len(lines))]
            with ThreadPoolExecutor(4) as pool:
                clips = list(pool.map(speak, *zip(*lines, strict=True), files))
            make(name, lines, clips, False, folder)
            if name == "practice-long":
                make("practice-hard", lines, clips, True, folder)


if __name__ == "__main__":
    main()
