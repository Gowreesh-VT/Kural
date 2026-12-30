//! One key combination that records and stops from any program (REC-4).

use std::sync::atomic::Ordering;

use tauri::Manager;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::kural::Kural;

/// Uses these keys instead of the ones before. An empty text means no shortcut.
pub fn set(kural: &Kural, keys: &str) {
    let shortcuts = kural.app.global_shortcut();
    let _ = shortcuts.unregister_all();
    let works = keys.is_empty()
        || shortcuts
            .on_shortcut(keys, |app, _, event| {
                if event.state == ShortcutState::Pressed {
                    let app = app.clone();
                    std::thread::spawn(move || app.state::<Kural>().toggle());
                }
            })
            .is_ok();
    kural.shortcut_taken.store(!works, Ordering::Relaxed);
}
