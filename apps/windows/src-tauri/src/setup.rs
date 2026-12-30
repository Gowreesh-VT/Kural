//! The download of the models, which can be paused and goes on where it was.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use kural_engine::models::{self, Trouble};
use serde::Serialize;
use tauri::Manager;
use ts_rs::TS;

use crate::News;
use crate::kural::{Answer, Kural, lock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DownloadState {
    /// Not started, or paused.
    #[default]
    Waiting,
    Running,
    /// Getting the speech model ready.
    Preparing,
    Done,
}

#[derive(Clone, Debug, Default, Serialize, TS)]
pub struct Download {
    pub state: DownloadState,
    pub done: u64,
    /// Bytes in all. Before the first start, those still to come.
    pub total: u64,
    pub problem: Option<String>,
}

#[derive(Default)]
pub struct Setup {
    now: Mutex<Download>,
    stop: AtomicBool,
}

impl Kural {
    pub fn has_models(&self) -> bool {
        models::helpers(&self.folder.join("models"), &self.worker).is_some()
    }

    pub fn download(&self) -> Download {
        let mut now = lock(&self.setup.now).clone();
        if now.state == DownloadState::Waiting && now.total == 0 {
            now.total = models::to_download(&self.folder.join("models"));
            if self.has_models() {
                now.state = DownloadState::Done;
            }
        }
        now
    }

    pub fn pause_download(&self) {
        self.setup.stop.store(true, Ordering::Relaxed);
    }

    pub fn start_download(&self) -> Answer<()> {
        {
            let mut now = lock(&self.setup.now);
            if matches!(now.state, DownloadState::Running | DownloadState::Preparing) {
                return Ok(());
            }
            now.state = DownloadState::Running;
            now.problem = None;
        }
        self.setup.stop.store(false, Ordering::Relaxed);
        self.tell(News::Download);
        let app = self.app.clone();
        std::thread::spawn(move || {
            let kural = app.state::<Kural>();
            let folder = kural.folder.join("models");
            let result = models::install(&folder, &kural.worker, &kural.setup.stop, &mut |x| {
                *lock(&kural.setup.now) = Download {
                    state: if x.preparing {
                        DownloadState::Preparing
                    } else {
                        DownloadState::Running
                    },
                    done: x.done,
                    total: x.total,
                    problem: None,
                };
                kural.tell(News::Download);
            });
            if result.is_ok() {
                kural.use_new_models();
            }
            let mut now = lock(&kural.setup.now);
            now.state = match result {
                Ok(()) => DownloadState::Done,
                Err(_) => DownloadState::Waiting,
            };
            now.problem = result.err().and_then(|error| explain(&error));
            drop(now);
            kural.tell(News::Download);
        });
        Ok(())
    }
}

/// `None` if the user stopped it.
fn explain(trouble: &Trouble) -> Option<String> {
    Some(match trouble {
        Trouble::Stopped => return None,
        Trouble::Offline => "Kural can't reach the internet. What is already here is kept.".into(),
        Trouble::Refused(_) => {
            "The speech model can't be downloaded right now. Try again later.".into()
        }
        Trouble::Damaged => "A file arrived damaged, so Kural threw it away. Try again.".into(),
        Trouble::DiskFull { needed } => format!(
            "This needs {:.1} GB of free space. Make some room and try again.",
            *needed as f64 / 1e9
        ),
        Trouble::NotReady => {
            "Kural couldn't get the speech model ready. Close other programs and try again.".into()
        }
        Trouble::File(_) => "Kural couldn't write the speech model to the disk. Try again.".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_problems_but_not_a_pause() {
        assert!(explain(&Trouble::Stopped).is_none());
        let text = explain(&Trouble::DiskFull {
            needed: 3_402_000_000,
        });
        assert!(text.unwrap().contains("3.4 GB"));
    }
}
