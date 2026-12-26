//! Pure notification evaluation, do-not-disturb schedules, and privacy rules.
//!
//! SPEC: "Notifications".

use crate::config::{Dnd, NotificationPrefs};

pub const DEDUP_WINDOW_MS: u64 = 2_000;
pub const MAX_BODY_CHARS: usize = 200;

/// Returns whether Do Not Disturb is active manually or under a daily schedule.
/// `minute_of_day` is minutes after local midnight (`0..1440`).
pub fn is_dnd_active(dnd: &Dnd, minute_of_day: u16) -> bool {
    if dnd.enabled {
        return true;
    }
    let Some(sched) = dnd.schedule else {
        return false;
    };
    if sched.start_minute == sched.end_minute {
        return false;
    }
    if sched.start_minute < sched.end_minute {
        minute_of_day >= sched.start_minute && minute_of_day < sched.end_minute
    } else {
        // Wraps past midnight, e.g. 22:00 (1320) to 07:00 (420).
        minute_of_day >= sched.start_minute || minute_of_day < sched.end_minute
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastSpec {
    pub title: String,
    pub body: String,
    pub silent: bool,
    pub flash_taskbar: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotifyDecision {
    Show(ToastSpec),
    Suppress {
        reason: SuppressReason,
        flash_taskbar: bool,
    },
    Deduplicate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuppressReason {
    /// Notifications are off for this service.
    Muted,
    /// Do not disturb is on, manually or by schedule.
    Dnd,
}

pub struct NotifyInput<'a> {
    pub service_name: &'a str,
    pub prefs: &'a NotificationPrefs,
    pub recipe_has_notification_sound: bool,
    pub dnd: &'a Dnd,
    pub minute_of_day: u16,
    pub window_focused: bool,
    pub flash_taskbar_setting: bool,
    pub is_duplicate_within_2s: bool,
    pub raw_title: &'a str,
    pub raw_body: &'a str,
    pub raw_silent: bool,
}

/// Apply the SPEC "Notifications" rule table in order.
pub fn evaluate_notification(input: &NotifyInput<'_>) -> NotifyDecision {
    if !input.prefs.enabled {
        return NotifyDecision::Suppress {
            reason: SuppressReason::Muted,
            flash_taskbar: false,
        };
    }

    let want_flash = !input.window_focused && input.flash_taskbar_setting;
    if is_dnd_active(input.dnd, input.minute_of_day) {
        return NotifyDecision::Suppress {
            reason: SuppressReason::Dnd,
            flash_taskbar: want_flash,
        };
    }

    if input.is_duplicate_within_2s {
        return NotifyDecision::Deduplicate;
    }

    let (title, body) = display_text(
        input.prefs,
        input.service_name,
        input.raw_title,
        input.raw_body,
    );

    let silent = input.raw_silent || !input.prefs.sound || input.recipe_has_notification_sound;

    NotifyDecision::Show(ToastSpec {
        title,
        body,
        silent,
        flash_taskbar: want_flash,
    })
}

/// The title and body the user may see, after the "show content" privacy rule.
/// Toasts and the inbox both use this, so they cannot disagree.
pub fn display_text(
    prefs: &NotificationPrefs,
    service_name: &str,
    raw_title: &str,
    raw_body: &str,
) -> (String, String) {
    if prefs.show_content {
        (
            raw_title.to_string(),
            truncate_chars(raw_body, MAX_BODY_CHARS),
        )
    } else {
        (service_name.to_string(), "New message".to_string())
    }
}

pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        text.chars().take(max_chars).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DndSchedule;

    fn base_input<'a>(prefs: &'a NotificationPrefs, dnd: &'a Dnd) -> NotifyInput<'a> {
        NotifyInput {
            service_name: "Slack",
            prefs,
            recipe_has_notification_sound: false,
            dnd,
            minute_of_day: 600,
            window_focused: false,
            flash_taskbar_setting: true,
            is_duplicate_within_2s: false,
            raw_title: "Alice",
            raw_body: "Hey there",
            raw_silent: false,
        }
    }

    #[test]
    fn mute_and_dnd_suppress_as_specified() {
        let mut prefs = NotificationPrefs::default();
        let mut dnd = Dnd::default();

        prefs.enabled = false;
        assert_eq!(
            evaluate_notification(&base_input(&prefs, &dnd)),
            NotifyDecision::Suppress {
                reason: SuppressReason::Muted,
                flash_taskbar: false
            }
        );

        prefs.enabled = true;
        dnd.enabled = true;
        assert_eq!(
            evaluate_notification(&base_input(&prefs, &dnd)),
            NotifyDecision::Suppress {
                reason: SuppressReason::Dnd,
                flash_taskbar: true
            }
        );
    }

    #[test]
    fn dnd_schedule_handles_same_day_and_midnight_wrap() {
        let same_day = Dnd {
            enabled: false,
            schedule: Some(DndSchedule {
                start_minute: 540,
                end_minute: 1020,
            }),
            hide_badges: false,
        };
        assert!(!is_dnd_active(&same_day, 539));
        assert!(is_dnd_active(&same_day, 540));
        assert!(!is_dnd_active(&same_day, 1020));

        let overnight = Dnd {
            enabled: false,
            schedule: Some(DndSchedule {
                start_minute: 1320,
                end_minute: 420,
            }),
            hide_badges: false,
        };
        assert!(is_dnd_active(&overnight, 1380));
        assert!(is_dnd_active(&overnight, 120));
        assert!(!is_dnd_active(&overnight, 700));
    }

    #[test]
    fn privacy_sound_truncation_and_dedup() {
        let mut prefs = NotificationPrefs::default();
        let dnd = Dnd::default();

        let mut dup = base_input(&prefs, &dnd);
        dup.is_duplicate_within_2s = true;
        assert_eq!(evaluate_notification(&dup), NotifyDecision::Deduplicate);

        prefs.show_content = false;
        prefs.sound = false;
        assert_eq!(
            evaluate_notification(&base_input(&prefs, &dnd)),
            NotifyDecision::Show(ToastSpec {
                title: "Slack".into(),
                body: "New message".into(),
                silent: true,
                flash_taskbar: true,
            })
        );

        prefs.show_content = true;
        prefs.sound = true;
        let long_body = "x".repeat(250);
        let mut long_in = base_input(&prefs, &dnd);
        long_in.raw_body = &long_body;
        long_in.recipe_has_notification_sound = true;
        long_in.window_focused = true;
        assert_eq!(
            evaluate_notification(&long_in),
            NotifyDecision::Show(ToastSpec {
                title: "Alice".into(),
                body: "x".repeat(MAX_BODY_CHARS),
                silent: true,
                flash_taskbar: false,
            })
        );
    }
}
