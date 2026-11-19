//! The seam between service logic and real webviews.
//!
//! SPEC: "Conventions and testing". `pingilot-win` implements [`WebviewHost`]
//! on WebView2; tests use [`FakeHost`].

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::ServiceId;
use crate::config::{Decision, LinkHandling, PermissionKind};

/// Pushed from the host back to whoever created a webview: things WebView2
/// itself decides (a navigation finished, a renderer died, a notification
/// or permission arrived), not something the manager asked for. Delivered on
/// the UI thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    NavigationCompleted,
    ProcessFailed,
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
    }

    /// Records every call. `suspend_succeeds` controls what `try_suspend` returns.
    pub struct FakeHost {
        pub calls: Vec<HostCall>,
        pub live: BTreeSet<ServiceId>,
        pub suspend_succeeds: bool,
        sinks: BTreeMap<ServiceId, HostEventSink>,
    }

    impl std::fmt::Debug for FakeHost {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("FakeHost")
                .field("calls", &self.calls)
                .field("live", &self.live)
                .field("suspend_succeeds", &self.suspend_succeeds)
                .finish()
        }
    }

    impl Default for FakeHost {
        fn default() -> Self {
            Self {
                calls: Vec::new(),
                live: BTreeSet::new(),
                suspend_succeeds: true,
                sinks: BTreeMap::new(),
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
}
