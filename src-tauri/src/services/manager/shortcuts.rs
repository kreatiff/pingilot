//! M5 keyboard shortcuts on the UI thread. `pingilot-win` maps a key press to a
//! `pingilot_core::shortcuts::Shortcut` and hides the key from the page; this
//! file turns it into manager actions. Selection logic (Nth, wrap-around,
//! workspace fallback) lives in `pingilot_core::workspace`.

use pingilot_core::ServiceId;
use pingilot_core::host::{HostEventSink, WebviewHost};
use pingilot_core::lifecycle::{self, Lifecycle};
use pingilot_core::shortcuts::Shortcut;
use pingilot_core::workspace::{self, Step};
use pingilot_core::zoom;

use super::ServiceManager;
use crate::state::AppState;

/// What the UI layer must do after a shortcut ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiShortcut {
    /// Open the quick switcher modal (M5-3 builds it).
    QuickSwitcher,
    /// Open the active service's settings.
    OpenSettings,
    /// A different service is now active: refresh and close open dialogs.
    Activated(ServiceId),
    /// An empty workspace is now showing: refresh the rail.
    WorkspaceChanged,
    /// Do Not Disturb was toggled: re-read it.
    DndToggled,
    /// `Ctrl+\`: fill the login of the active service from 1Password.
    FillLogin(ServiceId),
    /// `Ctrl+Q`: quit, asking first when the setting is on.
    Quit,
}

impl<H: WebviewHost> ServiceManager<H> {
    /// The workspace the user is looking at.
    fn current_workspace(&self, state: &AppState) -> Option<pingilot_core::WorkspaceId> {
        state.active_workspace()
    }

    /// Show workspace `ws`: its last active (or first enabled) service, or an empty
    /// service area when it has none. Returns the service now showing.
    pub fn switch_workspace(
        &mut self,
        state: &AppState,
        ws: pingilot_core::WorkspaceId,
        on_event: HostEventSink,
    ) -> Result<Option<ServiceId>, String> {
        let target = {
            let config = state.read_config();
            if !config.workspaces.iter().any(|w| w.id == ws) {
                return Err("no such workspace".into());
            }
            workspace::initial_service(&config, ws)
        };
        state.set_active_workspace(ws);
        match target {
            Some(id) => {
                self.switch_to(state, id, on_event);
            }
            None => {
                if let Some(previous) = self.active.take() {
                    self.drive(state, previous, lifecycle::Event::Deactivate, on_event);
                }
                state.set_active(None);
            }
        }
        Ok(target)
    }

