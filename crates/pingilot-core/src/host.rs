//! The seam between service logic and real webviews.
//!
//! SPEC: "Conventions and testing". `pingilot-win` implements [`WebviewHost`]
//! on WebView2; tests use [`FakeHost`].

use std::sync::Arc;

use crate::ServiceId;

/// Pushed from the host back to whoever created a webview: things WebView2
/// itself decides (a navigation finished, a renderer died), not something
/// the manager asked for. Delivered on the UI thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostEvent {
    NavigationCompleted,
    ProcessFailed,
}

/// `create`'s event callback. `Send + Sync` because it's stored inside a
/// COM handler and `Arc`-shared; everything it does must itself be safe to
/// call from the UI thread (SPEC "Threading rules").
pub type HostEventSink = Arc<dyn Fn(ServiceId, HostEvent) + Send + Sync>;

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
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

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
        };
        let received = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorder = received.clone();
        host.create(
            id,
            &spec,
            Arc::new(move |id, event| recorder.lock().unwrap().push((id, event))),
        )
        .unwrap();
        host.fire(id, HostEvent::NavigationCompleted);
        let got = received.lock().unwrap().clone();
        assert_eq!(got, vec![(id, HostEvent::NavigationCompleted)]);
        assert!(host.try_suspend(id).unwrap());
        host.close(id).unwrap();
        assert_eq!(host.resume(id), Err(HostError::NotFound));
        assert_eq!(host.calls.len(), 3);
    }
}
