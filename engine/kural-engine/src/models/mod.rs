//! Gets the models: downloads them, checks them, and gets the speech model ready.
//!
//! Kural's only network use besides the update check. Nothing about the user is sent.

mod fetch;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::Helpers;
use crate::speech::hide_window;
use fetch::{Fetcher, Wanted};

const SPEECH: &str = "indic-transcribe-flex-int8/1";
const PARTS: &str = "pyannote-segmentation/3.0/model.onnx";
const VOICE: &str = "wespeaker-resnet34-lm/1/model.onnx";
/// The files of the speech model once it is ready.
const SPEECH_FILES: [&str; 4] = [
    "encoder.onnx",
    "cross.onnx",
    "decoder.onnx",
    "bodhan_vocab.json",
];
/// Room for getting the speech model ready, besides what is downloaded.
const READY_BYTES: u64 = 2_300_000_000;

macro_rules! flex {
    ($file:literal) => {
        concat!(
            "https://huggingface.co/adidsh/indic-transcribe-flex-int8-onnx/resolve/",
            "a6d9314a47071c848df2ad7c3050c79617d6a9a7/model/",
            $file
        )
    };
}

/// Each has a fixed version and checksum, so a changed file is never used.
const SPEECH_DOWNLOADS: [Wanted; 3] = [
    Wanted {
        url: flex!("encoder.onnx"),
        name: "encoder.onnx",
        bytes: 1_121_847_999,
        sha256: "3cdc9d8f1308a9d37023989fe712b8bdf87b7ada29135c71ca2d5c4bce360a65",
    },
    Wanted {
        url: flex!("decoder.onnx"),
        name: "decoder.onnx",
        bytes: 448_247_830,
        sha256: "5ec5a8046366b880e49f24b99f4079127af188fbc0345a1900712f141703f124",
    },
    Wanted {
        url: flex!("bodhan_vocab.json"),
        name: "bodhan_vocab.json",
        bytes: 86_885,
        sha256: "571fa2fac0efa0cb7c4196cb17e899560cf0c91510f7f2d739243d3766d5fb44",
    },
];

