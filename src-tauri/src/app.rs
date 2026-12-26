//! Main window, the sidebar webview, tracing, single instance.
//!
//! SPEC "UI shell": the sidebar (Svelte) webview fills the whole window and
//! sits UNDER the service webviews, which cover the area right of the rail.
//! Never create webviews inside a synchronous Tauri command (WebView2 deadlock).

use pingilot_core::host::Rect;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::WebviewBuilder;
use tauri::window::WindowBuilder;
use tauri::{AppHandle, LogicalPosition, Manager, WebviewUrl, WindowEvent};
use tauri_plugin_window_state::{AppHandleExt as _, StateFlags, WindowExt as _};

use crate::state::AppState;

pub const MAIN_WINDOW: &str = "main";
pub const SIDEBAR_WEBVIEW: &str = "sidebar";
pub const MAIN_TRAY: &str = "main-tray";

/// Left rail width in logical pixels (SPEC "UI shell").
const RAIL_WIDTH: i32 = 64;

const WINDOW_STATE_FLAGS: StateFlags = StateFlags::from_bits_retain(
    StateFlags::SIZE.bits() | StateFlags::POSITION.bits() | StateFlags::MAXIMIZED.bits(),
);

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

/// Set at startup: show the window once the UI is ready, unless it starts hidden in the tray.
static SHOW_WHEN_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Shows the main window the first time it is called after startup (later calls do nothing).
pub fn show_when_ready(app: &AppHandle) {
    if SHOW_WHEN_READY.swap(false, std::sync::atomic::Ordering::SeqCst) {
        let app = app.clone();
        let _ = app.clone().run_on_main_thread(move || focus_main(&app));
    }
}

pub fn create_main_window(app: &AppHandle) -> tauri::Result<()> {
    crate::notify::ensure_aumid_registered(app);
    let state = crate::portability::init_state(app)?;
    app.manage(state);
    crate::portability::start_watcher(app);
    crate::hotkey::init(app);

    let window = WindowBuilder::new(app, MAIN_WINDOW)
        .title("Pingilot")
        .inner_size(1200.0, 800.0)
        .min_inner_size(800.0, 600.0)
        // Stay hidden until the UI has painted (`ui_ready`), so the first thing the user sees
        // is the finished window, not a half-sized frame.
        .visible(false)
        .build()?;
    set_taskbar_icon(&window);
    // Restore the saved size and position now: the sidebar is sized from the window below, and
    // the plugin's own restore can land after that, which left the content smaller than the window.
    if let Err(err) = window.restore_state(WINDOW_STATE_FLAGS) {
        tracing::warn!(?err, "could not restore the window state");
    }

    let (theme, start_hidden) = {
        let state = app.state::<AppState>();
        let settings = state.read_config().settings.clone();
        // `--minimized` is what the autostart entry passes at sign-in.
        let launched_at_login =
            std::env::args().any(|a| a == pingilot_core::autostart::MINIMIZED_ARG);
        (
            settings.theme,
            settings.start_minimized && launched_at_login,
        )
    };
    crate::settings::requote_legacy_autostart(app);
    crate::settings::claim_autostart(app);
    crate::settings::apply_theme(app, theme);
    crate::settings::apply_window_options(app, &app.state::<AppState>().read_config().settings);
    crate::settings::set_fill_shortcut(
        app.state::<AppState>()
            .read_config()
            .settings
            .onepassword
            .enabled,
    );
    SHOW_WHEN_READY.store(!start_hidden, std::sync::atomic::Ordering::SeqCst);
    // If the UI never reports in (a script error, say), show the window anyway.
    let app_for_fallback = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(4));
        show_when_ready(&app_for_fallback);
    });

    let size = window
        .inner_size()?
        .to_logical::<f64>(window.scale_factor()?);
    // The sidebar creates the shared WebView2 environment, so its browser arguments apply to
    // every service profile. They are read once here: changing them needs a restart.
    let browser_args = app
        .state::<AppState>()
        .read_config()
        .settings
        .browser_arguments();
    let sidebar = WebviewBuilder::new(SIDEBAR_WEBVIEW, WebviewUrl::App("index.html".into()))
        .additional_browser_args(&browser_args)
        .auto_resize();
    let sidebar = window.add_child(sidebar, LogicalPosition::new(0.0, 0.0), size)?;

    #[cfg(windows)]
    init_service_manager(app, &window, &sidebar, size.width, size.height)?;

    watch_layout(&window);
    setup_tray(app)?;
    Ok(())
}

