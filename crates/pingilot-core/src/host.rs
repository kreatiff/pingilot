//! The seam between service logic and real webviews.
//!
//! SPEC: "Conventions and testing". `pingilot-win` implements [`WebviewHost`]
//! on WebView2; tests use [`FakeHost`].

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::ServiceId;
use crate::config::{Decision, LinkHandling, PermissionKind, Theme};
use crate::shortcuts::Shortcut;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessFailedKind {
    RenderProcessExited,
    RenderProcessUnresponsive,
    BrowserProcessExited,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalHostEvent {
    PowerResume,
    BrowserProcessExited,
    /// A shortcut from `shortcuts::from_key` was pressed while focus was in any
    /// webview (a service page or the sidebar). The host has already hidden the
    /// key from the page.
    Shortcut(Shortcut),
}

pub type GlobalEventSink = Rc<dyn Fn(GlobalHostEvent)>;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProcessMemorySnapshot {
    pub total_bytes: u64,
    pub per_service_bytes: BTreeMap<ServiceId, u64>,
}

/// Pushed from the host back to whoever created a webview: things WebView2
/// itself decides (a navigation finished, a renderer died, a notification
/// or permission arrived), not something the manager asked for. Delivered on
/// the UI thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    NavigationCompleted,
    SuspendCompleted {
        succeeded: bool,
    },
    ProcessFailed {
        kind: ProcessFailedKind,
    },
    FullScreenChanged {
        fullscreen: bool,
    },
    ScriptResult {
        token: u64,
        result: Result<String, String>,
    },
    WebMessageReceived {
        message: String,
    },
    DocumentTitleChanged {
        title: String,
    },
    NotificationReceived {
        notification_id: u64,
        title: String,
        body: String,
        tag: Option<String>,
        silent: bool,
    },
    NotificationCloseRequested {
        notification_id: u64,
    },
    /// `Ctrl+\` was pressed inside one of the service's sign-in popup windows.
    PopupFillRequested,
    PermissionRequested {
        request_id: u64,
        kind: PermissionKind,
        origin: String,
    },
    NewWindowRequested {
        target_url: String,
    },
    ExternalNavigationRequested {
        uri: String,
    },
    AudibleChanged {
        audible: bool,
    },
    /// A sign-in popup navigated to the service's own host and was closed by
    /// the host; the manager loads `url` in the service webview.
    AuthPopupLanded {
        url: String,
    },
}

/// `create`'s event callback. `Rc`, not `Arc`, and deliberately not `Send`:
/// every WebView2 COM call lives on one UI thread only (SPEC "Threading
/// rules"), and a real sink typically closes over COM state that isn't
/// `Send` either, so requiring it here would just force a wrapper that
/// panics if ever actually sent across threads instead of catching the
/// mistake at compile time.
pub type HostEventSink = Rc<dyn Fn(ServiceId, HostEvent)>;

