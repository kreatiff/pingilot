//! The right-click menu on a rail service. It is a native popup menu, not HTML:
//! service webviews are child windows that cover everything right of the rail,
//! so a web menu would be clipped to the 64 px rail or force the page to hide.
//!
//! Item ids are `svc|<service id>|<action>`; `handle_menu_event` routes them.

use pingilot_core::ServiceId;
use pingilot_core::workspace;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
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

/// Prefix of the action for "Move to workspace": `ws<workspace id>`.
const WORKSPACE_ACTION: &str = "ws|";

/// The other workspaces a service can move to, with their menu labels. Empty when
/// there is only one workspace.
fn move_targets(state: &AppState, id: ServiceId) -> Vec<(pingilot_core::WorkspaceId, String)> {
    let config = state.read_config();
    let current = workspace::workspace_of(&config, id);
    config
        .workspaces
        .iter()
        .filter(|w| Some(w.id) != current)
        .map(|w| {
            let label = match &w.icon {
                Some(icon) => format!("{icon} {}", w.name),
                None => w.name.clone(),
            };
            (w.id, label.replace('&', "&&"))
        })
        .collect()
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
    let targets = move_targets(&state, id);
    let target_items: Vec<MenuItem<tauri::Wry>> = targets
        .iter()
        .map(|(ws, label)| {
            MenuItem::with_id(
                app,
                item_id(id, &format!("{WORKSPACE_ACTION}{ws}")),
                label,
                true,
                None::<&str>,
            )
        })
        .collect::<tauri::Result<_>>()?;
    let target_refs: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> = target_items
        .iter()
        .map(|i| i as &dyn tauri::menu::IsMenuItem<tauri::Wry>)
        .collect();
    let move_to = Submenu::with_items(
        app,
        "Move to workspace",
        !target_refs.is_empty(),
        &target_refs,
    )?;
    let mut items: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> =
        vec![&reload, &settings, &sep_a, &up, &down];
    if !target_refs.is_empty() {
        items.push(&move_to);
    }
    items.extend([
        &sep_b as &dyn tauri::menu::IsMenuItem<tauri::Wry>,
        &toggle,
        &remove,
    ]);
    let menu = Menu::with_items(app, &items)?;
    if let Some(window) = app.get_window(crate::app::MAIN_WINDOW) {
        window.popup_menu(&menu)?;
    }
    Ok(())
}

const LOGIN_PREFIX: &str = "login";

/// Parse `login|<service id>|<item id>`.
fn parse_login(raw: &str) -> Option<(ServiceId, String)> {
    let mut parts = raw.splitn(3, '|');
    if parts.next()? != LOGIN_PREFIX {
        return None;
    }
    let id = ServiceId::parse_str(parts.next()?).ok()?;
    let item = parts.next()?;
    (!item.is_empty()).then(|| (id, item.to_string()))
}

/// Menu text: `&` would turn the next letter into a keyboard mnemonic, so it is doubled.
fn menu_label(candidate: &crate::services::manager::fill::Candidate) -> String {
    let text = match &candidate.username {
        Some(user) => format!("{} - {user}", candidate.title),
        None => candidate.title.clone(),
    };
    text.replace('&', "&&")
}

/// The login picker for a sign-in popup, as a native menu at the cursor (a popup window is
/// outside the sidebar, so the sidebar's picker cannot be shown over it).
pub fn show_login_picker(
    app: &AppHandle,
    id: ServiceId,
    candidates: &[crate::services::manager::fill::Candidate],
) -> tauri::Result<()> {
    let items: Vec<MenuItem<tauri::Wry>> = candidates
        .iter()
        .map(|c| {
            MenuItem::with_id(
                app,
                format!("{LOGIN_PREFIX}|{id}|{}", c.id),
                menu_label(c),
                true,
                None::<&str>,
            )
        })
        .collect::<tauri::Result<_>>()?;
    let refs: Vec<&dyn tauri::menu::IsMenuItem<tauri::Wry>> = items
        .iter()
        .map(|i| i as &dyn tauri::menu::IsMenuItem<tauri::Wry>)
        .collect();
    let menu = Menu::with_items(app, &refs)?;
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

/// Moves a service to another workspace; the rail follows it only when it is the one on screen.
pub fn move_to_workspace(
    app: &AppHandle,
    id: ServiceId,
    ws: pingilot_core::WorkspaceId,
    index: Option<usize>,
) -> Result<(), String> {
    let state = app.state::<AppState>();
    state
        .write_config(|config| workspace::move_service(config, id, ws, index))
        .map_err(|err| err.to_string())?;
    if state.active() == Some(id) {
        state.set_active_workspace(ws);
    }
    let _ = app.emit("workspaces-changed", ());
    Ok(())
}

/// Routes a native menu click. Returns false for ids that are not ours.
pub fn handle_menu_event(app: &AppHandle, raw: &str) -> bool {
    if let Some((id, item)) = parse_login(raw) {
        #[cfg(windows)]
        crate::services::manager::runtime::onepassword_pick(app, id, item);
        #[cfg(not(windows))]
        let _ = (app, id, item);
        return true;
    }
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
        other if other.starts_with(WORKSPACE_ACTION) => {
            if let Ok(ws) = pingilot_core::WorkspaceId::parse_str(&other[WORKSPACE_ACTION.len()..])
                && let Err(err) = move_to_workspace(app, id, ws, None)
            {
                tracing::warn!(%err, "service menu: move to workspace failed");
            }
        }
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

    #[test]
    fn login_picker_ids_round_trip_and_labels_escape_mnemonics() {
        let id = ServiceId::now_v7();
        assert_eq!(
            parse_login(&format!("login|{id}|abc123")),
            Some((id, "abc123".to_string()))
        );
        assert_eq!(parse_login(&format!("svc|{id}|reload")), None);
        assert_eq!(parse_login(&format!("login|{id}|")), None);
        assert_eq!(parse_login("login|not-an-id|x"), None);

        let candidate = crate::services::manager::fill::Candidate {
            id: "a".into(),
            title: "R&D tools".into(),
            username: Some("alice".into()),
        };
        assert_eq!(menu_label(&candidate), "R&&D tools - alice");
    }
}
