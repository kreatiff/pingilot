//! The real `WebviewHost` (M1): one child `HWND` + `ICoreWebView2Controller`
//! per service, each in its own named WebView2 profile, created directly
//! against the one shared environment. This is `spike`'s technique
//! (`docs/decisions/0001-profiles.md`) generalized from four fixed probes to
//! an arbitrary, dynamic set of services, and made DPI-correct.
//!
//! Everything here runs on the main UI thread, started from `app.setup()`.
//! WebView2's async completion handlers are dispatched through the window
//! message pump, so most calls below are fire-and-forget (SPEC "Threading
//! rules"): `create` returns before the controller exists, and the service
//! becomes usable once its `CreateCoreWebView2ControllerCompletedHandler`
//! fires.
//!
//! **Logical vs. physical pixels.** `pingilot_core::host::Rect` is logical
//! (DPI-independent) by contract. Win32 child windows and
//! `ICoreWebView2Controller::Bounds` both want physical pixels, so this
//! module is the one place that converts, using whatever scale factor
//! [`Host::set_scale_factor`] was last given.
//!
//! **`Bounds` is relative to the `HWND` passed to `Create`, not to its
//! parent.** Each service gets its own child `HWND` already positioned at
//! the right place within the main window, so the controller's `Bounds`
//! inside *that* window is always zero-based (`{0, 0, width, height}`).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

use pingilot_core::ServiceId;
use pingilot_core::config::{Decision, LinkHandling, PermissionKind, Theme};
use pingilot_core::host::{
    GlobalEventSink, GlobalHostEvent, HostError, HostEvent, HostEventSink, ProcessFailedKind,
    ProcessMemorySnapshot, Rect, WebviewHost, WebviewSpec,
};
use pingilot_core::navigation::{
    NewWindowAction, PermissionResolution, TopLevelNavAction, auth_popup_landing,
    classify_new_window, classify_top_level_navigation, resolve_permission as eval_permission,
};
use pingilot_core::shortcuts::{self, Modifiers, Shortcut};
use tracing::warn;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_DOWNLOAD_STATE, COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
    COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
    COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_PERMISSION_KIND,
    COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY, COREWEBVIEW2_PERMISSION_KIND_CAMERA,
    COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ, COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE,
    COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION, COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS,
    COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
    COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES,
    COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS,
    COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS,
    COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION,
    COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
    COREWEBVIEW2_PERMISSION_STATE_DEFAULT, COREWEBVIEW2_PERMISSION_STATE_DENY,
    COREWEBVIEW2_PHYSICAL_KEY_STATUS, COREWEBVIEW2_PREFERRED_COLOR_SCHEME,
    COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO, COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
    COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT, COREWEBVIEW2_PROCESS_FAILED_KIND,
    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, ICoreWebView2, ICoreWebView2_4, ICoreWebView2_8,
    ICoreWebView2_13, ICoreWebView2_24, ICoreWebView2Controller, ICoreWebView2Deferral,
    ICoreWebView2DownloadStartingEventArgs, ICoreWebView2Environment7, ICoreWebView2Environment10,
    ICoreWebView2Environment13, ICoreWebView2NavigationStartingEventArgs,
    ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2Notification,
    ICoreWebView2NotificationReceivedEventArgs, ICoreWebView2PermissionRequestedEventArgs,
    ICoreWebView2PermissionRequestedEventArgs3, ICoreWebView2ProcessExtendedInfoCollection,
    ICoreWebView2ProcessFailedEventArgs, ICoreWebView2Profile4, ICoreWebView2Settings2,
    ICoreWebView2WebMessageReceivedEventArgs, ICoreWebView2WebResourceRequestedEventArgs,
};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    CallDevToolsProtocolMethodCompletedHandler, ContainsFullScreenElementChangedEventHandler,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    DocumentTitleChangedEventHandler, DownloadStartingEventHandler, ExecuteScriptCompletedHandler,
    GetProcessExtendedInfosCompletedHandler, IsDocumentPlayingAudioChangedEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, NotificationCloseRequestedEventHandler,
    NotificationReceivedEventHandler, PermissionRequestedEventHandler, ProcessFailedEventHandler,
    SetPermissionStateCompletedHandler, StateChangedEventHandler, TrySuspendCompletedHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
    WindowCloseRequestedEventHandler, take_pwstr,
};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::Shell::{SetCurrentProcessExplicitAppUserModelID, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow,
    FLASHW_TRAY, FLASHWINFO, FlashWindowEx, GetClientRect, GetForegroundWindow, HWND_TOP, IsWindow,
    MoveWindow, RegisterClassExW, SW_HIDE, SW_SHOWNA, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SetWindowPos, SetWindowTextW, ShowWindow, WM_DESTROY, WM_POWERBROADCAST, WM_SIZE,
    WNDCLASSEXW, WS_CHILD, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR};

const WINDOW_CLASS: windows::core::PCWSTR = windows::core::w!("PingilotServiceHost");
const POPUP_WINDOW_CLASS: windows::core::PCWSTR = windows::core::w!("PingilotPopupHost");