/// Logical (DPI-independent) rectangle in the main window's client area.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Everything needed to create one service webview.
#[derive(Debug, Clone, PartialEq)]
pub struct WebviewSpec {
    pub url: String,
    /// WebView2 profile name, e.g. `svc-<uuid>` (see `ServiceConfig::profile_name`).
    pub profile_name: String,
    pub user_agent: Option<String>,
    /// Scripts added with `AddScriptToExecuteOnDocumentCreated`, in order (main frame only).
    pub init_scripts: Vec<String>,
    pub zoom: f64,
    pub visible: bool,
    pub bounds: Rect,
    pub notifications_enabled: bool,
    pub permissions: BTreeMap<PermissionKind, Decision>,
    pub links: LinkHandling,
    pub internal_hosts: Vec<String>,
    pub auth_popup_hosts: Vec<String>,
    /// See `PingilotExt::auth_popup_returns_to_service`.
    pub auth_popup_returns_to_service: bool,
    /// Preferred colour scheme for the page (`prefers-color-scheme`).
    pub theme: Theme,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HostError {
    #[error("no webview for this service")]
    NotFound,
    #[error("webview call failed: {0}")]
    Platform(String),
}

pub trait WebviewHost {
    fn create(
        &mut self,
        id: ServiceId,
        spec: &WebviewSpec,
        on_event: HostEventSink,
    ) -> Result<(), HostError>;
    fn set_visible(&mut self, id: ServiceId, visible: bool) -> Result<(), HostError>;
    fn set_bounds(&mut self, id: ServiceId, rect: Rect) -> Result<(), HostError>;
    fn set_memory_low(&mut self, id: ServiceId, low: bool) -> Result<(), HostError>;
    /// Returns whether the webview actually suspended.
    fn try_suspend(&mut self, id: ServiceId) -> Result<bool, HostError>;
    fn resume(&mut self, id: ServiceId) -> Result<(), HostError>;
    fn reload(&mut self, id: ServiceId) -> Result<(), HostError>;
    /// Reload bypassing the cache (`Ctrl+Shift+R`).
    fn hard_reload(&mut self, _id: ServiceId) -> Result<(), HostError> {
        Ok(())
    }
    /// `Alt+Left` / `Alt+Right`. A no-op when there is no history to walk.
    fn go_history(&mut self, _id: ServiceId, _forward: bool) -> Result<(), HostError> {
        Ok(())
    }
    /// Apply a zoom factor (1.0 = 100%) to a live webview.
    fn set_zoom(&mut self, _id: ServiceId, _zoom: f64) -> Result<(), HostError> {
        Ok(())
    }
    /// DevTools for one service (debug builds only; the caller checks).
    fn open_devtools(&mut self, _id: ServiceId) -> Result<(), HostError> {
        Ok(())
    }
    /// Set `prefers-color-scheme` for a live service (its profile).
    fn set_color_scheme(&mut self, _id: ServiceId, _theme: Theme) -> Result<(), HostError> {
        Ok(())
    }
    /// Navigate the service's main webview to `url`.
    fn navigate(&mut self, _id: ServiceId, _url: &str) -> Result<(), HostError> {
        Ok(())
    }
    /// The address the service's top-level page is on right now (`ICoreWebView2::Source`), read
    /// from the browser, never from anything the page says. `None` when there is no live page.
    fn current_url(&self, _id: ServiceId) -> Option<String> {
        None
    }
    /// Address of the service's newest open popup window (a sign-in popup), from the browser.
    fn popup_url(&self, _id: ServiceId) -> Option<String> {
        None
    }
    /// Run a script in the service's newest popup window.
    fn execute_popup_script(&mut self, _id: ServiceId, _js: &str) -> Result<(), HostError> {
        Err(HostError::NotFound)
    }
    /// Show a short status in the popup's title bar (`None` restores it).
    fn set_popup_status(&mut self, _id: ServiceId, _status: Option<&str>) {}
    fn execute_script(&mut self, id: ServiceId, js: &str) -> Result<(), HostError>;
    fn close(&mut self, id: ServiceId) -> Result<(), HostError>;
    fn resolve_permission(
        &mut self,
        _id: ServiceId,
        _request_id: u64,
        _allow: bool,
    ) -> Result<(), HostError> {
        Ok(())
    }
    fn set_permission_decision(
        &mut self,
        _id: ServiceId,
        _kind: PermissionKind,
        _decision: Option<Decision>,
    ) -> Result<(), HostError> {
        Ok(())
    }
    fn set_notifications_enabled(
        &mut self,
        _id: ServiceId,
        _enabled: bool,
    ) -> Result<(), HostError> {
        Ok(())
    }
    fn report_notification_shown(
        &mut self,
        _id: ServiceId,
        _notification_id: u64,
    ) -> Result<(), HostError> {
        Ok(())
    }
    fn report_notification_clicked(
        &mut self,
        _id: ServiceId,
        _notification_id: u64,
    ) -> Result<(), HostError> {
        Ok(())
    }
    fn report_notification_closed(
        &mut self,
        _id: ServiceId,
        _notification_id: u64,
    ) -> Result<(), HostError> {
        Ok(())
    }
    fn eval_script(&mut self, _id: ServiceId, _js: &str) -> Result<u64, HostError> {
        Err(HostError::Platform("eval_script not supported".into()))
    }
    fn memory_snapshot(&self) -> Result<ProcessMemorySnapshot, HostError> {
        Ok(ProcessMemorySnapshot::default())
    }
    fn is_on_battery(&self) -> bool {
        false
    }
    fn recreate_environment(&mut self) -> Result<(), HostError> {
        Ok(())
    }
    fn set_global_event_sink(&mut self, _on_event: GlobalEventSink) {}
}

#[cfg(any(test, feature = "fake-host"))]
pub use fake::{FakeHost, HostCall};

#[cfg(any(test, feature = "fake-host"))]
mod fake {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    pub enum HostCall {
        Create(ServiceId, WebviewSpec),
        SetVisible(ServiceId, bool),
        SetBounds(ServiceId, Rect),
        SetMemoryLow(ServiceId, bool),
        TrySuspend(ServiceId),
        Resume(ServiceId),
        Reload(ServiceId),
        ExecuteScript(ServiceId, String),
        Close(ServiceId),
        ResolvePermission(ServiceId, u64, bool),
        SetPermissionDecision(ServiceId, PermissionKind, Option<Decision>),
        SetNotificationsEnabled(ServiceId, bool),
        ReportNotificationShown(ServiceId, u64),
        ReportNotificationClicked(ServiceId, u64),
        ReportNotificationClosed(ServiceId, u64),
        EvalScript(ServiceId, String, u64),
        RecreateEnvironment,
        HardReload(ServiceId),
        History(ServiceId, bool),
        SetZoom(ServiceId, f64),
        OpenDevTools(ServiceId),
        Navigate(ServiceId, String),
        ExecutePopupScript(ServiceId, String),
        SetPopupStatus(ServiceId, Option<String>),
        SetColorScheme(ServiceId, Theme),
    }

