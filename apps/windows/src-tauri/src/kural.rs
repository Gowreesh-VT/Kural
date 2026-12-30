//! Holds the engine, and everything the pages need to know.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

use kural_engine::{Engine, Error, ExportFormat, Listener, Settings, models};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;
use ts_rs::TS;

use crate::key::VoiceKey;
use crate::recording::Recording;
use crate::setup::Setup;
use crate::{News, Pc, shortcut};

/// What a page gets. A problem is already in the user's words.
pub type Answer<T> = Result<T, String>;

/// Things only this app has to remember.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    pub name: String,
    /// `null` uses the one Windows uses for calls.
    pub microphone: Option<String>,
    pub theme: Theme,
    pub text_size: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    System,
    Light,
    Dark,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            name: String::new(),
            microphone: None,
            theme: Theme::System,
            text_size: 15,
        }
    }
}

#[derive(Clone, Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub settings: Settings,
    pub prefs: Prefs,
    pub can_transcribe: bool,
    /// Another program has the shortcut.
    pub shortcut_taken: bool,
    pub folder: String,
}

pub struct Kural {
    pub app: AppHandle,
    pub folder: PathBuf,
    pub worker: PathBuf,
    /// Changing it waits for nobody, and everybody waits for the change.
    engine: RwLock<Answer<Arc<Engine>>>,
    prefs: Mutex<Prefs>,
    pub can_transcribe: AtomicBool,
    pub shortcut_taken: AtomicBool,
    pub recording: Recording,
    pub setup: Setup,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Brings the engine's events to the app.
struct Relay(AppHandle);

impl Listener for Relay {
    fn on_event(&self, event: kural_engine::Event) {
        if let Some(kural) = self.0.try_state::<Kural>() {
            kural.heard(event);
        }
    }
}

impl Kural {
    pub fn new(app: AppHandle, folder: PathBuf, worker: PathBuf) -> Self {
        let prefs = fs::read(folder.join("windows.json"))
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        Self {
            app,
            folder,
            worker,
            engine: RwLock::new(Err("Kural is starting. Try again in a moment.".into())),
            prefs: Mutex::new(prefs),
            can_transcribe: AtomicBool::new(false),
            shortcut_taken: AtomicBool::new(false),
            recording: Recording::default(),
            setup: Setup::default(),
        }
    }

    /// Opens the library, or opens it again once the models are here.
    pub fn open(&self) {
        let mut engine = self.engine.write().unwrap_or_else(PoisonError::into_inner);
        if let Ok(old) = std::mem::replace(&mut *engine, Err(String::new())) {
            // A command may still be using it.
            let until = Instant::now() + Duration::from_secs(20);
            while Arc::strong_count(&old) > 1 && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let helpers = models::helpers(&self.folder.join("models"), &self.worker);
        self.can_transcribe
            .store(helpers.is_some(), Ordering::Relaxed);
        let open = || {
            Engine::open(
                self.folder.to_string_lossy().into_owned(),
                helpers.clone(),
                Some(Arc::new(VoiceKey::default())),
                Arc::new(Relay(self.app.clone())),
            )
        };
        let until = Instant::now() + Duration::from_secs(5);
        let mut result = open();
        // The old one lets go of the files once its last work is done.
        while matches!(result, Err(Error::AlreadyOpen)) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
            result = open();
        }
        *engine = result.map_err(|error| describe(&error));
        drop(engine);
        self.tell(News::Changed);
    }

    /// Lets go of the library before Kural quits.
    pub fn close(&self) {
        let _ = self.stop();
        self.pause_download();
        let mut engine = self.engine.write().unwrap_or_else(PoisonError::into_inner);
        *engine = Err("Kural is closing.".into());
    }

