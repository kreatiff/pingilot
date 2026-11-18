//! Main window, the sidebar webview, tracing, single instance.
//!
//! SPEC "UI shell": the sidebar (Svelte) webview fills the whole window and
//! sits UNDER the service webviews, which cover the area right of the rail.
//! Never create webviews inside a synchronous Tauri command (WebView2 deadlock).

use tauri::webview::WebviewBuilder;
use tauri::window::WindowBuilder;
use tauri::{AppHandle, LogicalPosition, Manager, WebviewUrl};

pub const MAIN_WINDOW: &str = "main";
pub const SIDEBAR_WEBVIEW: &str = "sidebar";

pub fn init_tracing() {
    // TODO(M1): rolling daily files in app_local_data_dir()/logs via tracing-appender, 7 kept.
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,pingilot=debug"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

pub fn create_main_window(app: &AppHandle) -> tauri::Result<()> {
    let window = WindowBuilder::new(app, MAIN_WINDOW)
        .title("Pingilot")
        .inner_size(1200.0, 800.0)
        .min_inner_size(800.0, 600.0)
        .build()?;

    let size = window
        .inner_size()?
        .to_logical::<f64>(window.scale_factor()?);
    let sidebar =
        WebviewBuilder::new(SIDEBAR_WEBVIEW, WebviewUrl::App("index.html".into())).auto_resize();
    window.add_child(sidebar, LogicalPosition::new(0.0, 0.0), size)?;

    // TODO(M0): add two service webviews (WhatsApp Web, Gmail) in separate named
    // WebView2 profiles to the right of the rail. See docs/plans/M0.md.
    Ok(())
}

pub fn focus_main(app: &AppHandle) {
    if let Some(window) = app.get_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
