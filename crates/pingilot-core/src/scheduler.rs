//! Resource policy as pure functions. The 30-second tick in the app crate
//! feeds each service through [`decide`] / [`decide_with_config`] and turns
//! the result into lifecycle events.
//!
//! SPEC: "Service lifecycle and isolation" (policy defaults) and "Resource management".

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use crate::ServiceId;
use crate::config::ResourcePolicy;
use crate::lifecycle::Lifecycle;

pub const TICK_MS: u64 = 30_000;
/// Battery saver: how long a notifications-on service stays suspended before a sync wake.
pub const DUTY_SLEEP_MS: u64 = 5 * 60_000;
/// Battery saver: how long it stays awake after a sync wake.
pub const DUTY_AWAKE_MS: u64 = 30_000;
/// Retry delay after `TrySuspend` returns false.
pub const SUSPEND_RETRY_MS: u64 = 5 * 60_000;
pub const MEMORY_CAP_INTERVAL_MS: u64 = 60_000;

pub const WATCHDOG_SCRIPT: &str = "document.body ? document.body.childElementCount : -1";
pub const WATCHDOG_FAILURE_THRESHOLD: u8 = 2;

pub const CRASH_AUTO_RELOAD_DELAY_MS: u64 = 2_000;
pub const CRASH_WINDOW_MS: u64 = 10 * 60_000;
pub const CRASH_MAX_AUTO_RELOADS: usize = 3;

const MINUTE_MS: u64 = 60_000;

fn duration_to_ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulerConfig {
    pub tick_interval: Duration,
    pub memory_cap_interval: Duration,
    pub default_suspend_after: Duration,
    pub default_hibernate_after: Duration,
    pub suspend_retry_delay: Duration,
    pub duty_awake: Duration,
    pub duty_sleep: Duration,
    pub watchdog_post_nav_delay: Duration,
    pub watchdog_background_interval: Duration,
    pub watchdog_resume_delay: Duration,
    /// Milliseconds per configured minute for `with_default_minutes` and `ResourcePolicy::Custom`.
    /// `60_000` in normal mode; shortened in `debug_timers()`.
    pub custom_minute_ms: u64,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self::normal()
    }
}

impl SchedulerConfig {
    pub const fn normal() -> Self {
        Self {
            tick_interval: Duration::from_millis(TICK_MS),
            memory_cap_interval: Duration::from_millis(MEMORY_CAP_INTERVAL_MS),
            default_suspend_after: Duration::from_secs(5 * 60),
            default_hibernate_after: Duration::from_secs(60 * 60),
            suspend_retry_delay: Duration::from_millis(SUSPEND_RETRY_MS),
            duty_awake: Duration::from_millis(DUTY_AWAKE_MS),
            duty_sleep: Duration::from_millis(DUTY_SLEEP_MS),
            watchdog_post_nav_delay: Duration::from_secs(15),
            watchdog_background_interval: Duration::from_secs(5 * 60),
            watchdog_resume_delay: Duration::from_secs(5),
            custom_minute_ms: MINUTE_MS,
        }
    }

    /// Shortened preset for `--debug-timers` / `PINGILOT_DEBUG_TIMERS=1`.
    pub const fn debug_timers() -> Self {
        Self {
            tick_interval: Duration::from_secs(1),
            memory_cap_interval: Duration::from_secs(2),
            default_suspend_after: Duration::from_secs(3),
            default_hibernate_after: Duration::from_secs(10),
            suspend_retry_delay: Duration::from_secs(3),
            duty_awake: Duration::from_secs(2),
            duty_sleep: Duration::from_secs(4),
            watchdog_post_nav_delay: Duration::from_secs(2),
            watchdog_background_interval: Duration::from_secs(5),
            watchdog_resume_delay: Duration::from_secs(1),
            custom_minute_ms: 500,
        }
    }

