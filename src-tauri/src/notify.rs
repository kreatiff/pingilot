//! Notification evaluation, deduplication, click routing, and Windows toast display.
//!
//! Pure evaluation rules live in `pingilot_core::notify`. This module tracks
//! in-flight notification IDs (native WebView2 notifications and JS-shim fallback
//! notifications), deduplicates duplicates within 2 seconds, dispatches native
//! Windows toasts when available, and routes toast clicks back to the originating
//! service. Notification titles and bodies are NEVER logged (CLAUDE.md privacy).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use pingilot_core::ServiceId;
use pingilot_core::notify::{
    DEDUP_WINDOW_MS, NotifyDecision, NotifyInput, SuppressReason, ToastSpec, evaluate_notification,
};

use crate::state::AppState;

const ACTIVE_TTL: Duration = Duration::from_secs(600);
const DEDUP_TTL: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationSource {
    Native { notification_id: u64 },
    JsFallback { tag: Option<String> },
}

impl NotificationSource {
    fn native_id(&self) -> Option<u64> {
        match self {
            Self::Native { notification_id } => Some(*notification_id),
            Self::JsFallback { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveNotification {
    pub service_id: ServiceId,
    pub source: NotificationSource,
    pub shown_at: Instant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClickAction {
    Native(u64),
    JsFallback { tag: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotifyOutcome {
    Shown {
        toast_id: u64,
        spec: ToastSpec,
        report_shown: Option<u64>,
    },
    Suppressed {
        reason: SuppressReason,
        flash_taskbar: bool,
        report_closed: Option<u64>,
    },
    Deduplicated {
        report_closed: Option<u64>,
    },
}

#[derive(Debug, Default)]
pub struct NotificationManager {
    next_toast_id: u64,
    active: HashMap<u64, ActiveNotification>,
    dedup: HashMap<(ServiceId, Option<String>), Instant>,
}

impl NotificationManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluate an incoming notification against per-service prefs, DND, privacy,
    /// sound, and 2-second deduplication, updating active/dedup maps when shown.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_incoming(
        &mut self,
        state: &AppState,
        service_id: ServiceId,
        source: NotificationSource,
        title: &str,
        body: &str,
        tag: Option<&str>,
        page_silent: bool,
        window_focused: bool,
        minute_of_day: u16,
        now: Instant,
    ) -> NotifyOutcome {
        self.prune(now);

        let (service_name, prefs, dnd, flash_taskbar_setting, recipe_has_sound) = {
            let cfg = state.read_config();
            let Some(svc) = cfg.services.iter().find(|s| s.id == service_id) else {
                // Removed while its last messages were still queued: treat it as muted.
                return NotifyOutcome::Suppressed {
                    reason: SuppressReason::Muted,
                    flash_taskbar: false,
                    report_closed: source.native_id(),
                };
            };
            let recipe_has_sound = state
                .recipes()
                .get(&svc.recipe_id)
                .is_some_and(|r| r.manifest.config.has_notification_sound);
            (
                svc.name.clone(),
                svc.notifications,
                cfg.settings.dnd,
                cfg.settings.flash_taskbar,
                recipe_has_sound,
            )
        };

        let dedup_key = (service_id, tag.map(str::to_owned));
        let is_duplicate_within_2s = self.dedup.get(&dedup_key).is_some_and(|prev| {
            now.saturating_duration_since(*prev) < Duration::from_millis(DEDUP_WINDOW_MS)
        });

        let decision = evaluate_notification(&NotifyInput {
            service_name: &service_name,
            prefs: &prefs,
            recipe_has_notification_sound: recipe_has_sound,
            dnd: &dnd,
            minute_of_day,
            window_focused,
            flash_taskbar_setting,
            is_duplicate_within_2s,
            raw_title: title,
            raw_body: body,
            raw_silent: page_silent,
        });

        match decision {
            NotifyDecision::Show(spec) => {
                self.dedup.insert(dedup_key, now);
                self.next_toast_id = self.next_toast_id.saturating_add(1);
                let toast_id = self.next_toast_id;
                let report_shown = source.native_id();
                self.active.insert(
                    toast_id,
                    ActiveNotification {
                        service_id,
                        source,
                        shown_at: now,
                    },
                );
                NotifyOutcome::Shown {
                    toast_id,
                    spec,
                    report_shown,
                }
            }
            NotifyDecision::Suppress {
                reason,
                flash_taskbar,
            } => NotifyOutcome::Suppressed {
                reason,
                flash_taskbar,
                report_closed: source.native_id(),
            },
            NotifyDecision::Deduplicate => NotifyOutcome::Deduplicated {
                report_closed: source.native_id(),
            },
        }
    }

    pub fn close_native(&mut self, service_id: ServiceId, notification_id: u64) {
        self.active.retain(|_, entry| {
            !(entry.service_id == service_id
                && entry.source == NotificationSource::Native { notification_id })
        });
    }

    pub fn activate_toast(&mut self, toast_id: u64) -> Option<(ServiceId, ClickAction)> {
        let entry = self.active.remove(&toast_id)?;
        let action = match entry.source {
            NotificationSource::Native { notification_id } => ClickAction::Native(notification_id),
            NotificationSource::JsFallback { tag } => ClickAction::JsFallback { tag },
        };
        Some((entry.service_id, action))
    }

    #[cfg(test)]
    pub fn active_count(&self) -> usize {
        self.active.len()
    }

    fn prune(&mut self, now: Instant) {
        self.active
            .retain(|_, entry| now.saturating_duration_since(entry.shown_at) < ACTIVE_TTL);
        self.dedup
            .retain(|_, ts| now.saturating_duration_since(*ts) < DEDUP_TTL);
    }
}

/// Minutes since local midnight (`0..1440`) for DND schedule evaluation.
pub fn local_minute_of_day() -> u16 {
    let now = jiff::ZonedDateTime::now();
    u16::try_from(i16::from(now.hour()) * 60 + i16::from(now.minute())).unwrap_or(0)
}

#[cfg(windows)]
static REGISTER_AUMID: std::sync::Once = std::sync::Once::new();

#[cfg(windows)]
pub fn ensure_aumid_registered(app: &tauri::AppHandle) {
    use tauri::Manager as _;

    REGISTER_AUMID.call_once(|| {
        // Installed (release) builds get their toast identity from the installer's
        // Start menu shortcut; only dev builds need the registry fallback.
        if !cfg!(debug_assertions) {
            pingilot_win::host::set_process_aumid(app.config().identifier.as_str());
            return;
        }
        const TOAST_ICON: &[u8] = include_bytes!("../icons/128x128.png");
        let icon_path = app.path().app_data_dir().ok().and_then(|dir| {
            let _ = std::fs::create_dir_all(&dir);
            let dest = dir.join("toast-icon.png");
            // Rewrite it when the app icon has changed, not only when it is missing.
            if std::fs::read(&dest).is_ok_and(|current| current == TOAST_ICON)
                || std::fs::write(&dest, TOAST_ICON).is_ok()
            {
                Some(dest)
            } else {
                None
            }
        });
        pingilot_win::host::register_aumid(
            app.config().identifier.as_str(),
            "Pingilot",
            icon_path.as_deref(),
        );
    });
}

#[cfg(not(windows))]
pub fn ensure_aumid_registered(_app: &tauri::AppHandle) {}

#[cfg(windows)]
pub fn show_os_toast(app: &tauri::AppHandle, toast_id: u64, spec: &ToastSpec) {
    use tauri_winrt_notification::{Sound, Toast};

    ensure_aumid_registered(app);

    let build_toast = |app_id: &str| {
        let mut toast = Toast::new(app_id).title(&spec.title);
        if !spec.body.is_empty() {
            toast = toast.text1(&spec.body);
        }
        toast = toast.sound(if spec.silent {
            None
        } else {
            Some(Sound::Default)
        });
        let app_handle = app.clone();
        toast.on_activated(move |_arg| {
            let app_for_main = app_handle.clone();
            let _ = app_handle.run_on_main_thread(move || {
                if let Err(err) =
                    crate::services::manager::runtime::click_toast(&app_for_main, toast_id)
                {
                    tracing::debug!(toast_id, ?err, "toast click routing ignored");
                }
                crate::app::focus_main(&app_for_main);
            });
            Ok(())
        })
    };

    let primary_id = app.config().identifier.as_str();
    if build_toast(primary_id).show().is_ok() {
        return;
    }
    if let Err(err) = build_toast(Toast::POWERSHELL_APP_ID).show() {
        tracing::debug!(
            toast_id,
            ?err,
            "WinRT toast display unavailable in this session"
        );
    }
}

#[cfg(not(windows))]
pub fn show_os_toast(_app: &tauri::AppHandle, _toast_id: u64, _spec: &ToastSpec) {}

#[cfg(test)]
mod tests {
    use pingilot_core::config::{Config, NotificationPrefs, ServiceConfig};

    use super::*;

    fn test_state() -> (tempfile::TempDir, AppState, ServiceId) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let mut cfg = Config::default();
        let mut svc = ServiceConfig::new("custom", "Slack", "https://app.slack.com");
        svc.id = uuid::Uuid::now_v7();
        let id = svc.id;
        cfg.services.push(svc);
        pingilot_core::config::save(&path, &cfg).expect("save");
        (dir, AppState::load(path), id)
    }

    #[test]
    fn handles_show_mute_dnd_privacy_dedup_and_click() {
        let (_dir, state, id) = test_state();
        let mut mgr = NotificationManager::new();
        let t0 = Instant::now();

        // Normal show + native click routing.
        let outcome = mgr.handle_incoming(
            &state,
            id,
            NotificationSource::Native {
                notification_id: 11,
            },
            "Alice",
            "Hey there",
            Some("dm-1"),
            false,
            false,
            600,
            t0,
        );
        let toast_id = match outcome {
            NotifyOutcome::Shown {
                toast_id,
                spec,
                report_shown,
            } => {
                assert_eq!(spec.title, "Alice");
                assert_eq!(spec.body, "Hey there");
                assert!(!spec.silent);
                assert_eq!(report_shown, Some(11));
                toast_id
            }
            other => panic!("expected Shown, got {other:?}"),
        };

        // Within 2s with same tag -> Deduplicated.
        let dup = mgr.handle_incoming(
            &state,
            id,
            NotificationSource::JsFallback {
                tag: Some("dm-1".into()),
            },
            "Alice",
            "Hey there",
            Some("dm-1"),
            false,
            false,
            600,
            t0 + Duration::from_millis(500),
        );
        assert_eq!(
            dup,
            NotifyOutcome::Deduplicated {
                report_closed: None
            }
        );

        // Clicking toast returns service + Native(11) and removes active entry.
        assert_eq!(
            mgr.activate_toast(toast_id),
            Some((id, ClickAction::Native(11)))
        );
        assert_eq!(mgr.activate_toast(toast_id), None);

        // After 2s -> shown again cleanly, privacy hides content.
        state.set_service_notifications(
            id,
            NotificationPrefs {
                enabled: true,
                sound: false,
                show_content: false,
            },
        );
        let priv_out = mgr.handle_incoming(
            &state,
            id,
            NotificationSource::Native {
                notification_id: 12,
            },
            "Secret Title",
            "Secret Body",
            Some("dm-1"),
            false,
            true,
            600,
            t0 + Duration::from_secs(3),
        );
        match priv_out {
            NotifyOutcome::Shown { spec, .. } => {
                assert_eq!(spec.title, "Slack");
                assert_eq!(spec.body, "New message");
                assert!(spec.silent);
                assert!(!spec.flash_taskbar);
            }
            other => panic!("expected Shown, got {other:?}"),
        }
        mgr.close_native(id, 12);
        assert_eq!(mgr.active_count(), 0);

        // DND suppresses but preserves taskbar flash when unfocused.
        state.set_dnd_enabled(true);
        let dnd_out = mgr.handle_incoming(
            &state,
            id,
            NotificationSource::Native {
                notification_id: 13,
            },
            "Hi",
            "Body",
            None,
            false,
            false,
            600,
            t0 + Duration::from_secs(4),
        );
        assert_eq!(
            dnd_out,
            NotifyOutcome::Suppressed {
                reason: SuppressReason::Dnd,
                flash_taskbar: true,
                report_closed: Some(13),
            }
        );

        // Muted service suppresses without flashing.
        state.set_dnd_enabled(false);
        state.set_service_notifications(
            id,
            NotificationPrefs {
                enabled: false,
                sound: true,
                show_content: true,
            },
        );
        let mute_out = mgr.handle_incoming(
            &state,
            id,
            NotificationSource::Native {
                notification_id: 14,
            },
            "Hi",
            "Body",
            None,
            false,
            false,
            600,
            t0 + Duration::from_secs(5),
        );
        assert_eq!(
            mute_out,
            NotifyOutcome::Suppressed {
                reason: SuppressReason::Muted,
                flash_taskbar: false,
                report_closed: Some(14),
            }
        );
    }
}