    pub fn run_shortcut(
        &mut self,
        state: &AppState,
        shortcut: Shortcut,
        on_event: HostEventSink,
    ) -> Option<UiShortcut> {
        match shortcut {
            Shortcut::QuickSwitcher => Some(UiShortcut::QuickSwitcher),
            Shortcut::OpenSettings => self.active.map(|_| UiShortcut::OpenSettings),
            Shortcut::ToggleDnd => {
                let now = state.read_config().settings.dnd.enabled;
                state.set_dnd_enabled(!now);
                Some(UiShortcut::DndToggled)
            }
            Shortcut::NthService(n) => {
                let ws = self.current_workspace(state)?;
                let target = workspace::nth_service(&state.read_config(), ws, n)?;
                self.switch_to(state, target, on_event)
            }
            Shortcut::NextService | Shortcut::PrevService => {
                let ws = self.current_workspace(state)?;
                let step = if shortcut == Shortcut::NextService {
                    Step::Next
                } else {
                    Step::Prev
                };
                let target = workspace::step_service(&state.read_config(), ws, self.active, step)?;
                self.switch_to(state, target, on_event)
            }
            Shortcut::NthWorkspace(n) => {
                let ws = workspace::nth_workspace(&state.read_config(), n)?;
                if self.current_workspace(state) == Some(ws) {
                    return None;
                }
                match self.switch_workspace(state, ws, on_event).ok()? {
                    Some(target) => Some(UiShortcut::Activated(target)),
                    None => Some(UiShortcut::WorkspaceChanged),
                }
            }
            Shortcut::Reload => {
                let id = self.active_with_webview(state)?;
                self.refresh_service(state, id);
                None
            }
            Shortcut::HardReload => {
                let id = self.active_with_webview(state)?;
                if let Err(err) = self.host.hard_reload(id) {
                    tracing::warn!(?err, "shortcut: hard reload failed");
                }
                None
            }
            Shortcut::Back | Shortcut::Forward => {
                let id = self.active_with_webview(state)?;
                if let Err(err) = self.host.go_history(id, shortcut == Shortcut::Forward) {
                    tracing::warn!(?err, "shortcut: history navigation failed");
                }
                None
            }
            Shortcut::ZoomIn | Shortcut::ZoomOut | Shortcut::ZoomReset => {
                let id = self.active_with_webview(state)?;
                self.apply_zoom(state, id, shortcut);
                None
            }
            Shortcut::DevTools => {
                let id = self.active_with_webview(state)?;
                if let Err(err) = self.host.open_devtools(id) {
                    tracing::warn!(?err, "shortcut: DevTools failed");
                }
                None
            }
            Shortcut::FillOnePassword => self.active_with_webview(state).map(UiShortcut::FillLogin),
            Shortcut::Quit => Some(UiShortcut::Quit),
        }
    }

    fn switch_to(
        &mut self,
        state: &AppState,
        target: ServiceId,
        on_event: HostEventSink,
    ) -> Option<UiShortcut> {
        if self.active == Some(target) && !self.modal_open {
            return None;
        }
        self.activate(state, target, on_event);
        Some(UiShortcut::Activated(target))
    }

    /// The active service, only when it has a live webview to act on.
    fn active_with_webview(&self, state: &AppState) -> Option<ServiceId> {
        let id = self.active?;
        let lifecycle: Lifecycle = state.lifecycle(id);
        lifecycle.has_webview().then_some(id)
    }