const VOICE_DOWNLOADS: [Wanted; 2] = [
    Wanted {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-pyannote-segmentation-3-0/resolve/9403a6902bb58e3d5ae8c7e77c3422de279db2e0/model.onnx",
        name: PARTS,
        bytes: 5_992_913,
        sha256: "220ad67ca923bef2fa91f2390c786097bf305bceb5e261d4af67b38e938e1079",
    },
    Wanted {
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/wespeaker_en_voxceleb_resnet34_LM.onnx",
        name: VOICE,
        bytes: 26_530_589,
        sha256: "ce2c5db3fb2c438f1d58de35577c951bc27ea0d41ef74968de4a480a1a59e39b",
    },
];

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(
    feature = "web",
    derive(serde::Serialize, serde::Deserialize, ts_rs::TS),
    serde(rename_all = "camelCase")
)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    /// Everything is here, and the speech model is being got ready for this computer.
    pub preparing: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum Trouble {
    #[error("stopped")]
    Stopped,
    #[error("the internet isn't reachable")]
    Offline,
    #[error("the server answered {0}")]
    Refused(u16),
    #[error("a downloaded file is damaged")]
    Damaged,
    #[error("not enough room on the disk")]
    DiskFull {
        /// Bytes needed.
        needed: u64,
    },
    #[error("the speech model couldn't be got ready")]
    NotReady,
    #[error("file problem: {0}")]
    File(#[from] std::io::Error),
}

/// Both helpers, if every model is here. `folder` is the "models" folder.
pub fn helpers(folder: &Path, worker: &Path) -> Option<Helpers> {
    let speech = folder.join(SPEECH);
    let (parts, voice) = (folder.join(PARTS), folder.join(VOICE));
    let here = SPEECH_FILES.iter().all(|file| speech.join(file).is_file())
        && parts.is_file()
        && voice.is_file()
        && worker.is_file();
    let text = |path: &Path| path.to_string_lossy().into_owned();
    here.then(|| Helpers {
        speech: vec![text(worker), "speech".into(), text(&speech)],
        voices: vec![
            text(worker),
            text(&parts),
            text(&voice),
            "0.5".into(),
            "0.25".into(),
        ],
    })
}

/// Bytes still to download, for asking before it starts.
pub fn to_download(folder: &Path) -> u64 {
    let (total, done) = Plan::new(folder).sizes();
    total - done
}

/// Downloads what is missing and gets it ready. Continues where an earlier try stopped, and stops
/// soon after `stop` is set. `tell` gets the progress a few times each second.
pub fn install(
    folder: &Path,
    worker: &Path,
    stop: &AtomicBool,
    tell: &mut dyn FnMut(Progress),
) -> Result<(), Trouble> {
    let plan = Plan::new(folder);
    let (total, mut done) = plan.sizes();
    fs::create_dir_all(folder)?;
    let ready = if plan.speech { READY_BYTES } else { 0 };
    let needed = total - done + ready;
    if fs4::available_space(folder)? < needed {
        return Err(Trouble::DiskFull { needed });
    }
    let fetcher = Fetcher::new();
    let mut progress = |done, preparing| {
        tell(Progress {
            done,
            total,
            preparing,
        });
    };
    progress(done, false);
    for (file, to) in &plan.files {
        fetcher.fetch(file, to, stop, &mut |more| {
            done += more;
            progress(done, false);
        })?;
    }
    if plan.speech {
        progress(total, true);
        prepare(folder, worker)?;
        fs::remove_dir_all(downloads(folder))?;
    }
    Ok(())
}

fn downloads(folder: &Path) -> PathBuf {
    folder.join("download")
}

/// What is missing, and where to put it.
struct Plan {
    files: Vec<(Wanted, PathBuf)>,
    /// The speech model has to be got ready.
    speech: bool,
}

impl Plan {
    fn new(folder: &Path) -> Self {
        let ready = folder.join(SPEECH);
        let speech = !SPEECH_FILES.iter().all(|file| ready.join(file).is_file());
        let mut files = vec![];
        if speech {
            files.extend(SPEECH_DOWNLOADS.map(|file| (file, downloads(folder).join(file.name))));
        }
        for file in VOICE_DOWNLOADS {
            let to = folder.join(file.name);
            if !to.is_file() {
                files.push((file, to));
            }
        }
        Self { files, speech }
    }

    /// Bytes in all, and bytes already here.
    fn sizes(&self) -> (u64, u64) {
        self.files.iter().fold((0, 0), |(total, done), (file, to)| {
            (total + file.bytes, done + fetch::have(file, to))
        })
    }
}

fn prepare(folder: &Path, worker: &Path) -> Result<(), Trouble> {
    let mut command = Command::new(worker);
    command
        .arg("prepare")
        .arg(downloads(folder))
        .arg(folder.join(SPEECH));
    hide_window(&mut command);
    if command.output()?.status.success() {
        Ok(())
    } else {
        Err(Trouble::NotReady)
    }
}

/// Used by `fetch` between two reads.
fn stopped(stop: &AtomicBool) -> Result<(), Trouble> {
    if stop.load(Ordering::Relaxed) {
        Err(Trouble::Stopped)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: PathBuf) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
    }

    #[test]
    fn asks_only_for_what_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let worker = dir.path().join("worker");
        touch(worker.clone());
        let all: u64 = SPEECH_DOWNLOADS
            .iter()
            .chain(&VOICE_DOWNLOADS)
            .map(|x| x.bytes)
            .sum();
        assert_eq!(to_download(dir.path()), all);
        assert!(helpers(dir.path(), &worker).is_none());

        touch(dir.path().join(PARTS));
        assert_eq!(to_download(dir.path()), all - VOICE_DOWNLOADS[0].bytes);

        touch(dir.path().join(VOICE));
        for file in SPEECH_FILES {
            touch(dir.path().join(SPEECH).join(file));
        }
        assert_eq!(to_download(dir.path()), 0);
        let helpers = helpers(dir.path(), &worker).unwrap();
        assert_eq!(helpers.speech[1], "speech");
        assert_eq!(helpers.voices.len(), 5);
    }

    #[test]
    fn counts_what_an_earlier_try_left() {
        let dir = tempfile::tempdir().unwrap();
        let before = to_download(dir.path());
        let part = downloads(dir.path()).join("encoder.onnx.part");
        touch(part);
        assert_eq!(to_download(dir.path()), before - 1);
    }
}
