//! M4 resource management on the UI thread: the scheduler tick (suspend,
//! battery-saver duty cycle, unload), memory-cap eviction, the blank-page
//! watchdog, crash and unresponsive-renderer recovery, resume-from-sleep and
//! browser-process-exit recovery. SPEC "Resource management".
//!
//! Policy lives in `pingilot_core::scheduler` (pure, unit-tested); this file
//! only gathers inputs from `AppState` and the host and turns decisions into
//! lifecycle events. A child module of `manager` so it can reach
//! `ServiceManager`'s private fields.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use pingilot_core::ServiceId;
use pingilot_core::config::BatterySaver;
use pingilot_core::host::{GlobalHostEvent, HostEventSink, ProcessFailedKind, WebviewHost};
use pingilot_core::lifecycle::{self, Lifecycle};
use pingilot_core::scheduler::{
    Action, CrashDecision, CrashLimiter, PolicyInput, SchedulerConfig, ServiceMemorySnapshot,
    WATCHDOG_SCRIPT, WatchdogOutcome, WatchdogTracker, decide_with_config, parse_watchdog_result,
    select_eviction_victims,
};

use super::{ServiceManager, no_sink};
use crate::state::AppState;

/// Something the UI layer should be told about after a manager call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiNotice {
    StateChanged(ServiceId),
    Unresponsive(ServiceId),
    BrowserExited,
}

/// How long after recreating the environment to restore services; the
/// recreation completes asynchronously.
const RESTORE_DELAY: Duration = Duration::from_secs(1);
/// Services closed for an update come back by themselves if the installer never takes over.
const FAILSAFE_RESTORE: Duration = Duration::from_secs(90);
const MIB: u64 = 1024 * 1024;

struct Restore {
    due: Instant,
    active: Option<ServiceId>,
    ids: Vec<ServiceId>,
}

pub struct ResourceState {
    pub cfg: SchedulerConfig,
    epoch: Instant,
    watchdog: WatchdogTracker,
    crash: CrashLimiter,
    probes: HashMap<u64, ServiceId>,
    probe_due: Vec<(Instant, ServiceId)>,
    last_bg_probe: HashMap<ServiceId, Instant>,
    reload_due: Vec<(Instant, ServiceId)>,
    suspend_inflight: HashSet<ServiceId>,
    last_memory_check: Option<Instant>,
    restore: Option<Restore>,
    notices: Vec<UiNotice>,
}

impl Default for ResourceState {
    fn default() -> Self {
        Self {
            cfg: SchedulerConfig::normal(),
            epoch: Instant::now(),
            watchdog: WatchdogTracker::default(),
            crash: CrashLimiter::default(),
            probes: HashMap::new(),
            probe_due: Vec::new(),
            last_bg_probe: HashMap::new(),
            reload_due: Vec::new(),
            suspend_inflight: HashSet::new(),
            last_memory_check: None,
            restore: None,
            notices: Vec::new(),
        }
    }
}

impl ResourceState {
    /// Drop everything tracked for a service that was removed.
    pub(super) fn forget(&mut self, id: ServiceId) {
        self.watchdog.reset(id);
        self.crash.reset(id);
        self.probes.retain(|_, other| *other != id);
        self.probe_due.retain(|(_, other)| *other != id);
        self.reload_due.retain(|(_, other)| *other != id);
        self.last_bg_probe.remove(&id);
        self.suspend_inflight.remove(&id);
    }

    fn ms(&self, now: Instant) -> u64 {
        u64::try_from(now.saturating_duration_since(self.epoch).as_millis()).unwrap_or(u64::MAX)
    }
}

impl<H: WebviewHost> ServiceManager<H> {
    pub fn set_scheduler_config(&mut self, cfg: SchedulerConfig) {
        self.res.cfg = cfg;
    }

    pub fn drain_notices(&mut self) -> Vec<UiNotice> {
        std::mem::take(&mut self.res.notices)
    }

