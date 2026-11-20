//! App-wide settings: validation and side effects.
//!
//! Every Settings dialog change goes through [`apply`]. It validates first, then
//! applies the effects that can fail (global hotkey, autostart) and only saves
//! when they all worked, undoing the hotkey otherwise so the saved config never
//! disagrees with what is actually registered.

use pingilot_core::config::{Settings, Theme};
use tauri::{AppHandle, Emitter as _, Manager as _};
use tauri_plugin_autostart::ManagerExt as _;

use crate::state::AppState;

/// Fields the dialog does not edit: keep the live values, never the UI's copy
/// (Do Not Disturb can be toggled by a shortcut while the dialog is open).
fn keep_unedited(mut incoming: Settings, current: &Settings) -> Settings {
    incoming.dnd = current.dnd;
    incoming
}

pub fn apply(app: &AppHandle, incoming: Settings) -> Result<Settings, String> {
    let state = app.state::<AppState>();
    let current = state.read_config().settings.clone();
    let new = keep_unedited(incoming, &current)
        .validated()
        .map_err(|err| err.to_string())?;

    let hotkey_changed = new.global_hotkey != current.global_hotkey;
    if hotkey_changed {
        if let Err(err) = crate::hotkey::apply(app, new.global_hotkey.as_deref()) {
            let _ = crate::hotkey::apply(app, current.global_hotkey.as_deref());
            return Err(err);
        }
    }
    if new.autostart != current.autostart {
        if let Err(err) = set_autostart(app, new.autostart) {
            if hotkey_changed {
                let _ = crate::hotkey::apply(app, current.global_hotkey.as_deref());
            }
            return Err(err);
        }
    }

    let services: Vec<_> = state.read_config().services.iter().map(|s| s.id).collect();
    let mut new = new;
    new.link_rules
        .retain(|rule| services.contains(&rule.service_id));

    state.write_config(|config| config.settings = new.clone());
    set_fill_shortcut(new.onepassword.enabled);
    apply_window_options(app, &new);
    if new.window_title_follows_service != current.window_title_follows_service {
        crate::badges::sync_shell_badges(app);
    }

    if new.theme != current.theme {
        apply_theme(app, new.theme);
    }
    let _ = app.emit("settings-changed", ());
    Ok(new)
}

/// Tell the WebView2 host where downloads go.
pub fn apply_download_prefs(settings: &Settings) {
    #[cfg(windows)]
    pingilot_win::host::set_download_prefs(
        settings.downloads.dir.clone(),
        settings.downloads.open_folder_on_finish,
        settings.downloads.open_file_on_finish,
    );
    #[cfg(not(windows))]
    let _ = settings;
}

/// Always on top and the taskbar button. Safe to call repeatedly.
pub fn apply_window_options(app: &AppHandle, settings: &Settings) {
    apply_download_prefs(settings);
    let Some(window) = app.get_window(crate::app::MAIN_WINDOW) else {
        return;
    };
    if let Err(err) = window.set_always_on_top(settings.always_on_top) {
        tracing::warn!(?err, "could not change always on top");
    }
    if let Err(err) = window.set_skip_taskbar(!settings.show_in_taskbar) {
        tracing::warn!(?err, "could not change the taskbar button");
    }
}

/// `Ctrl+\` is only taken from pages while 1Password fill is on.
pub fn set_fill_shortcut(enabled: bool) {
    #[cfg(windows)]
    pingilot_win::host::set_fill_shortcut_enabled(enabled);
    #[cfg(not(windows))]
    let _ = enabled;
}

fn set_autostart(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let launcher = app.autolaunch();
    let result = if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    };
    result.map_err(|err| format!("could not change start with Windows: {err}"))
}

/// Window theme (drives the sidebar's `prefers-color-scheme`) and every live
/// service's profile.
pub fn apply_theme(app: &AppHandle, theme: Theme) {
    if let Some(window) = app.get_window(crate::app::MAIN_WINDOW) {
        let tauri_theme = match theme {
            Theme::System => None,
            Theme::Light => Some(tauri::Theme::Light),
            Theme::Dark => Some(tauri::Theme::Dark),
        };
        if let Err(err) = window.set_theme(tauri_theme) {
            tracing::warn!(?err, "could not set the window theme");
        }
    }
    #[cfg(windows)]
    {
        // The window's resolved theme, so `System` follows Windows.
        let dark = app
            .get_window(crate::app::MAIN_WINDOW)
            .and_then(|w| w.theme().ok())
            == Some(tauri::Theme::Dark);
        let on_main = app.clone();
        let _ = app.run_on_main_thread(move || {
            crate::services::manager::runtime::apply_theme(&on_main, dark);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unedited_fields_keep_their_live_values() {
        let mut current = Settings::default();
        current.dnd.enabled = true;
        let mut incoming = Settings {
            theme: Theme::Dark,
            ..Settings::default()
        };
        incoming.dnd.enabled = false;
        let merged = keep_unedited(incoming, &current);
        assert!(merged.dnd.enabled);
        assert_eq!(merged.theme, Theme::Dark);
    }
}