    /// Records every call. `suspend_succeeds` controls what `try_suspend` returns.
    pub struct FakeHost {
        pub calls: Vec<HostCall>,
        pub live: BTreeSet<ServiceId>,
        pub suspend_succeeds: bool,
        pub on_battery: bool,
        pub memory_snapshot: ProcessMemorySnapshot,
        pub recreate_succeeds: bool,
        /// What `current_url` answers, per service (tests set it).
        pub urls: BTreeMap<ServiceId, String>,
        /// What `popup_url` answers, per service.
        pub popup_urls: BTreeMap<ServiceId, String>,
        next_script_token: u64,
        sinks: BTreeMap<ServiceId, HostEventSink>,
        global_sink: Option<GlobalEventSink>,
    }

    impl std::fmt::Debug for FakeHost {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("FakeHost")
                .field("calls", &self.calls)
                .field("live", &self.live)
                .field("suspend_succeeds", &self.suspend_succeeds)
                .field("on_battery", &self.on_battery)
                .field("memory_snapshot", &self.memory_snapshot)
                .field("recreate_succeeds", &self.recreate_succeeds)
                .field("next_script_token", &self.next_script_token)
                .finish()
        }
    }

    impl Default for FakeHost {
        fn default() -> Self {
            Self {
                calls: Vec::new(),
                live: BTreeSet::new(),
                suspend_succeeds: true,
                on_battery: false,
                memory_snapshot: ProcessMemorySnapshot::default(),
                recreate_succeeds: true,
                urls: BTreeMap::new(),
                popup_urls: BTreeMap::new(),
                next_script_token: 1,
                sinks: BTreeMap::new(),
                global_sink: None,
            }
        }
    }

    impl FakeHost {
        fn require(&self, id: ServiceId) -> Result<(), HostError> {
            if self.live.contains(&id) {
                Ok(())
            } else {
                Err(HostError::NotFound)
            }
        }

