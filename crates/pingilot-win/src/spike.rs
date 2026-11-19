//! M0 platform spike: prove the risky WebView2 pieces directly, before any
//! of this becomes the real `WebviewHost` (M1). See `docs/plans/M0.md` and
//! the decision this settles in `docs/decisions/0001-profiles.md`.
//!
//! wry 0.55 (what Tauri 2.11 resolves) has no `with_profile_name` API, so
//! this module creates service webviews directly against the shared
//! `ICoreWebView2Environment` with `webview2-com`, bypassing wry only for
//! these probe webviews. The sidebar keeps using Tauri's normal path, and
//! [`run`] is the only thing the app crate calls: every Win32/COM type stays
//! in this crate, per `CLAUDE.md`.
//!
//! Everything here runs on the main UI thread, started from `app.setup()`.
//! WebView2's async completion handlers are dispatched through the window
//! message pump, so the calls below are fire-and-forget: they queue work
//! that resumes once Tauri's event loop starts pumping messages.

use std::cell::RefCell;

use tracing::{info, warn};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
    COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
    COREWEBVIEW2_PERMISSION_STATE_DEFAULT, COREWEBVIEW2_PROCESS_KIND_BROWSER, ICoreWebView2_2,
    ICoreWebView2_3, ICoreWebView2_19, ICoreWebView2_24, ICoreWebView2Controller,
    ICoreWebView2Environment8, ICoreWebView2Environment10,
    ICoreWebView2PermissionRequestedEventArgs,
};
use webview2_com::{
    CreateCoreWebView2ControllerCompletedHandler, ExecuteScriptCompletedHandler,
    NavigationCompletedEventHandler, NotificationReceivedEventHandler,
    PermissionRequestedEventHandler, TrySuspendCompletedHandler,
};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, RegisterClassExW, WNDCLASSEXW,
    WS_CHILD, WS_EX_NOACTIVATE, WS_VISIBLE,
};
use windows::core::{HSTRING, Interface};

const WINDOW_CLASS: windows::core::PCWSTR = windows::core::w!("PingilotServiceHostSpike");

/// Local test server started separately with `cargo xtask serve-test-pages`.
const NOTIFY_TEST_URL: &str = "http://127.0.0.1:4731/notify.html";

thread_local! {
    /// Dropping an `ICoreWebView2Controller` closes its webview. Everything
    /// here runs on the single UI thread, so a thread-local is enough to
    /// keep the probe controllers alive for the rest of the process.
    static KEEP_ALIVE: RefCell<Vec<ICoreWebView2Controller>> = const { RefCell::new(Vec::new()) };
}

fn keep_alive(controller: ICoreWebView2Controller) {
    KEEP_ALIVE.with(|controllers| controllers.borrow_mut().push(controller));
}

