//! Main window, the sidebar webview, tracing, single instance.
//!
//! SPEC "UI shell": the sidebar (Svelte) webview fills the whole window and
//! sits UNDER the service webviews, which cover the area right of the rail.
//! Never create webviews inside a synchronous Tauri command (WebView2 deadlock).

use pingilot_core::host::Rect;
use tauri::webview::WebviewBuilder;
use tauri::window::WindowBuilder;
use tauri::{AppHandle, LogicalPosition, Manager, WebviewUrl, WindowEvent};

use crate::state::AppState;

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

/// Bounds for the area right of the rail, in logical (DPI-independent)
/// pixels — `pingilot_core::host::Rect`'s own unit; only `pingilot-win`
/// converts to physical pixels (see `crates/pingilot-win/src/host.rs`).
fn service_area(window_width: f64, window_height: f64) -> Rect {
    let rail_width = f64::from(RAIL_WIDTH);
    Rect {
        x: rail_width,
        y: 0.0,
        width: (window_width - rail_width).max(0.0),
        height: window_height,
    }
}

pub fn create_main_window(app: &AppHandle) -> tauri::Result<()> {
    let config_path = app.path().app_data_dir()?.join("config.json");
    app.manage(AppState::load(config_path));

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

    #[cfg(windows)]
    init_service_manager(app, &window, &sidebar, size.width, size.height)?;

    watch_layout(&window);
    Ok(())
}

/// Builds the real `WebviewHost` and starts `ServiceManager` (M1), right
/// after the sidebar exists — its controller is the only way to reach the
/// one shared WebView2 environment every service must use too (SPEC
/// "Isolation"; see `docs/decisions/0001-profiles.md`). Everything here
/// must run inside `sidebar.with_webview`'s closure: `Host` owns WebView2
/// COM objects and can't cross back out through a return value (it isn't
/// `Send`), so it's registered into `services::manager::runtime`'s
/// thread-local from right where it's created.
#[cfg(windows)]
fn init_service_manager(
    app: &AppHandle,
    window: &tauri::window::Window,
    sidebar: &tauri::webview::Webview,
    width: f64,
    height: f64,
) -> tauri::Result<()> {
    let main_hwnd = window.hwnd()?.0 as isize;
    let scale_factor = window.scale_factor()?;
    let bounds = service_area(width, height);
    let app_handle = app.clone();
    sidebar.with_webview(move |platform_webview| {
        match pingilot_win::host::Host::new(main_hwnd, scale_factor, &platform_webview.controller())
        {
            Ok(host) => {
                crate::services::manager::runtime::init(host, bounds);
                crate::services::manager::runtime::startup(&app_handle);
            }
            Err(err) => {
                tracing::error!(
                    ?err,
                    "failed to reach the shared WebView2 environment; no service webviews will work"
                );
            }
        }
    })
}

/// Keeps service webviews aligned with the rail across resizes and DPI
/// changes (M1 acceptance box). Both events fire on the main thread, same
/// as `ServiceManager`'s thread-local, so no `run_on_main_thread` hop is
/// needed here (unlike commands, which run off the main thread).
fn watch_layout(window: &tauri::window::Window) {
    #[cfg(windows)]
    {
        let window_for_closure = window.clone();
        window.on_window_event(move |event| match event {
            WindowEvent::Resized(physical) => {
                let Ok(scale_factor) = window_for_closure.scale_factor() else {
                    return;
                };
                let logical = physical.to_logical::<f64>(scale_factor);
                crate::services::manager::runtime::relayout(service_area(
                    logical.width,
                    logical.height,
                ));
            }
            WindowEvent::ScaleFactorChanged {
                scale_factor,
                new_inner_size,
                ..
            } => {
                crate::services::manager::runtime::set_scale_factor(*scale_factor);
                let logical = new_inner_size.to_logical::<f64>(*scale_factor);
                crate::services::manager::runtime::relayout(service_area(
                    logical.width,
                    logical.height,
                ));
            }
            _ => {}
        });
    }
    #[cfg(not(windows))]
    {
        let _ = window;
    }
}

pub fn focus_main(app: &AppHandle) {
    if let Some(window) = app.get_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