/// Whether `Ctrl+\` is claimed for the 1Password fill. Off, the key reaches the page (and any
/// extension or site that wants it); on, it is hidden from the page and becomes a shortcut event.
static FILL_SHORTCUT_ENABLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Called when the 1Password setting changes.
pub fn set_fill_shortcut_enabled(enabled: bool) {
    FILL_SHORTCUT_ENABLED.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn fill_shortcut_enabled() -> bool {
    FILL_SHORTCUT_ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Where downloads go (the Settings > Downloads choice). `dir: None` leaves WebView2's own
/// download UI in charge.
#[derive(Debug, Clone, Default)]
struct DownloadPrefs {
    dir: Option<std::path::PathBuf>,
    open_folder: bool,
    open_file: bool,
}

static DOWNLOAD_PREFS: std::sync::Mutex<DownloadPrefs> = std::sync::Mutex::new(DownloadPrefs {
    dir: None,
    open_folder: false,
    open_file: false,
});

/// Called at startup and whenever the downloads setting changes. The path was already
/// validated by `Settings::validated`.
pub fn set_download_prefs(dir: Option<std::path::PathBuf>, open_folder: bool, open_file: bool) {
    if let Ok(mut prefs) = DOWNLOAD_PREFS.lock() {
        *prefs = DownloadPrefs {
            dir,
            open_folder,
            open_file,
        };
    }
}

fn download_prefs() -> DownloadPrefs {
    DOWNLOAD_PREFS
        .lock()
        .map(|prefs| prefs.clone())
        .unwrap_or_default()
}

thread_local! {
    static POPUPS: RefCell<HashMap<isize, ICoreWebView2Controller>> = RefCell::new(HashMap::new());
    /// Open popup windows in creation order with their owning service, so the newest popup of a
    /// service can be found (sign-in flows have one at a time).
    static POPUP_ORDER: RefCell<Vec<(isize, ServiceId)>> = const { RefCell::new(Vec::new()) };
    /// Host-wide event sink (`PowerResume`, `BrowserProcessExited`). Thread-local
    /// because the `WM_POWERBROADCAST` subclass procedure has no other way to
    /// reach it; every WebView2 call is on the one UI thread anyway.
    static GLOBAL_SINK: RefCell<Option<GlobalEventSink>> = const { RefCell::new(None) };
}

fn emit_global(event: GlobalHostEvent) {
    // Clone out of the cell first so a sink that re-enters the host cannot
    // hit a `RefCell` double borrow.
    let sink = GLOBAL_SINK.with(|s| s.borrow().clone());
    if let Some(sink) = sink {
        sink(event);
    }
}

fn platform_err(err: windows::core::Error) -> HostError {
    HostError::Platform(err.message())
}

struct LivePermissionState {
    notifications_enabled: bool,
    permissions: BTreeMap<PermissionKind, Decision>,
}

struct PendingPermission {
    args: ICoreWebView2PermissionRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

struct ServiceEntry {
    hwnd: HWND,
    url: String,
    bounds: Rect,
    visible: bool,
    memory_low: bool,
    controller: Option<ICoreWebView2Controller>,
    perm_state: Rc<RefCell<LivePermissionState>>,
    pending_permissions: Rc<RefCell<HashMap<u64, PendingPermission>>>,
    notifications: Rc<RefCell<HashMap<u64, ICoreWebView2Notification>>>,
    sink: HostEventSink,
}

/// Real `WebviewHost`: owns the shared environment and one child window per
/// live service. `services`/`scale_factor` are `Rc<RefCell<_>>` (not plain
/// fields) because `create`'s completion handler inserts into them later,
/// from a callback that outlives the `&mut self` borrow of the `create`
/// call itself — everything still runs on one thread, so `Rc`/`RefCell` is
/// enough; no `Send`/`Sync` is needed for state that's purely internal.
pub struct Host {
    /// Replaced by `recreate_environment` after the browser process exits.
    environment: Rc<RefCell<ICoreWebView2Environment10>>,
    main_hwnd: HWND,
    scale_factor: Rc<RefCell<f64>>,
    next_id: Rc<Cell<u64>>,
    services: Rc<RefCell<HashMap<ServiceId, ServiceEntry>>>,
    /// Last result of `GetProcessExtendedInfos`; refreshed (asynchronously) on
    /// every `memory_snapshot` call, so it is at most one scheduler tick stale.
    memory_cache: Rc<RefCell<ProcessMemorySnapshot>>,
}

impl Host {
    /// `main_hwnd` is the main window's `HWND` carried as raw bits, and
    /// `sidebar_controller` is the sidebar's own controller — the only way
    /// to reach the one shared `ICoreWebView2Environment` every service
    /// must use too (SPEC "Isolation"). `scale_factor` is the window's
    /// current DPI scale (`Window::scale_factor()`).
    pub fn new(
        main_hwnd: isize,
        scale_factor: f64,
        sidebar_controller: &ICoreWebView2Controller,
    ) -> Result<Self, HostError> {
        let environment = environment_from_controller(sidebar_controller).map_err(platform_err)?;
        tracing::debug!(
            scale_factor,
            "WebviewHost: attached to shared WebView2 environment"
        );
        let main = HWND(main_hwnd as *mut _);
        install_power_subclass(main);
        // Shortcuts must also work while the rail (the sidebar webview) has focus.
        if let Err(err) = install_accelerators(sidebar_controller) {
            warn!(
                ?err,
                "WebviewHost: AcceleratorKeyPressed on the sidebar failed"
            );
        }
        Ok(Self {
            environment: Rc::new(RefCell::new(environment)),
            main_hwnd: main,
            scale_factor: Rc::new(RefCell::new(scale_factor)),
            next_id: Rc::new(Cell::new(0)),
            services: Rc::new(RefCell::new(HashMap::new())),
            memory_cache: Rc::new(RefCell::new(ProcessMemorySnapshot::default())),
        })
    }

    /// Call whenever Tauri reports `WindowEvent::ScaleFactorChanged`, before
    /// the caller's next `set_bounds` (only the active service's bounds are
    /// ever meaningful in M1, and the manager always re-applies them right
    /// after a DPI change, so this just records the new scale).
    pub fn set_scale_factor(&mut self, factor: f64) {
        *self.scale_factor.borrow_mut() = factor;
    }

    pub fn scale_factor(&self) -> f64 {
        *self.scale_factor.borrow()
    }

    /// Whether the main window is the one the user is working in. True as well when a
    /// service webview (a child window) has the keyboard focus.
    pub fn is_window_foreground(&self) -> bool {
        // SAFETY: takes no arguments and only returns a handle, which may be null.
        unsafe { GetForegroundWindow() == self.main_hwnd }
    }

    /// Flash the taskbar button a few times. The caller decides whether the window is focused:
    /// tao's `request_user_attention` skips the flash when the window is merely the active one
    /// of its own thread, which can be true while another app is in front.
    pub fn flash_taskbar(&self) {
        let info = FLASHWINFO {
            cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
            hwnd: self.main_hwnd,
            dwFlags: FLASHW_TRAY,
            uCount: 4,
            dwTimeout: 0,
        };
        // SAFETY: `info` is fully initialised with its real size and outlives the call. The
        // return value is the previous caption state, not an error.
        let _ = unsafe { FlashWindowEx(&info) };
    }
}

impl WebviewHost for Host {
    fn create(
        &mut self,
        id: ServiceId,
        spec: &WebviewSpec,
        on_event: HostEventSink,
    ) -> Result<(), HostError> {
        let scale_factor = *self.scale_factor.borrow();
        let physical = to_physical(spec.bounds, scale_factor);
        let hwnd =
            create_child_window(self.main_hwnd, physical, spec.visible).map_err(platform_err)?;

        let perm_state = Rc::new(RefCell::new(LivePermissionState {
            notifications_enabled: spec.notifications_enabled,
            permissions: spec.permissions.clone(),
        }));
        let pending_permissions = Rc::new(RefCell::new(HashMap::new()));
        let notifications = Rc::new(RefCell::new(HashMap::new()));

        // Register the entry before async controller creation completes so
        // intervening `set_bounds`, `set_visible`, `set_memory_low`, or
        // `close` calls update it rather than failing with `NotFound`.
        self.services.borrow_mut().insert(
            id,
            ServiceEntry {
                hwnd,
                url: spec.url.clone(),
                bounds: spec.bounds,
                visible: spec.visible,
                memory_low: false,
                controller: None,
                perm_state: perm_state.clone(),
                pending_permissions: pending_permissions.clone(),
                notifications: notifications.clone(),
                sink: on_event.clone(),
            },
        );

        let services = self.services.clone();
        let scale_factor_rc = self.scale_factor.clone();
        let params = NewController {
            id,
            url: spec.url.clone(),
            profile_name: spec.profile_name.clone(),
            zoom: spec.zoom,
            user_agent: spec.user_agent.clone(),
            init_scripts: spec.init_scripts.clone().into(),
            links: spec.links,
            internal_hosts: spec.internal_hosts.clone(),
            auth_popup_hosts: spec.auth_popup_hosts.clone(),
            auth_popup_returns_to_service: spec.auth_popup_returns_to_service,
            theme: spec.theme,
            environment: self.environment.borrow().clone(),
            next_id: self.next_id.clone(),
            perm_state,
            pending_permissions,
            notifications,
        };

        let create_result: windows::core::Result<()> = (|| {
            // SAFETY: `self.environment` is kept alive by the sidebar's own
            // controller for the app's lifetime; `options`/`handler` are COM
            // objects WebView2 calls back into on this same UI thread once the
            // controller is ready (fire-and-forget, see module docs).
            unsafe {
                let environment = self.environment.borrow().clone();
                let options = environment.CreateCoreWebView2ControllerOptions()?;
                options.SetProfileName(&HSTRING::from(spec.profile_name.as_str()))?;

                let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                    move |result, controller| {
                        if let Err(err) = result {
                            warn!(?err, ?id, "WebviewHost: controller creation failed");
                            return Err(err);
                        }
                        let Some(controller) = controller else {
                            warn!(?id, "WebviewHost: controller completed with no controller");
                            return Ok(());
                        };
                        let pending = services.borrow().get(&id).map(|entry| ControllerState {
                            bounds: entry.bounds,
                            visible: entry.visible,
                            memory_low: entry.memory_low,
                            scale: *scale_factor_rc.borrow(),
                        });
                        let Some(state) = pending else {
                            // Closed while creation was in flight.
                            controller.Close()?;
                            return Ok(());
                        };
                        if let Err(err) =
                            setup_new_controller(&controller, hwnd, params, state, on_event)
                        {
                            warn!(?err, ?id, "WebviewHost: post-create setup failed");
                            return Ok(());
                        }
                        if let Some(entry) = services.borrow_mut().get_mut(&id) {
                            entry.controller = Some(controller);
                        } else {
                            let _ = controller.Close();
                        }
                        Ok(())
                    },
                ));
                environment.CreateCoreWebView2ControllerWithOptions(hwnd, &options, &handler)
            }
        })();
        if let Err(err) = create_result {
            self.services.borrow_mut().remove(&id);
            // SAFETY: `hwnd` was created above and is not owned by any entry now.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return Err(platform_err(err));
        }
        Ok(())
    }

    fn set_visible(&mut self, id: ServiceId, visible: bool) -> Result<(), HostError> {
        let mut services = self.services.borrow_mut();
        let entry = services.get_mut(&id).ok_or(HostError::NotFound)?;
        entry.visible = visible;
        set_hwnd_visible(entry.hwnd, visible);
        if let Some(controller) = &entry.controller {
            // SAFETY: `controller` is kept alive by this struct for as
            // long as the entry exists; plain property setter.
            unsafe { controller.SetIsVisible(visible) }.map_err(platform_err)?;
        }
        Ok(())
    }

    fn set_bounds(&mut self, id: ServiceId, rect: Rect) -> Result<(), HostError> {
        let mut services = self.services.borrow_mut();
        let entry = services.get_mut(&id).ok_or(HostError::NotFound)?;
        entry.bounds = rect;
        apply_bounds_optional(
            entry.hwnd,
            entry.controller.as_ref(),
            rect,
            *self.scale_factor.borrow(),
        );
        Ok(())
    }

    fn set_memory_low(&mut self, id: ServiceId, low: bool) -> Result<(), HostError> {
        let mut services = self.services.borrow_mut();
        let entry = services.get_mut(&id).ok_or(HostError::NotFound)?;
        entry.memory_low = low;
        if let Some(controller) = &entry.controller {
            set_controller_memory_low(controller, low)?;
        }
        Ok(())
    }

    fn try_suspend(&mut self, id: ServiceId) -> Result<bool, HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let controller = entry.controller.as_ref().ok_or(HostError::NotFound)?;
        let sink = entry.sink.clone();
        // SAFETY: see above; `TrySuspend` is async. The real outcome reaches
        // `ServiceManager` as `HostEvent::SuspendCompleted`; this call's own
        // `Ok(true)` only means "requested" (the trait's `bool` return is for
        // `FakeHost`'s synchronous tests).
        unsafe {
            let webview = controller.CoreWebView2().map_err(platform_err)?;
            let suspendable: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3 =
                webview.cast().map_err(platform_err)?;
            let handler = TrySuspendCompletedHandler::create(Box::new(move |result, succeeded| {
                let ok = match result {
                    Err(err) => {
                        warn!(?err, "WebviewHost: TrySuspend failed");
                        false
                    }
                    Ok(()) => {
                        tracing::debug!(succeeded, "WebviewHost: TrySuspend completed");
                        succeeded
                    }
                };
                sink(id, HostEvent::SuspendCompleted { succeeded: ok });
                Ok(())
            }));
            suspendable.TrySuspend(&handler).map_err(platform_err)?;
        }
        Ok(true)
    }

    fn resume(&mut self, id: ServiceId) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let controller = entry.controller.as_ref().ok_or(HostError::NotFound)?;
        // SAFETY: see above; `Resume` is a plain COM call.
        unsafe {
            let webview = controller.CoreWebView2().map_err(platform_err)?;
            let suspendable: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3 =
                webview.cast().map_err(platform_err)?;
            suspendable.Resume().map_err(platform_err)
        }
    }

    fn reload(&mut self, id: ServiceId) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let controller = entry.controller.as_ref().ok_or(HostError::NotFound)?;
        // SAFETY: see above.
        unsafe {
            let webview = controller.CoreWebView2().map_err(platform_err)?;
            webview.Reload().map_err(platform_err)
        }
    }

    fn hard_reload(&mut self, id: ServiceId) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let controller = entry.controller.as_ref().ok_or(HostError::NotFound)?;
        // SAFETY: see above. `Page.reload` with `ignoreCache` is the DevTools
        // protocol's hard reload; WebView2 has no direct API for it.
        unsafe {
            let webview = controller.CoreWebView2().map_err(platform_err)?;
            let handler =
                CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|result, _json| {
                    if let Err(err) = result {
                        warn!(?err, "WebviewHost: hard reload failed");
                    }
                    Ok(())
                }));
            webview
                .CallDevToolsProtocolMethod(
                    windows::core::w!("Page.reload"),
                    windows::core::w!("{\"ignoreCache\":true}"),
                    &handler,
                )
                .map_err(platform_err)
        }
    }

    fn go_history(&mut self, id: ServiceId, forward: bool) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let controller = entry.controller.as_ref().ok_or(HostError::NotFound)?;
        // SAFETY: see above; checks `CanGo*` first so an empty history is a no-op.
        unsafe {
            let webview = controller.CoreWebView2().map_err(platform_err)?;
            let mut can = BOOL(0);
            if forward {
                webview.CanGoForward(&mut can).map_err(platform_err)?;
                if can.as_bool() {
                    webview.GoForward().map_err(platform_err)?;
                }
            } else {
                webview.CanGoBack(&mut can).map_err(platform_err)?;
                if can.as_bool() {
                    webview.GoBack().map_err(platform_err)?;
                }
            }
        }
        Ok(())
    }

    fn set_zoom(&mut self, id: ServiceId, zoom: f64) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let controller = entry.controller.as_ref().ok_or(HostError::NotFound)?;
        // SAFETY: see above; a plain property setter.
        unsafe { controller.SetZoomFactor(zoom) }.map_err(platform_err)
    }

    fn open_devtools(&mut self, id: ServiceId) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let controller = entry.controller.as_ref().ok_or(HostError::NotFound)?;
        // SAFETY: see above.
        unsafe {
            let webview = controller.CoreWebView2().map_err(platform_err)?;
            webview.OpenDevToolsWindow().map_err(platform_err)
        }
    }

    fn set_color_scheme(&mut self, id: ServiceId, theme: Theme) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let controller = entry.controller.as_ref().ok_or(HostError::NotFound)?;
        // SAFETY: see above.
        unsafe {
            let webview = controller.CoreWebView2().map_err(platform_err)?;
            apply_color_scheme(&webview, theme).map_err(platform_err)
        }
    }

    fn navigate(&mut self, id: ServiceId, url: &str) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let controller = entry.controller.as_ref().ok_or(HostError::NotFound)?;
        // SAFETY: see above.
        unsafe {
            let webview = controller.CoreWebView2().map_err(platform_err)?;
            webview.Navigate(&HSTRING::from(url)).map_err(platform_err)
        }
    }

    fn popup_url(&self, id: ServiceId) -> Option<String> {
        let (_, controller) = newest_popup(id)?;
        // SAFETY: `controller` is live and this runs on the UI thread; `take_pwstr` frees the
        // CoTaskMem string WebView2 returns.
        unsafe {
            let webview = controller.CoreWebView2().ok()?;
            let mut raw = windows::core::PWSTR::null();
            webview.Source(&mut raw).ok()?;
            Some(take_pwstr(raw))
        }
    }

    fn execute_popup_script(&mut self, id: ServiceId, js: &str) -> Result<(), HostError> {
        let (_, controller) = newest_popup(id).ok_or(HostError::NotFound)?;
        // SAFETY: see `popup_url`; fire-and-forget like `execute_script`.
        unsafe {
            let webview = controller.CoreWebView2().map_err(platform_err)?;
            let handler = ExecuteScriptCompletedHandler::create(Box::new(|result, _json| {
                if let Err(err) = result {
                    warn!(?err, "WebviewHost: popup execute_script failed");
                }
                Ok(())
            }));
            webview
                .ExecuteScript(&HSTRING::from(js), &handler)
                .map_err(platform_err)
        }
    }

    fn set_popup_status(&mut self, id: ServiceId, status: Option<&str>) {
        let Some((hwnd, _)) = newest_popup(id) else {
            return;
        };
        let title = match status {
            Some(text) => format!("Pingilot - {text}"),
            None => "Pingilot".to_string(),
        };
        // SAFETY: `hwnd` is a live popup window of this process on the UI thread.
        unsafe {
            let _ = SetWindowTextW(HWND(hwnd as *mut core::ffi::c_void), &HSTRING::from(title));
        }
    }

    fn current_url(&self, id: ServiceId) -> Option<String> {
        let services = self.services.borrow();
        let controller = services.get(&id)?.controller.as_ref()?;
        // SAFETY: `controller` is live and this runs on the UI thread; `take_pwstr` frees the
        // CoTaskMem string WebView2 returns.
        unsafe {
            let webview = controller.CoreWebView2().ok()?;
            let mut raw = windows::core::PWSTR::null();
            webview.Source(&mut raw).ok()?;
            Some(take_pwstr(raw))
        }
    }

    fn execute_script(&mut self, id: ServiceId, js: &str) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let controller = entry.controller.as_ref().ok_or(HostError::NotFound)?;
        // SAFETY: see above; fire-and-forget, result discarded like the
        // M0 spike's probes — no caller needs the returned JSON yet.
        unsafe {
            let webview = controller.CoreWebView2().map_err(platform_err)?;
            let handler = ExecuteScriptCompletedHandler::create(Box::new(|result, _json| {
                if let Err(err) = result {
                    warn!(?err, "WebviewHost: execute_script failed");
                }
                Ok(())
            }));
            webview
                .ExecuteScript(&HSTRING::from(js), &handler)
                .map_err(platform_err)
        }
    }

    fn eval_script(&mut self, id: ServiceId, js: &str) -> Result<u64, HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let controller = entry.controller.as_ref().ok_or(HostError::NotFound)?;
        let sink = entry.sink.clone();
        let token = self.next_id.get();
        self.next_id.set(token.wrapping_add(1));
        // SAFETY: see above; the handler runs later on this same UI thread.
        unsafe {
            let webview = controller.CoreWebView2().map_err(platform_err)?;
            let handler = ExecuteScriptCompletedHandler::create(Box::new(move |result, json| {
                let result = result.map(|()| json).map_err(|e| e.message());
                sink(id, HostEvent::ScriptResult { token, result });
                Ok(())
            }));
            webview
                .ExecuteScript(&HSTRING::from(js), &handler)
                .map_err(platform_err)?;
        }
        Ok(token)
    }

    fn memory_snapshot(&self) -> Result<ProcessMemorySnapshot, HostError> {
        self.refresh_memory_cache();
        Ok(self.memory_cache.borrow().clone())
    }

    fn is_on_battery(&self) -> bool {
        system_is_on_battery()
    }

    fn recreate_environment(&mut self) -> Result<(), HostError> {
        let udf = user_data_folder(&self.environment.borrow()).map_err(platform_err)?;
        let slot = self.environment.clone();
        // SAFETY: the handler runs on this UI thread; `udf` is a live
        // `HSTRING` for the duration of the call.
        unsafe {
            let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                move |result, env| {
                    if let Err(err) = result {
                        warn!(?err, "WebviewHost: environment recreation failed");
                        return Ok(());
                    }
                    match env.and_then(|e| e.cast::<ICoreWebView2Environment10>().ok()) {
                        Some(env10) => {
                            *slot.borrow_mut() = env10;
                            tracing::debug!("WebviewHost: environment recreated");
                        }
                        None => warn!("WebviewHost: recreated environment lacks Environment10"),
                    }
                    Ok(())
                },
            ));
            webview2_com::Microsoft::Web::WebView2::Win32::CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                PCWSTR(udf.as_ptr()),
                None,
                &handler,
            )
            .map_err(platform_err)
        }
    }

    fn set_global_event_sink(&mut self, on_event: GlobalEventSink) {
        GLOBAL_SINK.with(|s| *s.borrow_mut() = Some(on_event));
    }

    fn close(&mut self, id: ServiceId) -> Result<(), HostError> {
        let entry = self
            .services
            .borrow_mut()
            .remove(&id)
            .ok_or(HostError::NotFound)?;
        // SAFETY: `entry.controller`/`entry.hwnd` and any pending deferrals are
        // this service's own; complete pending permission deferrals before
        // closing the controller and destroying its child window.
        unsafe {
            for (_, pending) in entry.pending_permissions.borrow_mut().drain() {
                let _ = pending.args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
                let _ = pending.deferral.Complete();
            }
            entry.notifications.borrow_mut().clear();
            if let Some(controller) = entry.controller {
                let _ = controller.Close();
            }
            let _ = DestroyWindow(entry.hwnd);
        }
        Ok(())
    }

    fn resolve_permission(
        &mut self,
        id: ServiceId,
        request_id: u64,
        allow: bool,
    ) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let pending = entry
            .pending_permissions
            .borrow_mut()
            .remove(&request_id)
            .ok_or(HostError::NotFound)?;
        // SAFETY: `pending.args` and `pending.deferral` are live COM objects
        // captured from `PermissionRequested` on this same UI thread.
        unsafe {
            let state = if allow {
                COREWEBVIEW2_PERMISSION_STATE_ALLOW
            } else {
                COREWEBVIEW2_PERMISSION_STATE_DENY
            };
            pending.args.SetState(state).map_err(platform_err)?;
            pending.deferral.Complete().map_err(platform_err)
        }
    }

    fn set_permission_decision(
        &mut self,
        id: ServiceId,
        kind: PermissionKind,
        decision: Option<Decision>,
    ) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let mut state = entry.perm_state.borrow_mut();
        match decision {
            Some(d) => {
                state.permissions.insert(kind, d);
            }
            None => {
                state.permissions.remove(&kind);
            }
        }
        Ok(())
    }

    fn set_notifications_enabled(&mut self, id: ServiceId, enabled: bool) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        entry.perm_state.borrow_mut().notifications_enabled = enabled;
        if let Some(controller) = &entry.controller {
            // SAFETY: `controller` is a live WebView2 controller on the UI thread.
            if let Ok(webview) = unsafe { controller.CoreWebView2() } {
                sync_profile_notification_permission(&webview, &entry.url, enabled);
            }
        }
        Ok(())
    }

    fn report_notification_shown(
        &mut self,
        id: ServiceId,
        notification_id: u64,
    ) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let notifs = entry.notifications.borrow();
        let Some(notif) = notifs.get(&notification_id) else {
            return Ok(());
        };
        // SAFETY: `notif` is a live `ICoreWebView2Notification` on the UI thread.
        unsafe { notif.ReportShown() }.map_err(platform_err)
    }

    fn report_notification_clicked(
        &mut self,
        id: ServiceId,
        notification_id: u64,
    ) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let Some(notif) = entry.notifications.borrow_mut().remove(&notification_id) else {
            return Ok(());
        };
        // SAFETY: `notif` is a live `ICoreWebView2Notification` on the UI thread.
        unsafe { notif.ReportClicked() }.map_err(platform_err)
    }

    fn report_notification_closed(
        &mut self,
        id: ServiceId,
        notification_id: u64,
    ) -> Result<(), HostError> {
        let services = self.services.borrow();
        let entry = services.get(&id).ok_or(HostError::NotFound)?;
        let Some(notif) = entry.notifications.borrow_mut().remove(&notification_id) else {
            return Ok(());
        };
        // SAFETY: `notif` is a live `ICoreWebView2Notification` on the UI thread.
        unsafe { notif.ReportClosed() }.map_err(platform_err)
    }
}