    fn apply_zoom(&mut self, state: &AppState, id: ServiceId, shortcut: Shortcut) {
        let current = state
            .read_config()
            .services
            .iter()
            .find(|s| s.id == id)
            .map_or(zoom::DEFAULT_ZOOM, |s| s.zoom);
        let next = match shortcut {
            Shortcut::ZoomIn => zoom::zoom_in(current),
            Shortcut::ZoomOut => zoom::zoom_out(current),
            _ => zoom::reset(),
        };
        if (next - current).abs() < f64::EPSILON {
            return;
        }
        if let Err(err) = self.host.set_zoom(id, next) {
            tracing::warn!(?err, "shortcut: set_zoom failed");
            return;
        }
        // Saved per service (SPEC "Keyboard shortcuts").
        state.write_config(|config| {
            if let Some(svc) = config.services.iter_mut().find(|s| s.id == id) {
                svc.zoom = next;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use pingilot_core::config::{Config, ServiceConfig, Workspace};
    use pingilot_core::host::{FakeHost, HostCall, HostEvent, Rect};

    use super::super::no_sink;
    use super::*;

    /// Workspace "One": a, b (disabled), c. Workspace "Two": d.
    struct Fixture {
        state: AppState,
        manager: ServiceManager<FakeHost>,
        ids: [ServiceId; 4],
        _dir: tempfile::TempDir,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let mut config = Config::default();
        let mut ids = [ServiceId::nil(); 4];
        for (i, name) in ["a", "b", "c", "d"].iter().enumerate() {
            let svc = ServiceConfig::new("custom", *name, "https://example.com");
            ids[i] = svc.id;
            config.services.push(svc);
        }
        config.services[1].enabled = false;
        let mut one = Workspace::new("One");
        one.service_ids = vec![ids[0], ids[1], ids[2]];
        let mut two = Workspace::new("Two");
        two.service_ids = vec![ids[3]];
        config.workspaces = vec![one, two];
        pingilot_core::config::save(&path, &config).expect("save");
        let state = AppState::load(path);
        let mut manager = ServiceManager::new(
            FakeHost::default(),
            Rect {
                x: 64.0,
                y: 0.0,
                width: 1000.0,
                height: 700.0,
            },
        );
        manager.activate(&state, ids[0], no_sink());
        manager.handle_host_event(&state, ids[0], HostEvent::NavigationCompleted);
        Fixture {
            state,
            manager,
            ids,
            _dir: dir,
        }
    }

    fn run(f: &mut Fixture, s: Shortcut) -> Option<UiShortcut> {
        f.manager.run_shortcut(&f.state, s, no_sink())
    }

    #[test]
    fn nth_service_switches_within_the_current_workspace_skipping_disabled() {
        let mut f = fixture();
        // Slot 2 is c, because b is disabled.
        assert_eq!(
            run(&mut f, Shortcut::NthService(2)),
            Some(UiShortcut::Activated(f.ids[2]))
        );
        assert_eq!(f.manager.active, Some(f.ids[2]));
        // Out of range, and the already-active service, do nothing.
        assert_eq!(run(&mut f, Shortcut::NthService(3)), None);
        assert_eq!(run(&mut f, Shortcut::NthService(2)), None);
        assert_eq!(f.manager.active, Some(f.ids[2]));
    }

    #[test]
    fn next_and_prev_wrap_around() {
        let mut f = fixture();
        assert_eq!(
            run(&mut f, Shortcut::PrevService),
            Some(UiShortcut::Activated(f.ids[2]))
        );
        assert_eq!(
            run(&mut f, Shortcut::NextService),
            Some(UiShortcut::Activated(f.ids[0]))
        );
    }

    #[test]
    fn nth_workspace_shows_its_last_active_or_first_service() {
        let mut f = fixture();
        assert_eq!(
            run(&mut f, Shortcut::NthWorkspace(2)),
            Some(UiShortcut::Activated(f.ids[3]))
        );
        // Ctrl+N now counts inside workspace Two.
        assert_eq!(run(&mut f, Shortcut::NthService(2)), None);
        assert_eq!(
            run(&mut f, Shortcut::NthWorkspace(1)),
            Some(UiShortcut::Activated(f.ids[0]))
        );
        assert_eq!(run(&mut f, Shortcut::NthWorkspace(3)), None);
    }

    #[test]
    fn activating_a_service_moves_the_rail_to_its_workspace() {
        let mut f = fixture();
        let two = f.state.read_config().workspaces[1].id;
        let one = f.state.read_config().workspaces[0].id;
        assert_eq!(f.state.active_workspace(), Some(one));
        // A toast click, quick switcher pick or link rule activates a service directly.
        f.manager.activate(&f.state, f.ids[3], no_sink());
        assert_eq!(f.state.active_workspace(), Some(two));
    }

    #[test]
    fn switching_to_an_empty_workspace_clears_the_service_area() {
        let mut f = fixture();
        let empty = f
            .state
            .write_config(|c| pingilot_core::workspace::add_workspace(c, "Empty", None))
            .expect("add");
        assert_eq!(
            f.manager.switch_workspace(&f.state, empty, no_sink()),
            Ok(None)
        );
        assert_eq!(f.state.active_workspace(), Some(empty));
        assert_eq!(f.state.active(), None);
        assert_eq!(f.manager.active, None);
        assert_eq!(f.state.lifecycle(f.ids[0]), Lifecycle::Background);
        // Ctrl+Alt+1 brings the first workspace back.
        assert_eq!(
            run(&mut f, Shortcut::NthWorkspace(1)),
            Some(UiShortcut::Activated(f.ids[0]))
        );
        assert_eq!(
            f.manager
                .switch_workspace(&f.state, uuid::Uuid::now_v7(), no_sink()),
            Err("no such workspace".to_string())
        );
    }

    #[test]
    fn reload_history_and_devtools_hit_the_active_service_only() {
        let mut f = fixture();
        run(&mut f, Shortcut::Reload);
        run(&mut f, Shortcut::HardReload);
        run(&mut f, Shortcut::Back);
        run(&mut f, Shortcut::Forward);
        run(&mut f, Shortcut::DevTools);
        let calls = &f.manager.host.calls;
        let a = f.ids[0];
        assert!(calls.contains(&HostCall::Reload(a)));
        assert!(calls.contains(&HostCall::HardReload(a)));
        assert!(calls.contains(&HostCall::History(a, false)));
        assert!(calls.contains(&HostCall::History(a, true)));
        assert!(calls.contains(&HostCall::OpenDevTools(a)));
    }

    #[test]
    fn shortcuts_that_need_a_webview_do_nothing_without_one() {
        let mut f = fixture();
        f.manager.active = None;
        let before = f.manager.host.calls.len();
        for s in [
            Shortcut::Reload,
            Shortcut::HardReload,
            Shortcut::Back,
            Shortcut::ZoomIn,
            Shortcut::DevTools,
        ] {
            assert_eq!(run(&mut f, s), None);
        }
        assert_eq!(f.manager.host.calls.len(), before);
        assert_eq!(run(&mut f, Shortcut::OpenSettings), None);
    }

    #[test]
    fn zoom_steps_apply_and_persist_per_service() {
        let mut f = fixture();
        let a = f.ids[0];
        let zoom_of = |f: &Fixture, id: ServiceId| {
            f.state
                .read_config()
                .services
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.zoom)
                .expect("service")
        };
        run(&mut f, Shortcut::ZoomIn);
        run(&mut f, Shortcut::ZoomIn);
        assert_eq!(zoom_of(&f, a), 1.25);
        assert!(f.manager.host.calls.contains(&HostCall::SetZoom(a, 1.25)));
        // Another service keeps its own zoom.
        assert_eq!(zoom_of(&f, f.ids[2]), 1.0);
        run(&mut f, Shortcut::ZoomOut);
        assert_eq!(zoom_of(&f, a), 1.1);
        run(&mut f, Shortcut::ZoomReset);
        assert_eq!(zoom_of(&f, a), 1.0);
        // Reset at 100% changes nothing and makes no host call.
        let calls = f.manager.host.calls.len();
        run(&mut f, Shortcut::ZoomReset);
        assert_eq!(f.manager.host.calls.len(), calls);
    }

    #[test]
    fn dnd_toggles_and_ui_shortcuts_are_reported() {
        let mut f = fixture();
        assert!(!f.state.read_config().settings.dnd.enabled);
        assert_eq!(
            run(&mut f, Shortcut::ToggleDnd),
            Some(UiShortcut::DndToggled)
        );
        assert!(f.state.read_config().settings.dnd.enabled);
        assert_eq!(
            run(&mut f, Shortcut::ToggleDnd),
            Some(UiShortcut::DndToggled)
        );
        assert!(!f.state.read_config().settings.dnd.enabled);
        assert_eq!(
            run(&mut f, Shortcut::QuickSwitcher),
            Some(UiShortcut::QuickSwitcher)
        );
        assert_eq!(
            run(&mut f, Shortcut::OpenSettings),
            Some(UiShortcut::OpenSettings)
        );
        assert_eq!(
            run(&mut f, Shortcut::FillOnePassword),
            Some(UiShortcut::FillLogin(f.ids[0]))
        );
    }

    #[test]
    fn switching_while_a_modal_is_open_reactivates_the_current_service() {
        let mut f = fixture();
        f.manager.set_modal_open(true);
        // The same service, but its webview was hidden by the dialog.
        assert_eq!(
            run(&mut f, Shortcut::NthService(1)),
            Some(UiShortcut::Activated(f.ids[0]))
        );
        assert!(!f.manager.modal_open);
    }
}
