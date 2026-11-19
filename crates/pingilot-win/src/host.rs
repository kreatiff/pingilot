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
use pingilot_core::config::{Decision, LinkHandling, PermissionKind};
use pingilot_core::host::{
    HostError, HostEvent, HostEventSink, ProcessFailedKind, Rect, WebviewHost, WebviewSpec,
};
use pingilot_core::navigation::{
    NewWindowAction, PermissionResolution, TopLevelNavAction, classify_new_window,
    classify_top_level_navigation, resolve_permission as eval_permission,
};
use tracing::warn;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY,
    COREWEBVIEW2_PERMISSION_KIND_CAMERA, COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ,
    COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE, COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION,
    COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS, COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
    COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES,
    COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS,
    COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS,
    COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION,
    COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
    COREWEBVIEW2_PERMISSION_STATE_DEFAULT, COREWEBVIEW2_PERMISSION_STATE_DENY,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, ICoreWebView2, ICoreWebView2_8, ICoreWebView2_13,
    ICoreWebView2_24, ICoreWebView2Controller, ICoreWebView2Deferral, ICoreWebView2Environment10,
    ICoreWebView2NavigationStartingEventArgs, ICoreWebView2NewWindowRequestedEventArgs,
    ICoreWebView2Notification, ICoreWebView2NotificationReceivedEventArgs,
    ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2PermissionRequestedEventArgs3,
    ICoreWebView2Profile4, ICoreWebView2Settings2, ICoreWebView2WebMessageReceivedEventArgs,
    ICoreWebView2WebResourceRequestedEventArgs,
};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    CreateCoreWebView2ControllerCompletedHandler, DocumentTitleChangedEventHandler,
    ExecuteScriptCompletedHandler, IsDocumentPlayingAudioChangedEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, NotificationCloseRequestedEventHandler,
    NotificationReceivedEventHandler, PermissionRequestedEventHandler, ProcessFailedEventHandler,
    SetPermissionStateCompletedHandler, TrySuspendCompletedHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler, WindowCloseRequestedEventHandler, take_pwstr,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegSetValueExW,
};
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow,
    GetClientRect, HWND_TOP, IsWindow, MoveWindow, RegisterClassExW, SW_HIDE, SW_SHOWNA,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow, WM_DESTROY, WM_SIZE,
    WNDCLASSEXW, WS_CHILD, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR};

const WINDOW_CLASS: windows::core::PCWSTR = windows::core::w!("PingilotServiceHost");
const POPUP_WINDOW_CLASS: windows::core::PCWSTR = windows::core::w!("PingilotPopupHost");

thread_local! {
    static POPUPS: RefCell<HashMap<isize, ICoreWebView2Controller>> = RefCell::new(HashMap::new());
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
}

/// Real `WebviewHost`: owns the shared environment and one child window per
/// live service. `services`/`scale_factor` are `Rc<RefCell<_>>` (not plain
/// fields) because `create`'s completion handler inserts into them later,
/// from a callback that outlives the `&mut self` borrow of the `create`
/// call itself — everything still runs on one thread, so `Rc`/`RefCell` is
/// enough; no `Send`/`Sync` is needed for state that's purely internal.
pub struct Host {
    environment: ICoreWebView2Environment10,
    main_hwnd: HWND,
    scale_factor: Rc<RefCell<f64>>,
    next_id: Rc<Cell<u64>>,
    services: Rc<RefCell<HashMap<ServiceId, ServiceEntry>>>,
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
        Ok(Self {
            environment,
            main_hwnd: HWND(main_hwnd as *mut _),
            scale_factor: Rc::new(RefCell::new(scale_factor)),
            next_id: Rc::new(Cell::new(0)),
            services: Rc::new(RefCell::new(HashMap::new())),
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
            environment: self.environment.clone(),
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
                let options = self.environment.CreateCoreWebView2ControllerOptions()?;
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
                self.environment
                    .CreateCoreWebView2ControllerWithOptions(hwnd, &options, &handler)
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
        // SAFETY: see above; `TrySuspend` is async but fire-and-forget is
        // fine here — M1/M4's `ServiceManager` reacts to the result through
        // its own event, not this call's return value (the trait's `bool`
        // return is for `FakeHost`'s synchronous tests).
        unsafe {
            let webview = controller.CoreWebView2().map_err(platform_err)?;
            let suspendable: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3 =
                webview.cast().map_err(platform_err)?;
            let handler = TrySuspendCompletedHandler::create(Box::new(|result, succeeded| {
                if let Err(err) = result {
                    warn!(?err, "WebviewHost: TrySuspend failed");
                } else {
                    tracing::debug!(succeeded, "WebviewHost: TrySuspend completed");
                }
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

        let mut token = 0i64;
        webview.add_PermissionRequested(&permission_handler, &mut token)?;

        let nav_sink = on_event.clone();
        let nav_handler = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
            nav_sink(id, HostEvent::NavigationCompleted);
            Ok(())
        }));
        webview.add_NavigationCompleted(&nav_handler, &mut token)?;

        let fail_sink = on_event.clone();
        let fail_handler = ProcessFailedEventHandler::create(Box::new(move |_, _| {
            fail_sink(
                id,
                HostEvent::ProcessFailed {
                    kind: ProcessFailedKind::RenderProcessExited,
                },
            );
            Ok(())
        }));
        webview.add_ProcessFailed(&fail_handler, &mut token)?;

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
            environment,
            perm_ctx,
            on_event: on_event.clone(),
        });
        webview.add_NewWindowRequested(&new_window_handler, &mut token)?;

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

#[derive(Clone)]
struct NewWindowCtx {
    id: ServiceId,
    service_url: String,
    profile_name: String,
    links: LinkHandling,
    internal_hosts: Vec<String>,
    auth_popup_hosts: Vec<String>,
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
                    NewWindowAction::AuthPopup | NewWindowAction::InAppPopup => {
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
                                    let perm_h =
                                        make_permission_handler(popup_ctx.perm_ctx.clone());
                                    let _ = popup_wv.add_PermissionRequested(&perm_h, &mut tok);

                                    let _ = args_for_cb.SetNewWindow(&popup_wv);
                                    let _ = args_for_cb.SetHandled(true);
                                }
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

/// Registers the process AUMID and writes `HKCU\Software\Classes\AppUserModelId\<app_id>`
/// so Windows Action Center / WinRT toast notifications are delivered instead of dropped.
pub fn register_aumid(app_id: &str, display_name: &str, icon_path: Option<&std::path::Path>) {
    let to_wide_z_bytes = |s: &str| -> Vec<u8> {
        let mut wide: Vec<u16> = s.encode_utf16().collect();
        wide.push(0);
        wide.into_iter().flat_map(u16::to_le_bytes).collect()
    };

    let app_id_h = HSTRING::from(app_id);
    // SAFETY: `app_id_h` is a valid null-terminated UTF-16 string alive across this call.
    if let Err(err) = unsafe { SetCurrentProcessExplicitAppUserModelID(PCWSTR(app_id_h.as_ptr())) }
    {
        warn!(
            ?err,
            "WebviewHost: SetCurrentProcessExplicitAppUserModelID failed"
        );
    }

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
