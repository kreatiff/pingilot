//! Editing the service list at runtime: enable, disable and remove. A child of
//! `manager` so it can reach `ServiceManager`'s private fields. List order
//! (reordering) is a plain config change and lives in `ui_api`.

use pingilot_core::ServiceId;
use pingilot_core::host::{HostEventSink, WebviewHost};
use pingilot_core::lifecycle;
use pingilot_core::workspace::{self, Step};

use super::ServiceManager;
use crate::state::AppState;

impl<H: WebviewHost> ServiceManager<H> {
    /// If `id` is the active service, move to the next enabled one in its
    /// workspace, or to nothing when it is the only one. Call before the
    /// service is disabled or removed.
    fn leave_service(&mut self, state: &AppState, id: ServiceId, on_event: HostEventSink) {
        if self.active != Some(id) {
            return;
        }
        let next = {
            let config = state.read_config();
            workspace::workspace_of(&config, id)
                .and_then(|ws| workspace::step_service(&config, ws, Some(id), Step::Next))
                .filter(|other| *other != id)
        };
        match next {
            Some(other) => self.activate(state, other, on_event),
            None => {
                self.active = None;
                state.set_active(None);
            }
        }
    }

    /// Enable or disable a service. Disabling closes its webview and, when it
    /// was showing, switches to another service.
    pub fn set_service_enabled(
        &mut self,
        state: &AppState,
        id: ServiceId,
        enabled: bool,
        on_event: HostEventSink,
    ) -> Result<(), String> {
        let current = state
            .read_config()
            .services
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.enabled)
            .ok_or_else(|| "no such service".to_string())?;
        if current == enabled {
            return Ok(());
        }
        if enabled {
            state.write_config(|c| set_enabled_flag(c, id, true));
            self.drive(state, id, lifecycle::Event::Enable, on_event);
        } else {
            self.leave_service(state, id, on_event.clone());
            state.write_config(|c| set_enabled_flag(c, id, false));
            self.drive(state, id, lifecycle::Event::Disable, on_event);
        }
        Ok(())
    }

    /// After an import changed `id`'s config: drop its old webview so the new URL, user agent
    /// and scripts take effect, and bring its runtime state in line with the new `enabled` flag.
    /// A service that was showing is shown again. Services that had no webview only get their
    /// state fixed up.
    pub fn reconcile_imported(
        &mut self,
        state: &AppState,
        id: ServiceId,
        was_loaded: bool,
        on_event: HostEventSink,
    ) {
        let enabled = state
            .read_config()
            .services
            .iter()
            .find(|s| s.id == id)
            .is_some_and(|s| s.enabled);
        // The import may have turned "show content" off.
        self.scrub_inbox_if_hidden(state, id);
        if !was_loaded {
            state.set_lifecycle(
                id,
                if enabled {
                    lifecycle::Lifecycle::Unloaded
                } else {
                    lifecycle::Lifecycle::Disabled
                },
            );
            return;
        }
        let was_active = self.active == Some(id);
        self.leave_service(state, id, on_event.clone());
        self.drive(state, id, lifecycle::Event::Disable, on_event.clone());
        if enabled {
            self.drive(state, id, lifecycle::Event::Enable, on_event.clone());
            if was_active {
                self.activate(state, id, on_event);
            }
        }
    }

    /// Remove a service from the config and close its webview. Its WebView2
    /// profile folder (logins, cookies) is left on disk.
    pub fn remove_service(
        &mut self,
        state: &AppState,
        id: ServiceId,
        on_event: HostEventSink,
    ) -> Result<(), String> {
        if !state.read_config().services.iter().any(|s| s.id == id) {
            return Err("no such service".into());
        }
        self.leave_service(state, id, on_event.clone());
        self.drive(state, id, lifecycle::Event::Disable, on_event);
        self.bridge.reset(id);
        self.res.forget(id);
        self.forget_fill(id);
        state.write_config(|config| workspace::delete_service(config, id));
        state.forget_runtime(id);
        Ok(())
    }
}

fn set_enabled_flag(config: &mut pingilot_core::config::Config, id: ServiceId, enabled: bool) {
    if let Some(svc) = config.services.iter_mut().find(|s| s.id == id) {
        svc.enabled = enabled;
    }
}

#[cfg(test)]
mod tests {
    use pingilot_core::config::{Config, ServiceConfig, Workspace};
    use pingilot_core::host::{FakeHost, HostCall, HostEvent, Rect};
    use pingilot_core::lifecycle::Lifecycle;

    use super::super::no_sink;
    use super::*;

    struct Fixture {
        state: AppState,
        manager: ServiceManager<FakeHost>,
        ids: [ServiceId; 3],
        _dir: tempfile::TempDir,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let mut config = Config::default();
        let mut ids = [ServiceId::nil(); 3];
        let mut ws = Workspace::new("Home");
        for (i, name) in ["a", "b", "c"].iter().enumerate() {
            let svc = ServiceConfig::new("custom", *name, "https://example.com");
            ids[i] = svc.id;
            ws.service_ids.push(svc.id);
            config.services.push(svc);
        }
        config.workspaces.push(ws);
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

