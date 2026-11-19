//! Tauri commands and events for the sidebar UI (SPEC "Architecture": ui_api).
//!
//! Rust owns all state; the UI sends commands and renders events. Commands
//! that create webviews must be `async` (WebView2 deadlocks in sync
//! commands) — `activate_service` hops onto the UI thread itself via
//! `AppHandle::run_on_main_thread`, since the real `ServiceManager` lives in
//! a thread-local there (it isn't `Send`; see `services::manager::runtime`).

use pingilot_core::ServiceId;
use pingilot_core::config::{ServiceConfig, Workspace};
use pingilot_core::lifecycle::Lifecycle;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct AppInfo {
    name: &'static str,
    version: &'static str,
}

#[tauri::command]
pub fn app_info() -> AppInfo {
    AppInfo {
        name: "Pingilot",
        version: env!("CARGO_PKG_VERSION"),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ServiceSummary {
    id: ServiceId,
    name: String,
    state: Lifecycle,
    active: bool,
}

/// Plain read from `AppState`, which is `Send + Sync` and safe from any
/// thread — no need to reach the UI-thread-only `ServiceManager` for this.
#[tauri::command]
pub fn list_services(state: State<'_, AppState>) -> Vec<ServiceSummary> {
    let active = state.active();
    let config = state.read_config();
    let to_summary = |svc: &ServiceConfig| ServiceSummary {
        id: svc.id,
        name: svc.name.clone(),
        state: state.lifecycle(svc.id),
        active: active == Some(svc.id),
    };
    let Some(workspace) = config.workspaces.first() else {
        return config.services.iter().map(to_summary).collect();
    };
    let mut out = Vec::with_capacity(config.services.len());
    for id in &workspace.service_ids {
        if let Some(svc) = config.services.iter().find(|s| s.id == *id) {
            out.push(to_summary(svc));
        }
    }
    for svc in &config.services {
        if !workspace.service_ids.contains(&svc.id) {
            out.push(to_summary(svc));
        }
    }
    out
}

/// Registers a new custom-URL service in the current workspace (creating a
/// default one if there isn't one yet). Doesn't create a webview itself —
/// that happens the first time the UI activates it — so there's no
/// WebView2 deadlock risk and this stays a plain, synchronous command.
#[tauri::command]
pub fn add_custom_service(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    url: String,
) -> Result<ServiceId, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("name must not be empty".into());
    }
    let parsed = url::Url::parse(&url).map_err(|err| format!("invalid URL: {err}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("only http:// and https:// URLs are supported".into());
    }

    let service = ServiceConfig::new("custom", name, parsed.as_str());
    let id = service.id;
    state.write_config(|config| {
        config.services.push(service);
        match config.workspaces.first_mut() {
            Some(workspace) => workspace.service_ids.push(id),
            None => {
                let mut workspace = Workspace::new("Home");
                workspace.service_ids.push(id);
                config.workspaces.push(workspace);
            }
        }
    });
    state.set_lifecycle(id, Lifecycle::Unloaded);

    let _ = app.emit("service-added", id);
    Ok(id)
}

/// Activates (or creates) a service's webview. Fire-and-forget: the actual
/// WebView2 work happens on the UI thread; the UI learns the result from
/// `service-state-changed`/`service-activated`, not this command's return.
#[tauri::command]
pub async fn activate_service(app: AppHandle, id: ServiceId) -> Result<(), String> {
    #[cfg(windows)]
    {
        let for_main_thread = app.clone();
        app.run_on_main_thread(move || {
            crate::services::manager::runtime::activate(&for_main_thread, id);
            let _ = for_main_thread.emit("service-activated", id);
        })
        .map_err(|err| err.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, id);
        Err("service webviews are Windows-only".into())
    }
}

/// Temporarily hide or restore the active service webview while a full-window
/// sidebar modal (such as the Add Service form) is open.
#[tauri::command]
pub async fn set_modal_open(app: AppHandle, open: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        app.run_on_main_thread(move || {
            crate::services::manager::runtime::set_modal_open(open);
        })
        .map_err(|err| err.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, open);
        Ok(())
    }
}
