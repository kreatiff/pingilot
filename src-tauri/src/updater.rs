//! In-app updates from GitHub Releases (Tauri updater plugin).
//!
//! The app checks `latest.json` on the newest GitHub release shortly after
//! start and every few hours after that. When a newer signed build exists it
//! emits `update-available` and the sidebar shows a ribbon. The user clicks
//! "Update and restart"; the installer is downloaded, its minisign signature
//! is verified against the public key in `tauri.conf.json`, and the NSIS
//! installer runs in passive mode (progress bar, no prompts), then relaunches
//! the app. Nothing is downloaded or installed without that click.
//!
//! Privacy: the only request is a plain GET of the endpoint. No identifiers
//! are sent. Release notes are never logged.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};

const FIRST_CHECK_DELAY: Duration = Duration::from_secs(30);
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

/// The update found by the last check, kept so `install_update` can use it.
#[derive(Default)]
pub struct UpdateState {
    pending: Mutex<Option<Update>>,
    installing: Mutex<bool>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub notes: Option<String>,
}

impl UpdateInfo {
    fn of(update: &Update) -> Self {
        Self {
            version: update.version.clone(),
            notes: update.body.clone().filter(|n| !n.trim().is_empty()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    downloaded: u64,
    total: Option<u64>,
}

/// Spawn the background checker. Debug builds skip it: a dev build is not a
/// release and would only log noise before the first release exists.
pub fn start(app: &AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    let app = app.clone();
    // A plain thread keeps this crate free of a direct tokio dependency.
    let spawned = std::thread::Builder::new()
        .name("update-checker".into())
        .spawn(move || {
            std::thread::sleep(FIRST_CHECK_DELAY);
            loop {
                if let Err(err) = tauri::async_runtime::block_on(check(&app)) {
                    tracing::debug!("update check failed: {err}");
                }
                std::thread::sleep(CHECK_INTERVAL);
            }
        });
    if let Err(err) = spawned {
        tracing::warn!("could not start the update checker: {err}");
    }
}

async fn check(app: &AppHandle) -> Result<Option<UpdateInfo>, String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let found = updater.check().await.map_err(|e| e.to_string())?;
    let info = found.as_ref().map(UpdateInfo::of);
    let state = app.state::<UpdateState>();
    *state.pending.lock().unwrap_or_else(PoisonError::into_inner) = found;
    if let Some(info) = &info {
        tracing::info!("update available: {}", info.version);
        let _ = app.emit("update-available", info);
    }
    Ok(info)
}

/// The update found so far, so a sidebar that loaded after the event still
/// shows the ribbon.
#[tauri::command]
pub fn get_pending_update(state: State<'_, UpdateState>) -> Option<UpdateInfo> {
    let guard = state.pending.lock().unwrap_or_else(PoisonError::into_inner);
    guard.as_ref().map(UpdateInfo::of)
}

/// Manual "Check for updates" (Settings > About). `None` means up to date.
#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    check(&app).await
}

/// Download, verify and install the pending update. On Windows the app exits
/// when the installer starts, and the installer relaunches it.
#[tauri::command]
pub async fn install_update(app: AppHandle, state: State<'_, UpdateState>) -> Result<(), String> {
    let update = state
        .pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .ok_or_else(|| "No update is available.".to_string())?;
    {
        let mut installing = state
            .installing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if *installing {
            return Ok(());
        }
        *installing = true;
    }

    let mut downloaded: u64 = 0;
    let progress_app = app.clone();
    let done_app = app.clone();
    let result = update
        .download_and_install(
            move |chunk, total| {
                downloaded += chunk as u64;
                let _ = progress_app.emit("update-progress", Progress { downloaded, total });
            },
            move || {
                // Installer is about to launch and the process will exit.
                crate::app::save_window_state(&done_app);
                let _ = done_app.emit("update-installing", ());
                close_services_before_install(&done_app);
            },
        )
        .await;

    *state
        .installing
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = false;
    if result.is_err() {
        // The installer never took over: reopen the services we closed.
        reopen_services(&app);
    }
    result.map_err(|e| e.to_string())
}

/// How long to wait after closing the webviews for WebView2 to write cookies and storage.
/// There is no completion signal for that write, so this is a fixed grace period.
#[cfg(windows)]
const FLUSH_GRACE: Duration = Duration::from_secs(2);

/// Close every service webview, then give WebView2 a moment to persist cookies and
/// storage, so the installer ending the process does not cut a write short.
fn close_services_before_install(app: &AppHandle) {
    #[cfg(windows)]
    {
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = app.clone();
        let queued = app.run_on_main_thread(move || {
            let count = crate::services::manager::runtime::unload_for_update(&handle);
            let _ = tx.send(count);
        });
        if queued.is_err() {
            tracing::warn!("update: could not close services before install");
            return;
        }
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(count) => {
                tracing::info!("update: closed {count} services before install");
                std::thread::sleep(FLUSH_GRACE);
            }
            Err(_) => tracing::warn!("update: timed out closing services before install"),
        }
    }
    #[cfg(not(windows))]
    let _ = app;
}

fn reopen_services(app: &AppHandle) {
    #[cfg(windows)]
    {
        let _ =
            app.run_on_main_thread(crate::services::manager::runtime::restore_after_failed_update);
    }
    #[cfg(not(windows))]
    let _ = app;
}
