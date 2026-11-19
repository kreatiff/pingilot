//! `ServiceManager` (M1): owns one `ServiceRuntime` per service, applies
//! `pingilot_core::lifecycle::transition` and performs the resulting effects
//! through a `WebviewHost` (real: `pingilot_win`, tests: `FakeHost`).
//!
//! Responsibilities (SPEC "Service lifecycle and isolation"):
//! - create service webviews in their named profile, inside the single shared environment;
//! - keep bounds right of the rail on resize, DPI change and rail width change;
//! - hidden webviews set `IsVisible = false` (required for `TrySuspend`);
//! - startup: last active service first, then notifications-on services every 500 ms
//!   (notification preloading is M2/M3, once badges exist; M1 only loads the one service).
//!
//! `ServiceManager<H>` itself is generic and holds no Tauri or COM state, so
//! it's unit-tested here with `pingilot_core::host::FakeHost`. The real
//! `pingilot_win::host::Host` isn't `Send` (it owns WebView2 COM objects),
//! so it can't live in Tauri's `.manage()` state; the Windows-only
//! `runtime` submodule below keeps the live `ServiceManager<Host>` in a
//! thread-local instead, matching SPEC "Threading rules" (every WebView2
//! call stays on the UI thread).

use pingilot_core::ServiceId;
use pingilot_core::config::{ServiceConfig, Workspace};
use pingilot_core::host::{HostEvent, HostEventSink, Rect, WebviewHost, WebviewSpec};
use pingilot_core::lifecycle::{self, Effect};

use crate::state::AppState;

pub struct ServiceManager<H: WebviewHost> {
    host: H,
    active: Option<ServiceId>,
    bounds: Rect,
    modal_open: bool,
}

impl<H: WebviewHost> ServiceManager<H> {
    pub fn new(host: H, bounds: Rect) -> Self {
        Self {
            host,
            active: None,
            bounds,
            modal_open: false,
        }
    }

    /// SPEC "Startup": show the workspace's last active service (falling
    /// back to the first enabled one in sidebar order); everything else
    /// stays `Unloaded` until the user opens it.
    pub fn startup(&mut self, state: &AppState, on_event: HostEventSink) {
        let target = {
            let config = state.read_config();
            config
                .workspaces
                .first()
                .and_then(|workspace| resolve_startup_target(workspace, &config.services))
        };
        if let Some(id) = target {
            self.activate(state, id, on_event);
        }
    }

    /// Deactivate whatever was active, activate `id`, and remember it as
    /// this workspace's last active service.
    pub fn activate(&mut self, state: &AppState, id: ServiceId, on_event: HostEventSink) {
        if let Some(previous) = self.active.filter(|&previous| previous != id) {
            self.drive(state, previous, lifecycle::Event::Deactivate, no_sink());
        }
        let already_had_webview = state.lifecycle(id).has_webview();
        let was_modal_open = self.modal_open;
        self.modal_open = false;
        self.drive(state, id, lifecycle::Event::Activate, on_event);
        if already_had_webview {
            if let Err(err) = self.host.set_bounds(id, self.bounds) {
                tracing::warn!(?err, "ServiceManager: set_bounds failed on activate");
            }
            if was_modal_open && self.active == Some(id) {
                if let Err(err) = self.host.set_visible(id, true) {
                    tracing::warn!(?err, "ServiceManager: set_visible failed on activate");
                }
            }
        }
        self.active = Some(id);
        state.set_active(Some(id));
        state.write_config(|config| {
            if let Some(workspace) = config
                .workspaces
                .iter_mut()
                .find(|w| w.service_ids.contains(&id))
            {
                workspace.touch_active(id);
            }
        });
    }

    /// Hide or show the active service webview so full-window UI modals can
    /// render over the service area (SPEC "UI shell").
    pub fn set_modal_open(&mut self, open: bool) {
        self.modal_open = open;
        if let Some(id) = self.active {
            if let Err(err) = self.host.set_visible(id, !open) {
                tracing::warn!(?err, "ServiceManager: set_visible failed for modal");
            }
        }
    }

