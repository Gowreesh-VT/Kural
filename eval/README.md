# Phase 0: accuracy test

Scripts that measure how well free, local models handle Tamil-English calls.
Python 3.11 or 3.12 and `ffmpeg`. Whisper, the ONNX build, speakers and voices also need packages:

```
python3.11 -m venv eval/.venv
eval/.venv/bin/pip install numpy==2.4.6 onnxruntime==1.32.0 sherpa-onnx==2.0.4 mlx==0.33.0 numba scipy tiktoken more-itertools tqdm huggingface_hub ruff mypy
eval/.venv/bin/pip install --no-deps mlx-whisper==0.4.3   # without PyTorch, which it doesn't need here
python3.11 eval/download.py                               # about 4.6 GB, with fixed versions and hash checks
```

`recordings/`, `references/`, `output/` and `models/` are private or large, and ignored by git. Never commit them.

```
swift build -c release --package-path eval/flex-mac   # once; needs macOS 15
python3.11 -m unittest discover eval                  # check the scripts
eval/.venv/bin/python eval/practice.py                # 4 practice calls, 14 minutes of computer voices
python3.11 eval/prepare.py 1 call.m4a --window 2:00 5:00
                                                      # then fill in references/1.txt
eval/.venv/bin/python eval/speakers.py 1 2 3 4 --voice wespeaker --threshold 0.5
python3.11 eval/run.py flex-mixed 1 2 3 4 --speakers wespeaker-0.5
eval/.venv/bin/python eval/voices.py 1 2 3 4          # output/voices.md
python3.11 eval/report.py                             # output/report.md
```

- Write the reference by listening, not by correcting a model's text. Otherwise that model gets an unfair advantage.
- Give Whisper longer pieces with `--pause 5`. It does badly on short Tamil ones. Don't do this with Flex:
  in a long piece with several people it can skip whole turns, above all when the sound is noisy.
- Try speaker thresholds 0.5, 0.6 and 0.7. In practice calls none was best everywhere.
- Start and end the window at a pause.
- Recordings 5 and 6 are locked until a model is chosen (`--final`).
- `flex-mac/` runs Indic-Transcribe with the model code in `apps/mac/Worker`, which comes from
  [Muesli](https://github.com/Muesli-HQ/muesli) (MIT, `apps/mac/Worker/LICENSE-Muesli`).