/// Entry point called once from `app.rs` after the sidebar webview exists.
/// `main_hwnd` is the main window's `HWND` carried as raw bits (so the
/// caller never has to name a Win32 type); `sidebar_controller` is the
/// sidebar's own `ICoreWebView2Controller`, used only to reach the shared
/// environment.
pub fn run(
    main_hwnd: isize,
    rail_width: i32,
    client_width: i32,
    client_height: i32,
    sidebar_controller: ICoreWebView2Controller,
) {
    let main_hwnd = HWND(main_hwnd as *mut _);
    let environment = match environment_from_controller(&sidebar_controller) {
        Ok(environment) => environment,
        Err(err) => {
            warn!(
                ?err,
                "M0 spike: could not reach the shared WebView2 environment"
            );
            return;
        }
    };

    let bounds = RECT {
        left: rail_width,
        top: 0,
        right: client_width.max(rail_width + 1),
        bottom: client_height.max(1),
    };
    let hidden_bounds = RECT {
        left: 0,
        top: 0,
        right: 1,
        bottom: 1,
    };

    let log_env = environment.clone();
    if let Err(err) = spawn_profile_webview(
        &environment,
        ServiceSpec {
            parent: main_hwnd,
            profile_name: "svc-whatsapp",
            url: "https://web.whatsapp.com/",
            bounds,
            visible: true,
        },
        |controller| {
            probe_ipc_lockout(&controller);
            keep_alive(controller);
        },
        |_controller| {},
    ) {
        warn!(
            ?err,
            "M0 spike: failed to create the WhatsApp probe webview"
        );
    }

    if let Err(err) = spawn_profile_webview(
        &environment,
        ServiceSpec {
            parent: main_hwnd,
            profile_name: "svc-gmail",
            url: "https://mail.google.com/",
            bounds,
            visible: false,
        },
        move |controller| {
            probe_ipc_lockout(&controller);
            log_process_table(&log_env);
            keep_alive(controller);
        },
        |_controller| {},
    ) {
        warn!(?err, "M0 spike: failed to create the Gmail probe webview");
    }

    // Hidden: proves raw access (TrySuspend/SetMemoryUsageTargetLevel) on a
    // genuinely idle, hidden webview. The static test page has no polling
    // scripts, unlike a busy real service (see docs/decisions/0001-profiles.md).
    if let Err(err) = spawn_profile_webview(
        &environment,
        ServiceSpec {
            parent: main_hwnd,
            profile_name: "svc-test-notify-hidden",
            url: NOTIFY_TEST_URL,
            bounds: hidden_bounds,
            visible: false,
        },
        keep_alive,
        |controller| probe_raw_access(&controller),
    ) {
        warn!(
            ?err,
            "M0 spike: failed to create the hidden test-page probe webview (is `cargo xtask serve-test-pages` running?)"
        );
    }

    // Visible: proves native NotificationReceived. WebView2 does not raise
    // it for a hidden (IsVisible=false) webview — confirmed by trying this
    // same probe hidden first (see docs/decisions/0001-profiles.md); that's
    // a real finding for M3, not a spike quirk.
    if let Err(err) = spawn_profile_webview(
        &environment,
        ServiceSpec {
            parent: main_hwnd,
            profile_name: "svc-test-notify-visible",
            url: NOTIFY_TEST_URL,
            bounds: hidden_bounds,
            visible: true,
        },
        |controller| {
            probe_notifications(&controller);
            keep_alive(controller);
        },
        |_controller| {},
    ) {
        warn!(
            ?err,
            "M0 spike: failed to create the visible test-page probe webview (is `cargo xtask serve-test-pages` running?)"
        );
    }
}

