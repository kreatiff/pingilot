//! The right-click menu on a rail service. It is a native popup menu, not HTML:
//! service webviews are child windows that cover everything right of the rail,
//! so a web menu would be clipped to the 64 px rail or force the page to hide.
//!
//! Item ids are `svc|<service id>|<action>`; `handle_menu_event` routes them.

use pingilot_core::ServiceId;
use pingilot_core::workspace;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::{AppHandle, Emitter as _, Manager as _};

use crate::state::AppState;

const PREFIX: &str = "svc";

fn item_id(id: ServiceId, action: &str) -> String {
    format!("{PREFIX}|{id}|{action}")
}

/// Parse `svc|<id>|<action>`.
fn parse(raw: &str) -> Option<(ServiceId, &str)> {
    let mut parts = raw.splitn(3, '|');
    if parts.next()? != PREFIX {
        return None;
    }
    let id = ServiceId::parse_str(parts.next()?).ok()?;
    Some((id, parts.next()?))
}

/// Position of a service in its workspace and that workspace's length.
fn position(state: &AppState, id: ServiceId) -> Option<(usize, usize)> {
    let config = state.read_config();
    let ws = config
        .workspaces
        .iter()
        .find(|w| w.service_ids.contains(&id))?;
    let index = ws.service_ids.iter().position(|s| *s == id)?;
    Some((index, ws.service_ids.len()))
}

/// Pops the menu up at the cursor. Must run on the main thread.
pub fn show(app: &AppHandle, id: ServiceId) -> tauri::Result<()> {
    let state = app.state::<AppState>();
    let (enabled, loaded) = {
        let config = state.read_config();
        let Some(svc) = config.services.iter().find(|s| s.id == id) else {
            return Ok(());
        };
        (svc.enabled, state.lifecycle(id).has_webview())
    };
    let (index, len) = position(&state, id).unwrap_or((0, 1));

    let reload = MenuItem::with_id(app, item_id(id, "reload"), "Reload", loaded, None::<&str>)?;
    let settings = MenuItem::with_id(
        app,
        item_id(id, "settings"),
        "Service settings...",
        true,
        None::<&str>,
    )?;
    let toggle = MenuItem::with_id(
        app,
        item_id(id, if enabled { "disable" } else { "enable" }),
        if enabled { "Disable" } else { "Enable" },
        true,
        None::<&str>,
    )?;
    let up = MenuItem::with_id(app, item_id(id, "up"), "Move up", index > 0, None::<&str>)?;
    let down = MenuItem::with_id(
        app,
        item_id(id, "down"),
        "Move down",
        index + 1 < len,
        None::<&str>,
    )?;
    let remove = MenuItem::with_id(app, item_id(id, "remove"), "Remove...", true, None::<&str>)?;
    let sep_a = PredefinedMenuItem::separator(app)?;
    let sep_b = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[
            &reload, &settings, &sep_a, &up, &down, &sep_b, &toggle, &remove,
        ],
    )?;
    if let Some(window) = app.get_window(crate::app::MAIN_WINDOW) {
        window.popup_menu(&menu)?;
    }
    Ok(())
}

/// Moves a service one place within its workspace.
fn move_by(app: &AppHandle, id: ServiceId, delta: isize) {
    let state = app.state::<AppState>();
    let Some((index, _)) = position(&state, id) else {
        return;
    };
    let Some(target) = index.checked_add_signed(delta) else {
        return;
    };
    state.write_config(|config| {
        if let Some(ws) = workspace::workspace_of(config, id) {
            let _ = workspace::reorder_service(config, ws, id, target);
        }
    });
    let _ = app.emit("service-updated", id);
}

/// Routes a native menu click. Returns false for ids that are not ours.
pub fn handle_menu_event(app: &AppHandle, raw: &str) -> bool {
    let Some((id, action)) = parse(raw) else {
        return false;
    };
    match action {
        "settings" => {
            let _ = app.emit("open-service-settings", id);
        }
        "remove" => {
            // Destructive: the sidebar asks for confirmation first.
            let _ = app.emit("confirm-remove-service", id);
        }
        "up" => move_by(app, id, -1),
        "down" => move_by(app, id, 1),
        #[cfg(windows)]
        "reload" => crate::services::manager::runtime::reload_service(app, id),
        #[cfg(windows)]
        "enable" => crate::services::manager::runtime::set_service_enabled(app, id, true),
        #[cfg(windows)]
        "disable" => crate::services::manager::runtime::set_service_enabled(app, id, false),
        other => tracing::debug!(action = other, "service menu: unhandled action"),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_ids_round_trip() {
        let id = ServiceId::now_v7();
        let raw = item_id(id, "disable");
        assert_eq!(parse(&raw), Some((id, "disable")));
    }

    #[test]
    fn foreign_and_malformed_ids_are_ignored() {
        assert_eq!(parse("show_hide"), None);
        assert_eq!(parse("quit"), None);
        assert_eq!(parse("svc|not-a-uuid|reload"), None);
        assert_eq!(parse(&format!("svc|{}", ServiceId::now_v7())), None);
    }
}
