//! Tauri commands and events for the sidebar UI (SPEC "Architecture": ui_api).
//!
//! Rust owns all state; the UI sends commands and renders events. Commands
//! that create webviews must be `async` (WebView2 deadlocks in sync
//! commands) — `activate_service` hops onto the UI thread itself via
//! `AppHandle::run_on_main_thread`, since the real `ServiceManager` lives in
//! a thread-local there (it isn't `Send`; see `services::manager::runtime`).

use pingilot_core::ServiceId;
use pingilot_core::badges::sidebar_label;
use pingilot_core::config::{ResourcePolicy, ServiceConfig, Workspace};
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
#[serde(rename_all = "camelCase")]
pub struct ServiceSummary {
    pub id: ServiceId,
    pub recipe_id: String,
    pub name: String,
    pub state: Lifecycle,
    pub active: bool,
    pub icon_svg: Option<String>,
    pub unread_label: String,
    pub direct_count: u32,
    pub indirect_count: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeSummary {
    pub id: String,
    pub name: String,
    pub icon_svg: String,
    pub service_url: String,
    pub has_team_id: bool,
    pub url_input_prefix: Option<String>,
    pub url_input_suffix: Option<String>,
    pub has_custom_url: bool,
}

/// Plain read from `AppState`, which is `Send + Sync` and safe from any
/// thread — no need to reach the UI-thread-only `ServiceManager` for this.
#[tauri::command]
pub fn list_services(state: State<'_, AppState>) -> Vec<ServiceSummary> {
    let active = state.active();
    let ordered: Vec<ServiceConfig> = {
        let config = state.read_config();
        let Some(workspace) = config.workspaces.first() else {
            return config
                .services
                .iter()
                .map(|svc| summarize_service(&state, svc, active))
                .collect();
        };
        let mut out = Vec::with_capacity(config.services.len());
        for id in &workspace.service_ids {
            if let Some(svc) = config.services.iter().find(|s| s.id == *id) {
                out.push(svc.clone());
            }
        }
        for svc in &config.services {
            if !workspace.service_ids.contains(&svc.id) {
                out.push(svc.clone());
            }
        }
        out
    };
    ordered
        .iter()
        .map(|svc| summarize_service(&state, svc, active))
        .collect()
}

fn summarize_service(
    state: &AppState,
    svc: &ServiceConfig,
    active: Option<ServiceId>,
) -> ServiceSummary {
    let rt = state.runtime(svc.id);
    let visible = if svc.enabled && rt.state != Lifecycle::Disabled {
        rt.unread.visible(&svc.badges)
    } else {
        pingilot_core::badges::Unread::ZERO
    };
    ServiceSummary {
        id: svc.id,
        recipe_id: svc.recipe_id.clone(),
        name: svc.name.clone(),
        state: rt.state,
        active: active == Some(svc.id),
        icon_svg: state
            .recipes()
            .get(&svc.recipe_id)
            .map(|r| r.icon_svg.clone()),
        unread_label: sidebar_label(visible),
        direct_count: visible.direct,
        indirect_count: visible.indirect,
    }
}

#[tauri::command]
pub fn list_recipes(state: State<'_, AppState>) -> Vec<RecipeSummary> {
    state
        .recipes()
        .list()
        .into_iter()
        .map(|r| RecipeSummary {
            id: r.manifest.id.clone(),
            name: r.manifest.name.clone(),
            icon_svg: r.icon_svg.clone(),
            service_url: r.manifest.config.service_url.clone(),
            has_team_id: r.manifest.config.has_team_id,
            url_input_prefix: r.manifest.config.url_input_prefix.clone(),
            url_input_suffix: r.manifest.config.url_input_suffix.clone(),
            has_custom_url: r.manifest.config.has_custom_url,
        })
        .collect()
}

struct NewServiceParams {
    recipe_id: String,
    name: String,
    team_id: Option<String>,
    custom_url: Option<String>,
    notifications_enabled: bool,
}

fn validate_http_url(raw: &str) -> Result<String, String> {
    let parsed = url::Url::parse(raw.trim()).map_err(|err| format!("invalid URL: {err}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("only http:// and https:// URLs are supported".into());
    }
    Ok(parsed.into())
}

fn create_service(
    app: &AppHandle,
    state: &AppState,
    params: NewServiceParams,
) -> Result<ServiceId, String> {
    let name = params.name.trim();
    if name.is_empty() {
        return Err("name must not be empty".into());
    }
    let cleaned_team = params
        .team_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let cleaned_custom_url = params
        .custom_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let (resolved_url, default_resources) = if params.recipe_id == "custom" {
        let raw_url = cleaned_custom_url.ok_or_else(|| "URL must not be empty".to_string())?;
        (validate_http_url(raw_url)?, ResourcePolicy::Default)
    } else {
        let recipe = state
            .recipes()
            .get(&params.recipe_id)
            .ok_or_else(|| format!("unknown recipe: {}", params.recipe_id))?;
        let raw_url = if recipe.manifest.config.has_custom_url
            && let Some(custom) = cleaned_custom_url
        {
            custom.to_string()
        } else {
            recipe
                .manifest
                .resolve_url(cleaned_team.as_deref())
                .map_err(|err| err.to_string())?
        };
        let resources = recipe
            .manifest
            .pingilot
            .as_ref()
            .and_then(|p| p.default_resources)
            .map(ResourcePolicy::from)
            .unwrap_or_default();
        (validate_http_url(&raw_url)?, resources)
    };

    let mut service = ServiceConfig::new(params.recipe_id, name, resolved_url);
    service.team_id = cleaned_team;
    service.notifications.enabled = params.notifications_enabled;
    service.resources = default_resources;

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

/// Registers a service from a bundled/user recipe or `"custom"` URL.
/// Doesn't create a webview itself — that happens when activated — so it
/// cannot deadlock WebView2 and stays a plain synchronous command.
#[tauri::command]
pub fn add_service(
    app: AppHandle,
    state: State<'_, AppState>,
    recipe_id: String,
    name: String,
    team_id: Option<String>,
    custom_url: Option<String>,
    notifications_enabled: Option<bool>,
) -> Result<ServiceId, String> {
    create_service(
        &app,
        &state,
        NewServiceParams {
            recipe_id,
            name,
            team_id,
            custom_url,
            notifications_enabled: notifications_enabled.unwrap_or(true),
        },
    )
}

/// Convenience wrapper for M1 callers adding a bare `"custom"` service.
#[tauri::command]
pub fn add_custom_service(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    url: String,
) -> Result<ServiceId, String> {
    create_service(
        &app,
        &state,
        NewServiceParams {
            recipe_id: "custom".into(),
            name,
            team_id: None,
            custom_url: Some(url),
            notifications_enabled: true,
        },
    )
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