    /// A real `WebviewHost` pushed this back (`NavigationCompleted`,
    /// `ProcessFailed`) — neither ever produces a `CreateWebview` effect
    /// (see `lifecycle::transition`), so no event sink is needed here.
    pub fn handle_host_event(&mut self, state: &AppState, id: ServiceId, event: HostEvent) {
        let lifecycle_event = match event {
            HostEvent::NavigationCompleted => lifecycle::Event::NavigationCompleted {
                selected: self.active == Some(id),
            },
            HostEvent::ProcessFailed => lifecycle::Event::ProcessFailed,
        };
        self.drive(state, id, lifecycle_event, no_sink());
    }

    /// Resize, DPI change, or rail width change: recompute the active
    /// service's bounds. Backgrounded services get fresh bounds lazily,
    /// the next time they're activated.
    pub fn relayout(&mut self, bounds: Rect) {
        self.bounds = bounds;
        if let Some(id) = self.active {
            if let Err(err) = self.host.set_bounds(id, bounds) {
                tracing::warn!(?err, "ServiceManager: set_bounds failed during relayout");
            }
        }
    }

    fn drive(
        &mut self,
        state: &AppState,
        id: ServiceId,
        event: lifecycle::Event,
        on_event: HostEventSink,
    ) {
        let current = state.lifecycle(id);
        let (next, effects) = match lifecycle::transition(current, event) {
            Ok(outcome) => outcome,
            Err(err) => {
                tracing::warn!(
                    ?err,
                    "ServiceManager: invalid lifecycle transition, ignoring"
                );
                return;
            }
        };
        tracing::debug!(?id, ?current, ?next, "ServiceManager: lifecycle transition");
        for effect in effects {
            self.perform(state, id, effect, on_event.clone());
        }
        state.set_lifecycle(id, next);
    }

    fn perform(
        &mut self,
        state: &AppState,
        id: ServiceId,
        effect: Effect,
        on_event: HostEventSink,
    ) {
        let result = match effect {
            Effect::CreateWebview { visible } => {
                match self.spec_for(state, id, visible && !self.modal_open) {
                    Some(spec) => self.host.create(id, &spec, on_event),
                    None => return,
                }
            }
            Effect::SetVisible(visible) => self.host.set_visible(id, visible && !self.modal_open),
            Effect::SetMemoryLow(low) => self.host.set_memory_low(id, low),
            Effect::TrySuspend => self.host.try_suspend(id).map(|_| ()),
            Effect::Resume => self.host.resume(id),
            Effect::Close => self.host.close(id),
            Effect::Reload => self.host.reload(id),
            // M4: scheduler owns the actual timers; nothing to do here yet.
            Effect::StartIdleTimers => Ok(()),
        };
        if let Err(err) = result {
            tracing::warn!(?err, ?effect, "ServiceManager: host call failed");
        }
    }

    fn spec_for(&self, state: &AppState, id: ServiceId, visible: bool) -> Option<WebviewSpec> {
        let config = state.read_config();
        let service = config.services.iter().find(|s| s.id == id)?;
        Some(WebviewSpec {
            url: service.url.clone(),
            profile_name: service.profile_name(),
            user_agent: service.user_agent.clone(),
            // M2: the bridge + recipe injection goes here.
            init_scripts: Vec::new(),
            zoom: service.zoom,
            visible,
            bounds: self.bounds,
        })
    }
}

fn resolve_startup_target(workspace: &Workspace, services: &[ServiceConfig]) -> Option<ServiceId> {
    let is_enabled = |id: ServiceId| services.iter().any(|s| s.id == id && s.enabled);
    workspace
        .last_active_service_id
        .filter(|&id| is_enabled(id))
        .or_else(|| {
            workspace
                .service_ids
                .iter()
                .copied()
                .find(|&id| is_enabled(id))
        })
}

fn no_sink() -> HostEventSink {
    std::rc::Rc::new(|_id, _event| {})
}

/// Wires `ServiceManager<pingilot_win::host::Host>` to Tauri. The manager
/// lives in a thread-local, not `.manage()`, because `Host` owns WebView2
/// COM objects and isn't `Send`; every function here must only ever run on
/// the UI thread (from `app.setup()`, a window event, or
/// `AppHandle::run_on_main_thread`).
#[cfg(windows)]
pub mod runtime {
    use std::cell::RefCell;
    use std::rc::Rc;

