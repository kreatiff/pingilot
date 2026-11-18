//! Resource policy as pure functions. The 30-second tick in the app crate
//! feeds each service through [`decide`] and turns the result into lifecycle events.
//!
//! SPEC: "Service lifecycle and isolation" (policy defaults) and "Resource management".

use crate::config::ResourcePolicy;
use crate::lifecycle::Lifecycle;

pub const TICK_MS: u64 = 30_000;
/// Battery saver: how long a notifications-on service stays suspended before a sync wake.
pub const DUTY_SLEEP_MS: u64 = 5 * 60_000;
/// Battery saver: how long it stays awake after a sync wake.
pub const DUTY_AWAKE_MS: u64 = 30_000;
/// Retry delay after `TrySuspend` returns false.
pub const SUSPEND_RETRY_MS: u64 = 5 * 60_000;

const MINUTE_MS: u64 = 60_000;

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
    let (suspend_min, hibernate_min) = match input.resources {
        ResourcePolicy::KeepAlive => return Action::Nothing,
        ResourcePolicy::Default => (input.default_suspend_min, input.default_hibernate_min),
        ResourcePolicy::Custom {
            suspend_min,
            hibernate_min,
        } => (suspend_min, hibernate_min),
    };
    let suspend_ms = u64::from(suspend_min) * MINUTE_MS;
    let hibernate_ms = u64::from(hibernate_min) * MINUTE_MS;

    if input.notifications_on {
        // Notification services are never unloaded, and only suspended in battery saver.
        if !input.battery_saver_active {
            return Action::Nothing;
        }
        return match state {
            Lifecycle::Background if idle_ms >= suspend_ms && in_state_ms >= DUTY_AWAKE_MS => {
                Action::Suspend
            }
            Lifecycle::Suspended if in_state_ms >= DUTY_SLEEP_MS => Action::WakeForSync,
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
}