fn set_controller_memory_low(
    controller: &ICoreWebView2Controller,
    low: bool,
) -> Result<(), HostError> {
    // SAFETY: `controller` is live on the UI thread; `ICoreWebView2_19` is a
    // version cast of its live `ICoreWebView2`, `SetMemoryUsageTargetLevel` is
    // a plain property setter.
    unsafe {
        let webview = controller.CoreWebView2().map_err(platform_err)?;
        let memory: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_19 =
            webview.cast().map_err(platform_err)?;
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        let level = if low {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
        } else {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
        };
        memory
            .SetMemoryUsageTargetLevel(level)
            .map_err(platform_err)
    }
}

/// Bundles `create`'s per-service setup so the completion handler closure
/// (and `setup_new_controller`) don't carry a long, clippy-unfriendly
/// argument list.
struct NewController {
    id: ServiceId,
    url: String,
    profile_name: String,
    zoom: f64,
    user_agent: Option<String>,
    init_scripts: VecDeque<String>,
    links: LinkHandling,
    internal_hosts: Vec<String>,
    auth_popup_hosts: Vec<String>,
    auth_popup_returns_to_service: bool,
    theme: Theme,
    environment: ICoreWebView2Environment10,
    next_id: Rc<Cell<u64>>,
    perm_state: Rc<RefCell<LivePermissionState>>,
    pending_permissions: Rc<RefCell<HashMap<u64, PendingPermission>>>,
    notifications: Rc<RefCell<HashMap<u64, ICoreWebView2Notification>>>,
}

