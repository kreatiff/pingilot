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

/// Left rail width in logical pixels (SPEC "UI shell").
const RAIL_WIDTH: i32 = 64;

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
    let sidebar = window.add_child(sidebar, LogicalPosition::new(0.0, 0.0), size)?;

    #[cfg(all(windows, debug_assertions))]
    spike_m0(&window, &sidebar, size.width as i32, size.height as i32)?;
    Ok(())
}

pub fn focus_main(app: &AppHandle) {
    if let Some(window) = app.get_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// M0 platform spike: two service webviews in their own named WebView2
/// profiles, created directly against the shared environment because wry
/// 0.55 has no `with_profile_name` of its own. See `docs/plans/M0.md` and
/// `docs/decisions/0001-profiles.md`. All Win32/COM types stay in
/// `pingilot-win`; this only passes plain numbers and the sidebar's own
/// controller across.
///
/// Debug-only: it navigates probe webviews to a hard-coded loopback test
/// server (`cargo xtask serve-test-pages`) and real third-party origins,
/// which must never run in a release build. Throwaway; see `CLAUDE.md`.
#[cfg(all(windows, debug_assertions))]
fn spike_m0(
    window: &tauri::window::Window,
    sidebar: &tauri::webview::Webview,
    width: i32,
    height: i32,
) -> tauri::Result<()> {
    let main_hwnd = window.hwnd()?.0 as isize;
    sidebar.with_webview(move |platform_webview| {
        pingilot_win::spike::run(
            main_hwnd,
            RAIL_WIDTH,
            width,
            height,
            platform_webview.controller(),
        );
    })
}
