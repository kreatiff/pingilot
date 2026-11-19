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

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use pingilot_core::ServiceId;
use pingilot_core::host::{HostError, HostEvent, HostEventSink, Rect, WebviewHost, WebviewSpec};
use tracing::warn;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION,
    COREWEBVIEW2_PERMISSION_STATE_ALLOW, COREWEBVIEW2_PERMISSION_STATE_DEFAULT,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, ICoreWebView2, ICoreWebView2Controller,
    ICoreWebView2Environment10, ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2Settings2,
    ICoreWebView2WebMessageReceivedEventArgs, ICoreWebView2WebResourceRequestedEventArgs,
};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    CreateCoreWebView2ControllerCompletedHandler, DocumentTitleChangedEventHandler,
    ExecuteScriptCompletedHandler, NavigationCompletedEventHandler,
    PermissionRequestedEventHandler, ProcessFailedEventHandler, TrySuspendCompletedHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler, take_pwstr,
};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_TOP, MoveWindow,
    RegisterClassExW, SW_HIDE, SW_SHOWNA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    ShowWindow, WNDCLASSEXW, WS_CHILD, WS_EX_NOACTIVATE, WS_VISIBLE,
};
use windows::core::{HSTRING, Interface, PCWSTR};

const WINDOW_CLASS: windows::core::PCWSTR = windows::core::w!("PingilotServiceHost");

fn platform_err(err: windows::core::Error) -> HostError {
    HostError::Platform(err.message())
}

struct ServiceEntry {
    hwnd: HWND,
    bounds: Rect,
    visible: bool,
    memory_low: bool,
    controller: Option<ICoreWebView2Controller>,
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

        // Register the entry before async controller creation completes so
        // intervening `set_bounds`, `set_visible`, `set_memory_low`, or
        // `close` calls update it rather than failing with `NotFound`.
        self.services.borrow_mut().insert(
            id,
            ServiceEntry {
                hwnd,
                bounds: spec.bounds,
                visible: spec.visible,
                memory_low: false,
                controller: None,
            },
        );

        let services = self.services.clone();
        let scale_factor_rc = self.scale_factor.clone();
        let params = NewController {
            id,
            url: spec.url.clone(),
            zoom: spec.zoom,
            user_agent: spec.user_agent.clone(),
            init_scripts: spec.init_scripts.clone().into(),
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
        // SAFETY: `entry.controller`/`entry.hwnd` are this service's own,
        // not shared; closing the controller before destroying its parent
        // window matches WebView2's documented teardown order.
        unsafe {
            if let Some(controller) = entry.controller {
                let _ = controller.Close();
            }
            let _ = DestroyWindow(entry.hwnd);
        }
        Ok(())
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
    zoom: f64,
    user_agent: Option<String>,
    init_scripts: VecDeque<String>,
}

struct ControllerState {
    bounds: Rect,
    visible: bool,
    memory_low: bool,
    scale: f64,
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
        zoom,
        user_agent,
        init_scripts,
    } = params;

    // Grant only Notifications, and only to this service's own origin;
    // everything else is left at Default (SPEC "Permissions..." — full
    // per-service prompts/"Remember" land in M3). Fixed in the M0 security
    // review after an earlier draft granted every kind. Built outside the
    // `unsafe` block below so its own inner `unsafe` (for the COM calls on
    // `args`) isn't flagged as redundantly nested under it.
    //
    // Compares *parsed* origins (scheme + host + port), not strings: an
    // earlier version checked `service_url.starts_with(requester_origin)`,
    // which a requester origin that happens to be a textual prefix of the
    // service's URL (not actually the same origin) could satisfy — a
    // security review on the M0 spike this carried forward from flagged
    // exactly that pattern.
    let service_origin = url::Url::parse(&url).map(|u| u.origin());
    let permission_handler = PermissionRequestedEventHandler::create(Box::new(
        move |_sender, args: Option<ICoreWebView2PermissionRequestedEventArgs>| {
            if let Some(args) = args {
                // SAFETY: `args` is the live event-args COM object handed
                // to us for the duration of this call.
                unsafe {
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
                    args.PermissionKind(&mut kind)?;
                    let mut uri = windows::core::PWSTR::null();
                    args.Uri(&mut uri)?;
                    let requester_origin = uri
                        .to_string()
                        .ok()
                        .and_then(|s| url::Url::parse(&s).ok())
                        .map(|u| u.origin());
                    let same_origin = matches!(
                        (&service_origin, &requester_origin),
                        (Ok(a), Some(b)) if a == b
                    );
                    if kind == COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS && same_origin {
                        args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?;
                    } else {
                        args.SetState(COREWEBVIEW2_PERMISSION_STATE_DEFAULT)?;
                    }
                }
            }
            Ok(())
        },
    ));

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
            fail_sink(id, HostEvent::ProcessFailed);
            Ok(())
        }));
        webview.add_ProcessFailed(&fail_handler, &mut token)?;

        let msg_handler = make_msg_handler(id, on_event.clone());
        webview.add_WebMessageReceived(&msg_handler, &mut token)?;

        let title_handler = make_title_handler(id, on_event.clone());
        webview.add_DocumentTitleChanged(&title_handler, &mut token)?;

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