    /// `NavigationCompleted`: probe for a blank page shortly after.
    pub(super) fn schedule_post_nav_probe(&mut self, id: ServiceId, now: Instant) {
        let due = now + self.res.cfg.watchdog_post_nav_delay;
        self.res.probe_due.retain(|(_, other)| *other != id);
        self.res.probe_due.push((due, id));
    }

    pub(super) fn on_suspend_completed(
        &mut self,
        state: &AppState,
        id: ServiceId,
        succeeded: bool,
        now: Instant,
    ) {
        self.res.suspend_inflight.remove(&id);
        match state.lifecycle(id) {
            Lifecycle::Background => {
                self.drive(
                    state,
                    id,
                    lifecycle::Event::SuspendResult {
                        suspended: succeeded,
                    },
                    no_sink(),
                );
                if !succeeded {
                    let retry = now + self.res.cfg.suspend_retry_delay;
                    state.update_runtime(id, |rt| rt.suspend_retry_at = Some(retry));
                }
                self.res.notices.push(UiNotice::StateChanged(id));
            }
            Lifecycle::Active if succeeded => {
                // The user switched back before the suspend finished: undo it.
                if let Err(err) = self.host.resume(id) {
                    tracing::warn!(?err, "resource: resume after late suspend failed");
                }
            }
            _ => {}
        }
    }

    pub(super) fn on_process_failed(
        &mut self,
        state: &AppState,
        id: ServiceId,
        kind: ProcessFailedKind,
        now: Instant,
    ) {
        match kind {
            ProcessFailedKind::RenderProcessExited => {
                self.bridge.reset(id);
                state.remove_prompts_for_service(id);
                self.res.watchdog.reset(id);
                self.res.suspend_inflight.remove(&id);
                self.drive(state, id, lifecycle::Event::ProcessFailed, no_sink());
                state.update_runtime(id, |rt| rt.crash_count = rt.crash_count.saturating_add(1));
                let now_ms = self.res.ms(now);
                if let CrashDecision::AutoReload { delay } = self.res.crash.record_crash(id, now_ms)
                {
                    self.res.reload_due.push((now + delay, id));
                } else {
                    state.update_runtime(id, |rt| rt.crash_limited = true);
                }
                self.res.notices.push(UiNotice::StateChanged(id));
            }
            ProcessFailedKind::RenderProcessUnresponsive => {
                state.update_runtime(id, |rt| rt.unresponsive = true);
                self.res.notices.push(UiNotice::Unresponsive(id));
            }
            // Handled host-wide, or recovered by WebView2 itself.
            ProcessFailedKind::BrowserProcessExited | ProcessFailedKind::Other => {}
        }
    }

    pub(super) fn on_script_result(
        &mut self,
        state: &AppState,
        token: u64,
        result: &Result<String, String>,
    ) {
        let Some(id) = self.res.probes.remove(&token) else {
            return;
        };
        let current = state.lifecycle(id);
        if !WatchdogTracker::can_probe_on_resume(current) {
            return;
        }
        let count = parse_watchdog_result(result);
        if self.res.watchdog.record_result(id, count) == WatchdogOutcome::Reload {
            tracing::debug!(?id, "watchdog: blank page, reloading");
            self.drive(state, id, lifecycle::Event::Reload, no_sink());
        }
    }

    /// Refresh the page the service is on (Ctrl+R / F5): same address, same place in the app.
    pub fn refresh_service(&mut self, state: &AppState, id: ServiceId) {
        self.res.crash.reset(id);
        self.res.reload_due.retain(|(_, other)| *other != id);
        state.update_runtime(id, |rt| rt.unresponsive = false);
        self.drive(state, id, lifecycle::Event::Reload, no_sink());
        self.res.notices.push(UiNotice::StateChanged(id));
    }

