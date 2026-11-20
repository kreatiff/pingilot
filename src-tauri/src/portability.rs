//! Config export, import and location commands. SPEC "Config portability".
//!
//! File dialogs are opened from Rust (`tauri-plugin-dialog`), so the sidebar needs no extra
//! capability and service pages can never reach them.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use pingilot_core::ServiceId;
use pingilot_core::config;
use pingilot_core::lifecycle::Lifecycle;
use pingilot_core::portable::{self, ImportPreview, ImportSelection, PortableConfig};
use serde::Serialize;
use tauri::{AppHandle, Emitter as _, Manager as _, State};
use tauri_plugin_dialog::DialogExt as _;

use crate::location::{self, ConfigLocation, Resolved, Source};
use crate::state::AppState;

/// A file bigger than this is not a Pingilot config.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// The file the user is reviewing, kept between `begin_import` and `apply_import`.
#[derive(Default)]
pub struct PendingImport(Mutex<Option<PortableConfig>>);

/// Where the config lives right now (also what the UI shows).
pub struct LocationState {
    pub default_dir: PathBuf,
    pub current: Mutex<Resolved>,
}

impl LocationState {
    fn snapshot(&self) -> ConfigLocation {
        let current = lock(&self.current);
        ConfigLocation::new(&current, &self.default_dir.join(location::DEFAULT_FILE))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Resolve the config location and load the app state from it. Called once at startup.
pub fn init_state(app: &AppHandle) -> tauri::Result<AppState> {
    let default_dir = app.path().app_data_dir()?;
    let args: Vec<String> = std::env::args().collect();
    let resolved = location::resolve(&default_dir, &args);
    if let Some(warning) = &resolved.warning {
        tracing::warn!(%warning, "config location ignored");
    }
    let state =
        AppState::load_with_recipes(resolved.path.clone(), Some(default_dir.join("recipes")));
    app.manage(LocationState {
        default_dir,
        current: Mutex::new(resolved),
    });
    app.manage(PendingImport::default());
    Ok(state)
}

/// Polls the config file for edits made by another program and tells the UI.
pub fn start_watcher(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(5));
            let state = app.state::<AppState>();
            if state.poll_external_change().is_some() {
                let _ = app.emit("config-changed-on-disk", ());
            }
        }
    });
}

#[tauri::command]
pub fn get_config_location(location: State<'_, LocationState>) -> ConfigLocation {
    location.snapshot()
}

/// Asks where to save, then writes the export. `None` when the user cancelled.
#[tauri::command]
pub async fn export_config(
    app: AppHandle,
    state: State<'_, AppState>,
    include_machine_settings: bool,
) -> Result<Option<String>, String> {
    let file = PortableConfig::from_config(&state.read_config(), include_machine_settings)
        .map_err(|err| err.to_string())?;
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("Pingilot config", &["json"])
        .set_file_name("pingilot-config.json")
        .blocking_save_file()
        .and_then(|p| p.into_path().ok())
    else {
        return Ok(None);
    };
    let json = serde_json::to_vec_pretty(&file).map_err(|err| err.to_string())?;
    std::fs::write(&path, json)
        .map_err(|err| format!("could not write {}: {err}", path.display()))?;
    Ok(Some(path.display().to_string()))
}

fn read_portable(path: &Path) -> Result<PortableConfig, String> {
    let len = std::fs::metadata(path)
        .map_err(|err| format!("could not read {}: {err}", path.display()))?
        .len();
    if len > MAX_FILE_BYTES {
        return Err("this file is too large to be a Pingilot config".into());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|err| format!("could not read {}: {err}", path.display()))?;
    PortableConfig::parse(&text).map_err(|err| err.to_string())
}