        /// Test helper: simulate WebView2 calling the event sink registered
        /// at `create` time, the way a real `NavigationCompleted` or
        /// `ProcessFailed` callback would.
        pub fn fire(&self, id: ServiceId, event: HostEvent) {
            if let Some(sink) = self.sinks.get(&id) {
                sink(id, event);
            }
        }

        /// Test helper: simulate a host-wide event such as `PowerResume` or
        /// `BrowserProcessExited`.
        pub fn fire_global(&self, event: GlobalHostEvent) {
            if let Some(sink) = &self.global_sink {
                sink(event);
            }
        }
    }

    impl WebviewHost for FakeHost {
        fn create(
            &mut self,
            id: ServiceId,
            spec: &WebviewSpec,
            on_event: HostEventSink,
        ) -> Result<(), HostError> {
            self.calls.push(HostCall::Create(id, spec.clone()));
            self.live.insert(id);
            self.sinks.insert(id, on_event);
            Ok(())
        }
        fn set_visible(&mut self, id: ServiceId, visible: bool) -> Result<(), HostError> {
            self.require(id)?;
            self.calls.push(HostCall::SetVisible(id, visible));
            Ok(())
        }
        fn set_bounds(&mut self, id: ServiceId, rect: Rect) -> Result<(), HostError> {
            self.require(id)?;
            self.calls.push(HostCall::SetBounds(id, rect));
            Ok(())
        }
        fn set_memory_low(&mut self, id: ServiceId, low: bool) -> Result<(), HostError> {
            self.require(id)?;
            self.calls.push(HostCall::SetMemoryLow(id, low));
            Ok(())
        }
        fn try_suspend(&mut self, id: ServiceId) -> Result<bool, HostError> {
            self.require(id)?;
            self.calls.push(HostCall::TrySuspend(id));
            Ok(self.suspend_succeeds)
        }
        fn resume(&mut self, id: ServiceId) -> Result<(), HostError> {
            self.require(id)?;
            self.calls.push(HostCall::Resume(id));
            Ok(())
        }
        fn reload(&mut self, id: ServiceId) -> Result<(), HostError> {
            self.require(id)?;
            self.calls.push(HostCall::Reload(id));
            Ok(())
        }
        fn hard_reload(&mut self, id: ServiceId) -> Result<(), HostError> {
            self.require(id)?;
            self.calls.push(HostCall::HardReload(id));
            Ok(())
        }
        fn go_history(&mut self, id: ServiceId, forward: bool) -> Result<(), HostError> {
            self.require(id)?;
            self.calls.push(HostCall::History(id, forward));
            Ok(())
        }
        fn set_zoom(&mut self, id: ServiceId, zoom: f64) -> Result<(), HostError> {
            self.require(id)?;
            self.calls.push(HostCall::SetZoom(id, zoom));
            Ok(())
        }
        fn set_color_scheme(&mut self, id: ServiceId, theme: Theme) -> Result<(), HostError> {
            self.require(id)?;
            self.calls.push(HostCall::SetColorScheme(id, theme));
            Ok(())
        }
        fn navigate(&mut self, id: ServiceId, url: &str) -> Result<(), HostError> {
            self.require(id)?;
            self.calls.push(HostCall::Navigate(id, url.to_string()));
            Ok(())
        }
        fn popup_url(&self, id: ServiceId) -> Option<String> {
            self.popup_urls.get(&id).cloned()
        }
        fn execute_popup_script(&mut self, id: ServiceId, js: &str) -> Result<(), HostError> {
            if !self.popup_urls.contains_key(&id) {
                return Err(HostError::NotFound);
            }
            self.calls
                .push(HostCall::ExecutePopupScript(id, js.to_owned()));
            Ok(())
        }
        fn set_popup_status(&mut self, id: ServiceId, status: Option<&str>) {
            self.calls
                .push(HostCall::SetPopupStatus(id, status.map(str::to_owned)));
        }
        fn current_url(&self, id: ServiceId) -> Option<String> {
            self.live
                .contains(&id)
                .then(|| self.urls.get(&id).cloned())
                .flatten()
        }
        fn open_devtools(&mut self, id: ServiceId) -> Result<(), HostError> {
            self.require(id)?;
            self.calls.push(HostCall::OpenDevTools(id));
            Ok(())
        }
        fn execute_script(&mut self, id: ServiceId, js: &str) -> Result<(), HostError> {
            self.require(id)?;
            self.calls.push(HostCall::ExecuteScript(id, js.to_owned()));
            Ok(())
        }
        fn close(&mut self, id: ServiceId) -> Result<(), HostError> {
            self.require(id)?;
            self.calls.push(HostCall::Close(id));
            self.live.remove(&id);
            Ok(())
        }
        fn resolve_permission(
            &mut self,
            id: ServiceId,
            request_id: u64,
            allow: bool,
        ) -> Result<(), HostError> {
            self.require(id)?;
            self.calls
                .push(HostCall::ResolvePermission(id, request_id, allow));
            Ok(())
        }
        fn set_permission_decision(
            &mut self,
            id: ServiceId,
            kind: PermissionKind,
            decision: Option<Decision>,
        ) -> Result<(), HostError> {
            self.require(id)?;
            self.calls
                .push(HostCall::SetPermissionDecision(id, kind, decision));
            Ok(())
        }
        fn set_notifications_enabled(
            &mut self,
            id: ServiceId,
            enabled: bool,
        ) -> Result<(), HostError> {
            self.require(id)?;
            self.calls
                .push(HostCall::SetNotificationsEnabled(id, enabled));
            Ok(())
        }
        fn report_notification_shown(
            &mut self,
            id: ServiceId,
            notification_id: u64,
        ) -> Result<(), HostError> {
            self.require(id)?;
            self.calls
                .push(HostCall::ReportNotificationShown(id, notification_id));
            Ok(())
        }
        fn report_notification_clicked(
            &mut self,
            id: ServiceId,
            notification_id: u64,
        ) -> Result<(), HostError> {
            self.require(id)?;
            self.calls
                .push(HostCall::ReportNotificationClicked(id, notification_id));
            Ok(())
        }
        fn report_notification_closed(
            &mut self,
            id: ServiceId,
            notification_id: u64,
        ) -> Result<(), HostError> {
            self.require(id)?;
            self.calls
                .push(HostCall::ReportNotificationClosed(id, notification_id));
            Ok(())
        }
        fn eval_script(&mut self, id: ServiceId, js: &str) -> Result<u64, HostError> {
            self.require(id)?;
            let token = self.next_script_token;
            self.next_script_token = self.next_script_token.saturating_add(1);
            self.calls
                .push(HostCall::EvalScript(id, js.to_owned(), token));
            Ok(token)
        }
        fn memory_snapshot(&self) -> Result<ProcessMemorySnapshot, HostError> {
            Ok(self.memory_snapshot.clone())
        }
        fn is_on_battery(&self) -> bool {
            self.on_battery
        }
        fn recreate_environment(&mut self) -> Result<(), HostError> {
            self.calls.push(HostCall::RecreateEnvironment);
            if !self.recreate_succeeds {
                return Err(HostError::Platform("recreate_environment failed".into()));
            }
            self.live.clear();
            self.sinks.clear();
            Ok(())
        }
        fn set_global_event_sink(&mut self, on_event: GlobalEventSink) {
            self.global_sink = Some(on_event);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::cell::RefCell;

    use super::*;

    #[test]
    fn fake_host_tracks_lifetimes() {
        let mut host = FakeHost::default();
        let id = uuid::Uuid::now_v7();
        assert_eq!(host.set_visible(id, true), Err(HostError::NotFound));
        let spec = WebviewSpec {
            url: "https://example.com".into(),
            profile_name: format!("svc-{id}"),
            user_agent: None,
            init_scripts: vec![],
            zoom: 1.0,
            visible: true,
            bounds: Rect::default(),
            notifications_enabled: true,
            permissions: BTreeMap::new(),
            links: LinkHandling::Default,
            internal_hosts: vec![],
            auth_popup_hosts: vec![],
            auth_popup_returns_to_service: false,
            theme: Theme::System,
        };
        let received = Rc::new(RefCell::new(Vec::new()));
        let recorder = received.clone();
        host.create(
            id,
            &spec,
            Rc::new(move |id, event| recorder.borrow_mut().push((id, event))),
        )
        .unwrap();
        host.fire(id, HostEvent::NavigationCompleted);
        let got = received.borrow().clone();
        assert_eq!(got, vec![(id, HostEvent::NavigationCompleted)]);
        assert!(host.try_suspend(id).unwrap());
        host.close(id).unwrap();
        assert_eq!(host.resume(id), Err(HostError::NotFound));
        assert_eq!(host.calls.len(), 3);
    }

    fn dummy_spec(id: ServiceId) -> WebviewSpec {
        WebviewSpec {
            url: "https://example.com".into(),
            profile_name: format!("svc-{id}"),
            user_agent: None,
            init_scripts: vec![],
            zoom: 1.0,
            visible: true,
            bounds: Rect::default(),
            notifications_enabled: true,
            permissions: BTreeMap::new(),
            links: LinkHandling::Default,
            internal_hosts: vec![],
            auth_popup_hosts: vec![],
            auth_popup_returns_to_service: false,
            theme: Theme::System,
        }
    }

    #[test]
    fn fake_host_eval_script_assigns_tokens_and_requires_live() {
        let mut host = FakeHost::default();
        let id = ServiceId::from_bytes([1; 16]);
        assert_eq!(host.eval_script(id, "1+1"), Err(HostError::NotFound));

        let spec = dummy_spec(id);
        if let Err(err) = host.create(id, &spec, Rc::new(|_, _| {})) {
            panic!("create failed: {err}");
        }

        let t1 = match host.eval_script(id, "a()") {
            Ok(token) => token,
            Err(err) => panic!("first eval_script failed: {err}"),
        };
        let t2 = match host.eval_script(id, "b()") {
            Ok(token) => token,
            Err(err) => panic!("second eval_script failed: {err}"),
        };
        assert_eq!(t1, 1);
        assert_eq!(t2, 2);
        assert!(
            host.calls
                .contains(&HostCall::EvalScript(id, "a()".into(), 1))
        );
        assert!(
            host.calls
                .contains(&HostCall::EvalScript(id, "b()".into(), 2))
        );
    }

    #[test]
    fn fake_host_global_sink_and_environment_recreation() {
        let mut host = FakeHost::default();
        let id = ServiceId::from_bytes([2; 16]);
        let spec = dummy_spec(id);
        if let Err(err) = host.create(id, &spec, Rc::new(|_, _| {})) {
            panic!("create failed: {err}");
        }

        let globals = Rc::new(RefCell::new(Vec::new()));
        let globals_clone = globals.clone();
        host.set_global_event_sink(Rc::new(move |ev| globals_clone.borrow_mut().push(ev)));
        host.fire_global(GlobalHostEvent::PowerResume);
        host.fire_global(GlobalHostEvent::BrowserProcessExited);
        assert_eq!(
            *globals.borrow(),
            vec![
                GlobalHostEvent::PowerResume,
                GlobalHostEvent::BrowserProcessExited
            ]
        );

        host.on_battery = true;
        assert!(host.is_on_battery());

        let mut per_service = BTreeMap::new();
        per_service.insert(id, 42_000);
        host.memory_snapshot = ProcessMemorySnapshot {
            total_bytes: 100_000,
            per_service_bytes: per_service.clone(),
        };
        assert_eq!(
            host.memory_snapshot(),
            Ok(ProcessMemorySnapshot {
                total_bytes: 100_000,
                per_service_bytes: per_service,
            })
        );

        if let Err(err) = host.recreate_environment() {
            panic!("recreate_environment failed: {err}");
        }
        assert!(host.live.is_empty());
        assert!(host.calls.contains(&HostCall::RecreateEnvironment));

        host.recreate_succeeds = false;
        assert!(matches!(
            host.recreate_environment(),
            Err(HostError::Platform(_))
        ));
    }
}