    #[must_use]
    pub fn with_default_minutes(mut self, suspend_min: u32, hibernate_min: u32) -> Self {
        self.default_suspend_after =
            Duration::from_millis(u64::from(suspend_min).saturating_mul(self.custom_minute_ms));
        self.default_hibernate_after =
            Duration::from_millis(u64::from(hibernate_min).saturating_mul(self.custom_minute_ms));
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolicyInput {
    pub state: Lifecycle,
    /// Time since the user last had this service active.
    pub idle_ms: u64,
    /// Time since the service entered its current state.
    pub in_state_ms: u64,
    pub notifications_on: bool,
    pub resources: ResourcePolicy,
    pub audible: bool,
    pub capturing_media: bool,
    pub fullscreen: bool,
    pub battery_saver_active: bool,
    /// Global "sleep background services" switch. Only affects `ResourcePolicy::Default`.
    pub sleep_enabled: bool,
    /// Settings defaults, in minutes.
    pub default_suspend_min: u32,
    pub default_hibernate_min: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Nothing,
    Suspend,
    /// Battery saver: resume briefly so badges sync.
    WakeForSync,
    Unload,
}

pub fn decide(input: &PolicyInput) -> Action {
    let cfg = SchedulerConfig::normal()
        .with_default_minutes(input.default_suspend_min, input.default_hibernate_min);
    decide_with_config(input, &cfg)
}

pub fn decide_with_config(input: &PolicyInput, config: &SchedulerConfig) -> Action {
    let PolicyInput {
        state,
        idle_ms,
        in_state_ms,
        ..
    } = *input;
    if !matches!(state, Lifecycle::Background | Lifecycle::Suspended) {
        return Action::Nothing;
    }
    if input.audible || input.capturing_media || input.fullscreen {
        return Action::Nothing;
    }
    let (suspend_ms, hibernate_ms) = match input.resources {
        ResourcePolicy::KeepAlive => return Action::Nothing,
        // The global switch stops the idle timers. A service on battery saver still duty-cycles
        // (its own setting), so only the notifications-off path is gated here.
        ResourcePolicy::Default if !input.sleep_enabled && !input.notifications_on => {
            return Action::Nothing;
        }
        ResourcePolicy::Default => (
            duration_to_ms(config.default_suspend_after),
            duration_to_ms(config.default_hibernate_after),
        ),
        ResourcePolicy::Custom {
            suspend_min,
            hibernate_min,
        } => (
            u64::from(suspend_min).saturating_mul(config.custom_minute_ms),
            u64::from(hibernate_min).saturating_mul(config.custom_minute_ms),
        ),
    };

    if input.notifications_on {
        // Notification services are never unloaded, and only suspended in battery saver.
        if !input.battery_saver_active {
            return Action::Nothing;
        }
        let awake_ms = duration_to_ms(config.duty_awake);
        let sleep_ms = duration_to_ms(config.duty_sleep);
        return match state {
            Lifecycle::Background if idle_ms >= suspend_ms && in_state_ms >= awake_ms => {
                Action::Suspend
            }
            Lifecycle::Suspended if in_state_ms >= sleep_ms => Action::WakeForSync,
            _ => Action::Nothing,
        };
    }

    if idle_ms >= hibernate_ms {
        return Action::Unload;
    }
    if state == Lifecycle::Background && idle_ms >= suspend_ms {
        return Action::Suspend;
    }
    Action::Nothing
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceMemorySnapshot {
    pub id: ServiceId,
    pub state: Lifecycle,
    pub notifications_on: bool,
    /// Monotonic ms when last active; `None` (never activated, e.g. preloaded) sorts as oldest (`0`).
    pub last_active_ms: Option<u64>,
    pub resources: ResourcePolicy,
    pub audible: bool,
    pub capturing_media: bool,
    pub fullscreen: bool,
    pub approx_memory_bytes: Option<u64>,
}

/// Select eligible `Background` services to unload when `total_memory_bytes > memory_cap_bytes`.
/// Ordering: notifications-off first, then LRU (`last_active_ms` ascending), then `id`.
/// Excludes `Active`, `Suspended`, `Loading`, `Crashed`, `Unloaded`, `Disabled`, `KeepAlive`,
/// `audible`, `capturing_media`, and `fullscreen`.
pub fn select_eviction_victims(
    services: &[ServiceMemorySnapshot],
    total_memory_bytes: u64,
    memory_cap_bytes: u64,
) -> Vec<ServiceId> {
    if total_memory_bytes <= memory_cap_bytes {
        return Vec::new();
    }
    let mut eligible: Vec<&ServiceMemorySnapshot> = services
        .iter()
        .filter(|s| {
            s.state == Lifecycle::Background
                && s.resources != ResourcePolicy::KeepAlive
                && !s.audible
                && !s.capturing_media
                && !s.fullscreen
        })
        .collect();

    eligible.sort_by_key(|s| (s.notifications_on, s.last_active_ms.unwrap_or(0), s.id));

    let mut projected = total_memory_bytes;
    let mut victims = Vec::new();
    for svc in eligible {
        victims.push(svc.id);
        projected = projected.saturating_sub(svc.approx_memory_bytes.unwrap_or(0));
        if projected <= memory_cap_bytes {
            break;
        }
    }
    victims
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchdogOutcome {
    Healthy,
    Suspect { consecutive_failures: u8 },
    Reload,
}

#[derive(Debug, Default, Clone)]
pub struct WatchdogTracker {
    consecutive_failures: HashMap<ServiceId, u8>,
}

impl WatchdogTracker {
    pub fn can_probe_background(state: Lifecycle) -> bool {
        state == Lifecycle::Background
    }

    pub fn can_probe_on_resume(state: Lifecycle) -> bool {
        matches!(state, Lifecycle::Active | Lifecycle::Background)
    }

    pub fn record_result(&mut self, id: ServiceId, child_count: i64) -> WatchdogOutcome {
        if child_count > 0 {
            self.consecutive_failures.remove(&id);
            return WatchdogOutcome::Healthy;
        }
        let next = self
            .consecutive_failures
            .get(&id)
            .copied()
            .unwrap_or(0)
            .saturating_add(1);
        if next >= WATCHDOG_FAILURE_THRESHOLD {
            self.consecutive_failures.remove(&id);
            WatchdogOutcome::Reload
        } else {
            self.consecutive_failures.insert(id, next);
            WatchdogOutcome::Suspect {
                consecutive_failures: next,
            }
        }
    }

    pub fn reset(&mut self, id: ServiceId) {
        self.consecutive_failures.remove(&id);
    }

    pub fn on_lifecycle_change(&mut self, id: ServiceId, new_state: Lifecycle) {
        if matches!(
            new_state,
            Lifecycle::Suspended | Lifecycle::Unloaded | Lifecycle::Crashed | Lifecycle::Disabled
        ) {
            self.reset(id);
        }
    }

    pub fn consecutive_failures(&self, id: ServiceId) -> u8 {
        self.consecutive_failures.get(&id).copied().unwrap_or(0)
    }
}

/// Parse WebView2 `ExecuteScript` JSON result for [`WATCHDOG_SCRIPT`].
/// Valid integer JSON yields that value (`0`, `-1`, or `>0`); script errors or
/// non-numeric results (`"null"`, `"undefined"`, malformed JSON) map to `-1`.
pub fn parse_watchdog_result(result: &Result<String, String>) -> i64 {
    let Ok(raw) = result else {
        return -1;
    };
    raw.trim().parse::<i64>().unwrap_or(-1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashDecision {
    AutoReload { delay: Duration },
    RateLimited,
}

#[derive(Debug, Clone)]
pub struct CrashLimiter {
    delay: Duration,
    window_ms: u64,
    max_reloads: usize,
    attempts: HashMap<ServiceId, VecDeque<u64>>,
}

impl Default for CrashLimiter {
    fn default() -> Self {
        Self::new(
            Duration::from_millis(CRASH_AUTO_RELOAD_DELAY_MS),
            CRASH_WINDOW_MS,
            CRASH_MAX_AUTO_RELOADS,
        )
    }
}

impl CrashLimiter {
    pub fn new(delay: Duration, window_ms: u64, max_reloads: usize) -> Self {
        Self {
            delay,
            window_ms,
            max_reloads,
            attempts: HashMap::new(),
        }
    }

    fn prune(queue: &mut VecDeque<u64>, now_ms: u64, window_ms: u64) {
        while let Some(&oldest) = queue.front() {
            if now_ms.saturating_sub(oldest) >= window_ms {
                queue.pop_front();
            } else {
                break;
            }
        }
    }

    /// Evaluates whether a crash at `now_ms` may auto-reload.
    /// Records the timestamp only when auto-reload is allowed.
    pub fn record_crash(&mut self, id: ServiceId, now_ms: u64) -> CrashDecision {
        let queue = self.attempts.entry(id).or_default();
        Self::prune(queue, now_ms, self.window_ms);
        if queue.len() < self.max_reloads {
            queue.push_back(now_ms);
            CrashDecision::AutoReload { delay: self.delay }
        } else {
            CrashDecision::RateLimited
        }
    }

    pub fn attempts_in_window(&mut self, id: ServiceId, now_ms: u64) -> usize {
        let Some(queue) = self.attempts.get_mut(&id) else {
            return 0;
        };
        Self::prune(queue, now_ms, self.window_ms);
        queue.len()
    }

    pub fn reset(&mut self, id: ServiceId) {
        self.attempts.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> PolicyInput {
        PolicyInput {
            state: Lifecycle::Background,
            idle_ms: 0,
            in_state_ms: 0,
            notifications_on: false,
            resources: ResourcePolicy::Default,
            audible: false,
            capturing_media: false,
            fullscreen: false,
            battery_saver_active: false,
            sleep_enabled: true,
            default_suspend_min: 5,
            default_hibernate_min: 60,
        }
    }

    const MIN: u64 = 60_000;

    #[test]
    fn notifications_off_suspends_then_unloads() {
        let mut i = base();
        i.idle_ms = 4 * MIN;
        assert_eq!(decide(&i), Action::Nothing);
        i.idle_ms = 5 * MIN;
        assert_eq!(decide(&i), Action::Suspend);
        i.state = Lifecycle::Suspended;
        i.idle_ms = 59 * MIN;
        assert_eq!(decide(&i), Action::Nothing);
        i.idle_ms = 60 * MIN;
        assert_eq!(decide(&i), Action::Unload);
    }

    #[test]
    fn global_sleep_off_stops_default_services_but_not_custom_or_battery_saver() {
        let mut i = base();
        i.sleep_enabled = false;
        i.idle_ms = 600 * MIN;
        assert_eq!(decide(&i), Action::Nothing, "default policy never sleeps");
        i.state = Lifecycle::Suspended;
        assert_eq!(decide(&i), Action::Nothing, "and never unloads");

        // A service with its own timers keeps them.
        let mut custom = base();
        custom.sleep_enabled = false;
        custom.resources = ResourcePolicy::Custom {
            suspend_min: 2,
            hibernate_min: 30,
        };
        custom.idle_ms = 2 * MIN;
        assert_eq!(decide(&custom), Action::Suspend);
        custom.state = Lifecycle::Suspended;
        custom.idle_ms = 30 * MIN;
        assert_eq!(decide(&custom), Action::Unload);

        // Battery saver is its own setting and still duty-cycles notification services.
        let mut bat = base();
        bat.sleep_enabled = false;
        bat.notifications_on = true;
        bat.battery_saver_active = true;
        bat.idle_ms = 10 * MIN;
        bat.in_state_ms = DUTY_AWAKE_MS;
        assert_eq!(decide(&bat), Action::Suspend);
    }

    #[test]
    fn notifications_on_stays_background() {
        let mut i = base();
        i.notifications_on = true;
        i.idle_ms = 600 * MIN;
        assert_eq!(decide(&i), Action::Nothing);
    }

    #[test]
    fn battery_saver_duty_cycles() {
        let mut i = base();
        i.notifications_on = true;
        i.battery_saver_active = true;
        i.idle_ms = 10 * MIN;
        i.in_state_ms = 10_000;
        assert_eq!(decide(&i), Action::Nothing, "awake less than 30 s");
        i.in_state_ms = DUTY_AWAKE_MS;
        assert_eq!(decide(&i), Action::Suspend);
        i.state = Lifecycle::Suspended;
        i.in_state_ms = DUTY_SLEEP_MS - 1;
        assert_eq!(decide(&i), Action::Nothing);
        i.in_state_ms = DUTY_SLEEP_MS;
        assert_eq!(decide(&i), Action::WakeForSync);
    }

    #[test]
    fn guards_block_everything() {
        for f in [
            |i: &mut PolicyInput| i.audible = true,
            |i: &mut PolicyInput| i.capturing_media = true,
            |i: &mut PolicyInput| i.fullscreen = true,
            |i: &mut PolicyInput| i.resources = ResourcePolicy::KeepAlive,
            |i: &mut PolicyInput| i.state = Lifecycle::Active,
        ] {
            let mut i = base();
            i.idle_ms = 1_000 * MIN;
            f(&mut i);
            assert_eq!(decide(&i), Action::Nothing);
        }
    }

    #[test]
    fn custom_policy_overrides_defaults() {
        let mut i = base();
        i.resources = ResourcePolicy::Custom {
            suspend_min: 1,
            hibernate_min: 2,
        };
        i.idle_ms = MIN;
        assert_eq!(decide(&i), Action::Suspend);
        i.idle_ms = 2 * MIN;
        assert_eq!(decide(&i), Action::Unload);
    }

    fn sid(byte: u8) -> ServiceId {
        ServiceId::from_bytes([byte; 16])
    }

    fn snap(byte: u8, state: Lifecycle) -> ServiceMemorySnapshot {
        ServiceMemorySnapshot {
            id: sid(byte),
            state,
            notifications_on: false,
            last_active_ms: Some(u64::from(byte) * 1_000),
            resources: ResourcePolicy::Default,
            audible: false,
            capturing_media: false,
            fullscreen: false,
            approx_memory_bytes: Some(100),
        }
    }

    #[test]
    fn debug_timers_preset_allows_sub_minute_suspend_and_unload() {
        let cfg = SchedulerConfig::debug_timers();
        let mut i = base();
        i.idle_ms = 2_999;
        assert_eq!(decide_with_config(&i, &cfg), Action::Nothing);

        i.idle_ms = 3_000;
        assert_eq!(decide_with_config(&i, &cfg), Action::Suspend);

        i.state = Lifecycle::Suspended;
        i.idle_ms = 9_999;
        assert_eq!(decide_with_config(&i, &cfg), Action::Nothing);

        i.idle_ms = 10_000;
        assert_eq!(decide_with_config(&i, &cfg), Action::Unload);

        // Custom policy uses custom_minute_ms (500 ms in debug_timers).
        i.state = Lifecycle::Background;
        i.resources = ResourcePolicy::Custom {
            suspend_min: 2,
            hibernate_min: 4,
        };
        i.idle_ms = 1_000;
        assert_eq!(decide_with_config(&i, &cfg), Action::Suspend);
        i.idle_ms = 2_000;
        assert_eq!(decide_with_config(&i, &cfg), Action::Unload);

        // Battery-saver duty cycle uses shortened duty_awake / duty_sleep.
        i.resources = ResourcePolicy::Default;
        i.notifications_on = true;
        i.battery_saver_active = true;
        i.idle_ms = 5_000;
        i.in_state_ms = 2_000;
        assert_eq!(decide_with_config(&i, &cfg), Action::Suspend);
        i.state = Lifecycle::Suspended;
        i.in_state_ms = 4_000;
        assert_eq!(decide_with_config(&i, &cfg), Action::WakeForSync);
    }

    #[test]
    fn decide_with_settings_minutes_honors_overrides() {
        let cfg = SchedulerConfig::normal().with_default_minutes(2, 10);
        let mut i = base();
        i.idle_ms = 2 * MIN;
        assert_eq!(decide_with_config(&i, &cfg), Action::Suspend);
        i.idle_ms = 10 * MIN;
        assert_eq!(decide_with_config(&i, &cfg), Action::Unload);

        // Calling with_default_minutes on debug_timers keeps sub-minute scaling.
        let dbg_cfg = SchedulerConfig::debug_timers().with_default_minutes(2, 10);
        assert_eq!(dbg_cfg.default_suspend_after, Duration::from_millis(1_000));
        assert_eq!(
            dbg_cfg.default_hibernate_after,
            Duration::from_millis(5_000)
        );
    }

    #[test]
    fn eviction_no_op_when_under_or_equal_cap() {
        let services = vec![snap(1, Lifecycle::Background)];
        assert!(select_eviction_victims(&services, 500, 500).is_empty());
        assert!(select_eviction_victims(&services, 400, 500).is_empty());
    }

    #[test]
    fn eviction_orders_notifications_off_then_lru() {
        let mut notif_off_newer = snap(4, Lifecycle::Background);
        notif_off_newer.notifications_on = false;
        notif_off_newer.last_active_ms = Some(5_000);

        let mut notif_off_oldest = snap(2, Lifecycle::Background);
        notif_off_oldest.notifications_on = false;
        notif_off_oldest.last_active_ms = Some(1_000);

        let mut notif_off_never_active = snap(3, Lifecycle::Background);
        notif_off_never_active.notifications_on = false;
        notif_off_never_active.last_active_ms = None;

        let mut notif_on_oldest = snap(1, Lifecycle::Background);
        notif_on_oldest.notifications_on = true;
        notif_on_oldest.last_active_ms = Some(100);

        let mut notif_on_tie_a = snap(5, Lifecycle::Background);
        notif_on_tie_a.notifications_on = true;
        notif_on_tie_a.last_active_ms = Some(2_000);

        let mut notif_on_tie_b = snap(6, Lifecycle::Background);
        notif_on_tie_b.notifications_on = true;
        notif_on_tie_b.last_active_ms = Some(2_000);

        let services = vec![
            notif_on_tie_b,
            notif_off_newer,
            notif_on_oldest,
            notif_off_never_active,
            notif_on_tie_a,
            notif_off_oldest,
        ];
        // Excess = 600 bytes -> evicts all 6 in strict order.
        let victims = select_eviction_victims(&services, 700, 100);
        assert_eq!(
            victims,
            vec![sid(3), sid(2), sid(4), sid(1), sid(5), sid(6)]
        );
    }

    #[test]
    fn eviction_excludes_non_background_and_protected_services() {
        let mut keep_alive = snap(1, Lifecycle::Background);
        keep_alive.resources = ResourcePolicy::KeepAlive;
        let mut audible = snap(2, Lifecycle::Background);
        audible.audible = true;
        let mut capturing = snap(3, Lifecycle::Background);
        capturing.capturing_media = true;
        let mut fullscreen = snap(4, Lifecycle::Background);
        fullscreen.fullscreen = true;

        let eligible = snap(99, Lifecycle::Background);
        let services = vec![
            snap(10, Lifecycle::Active),
            snap(11, Lifecycle::Suspended),
            snap(12, Lifecycle::Loading),
            snap(13, Lifecycle::Crashed),
            snap(14, Lifecycle::Unloaded),
            snap(15, Lifecycle::Disabled),
            keep_alive,
            audible,
            capturing,
            fullscreen,
            eligible,
        ];
        let victims = select_eviction_victims(&services, 1_000, 100);
        assert_eq!(victims, vec![sid(99)]);
    }

    #[test]
    fn eviction_stops_when_projected_reaches_cap() {
        let mut s1 = snap(1, Lifecycle::Background);
        s1.approx_memory_bytes = Some(150);
        let mut s2 = snap(2, Lifecycle::Background);
        s2.approx_memory_bytes = Some(150);
        let mut s3 = snap(3, Lifecycle::Background);
        s3.approx_memory_bytes = Some(150);

        // Total 1000, cap 700 -> need to shed at least 300 -> stops after s1 + s2 (700 <= 700).
        let victims = select_eviction_victims(&[s1, s2, s3], 1_000, 700);
        assert_eq!(victims, vec![sid(1), sid(2)]);
    }

    #[test]
    fn eviction_handles_none_memory_gracefully() {
        let mut s_none = snap(1, Lifecycle::Background);
        s_none.approx_memory_bytes = None;
        let mut s_some = snap(2, Lifecycle::Background);
        s_some.approx_memory_bytes = Some(300);

        // s1 has None (0 subtracted, still over cap), so s2 is also picked and brings total <= cap.
        let victims = select_eviction_victims(&[s_none, s_some], 500, 300);
        assert_eq!(victims, vec![sid(1), sid(2)]);

        // All None does not panic.
        let mut s3 = snap(3, Lifecycle::Background);
        s3.approx_memory_bytes = None;
        let victims_all_none = select_eviction_victims(&[s_none, s3], 500, 300);
        assert_eq!(victims_all_none, vec![sid(1), sid(3)]);
    }

    #[test]
    fn watchdog_reloads_on_two_consecutive_zero_or_minus_one() {
        let mut tracker = WatchdogTracker::default();
        let id = sid(1);
        assert_eq!(
            tracker.record_result(id, 0),
            WatchdogOutcome::Suspect {
                consecutive_failures: 1
            }
        );
        assert_eq!(tracker.record_result(id, 0), WatchdogOutcome::Reload);
        assert_eq!(tracker.consecutive_failures(id), 0);

        assert_eq!(
            tracker.record_result(id, -1),
            WatchdogOutcome::Suspect {
                consecutive_failures: 1
            }
        );
        assert_eq!(tracker.record_result(id, -1), WatchdogOutcome::Reload);

        assert_eq!(
            tracker.record_result(id, 0),
            WatchdogOutcome::Suspect {
                consecutive_failures: 1
            }
        );
        assert_eq!(tracker.record_result(id, -1), WatchdogOutcome::Reload);
    }

    #[test]
    fn watchdog_resets_on_positive_reload_and_inactive_states() {
        let mut tracker = WatchdogTracker::default();
        let id = sid(2);
        assert_eq!(
            tracker.record_result(id, 0),
            WatchdogOutcome::Suspect {
                consecutive_failures: 1
            }
        );
        assert_eq!(tracker.record_result(id, 5), WatchdogOutcome::Healthy);
        assert_eq!(tracker.consecutive_failures(id), 0);
        assert_eq!(
            tracker.record_result(id, 0),
            WatchdogOutcome::Suspect {
                consecutive_failures: 1
            }
        );

        // Active / Background / Loading preserve failure streak.
        for preserve in [Lifecycle::Active, Lifecycle::Background, Lifecycle::Loading] {
            tracker.on_lifecycle_change(id, preserve);
            assert_eq!(tracker.consecutive_failures(id), 1);
        }

        // Suspended / Unloaded / Crashed / Disabled clear failure streak.
        for clear in [
            Lifecycle::Suspended,
            Lifecycle::Unloaded,
            Lifecycle::Crashed,
            Lifecycle::Disabled,
        ] {
            tracker.record_result(id, 0); // ensure non-zero before clearing (if 1->Reload, set 1 below)
            if tracker.consecutive_failures(id) == 0 {
                tracker.record_result(id, 0);
            }
            tracker.on_lifecycle_change(id, clear);
            assert_eq!(tracker.consecutive_failures(id), 0);
        }
    }

    #[test]
    fn watchdog_probe_eligibility_and_json_parser() {
        assert!(WatchdogTracker::can_probe_background(Lifecycle::Background));
        assert!(!WatchdogTracker::can_probe_background(Lifecycle::Active));
        assert!(!WatchdogTracker::can_probe_background(Lifecycle::Suspended));

        assert!(WatchdogTracker::can_probe_on_resume(Lifecycle::Active));
        assert!(WatchdogTracker::can_probe_on_resume(Lifecycle::Background));
        assert!(!WatchdogTracker::can_probe_on_resume(Lifecycle::Suspended));
        assert!(!WatchdogTracker::can_probe_on_resume(Lifecycle::Crashed));
        assert!(!WatchdogTracker::can_probe_on_resume(Lifecycle::Unloaded));

        assert_eq!(parse_watchdog_result(&Ok("0".into())), 0);
        assert_eq!(parse_watchdog_result(&Ok(" -1 ".into())), -1);
        assert_eq!(parse_watchdog_result(&Ok("12".into())), 12);
        assert_eq!(parse_watchdog_result(&Ok("null".into())), -1);
        assert_eq!(parse_watchdog_result(&Ok("undefined".into())), -1);
        assert_eq!(parse_watchdog_result(&Err("com error".into())), -1);
    }

    #[test]
    fn crash_limiter_allows_three_then_rate_limits_within_10_min() {
        let mut limiter = CrashLimiter::default();
        let id = sid(7);
        let delay = Duration::from_millis(CRASH_AUTO_RELOAD_DELAY_MS);
        assert_eq!(
            limiter.record_crash(id, 0),
            CrashDecision::AutoReload { delay }
        );
        assert_eq!(
            limiter.record_crash(id, 5_000),
            CrashDecision::AutoReload { delay }
        );
        assert_eq!(
            limiter.record_crash(id, 10_000),
            CrashDecision::AutoReload { delay }
        );
        assert_eq!(limiter.record_crash(id, 15_000), CrashDecision::RateLimited);
        assert_eq!(limiter.attempts_in_window(id, 15_000), 3);
    }

    #[test]
    fn crash_limiter_rolling_window_boundary_and_reset() {
        let mut limiter = CrashLimiter::default();
        let id = sid(8);
        let delay = Duration::from_millis(CRASH_AUTO_RELOAD_DELAY_MS);
        assert_eq!(
            limiter.record_crash(id, 0),
            CrashDecision::AutoReload { delay }
        );
        assert_eq!(
            limiter.record_crash(id, 5_000),
            CrashDecision::AutoReload { delay }
        );
        assert_eq!(
            limiter.record_crash(id, 10_000),
            CrashDecision::AutoReload { delay }
        );

        // Just before 10 min expires: still rate-limited, and rejected attempt is not recorded.
        assert_eq!(
            limiter.record_crash(id, CRASH_WINDOW_MS - 1),
            CrashDecision::RateLimited
        );
        // Exactly at 10 min: timestamp 0 expires, freeing one slot.
        assert_eq!(
            limiter.record_crash(id, CRASH_WINDOW_MS),
            CrashDecision::AutoReload { delay }
        );
        assert_eq!(limiter.attempts_in_window(id, CRASH_WINDOW_MS), 3);

        limiter.reset(id);
        assert_eq!(limiter.attempts_in_window(id, CRASH_WINDOW_MS), 0);
    }
}