    fn enabled(f: &Fixture, id: ServiceId) -> bool {
        f.state
            .read_config()
            .services
            .iter()
            .find(|s| s.id == id)
            .expect("service")
            .enabled
    }

    #[test]
    fn disabling_the_active_service_switches_to_the_next_and_closes_it() {
        let mut f = fixture();
        f.manager
            .set_service_enabled(&f.state, f.ids[0], false, no_sink())
            .expect("disable");
        assert!(!enabled(&f, f.ids[0]));
        assert_eq!(f.state.lifecycle(f.ids[0]), Lifecycle::Disabled);
        assert!(f.manager.host.calls.contains(&HostCall::Close(f.ids[0])));
        assert_eq!(f.manager.active, Some(f.ids[1]));
        assert_eq!(f.state.active(), Some(f.ids[1]));
    }

    #[test]
    fn disabling_the_only_enabled_service_leaves_nothing_active() {
        let mut f = fixture();
        for id in [f.ids[1], f.ids[2]] {
            f.manager
                .set_service_enabled(&f.state, id, false, no_sink())
                .expect("disable");
        }
        f.manager
            .set_service_enabled(&f.state, f.ids[0], false, no_sink())
            .expect("disable");
        assert_eq!(f.manager.active, None);
        assert_eq!(f.state.active(), None);
    }

    #[test]
    fn disabling_a_background_service_keeps_the_active_one() {
        let mut f = fixture();
        f.manager
            .set_service_enabled(&f.state, f.ids[2], false, no_sink())
            .expect("disable");
        assert_eq!(f.manager.active, Some(f.ids[0]));
        assert_eq!(f.state.lifecycle(f.ids[2]), Lifecycle::Disabled);
    }

    #[test]
    fn enabling_makes_a_disabled_service_loadable_again() {
        let mut f = fixture();
        f.manager
            .set_service_enabled(&f.state, f.ids[1], false, no_sink())
            .expect("disable");
        f.manager
            .set_service_enabled(&f.state, f.ids[1], true, no_sink())
            .expect("enable");
        assert!(enabled(&f, f.ids[1]));
        assert_eq!(f.state.lifecycle(f.ids[1]), Lifecycle::Unloaded);
        // Doing it twice is a no-op, and an unknown id is an error.
        assert!(
            f.manager
                .set_service_enabled(&f.state, f.ids[1], true, no_sink())
                .is_ok()
        );
        assert!(
            f.manager
                .set_service_enabled(&f.state, ServiceId::now_v7(), true, no_sink())
                .is_err()
        );
    }

    #[test]
    fn reconciling_an_imported_active_service_restarts_and_reshows_it() {
        let mut f = fixture();
        f.manager
            .reconcile_imported(&f.state, f.ids[0], true, no_sink());
        assert!(f.manager.host.calls.contains(&HostCall::Close(f.ids[0])));
        assert_eq!(f.manager.active, Some(f.ids[0]));
        assert!(f.state.lifecycle(f.ids[0]).has_webview());
    }

    #[test]
    fn reconciling_an_imported_service_that_became_disabled_closes_it() {
        let mut f = fixture();
        f.state.write_config(|c| c.services[1].enabled = false);
        f.manager
            .reconcile_imported(&f.state, f.ids[1], false, no_sink());
        assert_eq!(f.state.lifecycle(f.ids[1]), Lifecycle::Disabled);
        f.state.write_config(|c| c.services[1].enabled = true);
        f.manager
            .reconcile_imported(&f.state, f.ids[1], false, no_sink());
        assert_eq!(f.state.lifecycle(f.ids[1]), Lifecycle::Unloaded);
    }

    #[test]
    fn removing_a_service_closes_it_and_forgets_it_everywhere() {
        let mut f = fixture();
        f.manager
            .remove_service(&f.state, f.ids[0], no_sink())
            .expect("remove");
        let config = f.state.read_config();
        assert_eq!(config.services.len(), 2);
        assert!(config.services.iter().all(|s| s.id != f.ids[0]));
        assert_eq!(config.workspaces[0].service_ids, vec![f.ids[1], f.ids[2]]);
        assert_eq!(config.workspaces[0].last_active_service_id, Some(f.ids[1]));
        drop(config);
        assert!(f.manager.host.calls.contains(&HostCall::Close(f.ids[0])));
        assert_eq!(f.manager.active, Some(f.ids[1]));
        assert!(
            f.manager
                .remove_service(&f.state, f.ids[0], no_sink())
                .is_err()
        );
    }

    #[test]
    fn removing_a_background_service_does_not_touch_the_active_one() {
        let mut f = fixture();
        f.manager
            .remove_service(&f.state, f.ids[2], no_sink())
            .expect("remove");
        assert_eq!(f.manager.active, Some(f.ids[0]));
        assert_eq!(f.state.read_config().services.len(), 2);
    }
}
