//! Tauri commands and events for the sidebar UI (SPEC "Architecture": ui_api).
//!
//! Rust owns all state; the UI sends commands and renders events. Commands
//! that create webviews must be `async` (WebView2 deadlocks in sync
//! commands) — `activate_service` hops onto the UI thread itself via
//! `AppHandle::run_on_main_thread`, since the real `ServiceManager` lives in
//! a thread-local there (it isn't `Send`; see `services::manager::runtime`).

use std::collections::BTreeMap;

use pingilot_core::ServiceId;
use pingilot_core::appearance::Appearance;
use pingilot_core::badges::sidebar_label;
use pingilot_core::config::{
    Decision, Dnd, NotificationPrefs, PermissionKind, ResourcePolicy, ServiceConfig, Workspace,
};
use pingilot_core::lifecycle::Lifecycle;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use crate::state::{AppState, PendingPermissionPrompt};

#[derive(Debug, Serialize)]
pub struct AppInfo {
    name: &'static str,
    version: &'static str,
}

/// A service as the quick switcher sees it.
#[derive(Debug, Deserialize)]
pub struct SwitcherCandidate {
    id: ServiceId,
    name: String,
    unread: u32,
}

/// Quick switcher ranking (`pingilot_core::switcher::rank`): ids best match first.
#[tauri::command]
pub fn rank_services(query: String, candidates: Vec<SwitcherCandidate>) -> Vec<ServiceId> {
    let candidates: Vec<pingilot_core::switcher::Candidate> = candidates
        .into_iter()
        .map(|c| pingilot_core::switcher::Candidate {
            id: c.id,
            name: c.name,
            unread: c.unread,
        })
        .collect();
    pingilot_core::switcher::rank(&query, &candidates)
}

/// The quit confirmation's OK button.
#[tauri::command]
pub fn quit_app(app: AppHandle) {
    crate::app::quit_app(&app);
}