    pub fn engine(&self) -> Answer<Arc<Engine>> {
        self.engine
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn tell(&self, news: News) {
        let _ = self.app.emit("kural", news);
    }

    pub fn say(&self, text: impl Into<String>) {
        self.tell(News::Message { text: text.into() });
    }

    pub fn state(&self) -> Answer<State> {
        Ok(State {
            settings: self.settings()?,
            prefs: self.prefs(),
            can_transcribe: self.can_transcribe.load(Ordering::Relaxed),
            shortcut_taken: self.shortcut_taken.load(Ordering::Relaxed),
            folder: self.folder.to_string_lossy().into_owned(),
        })
    }

    pub fn settings(&self) -> Answer<Settings> {
        self.engine()?.settings().map_err(|e| describe(&e))
    }

    pub fn save_settings(&self, settings: Settings) -> Answer<()> {
        let engine = self.engine()?;
        let before = self.settings()?;
        engine
            .save_settings(settings.clone())
            .map_err(|e| describe(&e))?;
        if before.shortcut != settings.shortcut {
            shortcut::set(self, &settings.shortcut);
        }
        self.tell(News::Changed);
        Ok(())
    }

    pub fn prefs(&self) -> Prefs {
        lock(&self.prefs).clone()
    }

    pub fn save_prefs(&self, prefs: Prefs) -> Answer<()> {
        let file = |error: std::io::Error| describe(&error.into());
        let text = serde_json::to_vec_pretty(&prefs).map_err(|e| file(e.into()))?;
        let path = self.folder.join("windows.json");
        let part = path.with_extension("part");
        fs::write(&part, text).map_err(file)?;
        fs::rename(part, path).map_err(file)?;
        let before = std::mem::replace(&mut *lock(&self.prefs), prefs.clone());
        if before.microphone != prefs.microphone {
            self.recording.change_microphone(prefs.microphone);
        }
        self.tell(News::Changed);
        Ok(())
    }

    pub fn show_window(&self) {
        if let Some(window) = self.app.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    }

    /// Asks where to save it. False if the user chose nowhere.
    pub fn export_meeting(&self, meeting_id: &str, format: ExportFormat) -> Answer<bool> {
        let engine = self.engine()?;
        let letters = self.settings()?.letters;
        let name = engine.export_name(meeting_id).map_err(|e| describe(&e))?;
        let text = engine.export_meeting(meeting_id, format, letters);
        self.save_as(
            &format!("{name}.{}", format.name()),
            &text.map_err(|e| describe(&e))?,
        )
    }

    /// No text, names or titles (PRD 13).
    pub fn export_diagnostics(&self) -> Answer<bool> {
        let facts = self.engine()?.diagnostics().map_err(|e| describe(&e))?;
        let mut facts: serde_json::Value = serde_json::from_str(&facts).unwrap_or_default();
        let pc = Pc::look();
        facts["system"] = serde_json::json!({
            "windows": if pc.windows_11 { "11" } else { "10" },
            "memory_gb": pc.memory_gb,
            "threads": std::thread::available_parallelism().map_or(0, |x| x.get()),
            "can_transcribe": self.can_transcribe.load(Ordering::Relaxed),
        });
        self.save_as("Kural diagnostics.json", &format!("{facts:#}\n"))
    }

    fn save_as(&self, name: &str, text: &str) -> Answer<bool> {
        let dialog = self.app.dialog().file().set_file_name(name);
        let Some(path) = dialog.blocking_save_file() else {
            return Ok(false);
        };
        let path = path.into_path().map_err(|_| "Kural can't save there.")?;
        fs::write(path, text).map_err(|e| describe(&e.into()))?;
        Ok(true)
    }
}

/// Problems in the user's words, the same as on the Mac.
pub fn describe(error: &Error) -> String {
    match error {
        Error::AlreadyOpen => "Kural is already open.",
        Error::AlreadyRecording => "A recording is already running.",
        Error::NewerDatabase => "These meetings were saved by a newer version of Kural. Update Kural to open them.",
        Error::File(_) => "Kural couldn't read or write its files. Check that the disk isn't full.",
        Error::Database(_) => "Kural couldn't use its meeting list. Restart Kural and try again.",
        Error::NoSuchPerson => "That speaker or person has changed. Try again.",
        Error::BadName => "Type a name of up to 100 letters.",
        Error::UnclearVoice => "Kural couldn't hear you clearly enough. Try again somewhere quieter, and keep talking.",
        Error::BadText => "Type some text, up to 10,000 letters.",
        Error::BackupFolder => "Kural can't find the backup folder. Connect its disk, or choose another folder.",
        Error::BadBackup => "Kural can't read that backup. Nothing was changed. Try another one.",
        Error::VoicesUnavailable => "Kural can't save voices right now. The voice model isn't installed, or Windows didn't give Kural its key.",
        Error::NotNow | Error::NotRecording | Error::NoSuchMeeting | Error::ConsentNeeded | Error::BadSetting => "That isn't possible right now.",
    }
    .to_owned()
}