    use pingilot_core::ServiceId;
    use pingilot_core::host::{HostEvent, HostEventSink, Rect};
    use pingilot_win::host::Host;
    use tauri::{AppHandle, Emitter as _, Manager as _};

    use super::ServiceManager;
    use crate::state::AppState;

    thread_local! {
        static MANAGER: RefCell<Option<ServiceManager<Host>>> = const { RefCell::new(None) };
    }

    /// Call once, from inside the sidebar's `with_webview` closure (the
    /// only place a `Host` can be built — see `app.rs`).
    pub fn init(host: Host, bounds: Rect) {
        MANAGER.with(|cell| *cell.borrow_mut() = Some(ServiceManager::new(host, bounds)));
    }

    fn with_manager<R>(f: impl FnOnce(&mut ServiceManager<Host>) -> R) -> Option<R> {
        MANAGER.with(|cell| cell.borrow_mut().as_mut().map(f))
    }

    fn event_sink(app_handle: AppHandle) -> HostEventSink {
        Rc::new(move |id: ServiceId, event: HostEvent| {
            let state = app_handle.state::<AppState>();
            with_manager(|manager| manager.handle_host_event(&state, id, event));
            let _ = app_handle.emit("service-state-changed", id);
        })
    }

    pub fn startup(app_handle: &AppHandle) {
        let state = app_handle.state::<AppState>();
        let sink = event_sink(app_handle.clone());
        with_manager(|manager| manager.startup(&state, sink));
    }

    pub fn activate(app_handle: &AppHandle, id: ServiceId) {
        let state = app_handle.state::<AppState>();
        let sink = event_sink(app_handle.clone());
        with_manager(|manager| manager.activate(&state, id, sink));
    }

    pub fn relayout(bounds: Rect) {
        with_manager(|manager| manager.relayout(bounds));
    }

    pub fn set_modal_open(open: bool) {
        with_manager(|manager| manager.set_modal_open(open));
    }

    /// `manager.host` is a private field of the parent module's
    /// `ServiceManager`, reachable here because `runtime` is declared
    /// inside that same module.
    pub fn set_scale_factor(factor: f64) {
        with_manager(|manager| manager.host.set_scale_factor(factor));
    }

    pub fn scale_factor() -> Option<f64> {
        with_manager(|manager| manager.host.scale_factor())
    }
}

#[cfg(test)]
mod tests {
    use pingilot_core::host::{FakeHost, HostCall};
    use pingilot_core::lifecycle::Lifecycle;

    use super::*;

    fn service(enabled: bool) -> ServiceConfig {
        let mut svc = ServiceConfig::new("custom", "Test", "https://example.com");
        svc.enabled = enabled;
        svc
    }

    fn fake_manager() -> ServiceManager<FakeHost> {
        ServiceManager::new(
            FakeHost::default(),
            Rect {
                x: 64.0,
                y: 0.0,
                width: 1136.0,
                height: 800.0,
            },
        )
    }