/// The sidebar finished its first render (cold-start span ends here).
#[tauri::command]
pub fn ui_ready(app: tauri::AppHandle) {
    crate::perf::ui_ready();
    crate::app::show_when_ready(&app);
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
    pub notifications_enabled: bool,
    pub audible: bool,
    pub capturing_media: bool,
    pub unresponsive: bool,
    pub crash_limited: bool,
    pub enabled: bool,
    pub appearance: Appearance,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DndScheduleDto {
    pub start_minute: u16,
    pub end_minute: u16,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DndDto {
    pub enabled: bool,
    pub schedule: Option<DndScheduleDto>,
}

impl From<Dnd> for DndDto {
    fn from(dnd: Dnd) -> Self {
        Self {
            enabled: dnd.enabled,
            schedule: dnd.schedule.map(|s| DndScheduleDto {
                start_minute: s.start_minute,
                end_minute: s.end_minute,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationPrefsDto {
    pub enabled: bool,
    pub sound: bool,
    pub show_content: bool,
}

impl From<NotificationPrefs> for NotificationPrefsDto {
    fn from(prefs: NotificationPrefs) -> Self {
        Self {
            enabled: prefs.enabled,
            sound: prefs.sound,
            show_content: prefs.show_content,
        }
    }
}

impl From<NotificationPrefsDto> for NotificationPrefs {
    fn from(dto: NotificationPrefsDto) -> Self {
        Self {
            enabled: dto.enabled,
            sound: dto.sound,
            show_content: dto.show_content,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceSettingsDto {
    pub id: ServiceId,
    pub name: String,
    pub notifications: NotificationPrefsDto,
    pub permissions: BTreeMap<PermissionKind, Decision>,
    pub appearance: Appearance,
    pub resources: ResourcePolicy,
    /// `false` hides this service's unread count and dot everywhere (rail, taskbar, tray).
    pub show_badge: bool,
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
        notifications_enabled: svc.notifications.enabled,
        audible: rt.audible,
        capturing_media: rt.capturing_media,
        unresponsive: rt.unresponsive,
        crash_limited: rt.crash_limited,
        enabled: svc.enabled,
        appearance: svc.appearance.clone(),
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

/// Reload a crashed or unresponsive service (user pressed Reload).
#[tauri::command]
pub async fn reload_service(app: AppHandle, id: ServiceId) -> Result<(), String> {
    #[cfg(windows)]
    {
        let on_ui = app.clone();
        app.run_on_main_thread(move || {
            crate::services::manager::runtime::reload_service(&on_ui, id);
        })
        .map_err(|err| err.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, id);
        Err("service webviews are Windows-only".into())
    }
}

/// User chose "Wait" on the "Not responding" prompt.
#[tauri::command]
pub async fn wait_unresponsive_service(app: AppHandle, id: ServiceId) -> Result<(), String> {
    #[cfg(windows)]
    {
        let on_ui = app.clone();
        app.run_on_main_thread(move || {
            crate::services::manager::runtime::wait_unresponsive(&on_ui, id);
        })
        .map_err(|err| err.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, id);
        Ok(())
    }
}

/// The bar's Fill button: same as pressing Ctrl+\ on that service.
#[tauri::command]
pub async fn onepassword_fill(app: AppHandle, id: ServiceId) -> Result<(), String> {
    #[cfg(windows)]
    {
        let on_main = app.clone();
        app.run_on_main_thread(move || {
            crate::services::manager::runtime::onepassword_fill(&on_main, id)
        })
        .map_err(|err| err.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, id);
        Ok(())
    }
}

/// A login chosen in the picker. The id must be one the picker offered.
#[tauri::command]
pub async fn onepassword_pick(
    app: AppHandle,
    id: ServiceId,
    item_id: String,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        let on_main = app.clone();
        app.run_on_main_thread(move || {
            crate::services::manager::runtime::onepassword_pick(&on_main, id, item_id);
        })
        .map_err(|err| err.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, id, item_id);
        Ok(())
    }
}

/// The bar's close button (or cancelling the picker).
#[tauri::command]
pub async fn onepassword_dismiss(app: AppHandle, id: ServiceId) -> Result<(), String> {
    #[cfg(windows)]
    {
        let on_main = app.clone();
        app.run_on_main_thread(move || {
            crate::services::manager::runtime::onepassword_dismiss(&on_main, id)
        })
        .map_err(|err| err.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, id);
        Ok(())
    }
}

/// Reserve space at the top of the service area for a sidebar banner, so the
/// service child `HWND` does not cover it.
#[tauri::command]
pub async fn set_top_inset(app: AppHandle, inset: f64) -> Result<(), String> {
    #[cfg(windows)]
    {
        app.run_on_main_thread(move || {
            crate::services::manager::runtime::set_top_inset(inset);
        })
        .map_err(|err| err.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, inset);
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsRow {
    pub id: ServiceId,
    /// Recipe id only: no user-chosen name, URL or page title, so the table
    /// is safe to paste into a bug report.
    pub recipe_id: String,
    pub state: Lifecycle,
    pub approx_memory_bytes: Option<u64>,
    pub unread: u32,
    pub idle_secs: Option<u64>,
    pub crash_count: u32,
}

#[tauri::command]
pub fn get_diagnostics(state: State<'_, AppState>) -> Vec<DiagnosticsRow> {
    let now = std::time::Instant::now();
    let services: Vec<(ServiceId, String)> = state
        .read_config()
        .services
        .iter()
        .map(|s| (s.id, s.recipe_id.clone()))
        .collect();
    services
        .into_iter()
        .map(|(id, recipe_id)| {
            let rt = state.runtime(id);
            DiagnosticsRow {
                id,
                recipe_id,
                state: rt.state,
                approx_memory_bytes: rt.approx_memory_bytes,
                unread: rt.unread.direct,
                idle_secs: rt
                    .last_active
                    .map(|t| now.saturating_duration_since(t).as_secs()),
                crash_count: rt.crash_count,
            }
        })
        .collect()
}

/// Saves a service's custom icon and box background after validating them.
/// Returns what was stored (normalised) so the dialog can show it.
#[tauri::command]
pub fn update_service_appearance(
    app: AppHandle,
    state: State<'_, AppState>,
    id: ServiceId,
    appearance: Appearance,
) -> Result<Appearance, String> {
    let appearance = appearance.validated().map_err(|err| err.to_string())?;
    let stored = appearance.clone();
    let found = state.write_config(|config| {
        config.services.iter_mut().find(|s| s.id == id).map(|svc| {
            svc.appearance = appearance;
        })
    });
    if found.is_none() {
        return Err(format!("unknown service: {id}"));
    }
    let _ = app.emit("service-updated", id);
    Ok(stored)
}

/// Pops up the native right-click menu for a rail service.
#[tauri::command]
pub async fn show_service_menu(app: AppHandle, id: ServiceId) -> Result<(), String> {
    let on_main = app.clone();
    app.run_on_main_thread(move || {
        if let Err(err) = crate::service_menu::show(&on_main, id) {
            tracing::warn!(?err, "service menu failed");
        }
    })
    .map_err(|err| err.to_string())
}

/// Drag-and-drop reorder: put `id` at `new_index` within its workspace.
#[tauri::command]
pub fn reorder_service(
    app: AppHandle,
    state: State<'_, AppState>,
    id: ServiceId,
    new_index: usize,
) -> Result<(), String> {
    state
        .write_config(|config| {
            let ws = pingilot_core::workspace::workspace_of(config, id)
                .ok_or(pingilot_core::workspace::WorkspaceError::ServiceNotFound)?;
            pingilot_core::workspace::reorder_service(config, ws, id, new_index)
        })
        .map_err(|err| err.to_string())?;
    let _ = app.emit("service-updated", id);
    Ok(())
}

/// Removes a service (the sidebar has already asked for confirmation).
#[tauri::command]
pub async fn remove_service(app: AppHandle, id: ServiceId) -> Result<(), String> {
    #[cfg(windows)]
    {
        let on_main = app.clone();
        app.run_on_main_thread(move || {
            crate::services::manager::runtime::remove_service(&on_main, id);
        })
        .map_err(|err| err.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, id);
        Err("service webviews are Windows-only".into())
    }
}

/// App-wide settings for the Settings dialog.
#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> pingilot_core::config::Settings {
    state.read_config().settings.clone()
}

/// Validate, apply side effects (hotkey, autostart, theme) and save. On any
/// failure nothing is saved and the error is shown in the dialog.
#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    settings: pingilot_core::config::Settings,
) -> Result<pingilot_core::config::Settings, String> {
    crate::settings::apply(&app, settings)
}

/// Third-party licence texts, generated by `cargo xtask licenses` and embedded
/// in the binary so they travel with every copy of the app.
#[tauri::command]
pub fn get_licenses() -> &'static str {
    include_str!("../resources/THIRD_PARTY_LICENSES.txt")
}

/// Opens the folder where user recipes live, creating it if needed.
#[tauri::command]
pub fn open_recipes_folder(app: AppHandle) -> Result<(), String> {
    use tauri::Manager as _;
    use tauri_plugin_opener::OpenerExt as _;
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|err| err.to_string())?
        .join("recipes");
    std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|err| err.to_string())
}

/// Why the global hotkey is not registered, or `None` when it is (or is off).
#[tauri::command]
pub fn get_hotkey_status(status: State<'_, crate::hotkey::HotkeyStatus>) -> Option<String> {
    status.error()
}

#[tauri::command]
pub fn get_dnd(state: State<'_, AppState>) -> DndDto {
    state.read_config().settings.dnd.into()
}

#[tauri::command]
pub fn set_dnd(app: AppHandle, state: State<'_, AppState>, enabled: bool) -> DndDto {
    state.set_dnd_enabled(enabled);
    let dto: DndDto = state.read_config().settings.dnd.into();
    let _ = app.emit("dnd-changed", dto);
    dto
}

#[tauri::command]
pub fn list_permission_prompts(state: State<'_, AppState>) -> Vec<PendingPermissionPrompt> {
    state.list_permission_prompts()
}

#[tauri::command]
pub async fn respond_permission_prompt(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: u64,
    allow: bool,
    remember: bool,
) -> Result<(), String> {
    let prompt = state
        .take_permission_prompt(request_id)
        .ok_or_else(|| format!("unknown permission request: {request_id}"))?;
    if remember {
        let decision = if allow {
            Decision::Allow
        } else {
            Decision::Deny
        };
        state.set_permission_decision(prompt.service_id, prompt.kind, decision);
    }
    #[cfg(windows)]
    {
        let for_main = app.clone();
        app.run_on_main_thread(move || {
            crate::services::manager::runtime::finish_permission_request(
                &for_main, prompt, allow, remember,
            );
        })
        .map_err(|err| err.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, prompt, allow, remember);
        Ok(())
    }
}

#[tauri::command]
pub fn get_service_settings(
    state: State<'_, AppState>,
    id: ServiceId,
) -> Result<ServiceSettingsDto, String> {
    let cfg = state.read_config();
    let svc = cfg
        .services
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| format!("unknown service: {id}"))?;
    Ok(ServiceSettingsDto {
        id: svc.id,
        name: svc.name.clone(),
        notifications: svc.notifications.into(),
        permissions: svc.permissions.clone(),
        appearance: svc.appearance.clone(),
        resources: svc.resources,
        show_badge: svc.badges.direct || svc.badges.indirect,
    })
}

/// Show or hide a service's unread count and dot. Hidden services also drop out of the
/// taskbar, tray and window-title totals (`Unread::visible` zeroes them).
#[tauri::command]
pub async fn update_service_badge(
    app: AppHandle,
    state: State<'_, AppState>,
    id: ServiceId,
    show: bool,
) -> Result<ServiceSummary, String> {
    if !state.set_service_badge_visible(id, show) {
        return Err(format!("unknown service: {id}"));
    }
    let summary = {
        let cfg = state.read_config();
        let active = state.active();
        cfg.services
            .iter()
            .find(|s| s.id == id)
            .map(|svc| summarize_service(&state, svc, active))
            .ok_or_else(|| format!("unknown service: {id}"))?
    };
    let _ = app.emit("service-state-changed", id);
    let for_main = app.clone();
    app.run_on_main_thread(move || crate::badges::sync_shell_badges(&for_main))
        .map_err(|err| err.to_string())?;
    Ok(summary)
}

/// Set a service's sleep policy: the global timers (`default`), its own timers (`custom`), or
/// never sleep (`keep_alive`).
#[tauri::command]
pub fn update_service_resources(
    state: State<'_, AppState>,
    id: ServiceId,
    resources: ResourcePolicy,
) -> Result<ResourcePolicy, String> {
    let resources = resources.validated().map_err(|err| err.to_string())?;
    if !state.set_service_resources(id, resources) {
        return Err(format!("unknown service: {id}"));
    }
    Ok(resources)
}

#[tauri::command]
pub async fn update_service_notifications(
    app: AppHandle,
    state: State<'_, AppState>,
    id: ServiceId,
    prefs: NotificationPrefsDto,
) -> Result<ServiceSummary, String> {
    let core_prefs: NotificationPrefs = prefs.into();
    if !state.set_service_notifications(id, core_prefs) {
        return Err(format!("unknown service: {id}"));
    }
    let summary = {
        let cfg = state.read_config();
        let active = state.active();
        cfg.services
            .iter()
            .find(|s| s.id == id)
            .map(|svc| summarize_service(&state, svc, active))
            .ok_or_else(|| format!("unknown service: {id}"))?
    };
    let _ = app.emit("service-state-changed", id);
    #[cfg(windows)]
    {
        let for_main = app.clone();
        app.run_on_main_thread(move || {
            crate::services::manager::runtime::sync_notifications_enabled(
                &for_main,
                id,
                core_prefs.enabled,
            );
        })
        .map_err(|err| err.to_string())?;
    }
    Ok(summary)
}

#[tauri::command]
pub async fn reset_service_permissions(
    app: AppHandle,
    state: State<'_, AppState>,
    id: ServiceId,
) -> Result<ServiceSettingsDto, String> {
    let (name, notifications, stored_keys, appearance, resources, show_badge) = {
        let cfg = state.read_config();
        let svc = cfg
            .services
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| format!("unknown service: {id}"))?;
        (
            svc.name.clone(),
            svc.notifications.into(),
            svc.permissions.keys().copied().collect::<Vec<_>>(),
            svc.appearance.clone(),
            svc.resources,
            svc.badges.direct || svc.badges.indirect,
        )
    };
    state.reset_service_permissions(id);
    let removed_prompts = state.remove_prompts_for_service(id);
    #[cfg(windows)]
    {
        let for_main = app.clone();
        app.run_on_main_thread(move || {
            crate::services::manager::runtime::sync_permissions_reset(
                &for_main,
                id,
                stored_keys,
                removed_prompts,
            );
        })
        .map_err(|err| err.to_string())?;
    }
    #[cfg(not(windows))]
    {
        let _ = (app, stored_keys, removed_prompts);
    }
    Ok(ServiceSettingsDto {
        id,
        name,
        notifications,
        permissions: BTreeMap::new(),
        appearance,
        resources,
        show_badge,
    })
}

#[tauri::command]
pub async fn simulate_toast_click(app: AppHandle, toast_id: u64) -> Result<(), String> {
    #[cfg(windows)]
    {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let for_main = app.clone();
        app.run_on_main_thread(move || {
            let res = crate::services::manager::runtime::click_toast(&for_main, toast_id)
                .map_err(str::to_string);
            if res.is_ok() {
                crate::app::focus_main(&for_main);
            }
            let _ = tx.send(res);
        })
        .map_err(|err| err.to_string())?;
        tauri::async_runtime::spawn_blocking(move || {
            rx.recv()
                .map_err(|_| "main thread dropped toast click".to_string())?
        })
        .await
        .map_err(|err| err.to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = (app, toast_id);
        Err("toasts are Windows-only".into())
    }
}
