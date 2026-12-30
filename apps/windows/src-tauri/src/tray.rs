//! The icon beside the clock, and the small pill over other programs.

use std::sync::atomic::Ordering;

use tauri::image::Image;
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, LogicalPosition, Manager};

use crate::kural::Kural;

const IDLE: &[u8] = include_bytes!("../icons/tray.png");
const RECORDING: &[u8] = include_bytes!("../icons/tray-recording.png");
const ID: &str = "kural";

fn menu(app: &AppHandle, recording: bool) -> tauri::Result<Menu<tauri::Wry>> {
    let item = |id, text| MenuItem::with_id(app, id, text, true, None::<&str>);
    let text = if recording {
        "Stop Recording"
    } else {
        "Record"
    };
    Menu::with_items(
        app,
        &[
            &item("toggle", text)?,
            &item("open", "Open Kural")?,
            &PredefinedMenuItem::separator(app)?,
            &item("quit", "Quit Kural")?,
        ],
    )
}

fn chosen(app: &AppHandle, event: &MenuEvent) {
    let (app, id) = (app.clone(), event.id.0.clone());
    std::thread::spawn(move || {
        let kural = app.state::<Kural>();
        match id.as_str() {
            "toggle" => kural.toggle(),
            "open" => kural.show_window(),
            "quit" => {
                kural.close();
                app.exit(0);
            }
            _ => {}
        }
    });
}

pub fn make(app: &AppHandle) -> tauri::Result<()> {
    TrayIconBuilder::with_id(ID)
        .icon(Image::from_bytes(IDLE)?)
        .tooltip("Kural")
        .menu(&menu(app, false)?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| chosen(app, &event))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                tray.app_handle().state::<Kural>().show_window();
            }
        })
        .build(app)?;
    Ok(())
}

pub fn show(kural: &Kural, recording: bool) {
    let app = &kural.app;
    let Some(tray) = app.tray_by_id(ID) else {
        return;
    };
    let (icon, text) = if recording {
        (RECORDING, "Kural is recording")
    } else {
        (IDLE, "Kural")
    };
    let _ = tray.set_icon(Image::from_bytes(icon).ok());
    let _ = tray.set_tooltip(Some(text));
    let _ = tray.set_menu(menu(app, recording).ok());
}

impl Kural {
    /// The pill shows while there is a recording, or a question about one, and Kural's own window
    /// isn't in front.
    pub fn show_pill(&self) {
        let windows = (
            self.app.get_webview_window("main"),
            self.app.get_webview_window("pill"),
        );
        let (Some(main), Some(pill)) = windows else {
            return;
        };
        let wanted = self.live().is_some() || self.recording.asking.load(Ordering::Relaxed);
        if !wanted || main.is_focused().unwrap_or(false) {
            let _ = pill.hide();
            return;
        }
        if pill.is_visible().unwrap_or(false) {
            return; // It stays where the user dragged it.
        }
        if let Ok(Some(screen)) = pill.primary_monitor() {
            let width = f64::from(screen.size().width) / screen.scale_factor();
            let _ = pill.set_position(LogicalPosition::new((width - 176.0) / 2.0, 12.0));
        }
        let _ = pill.show();
    }
}
