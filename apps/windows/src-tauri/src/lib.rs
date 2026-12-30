//! Kural for Windows: a small app around the same engine as the Mac's.

mod api;
mod key;
mod kural;
mod recording;
mod setup;
mod shortcut;
mod tray;

use std::path::PathBuf;
use std::time::Duration;

use kural_engine::Meeting;
use serde::Serialize;
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};
use ts_rs::TS;

use crate::kural::Kural;
use crate::recording::Live;

/// What the pages hear about, under the name "kural".
#[derive(Clone, Debug, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum News {
    /// Meetings, people or settings may be different now.
    Changed,
    Live {
        live: Option<Live>,
    },
    /// Loudness, from -100 to 0.
    Level {
        mic: f32,
        call: f32,
    },
    /// How much of a meeting is written, from 0 to 1.
    Progress {
        meeting_id: String,
        done: f32,
    },
    Ready {
        meeting_id: String,
    },
    Stopped {
        meeting: Meeting,
    },
    Download,
    Message {
        text: String,
    },
}

/// What this computer can do.
#[derive(Clone, Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Pc {
    /// Windows 10 can only record everything it plays (REC-14).
    pub windows_11: bool,
    pub memory_gb: u32,
}

impl Pc {
    pub fn look() -> Self {
        Self {
            windows_11: capture::one_app_works(),
            memory_gb: memory().map_or(0, |x| x.gb),
        }
    }
}

pub struct Memory {
    pub gb: u32,
    pub used_percent: u32,
}

#[cfg(windows)]
pub fn memory() -> Option<Memory> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut now = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // Safety: `now` says its own size.
    unsafe { GlobalMemoryStatusEx(&mut now).ok()? };
    Some(Memory {
        gb: (now.ullTotalPhys as f64 / f64::from(1 << 30)).round() as u32,
        used_percent: now.dwMemoryLoad,
    })
}

#[cfg(not(windows))]
pub fn memory() -> Option<Memory> {
    None
}

/// The user's own folder, or another one for trying things out.
fn folder(app: &AppHandle) -> tauri::Result<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(test) = std::env::var_os("KURAL_DATA") {
        return Ok(test.into());
    }
    // Not "Kural", where the installer puts the program. Uninstalling leaves the library alone.
    let folder = app.path().local_data_dir()?;
    Ok(folder.join("Kural Library"))
}

/// The helper that runs the models, beside the app.
fn worker() -> PathBuf {
    #[cfg(debug_assertions)]
    if let Some(test) = std::env::var_os("KURAL_WORKER") {
        return test.into();
    }
    let name = format!("kural-worker{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .unwrap_or_default()
        .with_file_name(name)
}

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(kural) = app.try_state::<Kural>() {
                kural.show_window();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(api::handler())
        .on_window_event(|window, event| {
            let Some(kural) = window.try_state::<Kural>() else {
                return;
            };
            match event {
                // Kural stays beside the clock, so that the shortcut goes on working.
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    if window.label() == "main" {
                        let _ = window.hide();
                    }
                    kural.show_pill();
                }
                WindowEvent::Focused(_) if window.label() == "main" => kural.show_pill(),
                _ => {}
            }
        })
        .setup(|app| {
            let handle = app.handle().clone();
            app.manage(Kural::new(handle.clone(), folder(&handle)?, worker()));
            tray::make(&handle)?;
            std::thread::spawn(move || {
                let kural = handle.state::<Kural>();
                kural.open();
                if let Ok(settings) = kural.settings() {
                    shortcut::set(&kural, &settings.shortcut);
                }
                kural.show_window();
                loop {
                    std::thread::sleep(Duration::from_secs(10));
                    kural.watch_memory();
                }
            });
            Ok(())
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|app, event| {
            // Windows is shutting down, or the user quit. What was recorded is kept.
            if let RunEvent::Exit = event {
                app.state::<Kural>().close();
            }
        }),
        Err(error) => panic!("Kural can't start: {error}"),
    }
}
