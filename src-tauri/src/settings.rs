//! App-wide settings: validation and side effects.
//!
//! Every Settings dialog change goes through [`apply`]. It validates first, then
//! applies the effects that can fail (global hotkey, autostart) and only saves
//! when they all worked, undoing the hotkey otherwise so the saved config never
//! disagrees with what is actually registered.

use pingilot_core::config::{Settings, Theme};
use tauri::{AppHandle, Emitter as _, Manager as _};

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
    if hotkey_changed && let Err(err) = crate::hotkey::apply(app, new.global_hotkey.as_deref()) {
        let _ = crate::hotkey::apply(app, current.global_hotkey.as_deref());
        return Err(err);
    }
    if new.autostart != current.autostart
        && let Err(err) = set_autostart(app, new.autostart)
    {
        if hotkey_changed {
            let _ = crate::hotkey::apply(app, current.global_hotkey.as_deref());
        }
        return Err(err);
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

/// The registry value name for "Start with Windows": the product name, which the NSIS
/// uninstaller hook (`windows/hooks.nsh`) also removes.
#[cfg(windows)]
fn autostart_name(app: &AppHandle) -> String {
    app.package_info().name.clone()
}

/// Turn "Start with Windows" on or off. The command line is written with the program path
/// quoted (see `pingilot_core::app_dirs::run_command`); off removes both registry values.
#[cfg(windows)]
fn set_autostart(app: &AppHandle, enabled: bool) -> Result<(), String> {
    use pingilot_core::autostart;

    let registry = pingilot_win::run_key::RegistryRunKey::current_user();
    let name = autostart_name(app);
    let result = if enabled {
        let exe = std::env::current_exe()
            .map_err(|err| format!("could not change start with Windows: {err}"))?;
        autostart::enable(&registry, &name, &exe, &[autostart::MINIMIZED_ARG])
    } else {
        autostart::disable(&registry, &name)
    };
    result.map_err(|err| format!("could not change start with Windows: {err}"))
}

#[cfg(not(windows))]
fn set_autostart(_app: &AppHandle, _enabled: bool) -> Result<(), String> {
    Err("start with Windows is only available on Windows".to_string())
}

/// Older builds registered "Start with Windows" with the program path unquoted. Rewrite such a
/// value quoted, once per start; it does nothing when the entry is missing, already quoted, or
/// starts a different program. Failures are logged and never block startup.
pub fn requote_legacy_autostart(app: &AppHandle) {
    #[cfg(windows)]
    {
        let registry = pingilot_win::run_key::RegistryRunKey::current_user();
        let result = std::env::current_exe()
            .map_err(|err| err.to_string())
            .and_then(|exe| {
                pingilot_core::autostart::requote_legacy(&registry, &autostart_name(app), &exe)
                    .map_err(|err| err.to_string())
            });
        match result {
            Ok(true) => tracing::info!("rewrote the start-with-Windows entry with a quoted path"),
            Ok(false) => {}
            Err(err) => tracing::warn!(%err, "could not check the start-with-Windows entry"),
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

/// "Start with Windows" stores whichever program turned it on, so after enabling it in a dev
/// build (or before reinstalling elsewhere) sign-in kept starting that other copy. When this is
/// the installed copy and the setting is on, re-point an entry that starts another copy to this
/// one. Dev builds never claim it. Failures are logged and never block startup.
pub fn claim_autostart(app: &AppHandle) {
    #[cfg(windows)]
    {
        use pingilot_core::autostart;

        if !app.state::<AppState>().read_config().settings.autostart {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        if !autostart::is_installed_copy(&exe) {
            return;
        }
        let registry = pingilot_win::run_key::RegistryRunKey::current_user();
        match autostart::claim(
            &registry,
            &autostart_name(app),
            &exe,
            &[autostart::MINIMIZED_ARG],
        ) {
            Ok(true) => tracing::info!("pointed start-with-Windows at the installed copy"),
            Ok(false) => {}
            Err(err) => tracing::warn!(%err, "could not update the start-with-Windows entry"),
        }
    }
    #[cfg(not(windows))]
    let _ = app;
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