#[derive(Debug, thiserror::Error)]
enum SpikeError {
    #[error(transparent)]
    Windows(#[from] windows::core::Error),
}

type Result<T> = std::result::Result<T, SpikeError>;

fn ensure_window_class_registered() {
    use std::sync::Once;
    static REGISTERED: Once = Once::new();
    REGISTERED.call_once(|| {
        // SAFETY: `wnd_proc` matches `WNDPROC`'s ABI and only forwards to
        // `DefWindowProcW`; the class struct is fully initialized before the
        // call, and `GetModuleHandleW(None)` returns this process's module.
        unsafe {
            let Ok(hinstance) = GetModuleHandleW(None) else {
                warn!("M0 spike: GetModuleHandleW failed, service webviews will not show");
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
                    "M0 spike: RegisterClassExW failed"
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

fn create_child_window(parent: HWND, bounds: RECT) -> Result<HWND> {
    ensure_window_class_registered();
    // SAFETY: `WINDOW_CLASS` names a class registered above on this same
    // thread; `parent` is the live main window handle passed in by the
    // caller, which outlives this child window.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE,
            WINDOW_CLASS,
            windows::core::w!(""),
            WS_CHILD | WS_VISIBLE,
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            Some(parent),
            None,
            None,
            None,
        )?
    };
    Ok(hwnd)
}

/// Pulls the one shared `ICoreWebView2Environment` out of an existing
/// controller (the sidebar's), cast up to the version that can create
/// profile-named controllers (`CreateCoreWebView2ControllerOptions`).
fn environment_from_controller(
    controller: &ICoreWebView2Controller,
) -> Result<ICoreWebView2Environment10> {
    // SAFETY: `controller` is a live COM object owned by Tauri's sidebar
    // webview for as long as the app runs; these are plain COM calls
    // (`CoreWebView2`/`Environment`/QueryInterface casts), no raw pointers
    // of our own.
    unsafe {
        let webview = controller.CoreWebView2()?;
        let environment = webview.cast::<ICoreWebView2_2>()?.Environment()?;
        Ok(environment.cast::<ICoreWebView2Environment10>()?)
    }
}

/// Everything `spawn_profile_webview` needs about one probe webview, bundled
/// so the function itself stays under clippy's argument-count limit.
struct ServiceSpec {
    parent: HWND,
    profile_name: &'static str,
    url: &'static str,
    bounds: RECT,
    visible: bool,
}

/// Creates one service webview directly in `environment`, under its own
/// named WebView2 profile, as a child of `spec.parent`. Fire-and-forget: the
/// controller, once ready, is positioned, navigated, and probed from
/// `on_ready` (fires as soon as the controller exists, receives it so the
/// caller can keep it alive) and `post_navigation` (fires once the page has
/// actually finished loading, for probes like `TrySuspend` that need the
/// page idle rather than mid-navigation).
fn spawn_profile_webview(
    environment: &ICoreWebView2Environment10,
    spec: ServiceSpec,
    on_ready: impl FnOnce(ICoreWebView2Controller) + 'static,
    post_navigation: impl FnOnce(ICoreWebView2Controller) + 'static,
) -> Result<()> {
    let ServiceSpec {
        parent,
        profile_name,
        url,
        bounds,
        visible,
    } = spec;
    let hwnd = create_child_window(parent, bounds)?;

    // SAFETY: `environment` outlives this call (kept alive by the sidebar's
    // own controller for the app's lifetime); `options` and `handler` are
    // COM objects the WebView2 runtime calls back into on this same UI
    // thread once the controller is ready.
    unsafe {
        let options = environment.CreateCoreWebView2ControllerOptions()?;
        options.SetProfileName(&HSTRING::from(profile_name))?;

        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |result, controller| {
                result?;
                let Some(controller) = controller else {
                    warn!(
                        profile_name,
                        "M0 spike: controller completed with no controller"
                    );
                    return Ok(());
                };
                if let Err(err) = finish_setup(&controller, url, bounds, visible, post_navigation) {
                    warn!(profile_name, ?err, "M0 spike: post-create setup failed");
                }
                on_ready(controller);
                Ok(())
            },
        ));
        environment.CreateCoreWebView2ControllerWithOptions(hwnd, &options, &handler)?;
    }
    Ok(())
}

fn finish_setup(
    controller: &ICoreWebView2Controller,
    url: &'static str,
    bounds: RECT,
    visible: bool,
    post_navigation: impl FnOnce(ICoreWebView2Controller) + 'static,
) -> Result<()> {
    // Grant only Notifications, and only to this exact service's own origin,
    // for this spike; everything else (camera, mic, geolocation, ...) is
    // left at Default so WebView2's normal UI handles it. These webviews
    // run real sessions (Gmail, WhatsApp), so a fail-open "allow everything"
    // handler would silently hand out camera/mic/location to them. The real
    // per-service prefs/prompts/"Remember" rules land in M3.
    let permission_handler = PermissionRequestedEventHandler::create(Box::new(
        move |_sender, args: Option<ICoreWebView2PermissionRequestedEventArgs>| {
            if let Some(args) = args {
                // SAFETY: `args` is the live event-args COM object handed to
                // us for the duration of this call; `kind`/`uri` are plain
                // out-params it fills synchronously, `SetState` a setter.
                unsafe {
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;
                    args.PermissionKind(&mut kind)?;
                    let mut uri = windows::core::PWSTR::null();
                    args.Uri(&mut uri)?;
                    let origin = uri.to_string().unwrap_or_default();
                    // `Uri()` is the request's origin, e.g.
                    // "http://127.0.0.1:4731/", shorter than `url`'s full
                    // path: check the known full address starts with it,
                    // not the other way around.
                    if kind == COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS
                        && !origin.is_empty()
                        && url.starts_with(&origin)
                    {
                        args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?;
                        info!(url, "M0 spike: PermissionRequested(Notifications), granted");
                    } else {
                        args.SetState(COREWEBVIEW2_PERMISSION_STATE_DEFAULT)?;
                        info!(
                            url,
                            kind = kind.0,
                            origin,
                            "M0 spike: PermissionRequested, left at Default (not this probe's own Notifications request)"
                        );
                    }
                }
            }
            Ok(())
        },
    ));

    // SAFETY: `controller` was just handed to us by WebView2's own
    // completion handler, so it is live; these are ordinary property
    // setters, event registration and a navigate call, all on the UI thread.
    unsafe {
        controller.SetBounds(bounds)?;
        controller.SetIsVisible(visible)?;
        let webview = controller.CoreWebView2()?;
        let mut token = 0i64;
        webview.add_PermissionRequested(&permission_handler, &mut token)?;

        let controller_for_nav = controller.clone();
        let mut post_navigation = Some(post_navigation);
        let nav_handler = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
            info!(url, "M0 spike: NavigationCompleted");
            if let Some(callback) = post_navigation.take() {
                callback(controller_for_nav.clone());
            }
            Ok(())
        }));
        webview.add_NavigationCompleted(&nav_handler, &mut token)?;

