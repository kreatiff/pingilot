//! The global show/hide hotkey (`settings.global_hotkey`, default `Ctrl+Alt+Space`).
//!
//! Validation lives in `pingilot_core::shortcuts::parse_accelerator`. A
//! combination another app already owns can't be registered, so the outcome is
//! kept in `HotkeyStatus` for Settings to show instead of failing silently.

use std::sync::Mutex;

use pingilot_core::shortcuts::parse_accelerator;
use tauri::{AppHandle, Manager as _};
use tauri_plugin_global_shortcut::{GlobalShortcutExt as _, ShortcutState};

use crate::state::AppState;

/// The last registration error, or `None` when the hotkey is registered or off.
#[derive(Default)]
pub struct HotkeyStatus(Mutex<Option<String>>);

impl HotkeyStatus {
    fn set(&self, error: Option<String>) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = error;
        }
    }

    pub fn error(&self) -> Option<String> {
        self.0.lock().ok().and_then(|slot| slot.clone())
    }
}

/// The plugin, with the handler that shows or hides the main window.
pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                crate::app::toggle_main(app);
            }
        })
        .build()
}

/// Registers `hotkey` (replacing any previous one); `None` turns it off. The
/// error, if any, is also stored in `HotkeyStatus`.
pub fn apply(app: &AppHandle, hotkey: Option<&str>) -> Result<(), String> {
    let result = register(app, hotkey);
    if let Err(err) = &result {
        tracing::warn!(error = %err, "global hotkey not registered");
    }
    if let Some(status) = app.try_state::<HotkeyStatus>() {
        status.set(result.clone().err());
    }
    result
}

fn register(app: &AppHandle, hotkey: Option<&str>) -> Result<(), String> {
    let shortcuts = app.global_shortcut();
    shortcuts.unregister_all().map_err(|e| e.to_string())?;
    let Some(text) = hotkey.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(());
    };
    let accelerator = parse_accelerator(text).map_err(|e| e.to_string())?;
    shortcuts
        .register(accelerator.to_string().as_str())
        .map_err(|e| {
            format!("{accelerator} could not be registered, another app may be using it ({e})")
        })
}

/// Called once at startup, after `AppState` exists.
pub fn init(app: &AppHandle) {
    app.manage(HotkeyStatus::default());
    let hotkey = app
        .state::<AppState>()
        .read_config()
        .settings
        .global_hotkey
        .clone();
    let _ = apply(app, hotkey.as_deref());
}