struct ControllerState {
    bounds: Rect,
    visible: bool,
    memory_low: bool,
    scale: f64,
}

#[derive(Clone)]
struct PermissionCtx {
    id: ServiceId,
    service_origin: Result<url::Origin, url::ParseError>,
    next_id: Rc<Cell<u64>>,
    perm_state: Rc<RefCell<LivePermissionState>>,
    pending_permissions: Rc<RefCell<HashMap<u64, PendingPermission>>>,
    on_event: HostEventSink,
}

/// Runs once, right after WebView2 hands back a freshly created controller:
/// sets bounds (zero-based — see module docs), visibility, zoom and user
/// agent, registers the event handlers the manager needs, then adds the
/// init scripts (in order) and navigates.
fn setup_new_controller(
    controller: &ICoreWebView2Controller,
    hwnd: HWND,
    params: NewController,
    state: ControllerState,
    on_event: HostEventSink,
) -> windows::core::Result<()> {
    let NewController {
        id,
        url,
        profile_name,
        zoom,
        user_agent,
        mut init_scripts,
        links,
        internal_hosts,
        auth_popup_hosts,
        auth_popup_returns_to_service,
        theme,
        environment,
        next_id,
        perm_state,
        pending_permissions,
        notifications,
    } = params;

    let perm_ctx = PermissionCtx {
        id,
        service_origin: url::Url::parse(&url).map(|u| u.origin()),
        next_id: next_id.clone(),
        perm_state,
        pending_permissions,
        on_event: on_event.clone(),
    };
    let notifications_enabled = perm_ctx.perm_state.borrow().notifications_enabled;
    let permission_handler = make_permission_handler(perm_ctx.clone());

    apply_bounds_optional(hwnd, Some(controller), state.bounds, state.scale);
    set_hwnd_visible(hwnd, state.visible);

    // SAFETY: `controller` was just handed to us by WebView2's own
    // completion handler, so it's live; these are ordinary property
    // setters, event registration and a navigate call, all on the UI thread.
    unsafe {
        controller.SetIsVisible(state.visible)?;
        controller.SetZoomFactor(zoom)?;

        let webview = controller.CoreWebView2()?;

        if let Some(user_agent) = user_agent {
            let settings2: ICoreWebView2Settings2 = webview.Settings()?.cast()?;
            let mut default_ua_raw = windows::core::PWSTR::null();
            settings2.UserAgent(&mut default_ua_raw)?;
            let default_ua = take_pwstr(default_ua_raw);
            settings2.SetUserAgent(&HSTRING::from(user_agent.as_str()))?;

            // SPEC "User agent": restore the default Edge UA for Google sign-in
            // so accounts.google.com does not reject custom service UAs.
            webview.AddWebResourceRequestedFilter(
                windows::core::w!("https://accounts.google.com/*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            )?;
            let ua_handler = make_ua_handler(default_ua);
            let mut ua_token = 0i64;
            webview.add_WebResourceRequested(&ua_handler, &mut ua_token)?;
        }

        if let Err(err) = install_accelerators(controller) {
            warn!(?id, ?err, "WebviewHost: AcceleratorKeyPressed failed");
        }

        if let Err(err) = apply_color_scheme(&webview, theme) {
            warn!(?id, ?err, "WebviewHost: PreferredColorScheme failed");
        }

        let mut token = 0i64;
        webview.add_PermissionRequested(&permission_handler, &mut token)?;

        let nav_sink = on_event.clone();
        let nav_handler = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
            nav_sink(id, HostEvent::NavigationCompleted);
            Ok(())
        }));
        webview.add_NavigationCompleted(&nav_handler, &mut token)?;

        let fail_sink = on_event.clone();
        let fail_handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
            let kind = args.map_or(ProcessFailedKind::Other, |a| failed_kind(&a));
            if kind == ProcessFailedKind::BrowserProcessExited {
                // Fires once per controller; the manager coalesces these.
                emit_global(GlobalHostEvent::BrowserProcessExited);
            } else {
                fail_sink(id, HostEvent::ProcessFailed { kind });
            }
            Ok(())
        }));
        webview.add_ProcessFailed(&fail_handler, &mut token)?;

        let fs_sink = on_event.clone();
        let fs_handler =
            ContainsFullScreenElementChangedEventHandler::create(Box::new(move |sender, _| {
                if let Some(wv) = sender {
                    let mut flag = BOOL(0);
                    if wv.ContainsFullScreenElement(&mut flag).is_ok() {
                        fs_sink(
                            id,
                            HostEvent::FullScreenChanged {
                                fullscreen: flag.as_bool(),
                            },
                        );
                    }
                }
                Ok(())
            }));
        webview.add_ContainsFullScreenElementChanged(&fs_handler, &mut token)?;

        let msg_handler = make_msg_handler(id, on_event.clone());
        webview.add_WebMessageReceived(&msg_handler, &mut token)?;

        let title_handler = make_title_handler(id, on_event.clone());
        webview.add_DocumentTitleChanged(&title_handler, &mut token)?;

        let nav_start_handler = make_nav_starting_handler(id, on_event.clone());
        webview.add_NavigationStarting(&nav_start_handler, &mut token)?;

        let new_window_handler = make_new_window_handler(NewWindowCtx {
            id,
            service_url: url.clone(),
            profile_name,
            links,
            internal_hosts,
            auth_popup_hosts,
            returns_to_service: auth_popup_returns_to_service,
            environment,
            perm_ctx,
            on_event: on_event.clone(),
        });
        webview.add_NewWindowRequested(&new_window_handler, &mut token)?;

        if let Ok(webview4) = webview.cast::<ICoreWebView2_4>() {
            let download_handler = make_download_handler();
            let _ = webview4.add_DownloadStarting(&download_handler, &mut token);
        }

        if let Ok(webview8) = webview.cast::<ICoreWebView2_8>() {
            let audio_handler = make_audio_handler(id, on_event.clone());
            let _ = webview8.add_IsDocumentPlayingAudioChanged(&audio_handler, &mut token);
        }

        if let Ok(webview24) = webview.cast::<ICoreWebView2_24>() {
            let notif_handler = make_notification_handler(id, next_id, notifications, on_event);
            if let Err(err) = webview24.add_NotificationReceived(&notif_handler, &mut token) {
                warn!(
                    ?id,
                    ?err,
                    "WebviewHost: add_NotificationReceived failed; using JS fallback"
                );
                init_scripts.push_front("window.__pingilotUseJsNotifications = true;".into());
            }
        } else {
            warn!(
                ?id,
                "WebviewHost: ICoreWebView2_24 unavailable; using JS notification fallback"
            );
            init_scripts.push_front("window.__pingilotUseJsNotifications = true;".into());
        }

        sync_profile_notification_permission(&webview, &url, notifications_enabled);

        add_scripts_then_navigate(webview, init_scripts, HSTRING::from(url.as_str()));
    }
    if state.memory_low {
        let _ = set_controller_memory_low(controller, true);
    }
    tracing::debug!(
        ?id,
        visible = state.visible,
        "WebviewHost: controller ready"
    );
    Ok(())
}

/// Sets the profile's preferred colour scheme, which is what
/// `prefers-color-scheme` reports to pages in that profile.
///
/// # Safety
/// `webview` must be a live webview on the UI thread.
unsafe fn apply_color_scheme(webview: &ICoreWebView2, theme: Theme) -> windows::core::Result<()> {
    let scheme: COREWEBVIEW2_PREFERRED_COLOR_SCHEME = match theme {
        Theme::System => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
        Theme::Light => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
        Theme::Dark => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
    };
    // SAFETY: per this function's contract.
    unsafe {
        let wv13: ICoreWebView2_13 = webview.cast()?;
        wv13.Profile()?.SetPreferredColorScheme(scheme)
    }
}