/// Tauri sets only the window's small icon. The taskbar button needs the large one, and without
/// a Start-menu shortcut (a copy run straight from its exe) nothing else supplies it.
fn set_taskbar_icon(window: &tauri::Window) {
    #[cfg(windows)]
    {
        let result = window
            .hwnd()
            .map_err(|err| err.to_string())
            .and_then(|hwnd| {
                pingilot_win::window_icon::set_large_icon_from_exe(hwnd.0 as isize)
                    .map_err(|err| err.to_string())
            });
        if let Err(err) = result {
            tracing::warn!(%err, "could not set the taskbar icon");
        }
    }
    #[cfg(not(windows))]
    let _ = window;
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show_hide = MenuItem::with_id(app, "show_hide", "Show / Hide", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show_hide, &quit])?;

    let mut builder = TrayIconBuilder::with_id(MAIN_TRAY)
        .tooltip("Pingilot")
        .show_menu_on_left_click(false)
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show_hide" => toggle_main(app),
            "quit" => quit_app(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_main(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder.build(app)?;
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
                // The manager now exists: give it the resolved dark/light state, so recipes that
                // start from here on are told the right thing.
                let theme = app_handle.state::<AppState>().read_config().settings.theme;
                crate::settings::apply_theme(&app_handle, theme);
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
/// changes (M1 acceptance box) and handles close-to-tray. Both resize/DPI
/// events fire on the main thread, same as `ServiceManager`'s thread-local,
/// so no `run_on_main_thread` hop is needed here (unlike commands, which run
/// off the main thread).
fn watch_layout(window: &tauri::window::Window) {
    let window_for_closure = window.clone();
    window.on_window_event(move |event| match event {
        #[cfg(windows)]
        WindowEvent::Resized(physical) => {
            if physical.width == 0 || physical.height == 0 {
                return;
            }
            let Some(scale_factor) = crate::services::manager::runtime::scale_factor()
                .or_else(|| window_for_closure.scale_factor().ok())
            else {
                return;
            };
            let logical = physical.to_logical::<f64>(scale_factor);
            crate::services::manager::runtime::relayout(service_area(
                logical.width,
                logical.height,
            ));
        }
        #[cfg(windows)]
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
            crate::badges::sync_shell_badges(window_for_closure.app_handle());
        }
        #[cfg(windows)]
        WindowEvent::Focused(_) => {
            crate::services::manager::runtime::refresh_focus(window_for_closure.app_handle());
        }
        WindowEvent::ThemeChanged(_) => {
            // Windows switched between light and dark: only matters when we follow it.
            let app = window_for_closure.app_handle();
            let theme = app.state::<AppState>().read_config().settings.theme;
            if theme == pingilot_core::config::Theme::System {
                crate::settings::apply_theme(app, theme);
            }
        }
        WindowEvent::CloseRequested { api, .. } => {
            let close_to_tray = window_for_closure
                .state::<AppState>()
                .read_config()
                .settings
                .close_to_tray;
            let _ = window_for_closure
                .app_handle()
                .save_window_state(WINDOW_STATE_FLAGS);
            if close_to_tray {
                tracing::debug!("CloseRequested with close_to_tray=true; hiding window to tray");
                api.prevent_close();
                let _ = window_for_closure.hide();
            }
        }
        _ => {}
    });
}

pub fn save_window_state(app: &AppHandle) {
    let _ = app.save_window_state(WINDOW_STATE_FLAGS);
}

/// Save the window state and exit. The tray's Quit and the confirm dialog both end here.
pub fn quit_app(app: &AppHandle) {
    save_window_state(app);
    app.exit(0);
}

/// `Ctrl+Q`: quit now, or bring the window forward and let the sidebar ask first.
pub fn request_quit(app: &AppHandle) {
    let confirm = app.state::<AppState>().read_config().settings.confirm_quit;
    if !confirm {
        quit_app(app);
        return;
    }
    focus_main(app);
    if let Some(sidebar) = app.get_webview(SIDEBAR_WEBVIEW) {
        let _ = sidebar.set_focus();
    }
    let _ = tauri::Emitter::emit(app, "shortcut", "confirm-quit");
}

pub fn toggle_main(app: &AppHandle) {
    if let Some(window) = app.get_window(MAIN_WINDOW) {
        if window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false) {
            let _ = window.hide();
        } else {
            focus_main(app);
        }
    }
}

pub fn focus_main(app: &AppHandle) {
    tracing::info!("focusing main window");
    if let Some(window) = app.get_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