    /// Reload the service from its home address (the right-click "Reload" and the crash and
    /// "Not responding" prompts). A service stranded on a sign-in or error page gets back in.
    pub fn reload_service(&mut self, state: &AppState, id: ServiceId) {
        self.refresh_service(state, id);
        if !state.lifecycle(id).has_webview() {
            return;
        }
        let home = state
            .read_config()
            .services
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.url.clone());
        if let Some(url) = home
            && let Err(err) = self.host.navigate(id, &url)
        {
            tracing::warn!(
                ?err,
                "ServiceManager: could not load the service's home page"
            );
        }
    }

    /// User chose Wait on the "Not responding" prompt.
    pub fn wait_unresponsive(&mut self, state: &AppState, id: ServiceId) {
        state.update_runtime(id, |rt| rt.unresponsive = false);
    }

    pub fn on_global_event(&mut self, state: &AppState, event: GlobalHostEvent, now: Instant) {
        match event {
            GlobalHostEvent::PowerResume => {
                let due = now + self.res.cfg.watchdog_resume_delay;
                for id in state.loaded_service_ids() {
                    if WatchdogTracker::can_probe_on_resume(state.lifecycle(id)) {
                        self.res.probe_due.retain(|(_, other)| *other != id);
                        self.res.probe_due.push((due, id));
                    }
                }
            }
            // Handled by the runtime (`handle_shortcut`), which needs the app handle.
            GlobalHostEvent::Shortcut(_) => {}
            GlobalHostEvent::BrowserProcessExited => {
                if self.res.restore.is_some() {
                    return; // every controller reports it; handle once
                }
                let ids = self.close_all_services(state);
                if let Err(err) = self.host.recreate_environment() {
                    tracing::warn!(?err, "resource: recreate_environment failed");
                }
                self.res.restore = Some(Restore {
                    due: now + RESTORE_DELAY,
                    active: self.active,
                    ids,
                });
                self.res.notices.push(UiNotice::BrowserExited);
            }
        }
    }

    /// Close every live service webview and forget their timers. Returns the ids that were
    /// loaded, active service first, so a caller can bring them back.
    fn close_all_services(&mut self, state: &AppState) -> Vec<ServiceId> {
        let mut ids = state.loaded_service_ids();
        ids.sort_by_key(|id| self.active != Some(*id));
        for id in &ids {
            self.bridge.reset(*id);
            state.remove_prompts_for_service(*id);
            self.res.watchdog.reset(*id);
            self.drive(
                state,
                *id,
                lifecycle::Event::BrowserProcessExited,
                no_sink(),
            );
        }
        self.res.suspend_inflight.clear();
        self.res.probes.clear();
        self.res.probe_due.clear();
        self.res.reload_due.clear();
        ids
    }

    /// Close every service webview cleanly before an update installer ends the process, so
    /// WebView2 can write cookies and storage to disk instead of being killed mid-write.
    /// The services come back after `FAILSAFE_RESTORE` unless `restore_now` runs first (the
    /// install failed); if the install succeeds the process exits before that.
    pub fn unload_for_update(&mut self, state: &AppState, now: Instant) -> usize {
        if self.res.restore.is_some() {
            return 0;
        }
        let ids = self.close_all_services(state);
        let count = ids.len();
        self.res.restore = Some(Restore {
            due: now + FAILSAFE_RESTORE,
            active: self.active,
            ids,
        });
        count
    }

    /// The install did not start: bring the closed services back on the next tick.
    pub fn restore_now(&mut self, now: Instant) {
        if let Some(restore) = self.res.restore.as_mut() {
            restore.due = now;
        }
    }

    /// One scheduler tick. `on_event` is the real host event sink, needed to
    /// re-create webviews.
    pub fn tick(&mut self, state: &AppState, now: Instant, on_event: &HostEventSink) {
        self.run_due_reloads(state, now);
        self.run_restore(state, now, on_event);
        self.run_due_probes(state, now);
        self.run_policy(state, now);
        self.run_memory(state, now);
        self.run_background_probes(state, now);
    }

    fn run_due_reloads(&mut self, state: &AppState, now: Instant) {
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.res.reload_due)
            .into_iter()
            .partition(|(at, _)| *at <= now);
        self.res.reload_due = later;
        for (_, id) in due {
            if state.lifecycle(id) == Lifecycle::Crashed {
                self.drive(state, id, lifecycle::Event::Reload, no_sink());
                self.res.notices.push(UiNotice::StateChanged(id));
            }
        }
    }

    fn run_restore(&mut self, state: &AppState, now: Instant, on_event: &HostEventSink) {
        if self.res.restore.as_ref().is_none_or(|r| r.due > now) {
            return;
        }
        let Some(restore) = self.res.restore.take() else {
            return;
        };
        for id in restore.ids {
            if Some(id) == restore.active {
                self.activate(state, id, on_event.clone());
            } else {
                self.preload(state, id, on_event.clone());
            }
            self.res.notices.push(UiNotice::StateChanged(id));
        }
    }

    fn run_due_probes(&mut self, state: &AppState, now: Instant) {
        let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.res.probe_due)
            .into_iter()
            .partition(|(at, _)| *at <= now);
        self.res.probe_due = later;
        for (_, id) in due {
            self.probe(state, id);
        }
    }

    fn run_background_probes(&mut self, state: &AppState, now: Instant) {
        let interval = self.res.cfg.watchdog_background_interval;
        for id in state.loaded_service_ids() {
            if !WatchdogTracker::can_probe_background(state.lifecycle(id)) {
                continue;
            }
            let due = self
                .res
                .last_bg_probe
                .get(&id)
                .is_none_or(|last| now.saturating_duration_since(*last) >= interval);
            if due {
                self.res.last_bg_probe.insert(id, now);
                self.probe(state, id);
            }
        }
    }

    fn probe(&mut self, state: &AppState, id: ServiceId) {
        if !WatchdogTracker::can_probe_on_resume(state.lifecycle(id)) {
            return;
        }
        match self.host.eval_script(id, WATCHDOG_SCRIPT) {
            Ok(token) => {
                self.res.probes.insert(token, id);
            }
            Err(err) => tracing::debug!(?id, ?err, "watchdog: probe not sent"),
        }
    }

    fn run_policy(&mut self, state: &AppState, now: Instant) {
        let (settings, services) = {
            let cfg = state.read_config();
            let services: Vec<_> = cfg
                .services
                .iter()
                .filter(|s| s.enabled)
                .map(|s| (s.id, s.notifications.enabled, s.resources))
                .collect();
            (cfg.settings.clone(), services)
        };
        let sched = self
            .res
            .cfg
            .with_default_minutes(settings.suspend_after_min, settings.hibernate_after_min);
        let battery_saver_active = match settings.battery_saver {
            BatterySaver::Off => false,
            BatterySaver::On => true,
            BatterySaver::OnBattery => self.host.is_on_battery(),
        };
        for (id, notifications_on, resources) in services {
            let rt = state.runtime(id);
            if !matches!(rt.state, Lifecycle::Background | Lifecycle::Suspended) {
                continue;
            }
            let since = |t: Instant| {
                u64::try_from(now.saturating_duration_since(t).as_millis()).unwrap_or(u64::MAX)
            };
            let input = PolicyInput {
                state: rt.state,
                idle_ms: since(rt.last_active.unwrap_or(rt.state_entered)),
                in_state_ms: since(rt.state_entered),
                notifications_on,
                resources,
                audible: rt.audible,
                capturing_media: rt.capturing_media,
                fullscreen: rt.fullscreen,
                battery_saver_active,
                sleep_enabled: settings.sleep_enabled,
                default_suspend_min: settings.suspend_after_min,
                default_hibernate_min: settings.hibernate_after_min,
            };
            match decide_with_config(&input, &sched) {
                Action::Nothing => {}
                Action::Suspend => {
                    let retry_blocked = rt.suspend_retry_at.is_some_and(|at| at > now);
                    if rt.state == Lifecycle::Background
                        && !retry_blocked
                        && self.res.suspend_inflight.insert(id)
                    {
                        self.drive(state, id, lifecycle::Event::SuspendDue, no_sink());
                    }
                }
                Action::WakeForSync => {
                    self.drive(state, id, lifecycle::Event::WakeForSync, no_sink());
                    self.res.notices.push(UiNotice::StateChanged(id));
                }
                Action::Unload => {
                    self.res.suspend_inflight.remove(&id);
                    self.drive(state, id, lifecycle::Event::UnloadDue, no_sink());
                    self.res.notices.push(UiNotice::StateChanged(id));
                }
            }
        }
    }

    fn run_memory(&mut self, state: &AppState, now: Instant) {
        let interval = self.res.cfg.memory_cap_interval;
        if self
            .res
            .last_memory_check
            .is_some_and(|last| now.saturating_duration_since(last) < interval)
        {
            return;
        }
        self.res.last_memory_check = Some(now);
        let snapshot = match self.host.memory_snapshot() {
            Ok(snapshot) => snapshot,
            Err(err) => {
                tracing::debug!(?err, "resource: memory snapshot failed");
                return;
            }
        };
        let (cap_mb, services) = {
            let cfg = state.read_config();
            let services: Vec<_> = cfg
                .services
                .iter()
                .filter(|s| s.enabled)
                .map(|s| (s.id, s.notifications.enabled, s.resources))
                .collect();
            (cfg.settings.memory_cap_mb, services)
        };
        let mut candidates = Vec::new();
        for (id, notifications_on, resources) in services {
            let bytes = snapshot.per_service_bytes.get(&id).copied();
            state.update_runtime(id, |rt| rt.approx_memory_bytes = bytes);
            let rt = state.runtime(id);
            candidates.push(ServiceMemorySnapshot {
                id,
                state: rt.state,
                notifications_on,
                last_active_ms: rt.last_active.map(|t| self.res.ms(t)),
                resources,
                audible: rt.audible,
                capturing_media: rt.capturing_media,
                fullscreen: rt.fullscreen,
                approx_memory_bytes: bytes,
            });
        }
        let Some(cap_mb) = cap_mb else {
            return;
        };
        let cap_bytes = u64::from(cap_mb).saturating_mul(MIB);
        for id in select_eviction_victims(&candidates, snapshot.total_bytes, cap_bytes) {
            tracing::debug!(?id, "resource: memory cap, unloading");
            self.drive(state, id, lifecycle::Event::UnloadDue, no_sink());
            self.res.notices.push(UiNotice::StateChanged(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use pingilot_core::config::{Config, ServiceConfig, Workspace};
    use pingilot_core::host::{FakeHost, HostCall, HostEvent, Rect};

    use super::*;

    struct Fixture {
        state: AppState,
        manager: ServiceManager<FakeHost>,
        a: ServiceId,
        b: ServiceId,
        _dir: tempfile::TempDir,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let mut a = ServiceConfig::new("custom", "A", "https://a.example.com");
        let mut b = ServiceConfig::new("custom", "B", "https://b.example.com");
        a.notifications.enabled = false;
        b.notifications.enabled = false;
        let mut cfg = Config::default();
        let mut ws = Workspace::new("Home");
        ws.service_ids = vec![a.id, b.id];
        cfg.workspaces.push(ws);
        let (ida, idb) = (a.id, b.id);
        cfg.services.push(a);
        cfg.services.push(b);
        pingilot_core::config::save(&path, &cfg).expect("save");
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
        manager.set_scheduler_config(SchedulerConfig::debug_timers());
        // `a` ends up Background: loaded, then another service activated.
        manager.activate(&state, ida, no_sink());
        manager.handle_host_event(&state, ida, HostEvent::NavigationCompleted);
        manager.activate(&state, idb, no_sink());
        manager.handle_host_event(&state, idb, HostEvent::NavigationCompleted);
        assert_eq!(state.lifecycle(ida), Lifecycle::Background);
        Fixture {
            state,
            manager,
            a: ida,
            b: idb,
            _dir: dir,
        }
    }

    fn sink() -> HostEventSink {
        Rc::new(|_, _| {})
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn count(f: &Fixture, call: &HostCall) -> usize {
        f.manager.host.calls.iter().filter(|c| *c == call).count()
    }

    #[test]
    fn notifications_off_service_suspends_then_unloads_on_schedule() {
        let mut f = fixture();
        let t0 = Instant::now();
        f.manager.tick(&f.state, t0 + secs(4), &sink());
        assert_eq!(count(&f, &HostCall::TrySuspend(f.a)), 1);
        // A second tick while the suspend is in flight must not re-request it.
        f.manager.tick(&f.state, t0 + secs(5), &sink());
        assert_eq!(count(&f, &HostCall::TrySuspend(f.a)), 1);
        f.manager.handle_host_event(
            &f.state,
            f.a,
            HostEvent::SuspendCompleted { succeeded: true },
        );
        assert_eq!(f.state.lifecycle(f.a), Lifecycle::Suspended);
        f.manager.tick(&f.state, t0 + secs(60), &sink());
        assert_eq!(f.state.lifecycle(f.a), Lifecycle::Unloaded);
        assert_eq!(count(&f, &HostCall::Close(f.a)), 1);
    }

    #[test]
    fn failed_suspend_stays_background_and_backs_off() {
        let mut f = fixture();
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        f.manager.tick(&f.state, t0 + ms(2600), &sink());
        assert_eq!(count(&f, &HostCall::TrySuspend(f.a)), 1);
        f.manager.handle_host_event(
            &f.state,
            f.a,
            HostEvent::SuspendCompleted { succeeded: false },
        );
        assert_eq!(f.state.lifecycle(f.a), Lifecycle::Background);
        // Retry delay is 3 s from the (real) completion time, so 2.9 s is too soon.
        f.manager.tick(&f.state, t0 + ms(2900), &sink());
        assert_eq!(count(&f, &HostCall::TrySuspend(f.a)), 1, "backed off");
        f.manager.tick(&f.state, t0 + ms(6000), &sink());
        assert_eq!(count(&f, &HostCall::TrySuspend(f.a)), 2, "retried later");
    }

    #[test]
    fn live_media_capture_never_suspends() {
        let mut f = fixture();
        f.state.update_runtime(f.a, |rt| rt.capturing_media = true);
        let t0 = Instant::now();
        f.manager.tick(&f.state, t0 + secs(600), &sink());
        assert_eq!(count(&f, &HostCall::TrySuspend(f.a)), 0);
        assert_eq!(f.state.lifecycle(f.a), Lifecycle::Background);
    }

    #[test]
    fn crash_auto_reloads_then_rate_limits() {
        let mut f = fixture();
        let t0 = Instant::now();
        let crash = |f: &mut Fixture| {
            f.manager.handle_host_event(
                &f.state,
                f.a,
                HostEvent::ProcessFailed {
                    kind: ProcessFailedKind::RenderProcessExited,
                },
            );
        };
        for n in 1..=3u64 {
            crash(&mut f);
            assert_eq!(f.state.lifecycle(f.a), Lifecycle::Crashed);
            assert!(!f.state.runtime(f.a).crash_limited);
            f.manager.tick(&f.state, t0 + secs(n * 10), &sink());
            assert_eq!(f.state.lifecycle(f.a), Lifecycle::Loading, "reload {n}");
            f.manager
                .handle_host_event(&f.state, f.a, HostEvent::NavigationCompleted);
        }
        crash(&mut f);
        assert!(f.state.runtime(f.a).crash_limited);
        f.manager.tick(&f.state, t0 + secs(100), &sink());
        assert_eq!(f.state.lifecycle(f.a), Lifecycle::Crashed, "no 4th reload");
        assert_eq!(f.state.runtime(f.a).crash_count, 4);
        // The user's Reload still works.
        f.manager.reload_service(&f.state, f.a);
        assert_eq!(f.state.lifecycle(f.a), Lifecycle::Loading);
    }

    #[test]
    fn reload_goes_to_the_home_page_but_refresh_stays_put() {
        let mut f = fixture();
        let home = f.state.read_config().services[0].url.clone();
        let id = f.state.read_config().services[0].id;
        f.manager.refresh_service(&f.state, id);
        assert!(
            !f.manager
                .host
                .calls
                .iter()
                .any(|c| matches!(c, HostCall::Navigate(..))),
            "refresh keeps the current page"
        );
        f.manager.reload_service(&f.state, id);
        assert!(
            f.manager.host.calls.contains(&HostCall::Navigate(id, home)),
            "reload returns to the service's own address"
        );
    }

    #[test]
    fn browser_exit_unloads_everything_then_restores_active_first() {
        let mut f = fixture();
        let t0 = Instant::now();
        f.manager
            .on_global_event(&f.state, GlobalHostEvent::BrowserProcessExited, t0);
        // A second report from another controller is coalesced.
        f.manager
            .on_global_event(&f.state, GlobalHostEvent::BrowserProcessExited, t0);
        assert_eq!(count(&f, &HostCall::RecreateEnvironment), 1);
        assert_eq!(f.state.lifecycle(f.a), Lifecycle::Unloaded);
        assert_eq!(f.state.lifecycle(f.b), Lifecycle::Unloaded);

        f.manager.tick(&f.state, t0 + secs(2), &sink());
        assert_eq!(
            f.state.lifecycle(f.b),
            Lifecycle::Loading,
            "active restored"
        );
        assert_eq!(f.state.lifecycle(f.a), Lifecycle::Loading, "preloaded");
    }

    #[test]
    fn update_closes_every_webview_without_touching_the_environment() {
        let mut f = fixture();
        let t0 = Instant::now();
        assert_eq!(f.manager.unload_for_update(&f.state, t0), 2);
        assert_eq!(f.state.lifecycle(f.a), Lifecycle::Unloaded);
        assert_eq!(f.state.lifecycle(f.b), Lifecycle::Unloaded);
        assert_eq!(count(&f, &HostCall::RecreateEnvironment), 0);
        // A second call while already closed is a no-op.
        assert_eq!(f.manager.unload_for_update(&f.state, t0), 0);

        // Nothing comes back while the installer is taking over...
        f.manager.tick(&f.state, t0 + secs(30), &sink());
        assert_eq!(f.state.lifecycle(f.b), Lifecycle::Unloaded);
    }

    #[test]
    fn failed_update_reopens_services_active_first() {
        let mut f = fixture();
        let t0 = Instant::now();
        f.manager.unload_for_update(&f.state, t0);
        f.manager.restore_now(t0 + secs(5));
        f.manager.tick(&f.state, t0 + secs(5), &sink());
        assert_eq!(
            f.state.lifecycle(f.b),
            Lifecycle::Loading,
            "active restored"
        );
        assert_eq!(f.state.lifecycle(f.a), Lifecycle::Loading, "preloaded");
    }

    #[test]
    fn update_failsafe_reopens_services_if_the_installer_never_starts() {
        let mut f = fixture();
        let t0 = Instant::now();
        f.manager.unload_for_update(&f.state, t0);
        f.manager.tick(&f.state, t0 + secs(120), &sink());
        assert_eq!(f.state.lifecycle(f.b), Lifecycle::Loading);
    }

    #[test]
    fn two_consecutive_blank_probes_reload_and_a_healthy_one_resets() {
        let mut f = fixture();
        let t0 = Instant::now();
        // Audible keeps `a` from suspending while we probe it.
        f.state.update_runtime(f.a, |rt| rt.audible = true);
        let probe = |f: &mut Fixture, at: u64, result: &str| {
            f.manager.tick(&f.state, t0 + secs(at), &sink());
            let token = f
                .manager
                .host
                .calls
                .iter()
                .rev()
                .find_map(|c| match c {
                    HostCall::EvalScript(id, _, token) if *id == f.a => Some(*token),
                    _ => None,
                })
                .expect("probe sent");
            f.manager.handle_host_event(
                &f.state,
                f.a,
                HostEvent::ScriptResult {
                    token,
                    result: Ok(result.to_owned()),
                },
            );
        };
        probe(&mut f, 6, "0");
        assert_eq!(
            count(&f, &HostCall::Reload(f.a)),
            0,
            "one blank is not enough"
        );
        probe(&mut f, 12, "5");
        probe(&mut f, 18, "0");
        assert_eq!(
            count(&f, &HostCall::Reload(f.a)),
            0,
            "healthy result reset it"
        );
        probe(&mut f, 24, "0");
        assert_eq!(count(&f, &HostCall::Reload(f.a)), 1, "two blanks reload");
    }
}
