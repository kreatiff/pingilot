//! The per-service lifecycle state machine.
//!
//! SPEC: "Service lifecycle and isolation". `transition` is pure: it returns
//! the next state and the effects the `ServiceManager` must perform through a
//! `WebviewHost`. Timers and policy live in `scheduler`.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Lifecycle {
    /// No webview. Last known count shown greyed.
    Unloaded,
    /// Webview created, navigating.
    Loading,
    /// Visible, memory target Normal.
    Active,
    /// Hidden, memory target Low, scripts still run.
    Background,
    /// Hidden, `TrySuspend` succeeded. Scripts paused.
    Suspended,
    /// Renderer process gone.
    Crashed,
    /// Turned off by the user. No webview.
    Disabled,
}

impl Lifecycle {
    /// Whether a webview exists in this state.
    pub fn has_webview(self) -> bool {
        matches!(
            self,
            Self::Loading | Self::Active | Self::Background | Self::Suspended | Self::Crashed
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The user selected this service.
    Activate,
    /// Startup preload of a notifications-on service.
    Preload,
    /// `NavigationCompleted`. `selected` = this is the currently selected service.
    NavigationCompleted {
        selected: bool,
    },
    /// Another service was activated.
    Deactivate,
    /// Scheduler: suspend timer fired and policy allows.
    SuspendDue,
    /// Result of `TrySuspend`.
    SuspendResult {
        suspended: bool,
    },
    /// Battery-saver duty cycle: resume briefly so badges sync.
    WakeForSync,
    /// Scheduler: unload (hibernate) timer fired and policy allows.
    UnloadDue,
    /// `ProcessFailed` with a render-process exit.
    ProcessFailed,
    /// `ProcessFailed` with `BrowserProcessExited`: all webviews are dead.
    BrowserProcessExited,
    /// Auto-reload after a crash, or the user pressed Reload.
    Reload,
    Disable,
    Enable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Create the webview in the service's profile, register handlers, add init scripts, navigate.
    CreateWebview {
        visible: bool,
    },
    SetVisible(bool),
    SetMemoryLow(bool),
    TrySuspend,
    Resume,
    /// Close the controller and drop the webview.
    Close,
    /// Reload the page in the existing webview.
    Reload,
    /// Start or restart idle timers for this service.
    StartIdleTimers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("event {event:?} is not valid in state {state:?}")]
pub struct InvalidTransition {
    pub state: Lifecycle,
    pub event: Event,
}

pub type Outcome = (Lifecycle, Vec<Effect>);

pub fn transition(state: Lifecycle, event: Event) -> Result<Outcome, InvalidTransition> {
    use Effect as F;
    use Event as E;
    use Lifecycle as L;

    let to_background = || {
        vec![
            F::SetVisible(false),
            F::SetMemoryLow(true),
            F::StartIdleTimers,
        ]
    };
    let to_active = || vec![F::SetMemoryLow(false), F::SetVisible(true)];

    let out = match (state, event) {
        (L::Unloaded, E::Activate) => (L::Loading, vec![F::CreateWebview { visible: true }]),
        (L::Unloaded, E::Preload) => (L::Loading, vec![F::CreateWebview { visible: false }]),

        (L::Loading, E::Activate) => (L::Loading, vec![F::SetVisible(true)]),
        (L::Loading, E::Deactivate) => (L::Loading, vec![F::SetVisible(false)]),
        (L::Loading, E::NavigationCompleted { selected: true }) => (L::Active, to_active()),
        (L::Loading, E::NavigationCompleted { selected: false }) => {
            (L::Background, to_background())
        }

        // Later navigations (in-page, redirects) don't change state.
        (L::Active | L::Background, E::NavigationCompleted { .. }) => (state, vec![]),

        (L::Active, E::Activate) => (L::Active, vec![]),
        (L::Active, E::Deactivate) => (L::Background, to_background()),

        (L::Background, E::Activate) => (L::Active, to_active()),
        (L::Background, E::Deactivate) => (L::Background, vec![]),
        (L::Background, E::SuspendDue) => (L::Background, vec![F::TrySuspend]),
        (L::Background, E::SuspendResult { suspended: true }) => (L::Suspended, vec![]),
        (L::Background, E::SuspendResult { suspended: false }) => (L::Background, vec![]),

        (L::Suspended, E::Activate) => {
            let mut fx = vec![F::Resume];
            fx.extend(to_active());
            (L::Active, fx)
        }
        (L::Suspended, E::Deactivate) => (L::Suspended, vec![]),
        (L::Suspended, E::WakeForSync) => (L::Background, vec![F::Resume, F::SetMemoryLow(true)]),

        (L::Background | L::Suspended, E::UnloadDue) => (L::Unloaded, vec![F::Close]),

        (L::Loading | L::Active | L::Background | L::Suspended, E::ProcessFailed) => {
            (L::Crashed, vec![F::SetVisible(false)])
        }
        (L::Crashed, E::Reload) => (L::Loading, vec![F::Reload]),
        (L::Crashed, E::Activate) => (L::Crashed, vec![F::SetVisible(false)]),
        (L::Crashed, E::Deactivate) => (L::Crashed, vec![F::SetVisible(false)]),
        (L::Loading | L::Active | L::Background, E::Reload) => (state, vec![F::Reload]),

        (s, E::BrowserProcessExited) if s.has_webview() => (L::Unloaded, vec![F::Close]),
        (L::Unloaded | L::Disabled, E::BrowserProcessExited) => (state, vec![]),

        (L::Disabled, E::Disable) => (L::Disabled, vec![]),
        (s, E::Disable) if s.has_webview() => (L::Disabled, vec![F::Close]),
        (L::Unloaded, E::Disable) => (L::Disabled, vec![]),
        (L::Disabled, E::Enable) => (L::Unloaded, vec![]),

        (L::Unloaded, E::Deactivate) => (L::Unloaded, vec![]),

        _ => return Err(InvalidTransition { state, event }),
    };
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use Effect as F;
    use Event as E;
    use Lifecycle as L;

    fn go(state: Lifecycle, event: Event) -> Outcome {
        transition(state, event).unwrap()
    }

    #[test]
    fn open_a_service() {
        assert_eq!(
            go(L::Unloaded, E::Activate),
            (L::Loading, vec![F::CreateWebview { visible: true }])
        );
        let (s, fx) = go(L::Loading, E::NavigationCompleted { selected: true });
        assert_eq!(s, L::Active);
        assert_eq!(fx, vec![F::SetMemoryLow(false), F::SetVisible(true)]);
    }

    #[test]
    fn preload_lands_in_background() {
        let (s, fx) = go(L::Unloaded, E::Preload);
        assert_eq!(
            (s, fx),
            (L::Loading, vec![F::CreateWebview { visible: false }])
        );
        let (s, fx) = go(L::Loading, E::NavigationCompleted { selected: false });
        assert_eq!(s, L::Background);
        assert!(fx.contains(&F::SetMemoryLow(true)));
    }

    #[test]
    fn suspend_round_trip() {
        assert_eq!(
            go(L::Background, E::SuspendDue),
            (L::Background, vec![F::TrySuspend])
        );
        assert_eq!(
            go(L::Background, E::SuspendResult { suspended: false }).0,
            L::Background
        );
        assert_eq!(
            go(L::Background, E::SuspendResult { suspended: true }).0,
            L::Suspended
        );
        let (s, fx) = go(L::Suspended, E::Activate);
        assert_eq!(s, L::Active);
        assert_eq!(fx.first(), Some(&F::Resume));
    }

    #[test]
    fn unload_and_crash() {
        assert_eq!(
            go(L::Suspended, E::UnloadDue),
            (L::Unloaded, vec![F::Close])
        );
        assert_eq!(go(L::Active, E::ProcessFailed).0, L::Crashed);
        assert_eq!(go(L::Crashed, E::Reload), (L::Loading, vec![F::Reload]));
    }

    #[test]
    fn disable_closes_only_when_loaded() {
        assert_eq!(go(L::Background, E::Disable), (L::Disabled, vec![F::Close]));
        assert_eq!(go(L::Unloaded, E::Disable), (L::Disabled, vec![]));
        assert_eq!(go(L::Disabled, E::Enable), (L::Unloaded, vec![]));
    }

    #[test]
    fn invalid_transitions_are_errors() {
        assert!(transition(L::Unloaded, E::SuspendDue).is_err());
        assert!(transition(L::Active, E::UnloadDue).is_err());
        assert!(transition(L::Disabled, E::Activate).is_err());
    }

    #[test]
    fn process_failed_hides_webview_from_every_loaded_state() {
        for state in [L::Loading, L::Active, L::Background, L::Suspended] {
            let Ok((next, fx)) = transition(state, E::ProcessFailed) else {
                panic!("ProcessFailed should succeed from {state:?}");
            };
            assert_eq!(next, L::Crashed);
            assert_eq!(fx, vec![F::SetVisible(false)]);
        }
    }

    #[test]
    fn crashed_activate_and_deactivate_keep_webview_hidden() {
        assert_eq!(
            transition(L::Crashed, E::Activate),
            Ok((L::Crashed, vec![F::SetVisible(false)]))
        );
        assert_eq!(
            transition(L::Crashed, E::Deactivate),
            Ok((L::Crashed, vec![F::SetVisible(false)]))
        );
    }

    #[test]
    fn browser_process_exited_closes_loaded_and_is_noop_otherwise() {
        for loaded in [
            L::Loading,
            L::Active,
            L::Background,
            L::Suspended,
            L::Crashed,
        ] {
            assert_eq!(
                transition(loaded, E::BrowserProcessExited),
                Ok((L::Unloaded, vec![F::Close]))
            );
        }
        assert_eq!(
            transition(L::Unloaded, E::BrowserProcessExited),
            Ok((L::Unloaded, vec![]))
        );
        assert_eq!(
            transition(L::Disabled, E::BrowserProcessExited),
            Ok((L::Disabled, vec![]))
        );
        // Recreated environment reloads via Activate / Preload.
        assert_eq!(
            transition(L::Unloaded, E::Activate),
            Ok((L::Loading, vec![F::CreateWebview { visible: true }]))
        );
        assert_eq!(
            transition(L::Unloaded, E::Preload),
            Ok((L::Loading, vec![F::CreateWebview { visible: false }]))
        );
    }
}
