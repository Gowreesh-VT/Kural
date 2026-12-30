"""Find who spoke when with sherpa-onnx, on the whole recording (not only the window).

  eval/.venv/bin/python eval/speakers.py 1 2 3 4 --voice wespeaker --threshold 0.5
Then: run.py flex-mixed 1 --speakers wespeaker-0.5
"""

from __future__ import annotations

import argparse
import json
import time

import sherpa_onnx

import data

SEGMENTATION = data.EVAL / "models/sherpa-onnx-pyannote-segmentation-3-0/model.onnx"
VOICES = {
    "wespeaker": data.EVAL / "models/wespeaker_en_voxceleb_resnet34_LM.onnx",
    "campplus": data.EVAL / "models/wespeaker_en_voxceleb_CAM++_LM.onnx",
}


def finder(voice: str, threshold: float) -> sherpa_onnx.OfflineSpeakerDiarization:
    config = sherpa_onnx.OfflineSpeakerDiarizationConfig(
        segmentation=sherpa_onnx.OfflineSpeakerSegmentationModelConfig(
            pyannote=sherpa_onnx.OfflineSpeakerSegmentationPyannoteModelConfig(model=str(SEGMENTATION)), num_threads=4
        ),
        embedding=sherpa_onnx.SpeakerEmbeddingExtractorConfig(model=str(VOICES[voice]), num_threads=4),
        clustering=sherpa_onnx.FastClusteringConfig(num_clusters=-1, threshold=threshold),
    )
    if not config.validate():
        raise SystemExit("Speaker models are missing. Run download.py first.")
    return sherpa_onnx.OfflineSpeakerDiarization(config)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("recordings", nargs="+", choices=(*data.PRACTICE, *data.CHOOSING, *data.FINAL))
    parser.add_argument("--voice", choices=VOICES, default="wespeaker")
    parser.add_argument("--threshold", type=float, nargs="+", default=[0.5], help="lower finds more people")
    parser.add_argument("--final", action="store_true", help="allow 5 and 6; use once, after choosing")
    args = parser.parse_args()
    data.check_final(args.recordings, args.final)
    for threshold in args.threshold:
        tool = finder(args.voice, threshold)
        for recording in args.recordings:
            found: dict[str, list[list[float | str]]] = {}
            for track, wav in data.tracks(recording).items():
                if track == "mic":
                    continue  # one person (SPK-1)
                audio = data.read_audio(str(wav))
                start = time.monotonic()
                turns = tool.process(audio).sort_by_start_time()
                found[track] = [[t.start, t.end, f"{track}-{t.speaker}"] for t in turns]
                people = len({t.speaker for t in turns})
                print(
                    f"{recording} {track}: {args.voice}-{threshold:g}, {people} people, {len(turns)} turns, "
                    f"{len(audio) / data.RATE:.0f} s of sound in {time.monotonic() - start:.1f} s"
                )
            folder = data.OUTPUT / recording
            folder.mkdir(parents=True, exist_ok=True)
            (folder / f"speakers-{args.voice}-{threshold:g}.json").write_text(json.dumps(found), encoding="utf-8")


if __name__ == "__main__":
    main()