    #[test]
    fn startup_activates_last_active_service() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        let b = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id, b.id];
            ws.last_active_service_id = Some(b.id);
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            cfg.services.push(b.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.startup(&state, no_sink());
        assert_eq!(state.lifecycle(b.id), Lifecycle::Loading);

        manager.handle_host_event(&state, b.id, HostEvent::NavigationCompleted);

        assert_eq!(manager.active, Some(b.id));
        assert_eq!(state.lifecycle(b.id), Lifecycle::Active);
        assert_eq!(state.lifecycle(a.id), Lifecycle::Unloaded);
    }

    #[test]
    fn startup_falls_back_to_first_enabled_when_last_active_is_gone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(false);
        let b = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id, b.id];
            ws.last_active_service_id = Some(a.id); // disabled now
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            cfg.services.push(b.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.startup(&state, no_sink());

        assert_eq!(manager.active, Some(b.id));
    }

    #[test]
    fn activate_deactivates_the_previous_service_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        let b = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id, b.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            cfg.services.push(b.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.activate(&state, a.id, no_sink());
        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);
        manager.activate(&state, b.id, no_sink());
        manager.handle_host_event(&state, b.id, HostEvent::NavigationCompleted);

        assert_eq!(manager.active, Some(b.id));
        assert_eq!(state.lifecycle(a.id), Lifecycle::Background);
        assert_eq!(state.lifecycle(b.id), Lifecycle::Active);
        assert_eq!(
            state.read_config().workspaces[0].last_active_service_id,
            Some(b.id)
        );
    }

    #[test]
    fn navigation_completed_flips_loading_to_active_for_the_selected_service() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.activate(&state, a.id, no_sink());
        assert_eq!(state.lifecycle(a.id), Lifecycle::Loading);

        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);
        assert_eq!(state.lifecycle(a.id), Lifecycle::Active);
    }

    #[test]
    fn process_failed_crashes_from_any_loaded_state() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.activate(&state, a.id, no_sink());
        manager.handle_host_event(&state, a.id, HostEvent::ProcessFailed);

        assert_eq!(state.lifecycle(a.id), Lifecycle::Crashed);
    }

    #[test]
    fn create_webview_spec_matches_service_config() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.activate(&state, a.id, no_sink());

        let calls = &manager.host.calls;
        assert_eq!(calls.len(), 1);
        match &calls[0] {
            HostCall::Create(id, spec) => {
                assert_eq!(*id, a.id);
                assert_eq!(spec.url, a.url);
                assert_eq!(spec.profile_name, a.profile_name());
                assert!(spec.visible);
            }
            other => panic!("expected Create, got {other:?}"),
        }
    }

    #[test]
    fn reactivating_background_service_after_relayout_updates_its_bounds() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        let b = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id, b.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            cfg.services.push(b.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.activate(&state, a.id, no_sink());
        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);
        manager.activate(&state, b.id, no_sink());
        manager.handle_host_event(&state, b.id, HostEvent::NavigationCompleted);

        let new_bounds = Rect {
            x: 64.0,
            y: 0.0,
            width: 900.0,
            height: 700.0,
        };
        manager.relayout(new_bounds);
        manager.host.calls.clear();

        manager.activate(&state, a.id, no_sink());
        assert!(
            manager
                .host
                .calls
                .contains(&HostCall::SetBounds(a.id, new_bounds)),
            "expected SetBounds for reactivated background service, got {:?}",
            manager.host.calls
        );
    }

    #[test]
    fn set_modal_open_hides_and_restores_active_webview() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.activate(&state, a.id, no_sink());
        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);
        manager.host.calls.clear();

        manager.set_modal_open(true);
        manager.set_modal_open(false);

        assert_eq!(
            manager.host.calls,
            vec![
                HostCall::SetVisible(a.id, false),
                HostCall::SetVisible(a.id, true),
            ]
        );
    }

    #[test]
    fn ten_services_survive_restart_in_order_and_last_active_loads_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let services: Vec<ServiceConfig> = (1..=10)
            .map(|i| {
                ServiceConfig::new(
                    "custom",
                    format!("Svc {i}"),
                    format!("https://s{i}.example"),
                )
            })
            .collect();
        let expected_ids: Vec<ServiceId> = services.iter().map(|s| s.id).collect();
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = expected_ids.clone();
            cfg.workspaces.push(ws);
            cfg.services = services;
            pingilot_core::config::save(&path, &cfg).expect("save");
        }

        {
            let state = AppState::load(path.clone());
            let mut manager = fake_manager();
            manager.activate(&state, expected_ids[6], no_sink());
        }

        let reloaded = AppState::load(path);
        let mut manager = fake_manager();
        manager.startup(&reloaded, no_sink());

        assert_eq!(
            reloaded.read_config().workspaces[0].service_ids,
            expected_ids
        );
        assert_eq!(manager.active, Some(expected_ids[6]));
        assert_eq!(reloaded.lifecycle(expected_ids[6]), Lifecycle::Loading);
        for (idx, id) in expected_ids.iter().enumerate() {
            if idx != 6 {
                assert_eq!(reloaded.lifecycle(*id), Lifecycle::Unloaded);
            }
        }
    }
}