/// An imported service must be a plain web address ("custom") or one of the recipes installed on
/// this computer, and a recipe service must point where the recipe says (its team id fills the
/// address) unless the recipe allows a custom address. Otherwise a file could dress a lookalike
/// site up as Slack and have it picked up as that recipe's trusted service.
fn check_recipes(state: &AppState, file: &PortableConfig) -> Result<(), String> {
    for service in &file.services {
        if service.recipe_id == "custom" {
            continue;
        }
        let name = &service.name;
        let recipe = state.recipes().get(&service.recipe_id).ok_or_else(|| {
            format!(
                "\"{name}\" uses the recipe \"{}\", which is not installed on this computer",
                service.recipe_id
            )
        })?;
        if recipe.manifest.config.has_custom_url {
            continue;
        }
        let expected = recipe
            .manifest
            .resolve_url(service.team_id.as_deref())
            .map_err(|err| format!("\"{name}\": {err}"))?;
        let same = |a: &str, b: &str| match (url::Url::parse(a), url::Url::parse(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
        if !same(&expected, &service.url) {
            return Err(format!(
                "\"{name}\" does not open the address its {} recipe uses ({expected})",
                service.recipe_id
            ));
        }
    }
    Ok(())
}

fn stage(
    state: &AppState,
    pending: &PendingImport,
    file: PortableConfig,
) -> Result<ImportPreview, String> {
    check_recipes(state, &file)?;
    let preview = portable::preview(&state.read_config(), &file).map_err(|err| err.to_string())?;
    *lock(&pending.0) = Some(file);
    Ok(preview)
}

/// Asks for a file and returns what importing it would change. `None` when cancelled.
#[tauri::command]
pub async fn begin_import(
    app: AppHandle,
    state: State<'_, AppState>,
    pending: State<'_, PendingImport>,
) -> Result<Option<ImportPreview>, String> {
    let Some(path) = app
        .dialog()
        .file()
        .add_filter("Pingilot config", &["json"])
        .blocking_pick_file()
        .and_then(|p| p.into_path().ok())
    else {
        return Ok(None);
    };
    let file = read_portable(&path)?;
    stage(&state, &pending, file).map(Some)
}

/// Review the live config file as an import (the file was changed by another program).
#[tauri::command]
pub fn begin_import_from_disk(
    state: State<'_, AppState>,
    pending: State<'_, PendingImport>,
) -> Result<ImportPreview, String> {
    let on_disk = config::read_file(&state.config_path()).map_err(|err| err.to_string())?;
    let file = PortableConfig::from_config(&on_disk, true)
        .and_then(PortableConfig::validated)
        .map_err(|err| err.to_string())?;
    stage(&state, &pending, file)
}

#[tauri::command]
pub fn cancel_import(pending: State<'_, PendingImport>) {
    *lock(&pending.0) = None;
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub added: usize,
    pub updated: usize,
    pub settings_applied: bool,
}

/// Apply what the user ticked in the review. Settings go first and through the same checked
/// path as the Settings dialog (hotkey and autostart can fail and are rolled back); if they
/// are refused nothing is changed.
#[tauri::command]
pub async fn apply_import(
    app: AppHandle,
    state: State<'_, AppState>,
    pending: State<'_, PendingImport>,
    selection: ImportSelection,
) -> Result<ImportResult, String> {
    let file = lock(&pending.0)
        .clone()
        .ok_or_else(|| "there is nothing to import; open the file again".to_string())?;
    let offered: Vec<ServiceId> = file.services.iter().map(|s| s.id).collect();
    if selection.service_ids.iter().any(|id| !offered.contains(id)) {
        return Err("the selection does not match the file".into());
    }

    let current = state.read_config().settings.clone();
    let merged =
        portable::merge_settings(&current, &file, &selection).map_err(|e| e.to_string())?;
    let settings_applied = merged != current;
    if settings_applied {
        crate::settings::apply(&app, merged)?;
    }

    // Which of the updated services have a webview now (read before the config changes).
    let was_loaded: Vec<(ServiceId, bool)> = selection
        .service_ids
        .iter()
        .filter(|id| state.read_config().services.iter().any(|s| s.id == **id))
        .map(|id| (*id, state.lifecycle(*id).has_webview()))
        .collect();
    let applied = state
        .write_config(|config| portable::apply_services(config, &file, &selection.service_ids));
    for id in &applied.added {
        let enabled = state
            .read_config()
            .services
            .iter()
            .any(|s| s.id == *id && s.enabled);
        state.set_lifecycle(
            *id,
            if enabled {
                Lifecycle::Unloaded
            } else {
                Lifecycle::Disabled
            },
        );
    }
    #[cfg(windows)]
    {
        let on_main = app.clone();
        let updated: Vec<(ServiceId, bool)> = was_loaded
            .into_iter()
            .filter(|(id, _)| applied.updated.contains(id))
            .collect();
        app.run_on_main_thread(move || {
            crate::services::manager::runtime::reconcile_imported(&on_main, &updated);
        })
        .map_err(|err| err.to_string())?;
    }
    #[cfg(not(windows))]
    let _ = was_loaded;

    *lock(&pending.0) = None;
    let _ = app.emit("config-imported", ());
    Ok(ImportResult {
        added: applied.added.len(),
        updated: applied.updated.len(),
        settings_applied,
    })
}

/// Pick a new place for the config file. Returns the chosen path without applying it.
#[tauri::command]
pub async fn choose_config_location(app: AppHandle) -> Result<Option<String>, String> {
    let picked = app
        .dialog()
        .file()
        .add_filter("Pingilot config", &["json"])
        .set_file_name(location::DEFAULT_FILE)
        .blocking_save_file()
        .and_then(|p| p.into_path().ok());
    Ok(picked.map(|p| p.display().to_string()))
}

/// Pick the folder downloads are saved to. Returns it without saving the setting.
#[tauri::command]
pub async fn choose_download_folder(app: AppHandle) -> Result<Option<String>, String> {
    let picked = app
        .dialog()
        .file()
        .blocking_pick_folder()
        .and_then(|p| p.into_path().ok());
    Ok(picked.map(|p| p.display().to_string()))
}

/// Move the config to `path` (`None` = back to the default location). Refuses to overwrite a
/// file at `path`; going back to the default sets an existing default file aside instead.
#[tauri::command]
pub fn set_config_location(
    state: State<'_, AppState>,
    location: State<'_, LocationState>,
    path: Option<String>,
) -> Result<ConfigLocation, String> {
    if lock(&location.current).source == Source::Flag {
        return Err("Pingilot was started with --config, which decides the location. Start it without that flag to change it here.".into());
    }
    let default_path = location.default_dir.join(location::DEFAULT_FILE);
    let (target, pointer) = match path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => (PathBuf::from(p), Some(PathBuf::from(p))),
        None => (default_path.clone(), None),
    };
    if target == state.config_path() {
        return Ok(location.snapshot());
    }
    if let Some(reason) = location::unusable_reason(&target) {
        return Err(format!("{} cannot be used: {reason}", target.display()));
    }
    state.move_config_to(&target, pointer.is_none())?;
    location::write_pointer(&location.default_dir, pointer.as_deref()).map_err(|err| {
        format!("the config was moved but the location could not be remembered: {err}")
    })?;
    *lock(&location.current) = Resolved {
        path: target,
        source: if pointer.is_some() {
            Source::Pointer
        } else {
            Source::Default
        },
        warning: None,
    };
    Ok(location.snapshot())
}

#[cfg(test)]
mod tests {
    use pingilot_core::config::ServiceConfig;

    use super::*;

    fn state() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = AppState::load(dir.path().join("config.json"));
        (dir, state)
    }

    fn file_with(service: ServiceConfig) -> PortableConfig {
        PortableConfig {
            services: vec![service],
            ..PortableConfig::default()
        }
    }

    #[test]
    fn recipe_services_must_use_the_recipes_address() {
        let (_dir, state) = state();

        let mut slack = ServiceConfig::new("slack", "Work", "https://acme.slack.com/");
        slack.team_id = Some("acme".into());
        assert!(check_recipes(&state, &file_with(slack.clone())).is_ok());

        slack.url = "https://acme.slack.com.evil.example/".into();
        let err = check_recipes(&state, &file_with(slack.clone())).expect_err("lookalike");
        assert!(err.contains("does not open the address"), "{err}");

        slack.team_id = None;
        assert!(
            check_recipes(&state, &file_with(slack)).is_err(),
            "needs its team id"
        );

        let unknown = ServiceConfig::new("not-installed", "X", "https://x.example");
        assert!(
            check_recipes(&state, &file_with(unknown))
                .expect_err("unknown")
                .contains("not installed")
        );

        let custom = ServiceConfig::new("custom", "Any", "https://anything.example");
        assert!(check_recipes(&state, &file_with(custom)).is_ok());
    }
}