        webview.Navigate(&HSTRING::from(url))?;
    }
    Ok(())
}

/// Logs the WebView2 process table so the M0 "one shared browser process"
/// acceptance box can be read straight out of the console: count the
/// `Browser`-kind rows (should be exactly one across every profile).
fn log_process_table(environment: &ICoreWebView2Environment10) {
    let environment8: std::result::Result<ICoreWebView2Environment8, _> = environment.cast();
    let Ok(environment8) = environment8 else {
        warn!("M0 spike: ICoreWebView2Environment8 unavailable, skipping process table");
        return;
    };
    // SAFETY: `environment` is the shared environment kept alive by the
    // sidebar's controller; `GetProcessInfos` is a synchronous, read-only
    // COM call.
    let infos = unsafe { environment8.GetProcessInfos() };
    let Ok(infos) = infos else {
        warn!("M0 spike: GetProcessInfos failed");
        return;
    };
    // SAFETY: `infos` was just returned above and is a plain read-only
    // collection; `Count`/`GetValueAtIndex`/`ProcessId`/`Kind` never retain
    // pointers past the call.
    unsafe {
        let mut count = 0u32;
        if infos.Count(&mut count).is_err() {
            return;
        }
        let mut browser_processes = 0u32;
        for index in 0..count {
            let Ok(info) = infos.GetValueAtIndex(index) else {
                continue;
            };
            let mut pid = 0i32;
            let mut kind = COREWEBVIEW2_PROCESS_KIND_BROWSER;
            let _ = info.ProcessId(&mut pid);
            let _ = info.Kind(&mut kind);
            if kind == COREWEBVIEW2_PROCESS_KIND_BROWSER {
                browser_processes += 1;
            }
            info!(pid, kind = kind.0, "M0 spike: webview2 process");
        }
        info!(
            browser_processes,
            total_processes = count,
            "M0 spike: process table (expect browser_processes == 1 across all profiles)"
        );
    }
}

/// Raw-access proof for the hidden service: drop its memory target to Low
/// and try to suspend it, logging both results per the M0 acceptance boxes.
fn probe_raw_access(controller: &ICoreWebView2Controller) {
    // SAFETY: `controller` is kept alive by the caller for the app's
    // lifetime; these are ordinary COM calls on the UI thread.
    let webview = unsafe { controller.CoreWebView2() };
    let Ok(webview) = webview else {
        warn!("M0 spike: no ICoreWebView2 for raw-access probe");
        return;
    };

    let memory: std::result::Result<ICoreWebView2_19, _> = webview.cast();
    match memory {
        Ok(memory) => {
            // SAFETY: see above; `SetMemoryUsageTargetLevel` is a plain
            // property setter.
            let result = unsafe {
                memory.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW)
            };
            info!(
                ok = result.is_ok(),
                "M0 spike: SetMemoryUsageTargetLevel(Low)"
            );
        }
        Err(err) => warn!(?err, "M0 spike: ICoreWebView2_19 unavailable"),
    }

    let suspendable: std::result::Result<ICoreWebView2_3, _> = webview.cast();
    match suspendable {
        Ok(suspendable) => {
            let handler = TrySuspendCompletedHandler::create(Box::new(|result, succeeded| {
                match result {
                    Ok(()) => info!(succeeded, "M0 spike: TrySuspend completed"),
                    Err(err) => warn!(?err, "M0 spike: TrySuspend failed"),
                }
                Ok(())
            }));
            // SAFETY: see above; the handler runs later on this same UI
            // thread once WebView2 finishes suspending.
            if let Err(err) = unsafe { suspendable.TrySuspend(&handler) } {
                warn!(?err, "M0 spike: TrySuspend call failed");
            }
        }
        Err(err) => warn!(?err, "M0 spike: ICoreWebView2_3 unavailable"),
    }
}

