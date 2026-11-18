//! Tauri commands and events for the sidebar UI (SPEC "Architecture": ui_api).
//!
//! Rust owns all state; the UI sends commands and renders events. Commands
//! that create webviews must be `async` (WebView2 deadlocks in sync commands).

use serde::Serialize;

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
