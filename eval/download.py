"""Download the Phase 0 models into eval/models, at fixed versions, and check their SHA-256.

python3.11 eval/download.py            all of them (about 4.6 GB)
python3.11 eval/download.py core       just one
"""

from __future__ import annotations

import hashlib
import json
import shutil
import subprocess
import sys
import tarfile
import urllib.request
from pathlib import Path

MODELS = Path(__file__).parent / "models"

# name: (Hugging Face repository, version, files to take)
HUGGING_FACE = {
    "core": (
        "Muesli-HQ/indic-transcribe-core-coreml",
        "65a3980ce14b240c3de15ce50c3d12986c413a33",
        ("variants/int8/encoder.mlpackage/", "variants/mlx-decoder-int8/", "native-assets/", "LICENSE", "NOTICE"),
    ),
    "flex-onnx": (
        "adidsh/indic-transcribe-flex-int8-onnx",
        "a6d9314a47071c848df2ad7c3050c79617d6a9a7",
        ("model/", "config/", "LICENSE", "NOTICE"),
    ),
    "whisper-turbo": ("mlx-community/whisper-large-v3-turbo", "a4aaeec0636e6fef84abdcbe3544cb2bf7e9f6fb", ("",)),
}
FOLDERS = {
    "core": "indic-transcribe-core-coreml-int8",
    "flex-onnx": "indic-transcribe-flex-int8-onnx",
    "whisper-turbo": "whisper-large-v3-turbo",
}
SHERPA = "https://api.github.com/repos/k2-fsa/sherpa-onnx/releases/tags/"
# name: (release, file)
GITHUB = {
    "pyannote-segmentation": ("speaker-segmentation-models", "sherpa-onnx-pyannote-segmentation-3-0.tar.bz2"),
    "nemotron-speakers": ("speaker-segmentation-models", "sherpa-onnx-nemotron-3-diarization-int8-2026-12-21.tar.bz2"),
    "wespeaker": ("speaker-recongition-models", "wespeaker_en_voxceleb_resnet34_LM.onnx"),
    "campplus": ("speaker-recongition-models", "wespeaker_en_voxceleb_CAM++_LM.onnx"),
}


def read_json(url: str) -> dict:
    with urllib.request.urlopen(url, timeout=30) as reply:
        return json.load(reply)


def fetch(url: str, target: Path, sha256: str | None, size: int | None) -> None:
    if not target.exists():
        target.parent.mkdir(parents=True, exist_ok=True)
        part = target.with_name(target.name + ".part")
        subprocess.run(["curl", "-fsSL", "--retry", "5", "-C", "-", "-o", str(part), url], check=True)
        part.rename(target)
    if size is not None and target.stat().st_size != size:
        sys.exit(f"{target} has the wrong size. Delete it and try again.")
    if sha256:
        with target.open("rb") as file:
            if hashlib.file_digest(file, "sha256").hexdigest() != sha256:
                sys.exit(f"{target} doesn't match its published SHA-256. Delete it and try again.")


def hugging_face(name: str) -> None:
    repository, version, wanted = HUGGING_FACE[name]
    info = read_json(f"https://huggingface.co/api/models/{repository}/revision/{version}?blobs=true")
    for file in info["siblings"]:
        path = file["rfilename"]
        if path.startswith(wanted):
            fetch(
                f"https://huggingface.co/{repository}/resolve/{info['sha']}/{path}",
                MODELS / FOLDERS[name] / path,
                (file.get("lfs") or {}).get("sha256"),
                file.get("size"),
            )
    (MODELS / FOLDERS[name] / "VERSION").write_text(f"{repository} {info['sha']}\n")


def github(name: str) -> None:
    release, wanted = GITHUB[name]
    asset = next(a for a in read_json(SHERPA + release)["assets"] if a["name"] == wanted)
    digest = (asset.get("digest") or "").removeprefix("sha256:") or None
    target = MODELS / wanted
    fetch(asset["browser_download_url"], target, digest, asset["size"])
    if not digest:
        print(f"{name}: no published SHA-256, so only the size was checked")
    if wanted.endswith(".tar.bz2") and not (MODELS / wanted.removesuffix(".tar.bz2")).exists():
        with tarfile.open(target) as archive:
            archive.extractall(MODELS, filter="data")


def main() -> None:
    names = sys.argv[1:] or [*HUGGING_FACE, *GITHUB]
    MODELS.mkdir(exist_ok=True)
    if shutil.disk_usage(MODELS).free < 8e9:
        sys.exit("Less than 8 GB free; not downloading")
    for name in names:
        hugging_face(name) if name in HUGGING_FACE else github(name)
        print(f"{name}: ready", flush=True)


if __name__ == "__main__":
    main()