/// Hooks `AcceleratorKeyPressed` so the shortcut table works while focus is
/// inside the page. Only keys in `shortcuts::from_key` are marked handled;
/// everything else reaches the page untouched.
fn install_accelerators(controller: &ICoreWebView2Controller) -> windows::core::Result<()> {
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(|_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // SAFETY: `args` is the live event args on the UI thread, valid for
        // the duration of this callback; the getters only fill the out values.
        unsafe {
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND(0);
            args.KeyEventKind(&mut kind)?;
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
            {
                return Ok(());
            }
            let mut vk = 0u32;
            args.VirtualKey(&mut vk)?;
            let mods = Modifiers::new(
                key_is_down(VK_CONTROL.0),
                key_is_down(VK_SHIFT.0),
                key_is_down(VK_MENU.0),
            );
            let Some(shortcut) = shortcuts::from_key(vk, mods, cfg!(debug_assertions)) else {
                return Ok(());
            };
            // `Ctrl+\` is only claimed while the 1Password fill is on; otherwise it keeps
            // reaching the page.
            if shortcut == Shortcut::FillOnePassword && !fill_shortcut_enabled() {
                return Ok(());
            }
            args.SetHandled(true)?;
            let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
            args.PhysicalKeyStatus(&mut status)?;
            // Holding a key repeats it; only zoom is meant to auto-repeat.
            let repeat = status.WasKeyDown.as_bool();
            if !repeat || matches!(shortcut, Shortcut::ZoomIn | Shortcut::ZoomOut) {
                emit_global(GlobalHostEvent::Shortcut(shortcut));
            }
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: `controller` is live on the UI thread; WebView2 keeps the handler.
    unsafe { controller.add_AcceleratorKeyPressed(&handler, &mut token) }
}

/// Popup windows only know one shortcut: `Ctrl+\`, to fill a sign-in popup from 1Password.
fn install_popup_fill_accelerator(
    controller: &ICoreWebView2Controller,
    id: ServiceId,
    on_event: HostEventSink,
) -> windows::core::Result<()> {
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // SAFETY: `args` is the live event args on the UI thread for this callback.
        unsafe {
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND(0);
            args.KeyEventKind(&mut kind)?;
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN || !fill_shortcut_enabled() {
                return Ok(());
            }
            let mut vk = 0u32;
            args.VirtualKey(&mut vk)?;
            let mods = Modifiers::new(
                key_is_down(VK_CONTROL.0),
                key_is_down(VK_SHIFT.0),
                key_is_down(VK_MENU.0),
            );
            if shortcuts::from_key(vk, mods, false) != Some(Shortcut::FillOnePassword) {
                return Ok(());
            }
            args.SetHandled(true)?;
            let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
            args.PhysicalKeyStatus(&mut status)?;
            if !status.WasKeyDown.as_bool() {
                on_event(id, HostEvent::PopupFillRequested);
            }
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: `controller` is live on the UI thread; WebView2 keeps the handler.
    unsafe { controller.add_AcceleratorKeyPressed(&handler, &mut token) }
}

/// The newest open popup of a service: its window and controller.
fn newest_popup(id: ServiceId) -> Option<(isize, ICoreWebView2Controller)> {
    let hwnd = POPUP_ORDER.with(|order| {
        order
            .borrow()
            .iter()
            .rev()
            .find(|(_, owner)| *owner == id)
            .map(|(hwnd, _)| *hwnd)
    })?;
    let controller = POPUPS.with(|p| p.borrow().get(&hwnd).cloned())?;
    Some((hwnd, controller))
}

fn key_is_down(vk: u16) -> bool {
    // SAFETY: `GetKeyState` has no preconditions. The high bit means "down".
    unsafe { GetKeyState(i32::from(vk)) < 0 }
}

fn make_audio_handler(
    id: ServiceId,
    on_event: HostEventSink,
) -> webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2IsDocumentPlayingAudioChangedEventHandler
{
    IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |sender, _args| {
        if let Some(wv) = sender
            && let Ok(wv8) = wv.cast::<ICoreWebView2_8>()
        {
            // SAFETY: `wv8` is a live `ICoreWebView2_8` on the UI thread.
            unsafe {
                let mut playing = BOOL(0);
                if wv8.IsDocumentPlayingAudio(&mut playing).is_ok() {
                    on_event(
                        id,
                        HostEvent::AudibleChanged {
                            audible: playing.as_bool(),
                        },
                    );
                }
            }
        }
        Ok(())
    }))
}

fn map_permission_kind(kind: COREWEBVIEW2_PERMISSION_KIND) -> Option<PermissionKind> {
    if kind == COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS {
        Some(PermissionKind::Notifications)
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_CAMERA {
        Some(PermissionKind::Camera)
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_MICROPHONE {
        Some(PermissionKind::Microphone)
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION {
        Some(PermissionKind::Geolocation)
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ {
        Some(PermissionKind::ClipboardRead)
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS {
        Some(PermissionKind::OtherSensors)
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY {
        Some(PermissionKind::Autoplay)
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS {
        Some(PermissionKind::MultipleAutomaticDownloads)
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE {
        Some(PermissionKind::FileReadWrite)
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS {
        Some(PermissionKind::LocalFonts)
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES {
        Some(PermissionKind::Midi)
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT {
        Some(PermissionKind::WindowManagement)
    } else {
        None
    }
}

fn make_permission_handler(
    ctx: PermissionCtx,
) -> webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2PermissionRequestedEventHandler {
    PermissionRequestedEventHandler::create(Box::new(
        move |_sender, args: Option<ICoreWebView2PermissionRequestedEventArgs>| {
            let Some(args) = args else {
                return Ok(());
            };
            // SAFETY: `args` is the live event-args COM object handed to us for this call.
            unsafe {
                let mut raw_kind = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
                args.PermissionKind(&mut raw_kind)?;
                let mut uri_raw = windows::core::PWSTR::null();
                args.Uri(&mut uri_raw)?;
                let requester_uri = take_pwstr(uri_raw);
                let requester_origin = url::Url::parse(&requester_uri).ok().map(|u| u.origin());

                let Some(kind) = map_permission_kind(raw_kind) else {
                    args.SetState(COREWEBVIEW2_PERMISSION_STATE_DEFAULT)?;
                    return Ok(());
                };

                if kind == PermissionKind::Notifications {
                    let same_origin = matches!(
                        (&ctx.service_origin, &requester_origin),
                        (Ok(a), Some(b)) if a == b
                    );
                    let allow = same_origin && ctx.perm_state.borrow().notifications_enabled;
                    tracing::debug!(
                        id = ?ctx.id,
                        same_origin,
                        allow,
                        "WebviewHost: resolved Notifications permission"
                    );
                    args.SetState(if allow {
                        COREWEBVIEW2_PERMISSION_STATE_ALLOW
                    } else {
                        COREWEBVIEW2_PERMISSION_STATE_DENY
                    })?;
                    return Ok(());
                }

                if let Ok(args3) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
                    let _ = args3.SetSavesInProfile(false);
                }

                let resolution = {
                    let st = ctx.perm_state.borrow();
                    eval_permission(kind, st.notifications_enabled, &st.permissions)
                };
                match resolution {
                    PermissionResolution::Allow => {
                        args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?;
                    }
                    PermissionResolution::Deny => {
                        args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                    }
                    PermissionResolution::Prompt => {
                        let deferral = args.GetDeferral()?;
                        let req_id = ctx.next_id.get().saturating_add(1);
                        ctx.next_id.set(req_id);
                        ctx.pending_permissions
                            .borrow_mut()
                            .insert(req_id, PendingPermission { args, deferral });
                        let origin = requester_origin
                            .map(|o| o.ascii_serialization())
                            .unwrap_or_default();
                        (ctx.on_event)(
                            ctx.id,
                            HostEvent::PermissionRequested {
                                request_id: req_id,
                                kind,
                                origin,
                            },
                        );
                    }
                }
            }
            Ok(())
        },
    ))
}

fn make_notification_handler(
    id: ServiceId,
    next_id: Rc<Cell<u64>>,
    notifications: Rc<RefCell<HashMap<u64, ICoreWebView2Notification>>>,
    on_event: HostEventSink,
) -> webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2NotificationReceivedEventHandler {
    NotificationReceivedEventHandler::create(Box::new(
        move |_sender, args: Option<ICoreWebView2NotificationReceivedEventArgs>| {
            let Some(args) = args else {
                return Ok(());
            };
            // SAFETY: `args` and `notif` are live WebView2 COM objects on the UI thread.
            unsafe {
                args.SetHandled(true)?;
                let notif = args.Notification()?;
                let mut title_raw = windows::core::PWSTR::null();
                let mut body_raw = windows::core::PWSTR::null();
                let mut tag_raw = windows::core::PWSTR::null();
                let mut silent = BOOL(0);
                let _ = notif.Title(&mut title_raw);
                let _ = notif.Body(&mut body_raw);
                let _ = notif.Tag(&mut tag_raw);
                let _ = notif.IsSilent(&mut silent);
                let title = take_pwstr(title_raw);
                let body = take_pwstr(body_raw);
                let tag_str = take_pwstr(tag_raw);
                let tag = (!tag_str.is_empty()).then_some(tag_str);

                let notification_id = next_id.get().saturating_add(1);
                next_id.set(notification_id);
                notifications
                    .borrow_mut()
                    .insert(notification_id, notif.clone());

                let close_map = notifications.clone();
                let close_sink = on_event.clone();
                let close_handler =
                    NotificationCloseRequestedEventHandler::create(Box::new(move |_, _| {
                        close_map.borrow_mut().remove(&notification_id);
                        close_sink(
                            id,
                            HostEvent::NotificationCloseRequested { notification_id },
                        );
                        Ok(())
                    }));
                let mut close_token = 0i64;
                let _ = notif.add_CloseRequested(&close_handler, &mut close_token);

                on_event(
                    id,
                    HostEvent::NotificationReceived {
                        notification_id,
                        title,
                        body,
                        tag,
                        silent: silent.as_bool(),
                    },
                );
            }
            Ok(())
        },
    ))
}

fn make_nav_starting_handler(
    id: ServiceId,
    on_event: HostEventSink,
) -> webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2NavigationStartingEventHandler {
    NavigationStartingEventHandler::create(Box::new(
        move |_sender, args: Option<ICoreWebView2NavigationStartingEventArgs>| {
            let Some(args) = args else {
                return Ok(());
            };
            // SAFETY: `args` is the live NavigationStarting COM event args on the UI thread.
            unsafe {
                let mut uri_raw = windows::core::PWSTR::null();
                if args.Uri(&mut uri_raw).is_ok() {
                    let uri = take_pwstr(uri_raw);
                    match classify_top_level_navigation(&uri) {
                        TopLevelNavAction::Allow => {}
                        TopLevelNavAction::Cancel => {
                            let _ = args.SetCancel(true);
                        }
                        TopLevelNavAction::OpenExternal(ext_uri) => {
                            let _ = args.SetCancel(true);
                            on_event(id, HostEvent::ExternalNavigationRequested { uri: ext_uri });
                        }
                    }
                }
            }
            Ok(())
        },
    ))
}

/// With a download folder set, save there without asking (never overwriting an existing
/// file) and optionally reveal the folder or open the file when it finishes. Paths are never
/// logged. Any failure leaves WebView2's own download dialog in charge.
fn make_download_handler()
-> webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadStartingEventHandler {
    DownloadStartingEventHandler::create(Box::new(
        move |_sender, args: Option<ICoreWebView2DownloadStartingEventArgs>| {
            let Some(args) = args else {
                return Ok(());
            };
            let prefs = download_prefs();
            let Some(dir) = prefs.dir.clone() else {
                return Ok(());
            };
            if std::fs::create_dir_all(&dir).is_err() {
                warn!("downloads: the download folder cannot be created; using the default dialog");
                return Ok(());
            }
            // SAFETY: `args` is the live DownloadStarting COM event args on the UI thread; the
            // `PWSTR` WebView2 returns is freed by `take_pwstr`.
            unsafe {
                let mut raw = windows::core::PWSTR::null();
                args.ResultFilePath(&mut raw)?;
                let suggested = take_pwstr(raw);
                let target =
                    pingilot_core::downloads::target_path(&dir, &suggested, &|p| p.exists());
                args.SetResultFilePath(&HSTRING::from(target.as_os_str()))?;
                args.SetHandled(true)?;

                if !(prefs.open_folder || prefs.open_file) {
                    return Ok(());
                }
                let Ok(operation) = args.DownloadOperation() else {
                    return Ok(());
                };
                let (open_folder, open_file) = (prefs.open_folder, prefs.open_file);
                let finished = StateChangedEventHandler::create(Box::new(move |op, _| {
                    let Some(op) = op else {
                        return Ok(());
                    };
                    let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                    // SAFETY: `op` is the live download operation that raised this event.
                    if op.State(&mut state).is_err()
                        || state != COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED
                    {
                        return Ok(());
                    }
                    let mut raw = windows::core::PWSTR::null();
                    // SAFETY: as above; freed by `take_pwstr`.
                    if op.ResultFilePath(&mut raw).is_ok() {
                        let path = take_pwstr(raw);
                        finish_download(&path, open_folder, open_file);
                    }
                    Ok(())
                }));
                let mut token = Default::default();
                let _ = operation.add_StateChanged(&finished, &mut token);
            }
            Ok(())
        },
    ))
}

/// Reveal the finished download in Explorer and/or open it. Only inert file types are ever
/// opened (`pingilot_core::downloads::safe_to_open`), because a page picks the file name.
fn finish_download(path: &str, open_folder: bool, open_file: bool) {
    let file_name = path.rsplit(['\\', '/']).next().unwrap_or_default();
    if open_file && pingilot_core::downloads::safe_to_open(file_name) {
        shell_open(path, None);
    } else if open_folder {
        shell_open("explorer.exe", Some(&format!("/select,\"{path}\"")));
    }
}

fn shell_open(file: &str, params: Option<&str>) {
    let file = HSTRING::from(file);
    let params = params.map(HSTRING::from);
    // SAFETY: both strings outlive the call; `ShellExecuteW` copies what it needs. A failed
    // launch only means nothing opens.
    unsafe {
        let _ = match &params {
            Some(params) => ShellExecuteW(
                None,
                &HSTRING::from("open"),
                &file,
                params,
                PCWSTR::null(),
                SW_SHOWNORMAL,
            ),
            None => ShellExecuteW(
                None,
                &HSTRING::from("open"),
                &file,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            ),
        };
    }
}

#[derive(Clone)]
struct NewWindowCtx {
    id: ServiceId,
    service_url: String,
    profile_name: String,
    links: LinkHandling,
    internal_hosts: Vec<String>,
    auth_popup_hosts: Vec<String>,
    returns_to_service: bool,
    environment: ICoreWebView2Environment10,
    perm_ctx: PermissionCtx,
    on_event: HostEventSink,
}

fn make_new_window_handler(
    ctx: NewWindowCtx,
) -> webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2NewWindowRequestedEventHandler {
    NewWindowRequestedEventHandler::create(Box::new(
        move |_sender, args: Option<ICoreWebView2NewWindowRequestedEventArgs>| {
            let Some(args) = args else {
                return Ok(());
            };
            // SAFETY: `args` and `ctx.environment` are live COM objects on the UI thread.
            unsafe {
                let mut uri_raw = windows::core::PWSTR::null();
                args.Uri(&mut uri_raw)?;
                let target_url = take_pwstr(uri_raw);

                match classify_new_window(
                    &target_url,
                    &ctx.service_url,
                    ctx.links,
                    &ctx.internal_hosts,
                    &ctx.auth_popup_hosts,
                ) {
                    NewWindowAction::Block => {
                        args.SetHandled(true)?;
                    }
                    NewWindowAction::OpenExternal(uri) => {
                        args.SetHandled(true)?;
                        (ctx.on_event)(ctx.id, HostEvent::ExternalNavigationRequested { uri });
                    }
                    popup_kind @ (NewWindowAction::AuthPopup | NewWindowAction::InAppPopup) => {
                        let lands_in_service =
                            popup_kind == NewWindowAction::AuthPopup && ctx.returns_to_service;
                        let deferral = args.GetDeferral()?;
                        let (mut w, mut h) = (860i32, 720i32);
                        if let Ok(features) = args.WindowFeatures() {
                            let mut has_size = BOOL(0);
                            if features.HasSize(&mut has_size).is_ok() && has_size.as_bool() {
                                let (mut fw, mut fh) = (0u32, 0u32);
                                let _ = features.Width(&mut fw);
                                let _ = features.Height(&mut fh);
                                if fw >= 320 && fh >= 240 {
                                    w = fw.min(1920) as i32;
                                    h = fh.min(1200) as i32;
                                }
                            }
                        }
                        let Ok(popup_hwnd) = create_popup_window(w, h) else {
                            let _ = deferral.Complete();
                            return Ok(());
                        };
                        let options = match ctx.environment.CreateCoreWebView2ControllerOptions() {
                            Ok(opt) => opt,
                            Err(_) => {
                                let _ = DestroyWindow(popup_hwnd);
                                let _ = deferral.Complete();
                                return Ok(());
                            }
                        };
                        if options
                            .SetProfileName(&HSTRING::from(ctx.profile_name.as_str()))
                            .is_err()
                        {
                            let _ = DestroyWindow(popup_hwnd);
                            let _ = deferral.Complete();
                            return Ok(());
                        }
                        let popup_ctx = ctx.clone();
                        let deferral_for_cb = deferral.clone();
                        let args_for_cb = args.clone();
                        let handler = CreateCoreWebView2ControllerCompletedHandler::create(
                            Box::new(move |result, controller| {
                                if result.is_err() || !IsWindow(Some(popup_hwnd)).as_bool() {
                                    let _ = DestroyWindow(popup_hwnd);
                                    let _ = deferral_for_cb.Complete();
                                    return Ok(());
                                }
                                let Some(controller) = controller else {
                                    let _ = DestroyWindow(popup_hwnd);
                                    let _ = deferral_for_cb.Complete();
                                    return Ok(());
                                };
                                let mut client = RECT::default();
                                let _ = GetClientRect(popup_hwnd, &mut client);
                                let _ = controller.SetBounds(RECT {
                                    left: 0,
                                    top: 0,
                                    right: client.right,
                                    bottom: client.bottom,
                                });
                                let _ = controller.SetIsVisible(true);
                                if let Ok(popup_wv) = controller.CoreWebView2() {
                                    let mut tok = 0i64;
                                    let close_h = WindowCloseRequestedEventHandler::create(
                                        Box::new(move |_, _| {
                                            let _ = DestroyWindow(popup_hwnd);
                                            Ok(())
                                        }),
                                    );
                                    let _ = popup_wv.add_WindowCloseRequested(&close_h, &mut tok);
                                    let nav_h = make_nav_starting_handler(
                                        popup_ctx.id,
                                        popup_ctx.on_event.clone(),
                                    );
                                    let _ = popup_wv.add_NavigationStarting(&nav_h, &mut tok);
                                    if lands_in_service {
                                        let land_ctx = popup_ctx.clone();
                                        let land_h = NavigationStartingEventHandler::create(
                                            Box::new(move |_sender, args| {
                                                let Some(args) = args else {
                                                    return Ok(());
                                                };
                                                let mut raw = windows::core::PWSTR::null();
                                                if args.Uri(&mut raw).is_ok() {
                                                    let uri = take_pwstr(raw);
                                                    if auth_popup_landing(
                                                        &uri,
                                                        &land_ctx.service_url,
                                                        &land_ctx.internal_hosts,
                                                        &land_ctx.auth_popup_hosts,
                                                    ) {
                                                        let _ = args.SetCancel(true);
                                                        let _ = DestroyWindow(popup_hwnd);
                                                        (land_ctx.on_event)(
                                                            land_ctx.id,
                                                            HostEvent::AuthPopupLanded { url: uri },
                                                        );
                                                    }
                                                }
                                                Ok(())
                                            }),
                                        );
                                        let _ = popup_wv.add_NavigationStarting(&land_h, &mut tok);
                                    }
                                    let perm_h =
                                        make_permission_handler(popup_ctx.perm_ctx.clone());
                                    let _ = popup_wv.add_PermissionRequested(&perm_h, &mut tok);

                                    let _ = args_for_cb.SetNewWindow(&popup_wv);
                                    let _ = args_for_cb.SetHandled(true);
                                }
                                let _ = install_popup_fill_accelerator(
                                    &controller,
                                    popup_ctx.id,
                                    popup_ctx.on_event.clone(),
                                );
                                POPUP_ORDER.with(|order| {
                                    order
                                        .borrow_mut()
                                        .push((popup_hwnd.0 as isize, popup_ctx.id));
                                });
                                POPUPS.with(|p| {
                                    p.borrow_mut().insert(popup_hwnd.0 as isize, controller);
                                });
                                let _ = deferral_for_cb.Complete();
                                (popup_ctx.on_event)(
                                    popup_ctx.id,
                                    HostEvent::NewWindowRequested {
                                        target_url: target_url.clone(),
                                    },
                                );
                                Ok(())
                            }),
                        );
                        if ctx
                            .environment
                            .CreateCoreWebView2ControllerWithOptions(popup_hwnd, &options, &handler)
                            .is_err()
                        {
                            let _ = DestroyWindow(popup_hwnd);
                            let _ = deferral.Complete();
                        }
                    }
                }
            }
            Ok(())
        },
    ))
}

fn ensure_popup_class_registered() {
    use std::sync::Once;
    static REGISTERED: Once = Once::new();
    REGISTERED.call_once(|| {
        // SAFETY: `popup_wnd_proc` matches `WNDPROC`'s ABI; `GetModuleHandleW(None)`
        // returns this process's module.
        unsafe {
            let Ok(hinstance) = GetModuleHandleW(None) else {
                return;
            };
            let class = WNDCLASSEXW {
                cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or_default(),
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(popup_wnd_proc),
                hInstance: HINSTANCE(hinstance.0),
                hbrBackground: HBRUSH::default(),
                lpszClassName: POPUP_WINDOW_CLASS,
                ..Default::default()
            };
            let _ = RegisterClassExW(&class);
        }
    });
}

unsafe extern "system" fn popup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SIZE => {
            let mut client = RECT::default();
            // SAFETY: `hwnd` is a live top-level popup window on this UI thread.
            unsafe {
                if GetClientRect(hwnd, &mut client).is_ok() {
                    POPUPS.with(|p| {
                        if let Some(controller) = p.borrow().get(&(hwnd.0 as isize)) {
                            let _ = controller.SetBounds(RECT {
                                left: 0,
                                top: 0,
                                right: client.right,
                                bottom: client.bottom,
                            });
                        }
                    });
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        }
        WM_DESTROY => {
            POPUP_ORDER.with(|order| order.borrow_mut().retain(|(h, _)| *h != hwnd.0 as isize));
            POPUPS.with(|p| {
                if let Some(controller) = p.borrow_mut().remove(&(hwnd.0 as isize)) {
                    // SAFETY: closing the popup's controller on popup destroy.
                    unsafe {
                        let _ = controller.Close();
                    }
                }
            });
            // SAFETY: forwarding WM_DESTROY to DefWindowProcW.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        // SAFETY: default handling for all other window messages.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn create_popup_window(width: i32, height: i32) -> windows::core::Result<HWND> {
    ensure_popup_class_registered();
    // SAFETY: `POPUP_WINDOW_CLASS` is registered above on this UI thread.
    unsafe {
        CreateWindowExW(
            Default::default(),
            POPUP_WINDOW_CLASS,
            windows::core::w!("Pingilot"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            width,
            height,
            None,
            None,
            None,
            None,
        )
    }
}

fn make_ua_handler(
    default_ua: String,
) -> webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebResourceRequestedEventHandler {
    let default_ua_hstring = HSTRING::from(default_ua.as_str());
    WebResourceRequestedEventHandler::create(Box::new(
        move |_sender, args: Option<ICoreWebView2WebResourceRequestedEventArgs>| {
            if let Some(args) = args {
                // SAFETY: `args` and its request/headers are live COM objects
                // for the duration of this WebResourceRequested callback.
                unsafe {
                    if let Ok(req) = args.Request()
                        && let Ok(headers) = req.Headers()
                    {
                        let _ = headers.SetHeader(
                            windows::core::w!("User-Agent"),
                            PCWSTR(default_ua_hstring.as_ptr()),
                        );
                    }
                }
            }
            Ok(())
        },
    ))
}

fn make_msg_handler(
    id: ServiceId,
    on_event: HostEventSink,
) -> webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebMessageReceivedEventHandler {
    WebMessageReceivedEventHandler::create(Box::new(
        move |sender, args: Option<ICoreWebView2WebMessageReceivedEventArgs>| {
            if let (Some(sender), Some(args)) = (sender, args) {
                // SAFETY: `sender` and `args` are live COM objects on the UI thread;
                // `take_pwstr` frees WebView2's CoTaskMem-allocated strings.
                unsafe {
                    let mut main_raw = windows::core::PWSTR::null();
                    let mut msg_src_raw = windows::core::PWSTR::null();
                    if sender.Source(&mut main_raw).is_ok() && args.Source(&mut msg_src_raw).is_ok()
                    {
                        let main_src = take_pwstr(main_raw);
                        let msg_src = take_pwstr(msg_src_raw);
                        if main_src == msg_src {
                            let mut raw = windows::core::PWSTR::null();
                            if args.TryGetWebMessageAsString(&mut raw).is_ok() {
                                let message = take_pwstr(raw);
                                on_event(id, HostEvent::WebMessageReceived { message });
                            }
                        }
                    }
                }
            }
            Ok(())
        },
    ))
}

fn make_title_handler(
    id: ServiceId,
    on_event: HostEventSink,
) -> webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DocumentTitleChangedEventHandler {
    DocumentTitleChangedEventHandler::create(Box::new(move |sender, _args| {
        if let Some(webview) = sender {
            // SAFETY: `webview` is the live `ICoreWebView2` raising the event.
            unsafe {
                let mut raw = windows::core::PWSTR::null();
                if webview.DocumentTitle(&mut raw).is_ok() {
                    let title = take_pwstr(raw);
                    on_event(id, HostEvent::DocumentTitleChanged { title });
                }
            }
        }
        Ok(())
    }))
}

/// Adds `scripts` to the main frame in order, then navigates — matching the
/// trait's documented contract for `WebviewSpec::init_scripts`.
/// `AddScriptToExecuteOnDocumentCreated`'s completion handler is one-shot
/// (`FnOnce`), so chaining by plain moves (no `Option`/`take`) is safe.
fn add_scripts_then_navigate(webview: ICoreWebView2, mut scripts: VecDeque<String>, url: HSTRING) {
    let Some(script) = scripts.pop_front() else {
        // SAFETY: `webview` is kept alive by the caller (the service's own
        // `ServiceEntry`) for the rest of its life; `Navigate` is a plain call.
        if let Err(err) = unsafe { webview.Navigate(&url) } {
            warn!(?err, "WebviewHost: Navigate failed");
        }
        return;
    };
    let next_webview = webview.clone();
    let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
        move |result, _id| {
            if let Err(err) = result {
                warn!(
                    ?err,
                    "WebviewHost: AddScriptToExecuteOnDocumentCreated failed"
                );
            }
            add_scripts_then_navigate(next_webview, scripts, url);
            Ok(())
        },
    ));
    // SAFETY: `webview` outlives this call; `handler` runs later, on this
    // same UI thread, once WebView2 finishes registering the script.
    if let Err(err) = unsafe {
        webview.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script.as_str()), &handler)
    } {
        warn!(
            ?err,
            "WebviewHost: AddScriptToExecuteOnDocumentCreated call failed"
        );
    }
}

fn to_physical(rect: Rect, scale: f64) -> RECT {
    RECT {
        left: (rect.x * scale).round() as i32,
        top: (rect.y * scale).round() as i32,
        right: ((rect.x + rect.width) * scale).round() as i32,
        bottom: ((rect.y + rect.height) * scale).round() as i32,
    }
}

/// Repositions the child window within the main window (physical pixels),
/// then sets the controller's bounds (when already created) to match that
/// window's own client rect — `Bounds` is relative to whichever `HWND` the
/// controller was created against, not to that window's parent (see module docs).
fn apply_bounds_optional(
    hwnd: HWND,
    controller: Option<&ICoreWebView2Controller>,
    rect: Rect,
    scale: f64,
) {
    let physical = to_physical(rect, scale);
    let width = (physical.right - physical.left).max(0);
    let height = (physical.bottom - physical.top).max(0);
    tracing::debug!(
        left = physical.left,
        top = physical.top,
        width,
        height,
        scale,
        "WebviewHost: applied bounds"
    );
    // SAFETY: `hwnd`/optional `controller` are this service's own, kept
    // alive by its `ServiceEntry` for as long as this call can run; both
    // are ordinary repositioning calls on the UI thread.
    unsafe {
        let _ = MoveWindow(hwnd, physical.left, physical.top, width, height, true);
        if let Some(controller) = controller {
            let _ = controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            });
        }
    }
}

fn set_hwnd_visible(hwnd: HWND, visible: bool) {
    // SAFETY: `hwnd` is a live child window owned by `ServiceEntry` on the UI thread.
    unsafe {
        let _ = ShowWindow(hwnd, if visible { SW_SHOWNA } else { SW_HIDE });
        if visible {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

fn ensure_window_class_registered() {
    use std::sync::Once;
    static REGISTERED: Once = Once::new();
    REGISTERED.call_once(|| {
        // SAFETY: `wnd_proc` matches `WNDPROC`'s ABI and only forwards to
        // `DefWindowProcW`; the class struct is fully initialized before
        // the call, and `GetModuleHandleW(None)` returns this process's
        // module.
        unsafe {
            let Ok(hinstance) = GetModuleHandleW(None) else {
                warn!("WebviewHost: GetModuleHandleW failed, service webviews will not show");
                return;
            };
            let class = WNDCLASSEXW {
                cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or_default(),
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                hInstance: HINSTANCE(hinstance.0),
                hbrBackground: HBRUSH::default(),
                lpszClassName: WINDOW_CLASS,
                ..Default::default()
            };
            if RegisterClassExW(&class) == 0 {
                warn!(
                    error = ?windows::core::Error::from_win32(),
                    "WebviewHost: RegisterClassExW failed"
                );
            }
        }
    });
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: standard default window procedure; this host window never
    // keeps state of its own, it only exists to parent a WebView2 controller.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn create_child_window(parent: HWND, bounds: RECT, visible: bool) -> windows::core::Result<HWND> {
    ensure_window_class_registered();
    let style = if visible {
        WS_CHILD | WS_VISIBLE
    } else {
        WS_CHILD
    };
    let width = (bounds.right - bounds.left).max(0);
    let height = (bounds.bottom - bounds.top).max(0);
    // SAFETY: `WINDOW_CLASS` names a class registered above on this same
    // thread; `parent` is the live main window handle passed in by the
    // caller, which outlives every child window created from it.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE,
            WINDOW_CLASS,
            windows::core::w!(""),
            style,
            bounds.left,
            bounds.top,
            width,
            height,
            Some(parent),
            None,
            None,
            None,
        )?
    };
    if visible {
        // SAFETY: `hwnd` was just created above and is live on this UI thread.
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
    Ok(hwnd)
}

/// Pulls the one shared `ICoreWebView2Environment` out of an existing
/// controller (the sidebar's), cast up to the version that can create
/// profile-named controllers (`CreateCoreWebView2ControllerOptions`).
fn environment_from_controller(
    controller: &ICoreWebView2Controller,
) -> windows::core::Result<ICoreWebView2Environment10> {
    // SAFETY: `controller` is a live COM object owned by Tauri's sidebar
    // webview for as long as the app runs; these are plain COM calls
    // (`CoreWebView2`/`Environment`/QueryInterface casts), no raw pointers
    // of our own.
    unsafe {
        let webview = controller.CoreWebView2()?;
        let environment = webview
            .cast::<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_2>()?
            .Environment()?;
        environment.cast::<ICoreWebView2Environment10>()
    }
}

/// Sets this process's AppUserModelID. The installer's Start menu shortcut
/// carries the same id, which is what makes toasts activate the app.
pub fn set_process_aumid(app_id: &str) {
    let app_id_h = HSTRING::from(app_id);
    // SAFETY: `app_id_h` is a valid null-terminated UTF-16 string alive across this call.
    if let Err(err) = unsafe { SetCurrentProcessExplicitAppUserModelID(PCWSTR(app_id_h.as_ptr())) }
    {
        warn!(
            ?err,
            "WebviewHost: SetCurrentProcessExplicitAppUserModelID failed"
        );
    }
}

/// Dev-build fallback: sets the process AUMID and writes
/// `HKCU\Software\Classes\AppUserModelId\<app_id>` so toasts are delivered
/// without the installer's shortcut. Installed builds only call [`set_process_aumid`].
pub fn register_aumid(app_id: &str, display_name: &str, icon_path: Option<&std::path::Path>) {
    let to_wide_z_bytes = |s: &str| -> Vec<u8> {
        let mut wide: Vec<u16> = s.encode_utf16().collect();
        wide.push(0);
        wide.into_iter().flat_map(u16::to_le_bytes).collect()
    };

    set_process_aumid(app_id);

    let subkey = HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{app_id}"));
    let mut key = HKEY::default();
    // SAFETY: `subkey` is valid UTF-16 and `key` receives the opened handle.
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
    };
    if status != ERROR_SUCCESS {
        warn!(
            code = status.0,
            "WebviewHost: failed to register HKCU AppUserModelId key"
        );
        return;
    }

    let display_bytes = to_wide_z_bytes(display_name);
    // SAFETY: `key` is a valid opened HKCU registry handle and `display_bytes` is null-terminated UTF-16.
    let _ = unsafe {
        RegSetValueExW(
            key,
            windows::core::w!("DisplayName"),
            None,
            REG_SZ,
            Some(&display_bytes),
        )
    };
    if let Some(path_str) = icon_path.and_then(|p| p.to_str()) {
        let icon_bytes = to_wide_z_bytes(path_str);
        // SAFETY: `key` is a valid opened HKCU registry handle and `icon_bytes` is null-terminated UTF-16.
        let _ = unsafe {
            RegSetValueExW(
                key,
                windows::core::w!("IconUri"),
                None,
                REG_SZ,
                Some(&icon_bytes),
            )
        };
    }
    // SAFETY: `key` was opened by `RegCreateKeyExW` above.
    let _ = unsafe { RegCloseKey(key) };
}

fn sync_profile_notification_permission(webview: &ICoreWebView2, service_url: &str, enabled: bool) {
    let Ok(parsed) = url::Url::parse(service_url) else {
        return;
    };
    let origin = parsed.origin().ascii_serialization();
    if origin.is_empty() || origin == "null" {
        return;
    }
    let Ok(webview13) = webview.cast::<ICoreWebView2_13>() else {
        return;
    };
    // SAFETY: `webview13` is a live WebView2 object on the UI thread and `origin_h` stays live
    // across `SetPermissionState`.
    unsafe {
        let Ok(profile) = webview13.Profile() else {
            return;
        };
        let Ok(profile4) = profile.cast::<ICoreWebView2Profile4>() else {
            return;
        };
        let state = if enabled {
            COREWEBVIEW2_PERMISSION_STATE_ALLOW
        } else {
            COREWEBVIEW2_PERMISSION_STATE_DENY
        };
        let origin_h = HSTRING::from(origin.as_str());
        let handler = SetPermissionStateCompletedHandler::create(Box::new(|res| {
            if let Err(err) = res {
                warn!(?err, "WebviewHost: SetPermissionState failed");
            }
            Ok(())
        }));
        if let Err(err) = profile4.SetPermissionState(
            COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
            PCWSTR(origin_h.as_ptr()),
            state,
            &handler,
        ) {
            warn!(?err, "WebviewHost: SetPermissionState call failed");
        }
    }
}

// ---- M4: process failure kind, power state, memory, power-resume ----------

fn failed_kind(args: &ICoreWebView2ProcessFailedEventArgs) -> ProcessFailedKind {
    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND(-1);
    // SAFETY: `args` is the live event-args object handed to this callback.
    if unsafe { args.ProcessFailedKind(&mut kind) }.is_err() {
        return ProcessFailedKind::Other;
    }
    if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
        ProcessFailedKind::BrowserProcessExited
    } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
        ProcessFailedKind::RenderProcessExited
    } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE {
        ProcessFailedKind::RenderProcessUnresponsive
    } else {
        // GPU, utility, frame-render and helper-process failures: WebView2
        // recovers these itself and they leave the page usable.
        ProcessFailedKind::Other
    }
}

/// `true` only when the machine is definitely running on battery
/// (`ACLineStatus == 0`); unknown (255) counts as plugged in.
fn system_is_on_battery() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a valid, writable `SYSTEM_POWER_STATUS`.
    unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.ACLineStatus == 0
}

fn user_data_folder(environment: &ICoreWebView2Environment10) -> windows::core::Result<HSTRING> {
    let env7: ICoreWebView2Environment7 = environment.cast()?;
    let mut raw = windows::core::PWSTR::null();
    // SAFETY: `env7` is live; `take_pwstr` frees the CoTaskMem string WebView2 returns.
    let folder = unsafe {
        env7.UserDataFolder(&mut raw)?;
        take_pwstr(raw)
    };
    Ok(HSTRING::from(folder))
}

/// Private bytes of `pid`, or `None` if it cannot be opened (already gone,
/// or access denied).
fn private_bytes(pid: u32) -> Option<u64> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>()).ok()?,
        ..Default::default()
    };
    // SAFETY: plain Win32 calls; the handle is closed before returning and the
    // counters struct is correctly sized and writable.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let ok = GetProcessMemoryInfo(
            process,
            std::ptr::from_mut(&mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        )
        .is_ok();
        let _ = CloseHandle(process);
        ok.then_some(counters.PrivateUsage as u64)
    }
}

impl Host {
    /// Kicks off `GetProcessExtendedInfos`; when it completes, sums private
    /// bytes per process, attributes each process to the services whose
    /// origin matches one of its frames (split evenly when several match),
    /// and stores the result in `memory_cache`. Attribution is approximate:
    /// renderers can be shared between services (SPEC).
    fn refresh_memory_cache(&self) {
        let origins: Vec<(ServiceId, url::Origin)> = self
            .services
            .borrow()
            .iter()
            .filter_map(|(id, e)| url::Url::parse(&e.url).ok().map(|u| (*id, u.origin())))
            .collect();
        let cache = self.memory_cache.clone();
        let env = self.environment.borrow().clone();
        let Ok(env13) = env.cast::<ICoreWebView2Environment13>() else {
            return;
        };
        // SAFETY: the handler runs on this UI thread; every COM object it
        // touches is handed to it by WebView2 for the duration of the call.
        let started = unsafe {
            let handler =
                GetProcessExtendedInfosCompletedHandler::create(Box::new(move |result, infos| {
                    if result.is_ok()
                        && let Some(infos) = infos
                    {
                        *cache.borrow_mut() = summarize_processes(&infos, &origins);
                    }
                    Ok(())
                }));
            env13.GetProcessExtendedInfos(&handler)
        };
        if let Err(err) = started {
            warn!(?err, "WebviewHost: GetProcessExtendedInfos failed");
        }
    }
}

fn summarize_processes(
    infos: &ICoreWebView2ProcessExtendedInfoCollection,
    origins: &[(ServiceId, url::Origin)],
) -> ProcessMemorySnapshot {
    let mut snapshot = ProcessMemorySnapshot::default();
    // SAFETY: `infos` and everything derived from it are live COM objects on
    // the UI thread; each `take_pwstr` frees the string it is given.
    unsafe {
        let mut count = 0u32;
        if infos.Count(&mut count).is_err() {
            return snapshot;
        }
        for i in 0..count {
            let Ok(info) = infos.GetValueAtIndex(i) else {
                continue;
            };
            let Ok(process) = info.ProcessInfo() else {
                continue;
            };
            let mut pid = 0i32;
            if process.ProcessId(&mut pid).is_err() {
                continue;
            }
            let Some(bytes) = u32::try_from(pid).ok().and_then(private_bytes) else {
                continue;
            };
            snapshot.total_bytes = snapshot.total_bytes.saturating_add(bytes);

            let mut matched: Vec<ServiceId> = Vec::new();
            if let Ok(frames) = info.AssociatedFrameInfos()
                && let Ok(iter) = frames.GetIterator()
            {
                let mut has = BOOL(0);
                while iter.HasCurrent(&mut has).is_ok() && has.as_bool() {
                    if let Ok(frame) = iter.GetCurrent() {
                        let mut raw = windows::core::PWSTR::null();
                        if frame.Source(&mut raw).is_ok() {
                            let source = take_pwstr(raw);
                            if let Ok(u) = url::Url::parse(&source) {
                                let origin = u.origin();
                                for (id, o) in origins {
                                    if *o == origin && !matched.contains(id) {
                                        matched.push(*id);
                                    }
                                }
                            }
                        }
                    }
                    let mut moved = BOOL(0);
                    if iter.MoveNext(&mut moved).is_err() || !moved.as_bool() {
                        break;
                    }
                }
            }
            if !matched.is_empty() {
                let share = bytes / matched.len() as u64;
                for id in matched {
                    *snapshot.per_service_bytes.entry(id).or_insert(0) += share;
                }
            }
        }
    }
    snapshot
}

const POWER_SUBCLASS_ID: usize = 0x5049_4e47; // "PING"

/// Emits `GlobalHostEvent::PowerResume` when Windows resumes from sleep.
fn install_power_subclass(hwnd: HWND) {
    // SAFETY: `hwnd` is the live main window; `power_subclass_proc` stays
    // valid for the process lifetime and keeps no reference data.
    let ok = unsafe { SetWindowSubclass(hwnd, Some(power_subclass_proc), POWER_SUBCLASS_ID, 0) };
    if !ok.as_bool() {
        warn!("WebviewHost: SetWindowSubclass for power events failed");
    }
}

unsafe extern "system" fn power_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_POWERBROADCAST && wparam.0 as u32 == PBT_APMRESUMEAUTOMATIC {
        emit_global(GlobalHostEvent::PowerResume);
    }
    // SAFETY: forwards to the next handler in the subclass chain, as required.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
const PBT_APMRESUMEAUTOMATIC: u32 = 0x0012;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_physical_aligns_rail_across_dpi_scales() {
        let logical = Rect {
            x: 64.0,
            y: 0.0,
            width: 1136.0,
            height: 800.0,
        };

        let p100 = to_physical(logical, 1.0);
        assert_eq!(
            (p100.left, p100.top, p100.right, p100.bottom),
            (64, 0, 1200, 800)
        );

        let p125 = to_physical(logical, 1.25);
        assert_eq!(
            (p125.left, p125.top, p125.right, p125.bottom),
            (80, 0, 1500, 1000)
        );

        let p150 = to_physical(logical, 1.5);
        assert_eq!(
            (p150.left, p150.top, p150.right, p150.bottom),
            (96, 0, 1800, 1200)
        );

        let p200 = to_physical(logical, 2.0);
        assert_eq!(
            (p200.left, p200.top, p200.right, p200.bottom),
            (128, 0, 2400, 1600)
        );
    }
}