/// Runs the `window.__TAURI_INTERNALS__.invoke(...)` lockout check from
/// `docs/SPEC.md` "Injection layer and bridge" on a service controller: this
/// webview was never given the sidebar's Tauri IPC capability, so the
/// global must be absent.
fn probe_ipc_lockout(controller: &ICoreWebView2Controller) {
    // SAFETY: `controller` is kept alive by the caller; `ExecuteScript` runs
    // the given script in the page and reports the JSON-encoded result
    // through the handler, later, on this same UI thread.
    let webview = unsafe { controller.CoreWebView2() };
    let Ok(webview) = webview else {
        warn!("M0 spike: no ICoreWebView2 for IPC-lockout probe");
        return;
    };
    let handler = ExecuteScriptCompletedHandler::create(Box::new(|result, json| {
        match result {
            Ok(()) => {
                if json.trim() == "\"undefined\"" {
                    info!(
                        "M0 spike: IPC lockout confirmed, window.__TAURI_INTERNALS__ is undefined"
                    );
                } else {
                    warn!(
                        json,
                        "M0 spike: IPC lockout FAILED, __TAURI_INTERNALS__ is reachable"
                    );
                }
            }
            Err(err) => warn!(?err, "M0 spike: IPC-lockout probe script failed"),
        }
        Ok(())
    }));
    // SAFETY: see above.
    if let Err(err) = unsafe {
        webview.ExecuteScript(
            &HSTRING::from("typeof window.__TAURI_INTERNALS__"),
            &handler,
        )
    } {
        warn!(?err, "M0 spike: ExecuteScript call failed");
    }
}

/// Registers the native `NotificationReceived` pipeline on a probe webview,
/// then requests permission and fires `new Notification(...)` once
/// navigation completes, proving the event reaches Rust without any JS
/// fallback.
fn probe_notifications(controller: &ICoreWebView2Controller) {
    // SAFETY: `controller` is kept alive by the caller; event registration
    // and the later `ExecuteScript` call are both on the UI thread.
    let webview = unsafe { controller.CoreWebView2() };
    let Ok(webview) = webview else {
        warn!("M0 spike: no ICoreWebView2 for notification probe");
        return;
    };
    let notifications: std::result::Result<ICoreWebView2_24, _> = webview.cast();
    let Ok(notifications) = notifications else {
        warn!("M0 spike: ICoreWebView2_24 unavailable, no native NotificationReceived");
        return;
    };
    let received_handler = NotificationReceivedEventHandler::create(Box::new(|_, _| {
        info!("M0 spike: NotificationReceived fired");
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: see above.
    if let Err(err) =
        unsafe { notifications.add_NotificationReceived(&received_handler, &mut token) }
    {
        warn!(?err, "M0 spike: add_NotificationReceived failed");
        return;
    }

    let fire_handler = NavigationCompletedEventHandler::create(Box::new(move |sender, _| {
        if let Some(webview) = sender {
            let script = ExecuteScriptCompletedHandler::create(Box::new(|result, json| {
                match result {
                    Ok(()) => info!(json, "M0 spike: fire script settled"),
                    Err(err) => warn!(?err, "M0 spike: fire script failed"),
                }
                Ok(())
            }));
            // A bare `new Notification()` silently no-ops while permission
            // is still "default" (modern Chromium removed the implicit
            // prompt from the constructor), so request it first; our
            // PermissionRequested handler grants it synchronously, before
            // `requestPermission()` returns. `ExecuteScript` (unlike
            // `ExecuteScriptWithResult`) does not await a returned promise,
            // so this polls `Notification.permission` (cached in a local so
            // one read backs both the check and the message: the native
            // grant can land a tick after `requestPermission()` returns)
            // rather than depending on the request's own `.then()`.
            const FIRE_SCRIPT: &str = "(function attempt(retriesLeft) { \
                Notification.requestPermission(); \
                var state = Notification.permission; \
                if (state !== 'granted') { \
                    if (retriesLeft > 0) { \
                        setTimeout(function () { attempt(retriesLeft - 1); }, 50); \
                    } \
                    return 'not granted yet: ' + state; \
                } \
                try { \
                    new Notification('Pingilot M0 spike', { body: 'probe' }); \
                    return 'created'; \
                } catch (e) { \
                    return 'threw: ' + e; \
                } \
            })(5)";
            // SAFETY: `webview` is the event's own sender, live for the
            // duration of this callback.
            let _ = unsafe { webview.ExecuteScript(&HSTRING::from(FIRE_SCRIPT), &script) };
        }
        Ok(())
    }));
    let mut nav_token = 0i64;
    // SAFETY: see above.
    if let Err(err) = unsafe { webview.add_NavigationCompleted(&fire_handler, &mut nav_token) } {
        warn!(
            ?err,
            "M0 spike: add_NavigationCompleted (notify probe) failed"
        );
    }
}
