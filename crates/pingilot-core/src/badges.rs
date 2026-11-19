//! Unread counts: the title fallback parser, totals and badge labels.
//!
//! SPEC: "Unread counts, badges and tray".

use serde::{Deserialize, Serialize};

use crate::config::BadgePrefs;

/// Counts are clamped to this range (SPEC: bridge receiving rules).
pub const MAX_COUNT: u32 = 99_999;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Unread {
    /// DMs and mentions.
    pub direct: u32,
    /// Other activity, shown as a dot.
    pub indirect: u32,
}

impl Unread {
    pub const ZERO: Unread = Unread {
        direct: 0,
        indirect: 0,
    };

    /// Build from untrusted numbers, clamping each to `0..=MAX_COUNT`.
    pub fn clamped(direct: i64, indirect: i64) -> Self {
        let clamp = |n: i64| u32::try_from(n.clamp(0, i64::from(MAX_COUNT))).unwrap_or(0);
        Self {
            direct: clamp(direct),
            indirect: clamp(indirect),
        }
    }

    pub fn is_zero(self) -> bool {
        self.direct == 0 && self.indirect == 0
    }

    /// Apply a service's badge preferences.
    pub fn visible(self, prefs: &BadgePrefs) -> Self {
        Self {
            direct: if prefs.direct { self.direct } else { 0 },
            indirect: if prefs.indirect { self.indirect } else { 0 },
        }
    }
}

/// Title fallback rule (SPEC "Title fallback rule"):
/// - match the first `(...)` in the title;
/// - `•` means indirect = 1;
/// - otherwise join all digits in the group ("(1,234)" gives 1234), no digits gives 0;
/// - no match gives zero.
pub fn parse_title(title: &str) -> Unread {
    let Some(open) = title.find('(') else {
        return Unread::ZERO;
    };
    let rest = &title[open + 1..];
    let Some(close) = rest.find(')') else {
        return Unread::ZERO;
    };
    let group = rest[..close].trim();
    if group == "\u{2022}" {
        return Unread {
            direct: 0,
            indirect: 1,
        };
    }
    let digits: String = group.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return Unread::ZERO;
    }
    let n = digits.parse::<u64>().unwrap_or(u64::MAX);
    Unread::clamped(i64::try_from(n).unwrap_or(i64::MAX), 0)
}

/// Sum the counts of services that are included in the total.
pub fn total<'a>(items: impl IntoIterator<Item = (Unread, &'a BadgePrefs)>) -> Unread {
    items
        .into_iter()
        .filter(|(_, prefs)| prefs.include_in_total)
        .map(|(unread, prefs)| unread.visible(prefs))
        .fold(Unread::ZERO, |acc, u| Unread {
            direct: acc.direct.saturating_add(u.direct).min(MAX_COUNT),
            indirect: acc.indirect.saturating_add(u.indirect).min(MAX_COUNT),
        })
}

/// What the taskbar overlay shows (SPEC "Badge display").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Overlay {
    None,
    /// 1 to 99.
    Count(u32),
    /// 100 or more: a filled dot.
    Many,
    /// Indirect activity only: a small dot.
    Activity,
}

pub fn overlay(total: Unread) -> Overlay {
    match total.direct {
        0 if total.indirect > 0 => Overlay::Activity,
        0 => Overlay::None,
        n @ 1..=99 => Overlay::Count(n),
        _ => Overlay::Many,
    }
}

/// Sidebar label: "", "•", "1".."99", or "99+".
pub fn sidebar_label(unread: Unread) -> String {
    match unread.direct {
        0 if unread.indirect > 0 => "\u{2022}".into(),
        0 => String::new(),
        n @ 1..=99 => n.to_string(),
        _ => "99+".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(direct: u32, indirect: u32) -> Unread {
        Unread { direct, indirect }
    }

    #[test]
    fn title_parser() {
        assert_eq!(parse_title("(3) Inbox"), u(3, 0));
        assert_eq!(parse_title("Inbox (12) - Gmail"), u(12, 0));
        assert_eq!(parse_title("(1,234) Inbox"), u(1234, 0));
        assert_eq!(parse_title("(\u{2022}) Slack"), u(0, 1));
        assert_eq!(parse_title("( \u{2022} ) Slack"), u(0, 1));
        assert_eq!(parse_title("Re: (no subject)"), u(0, 0));
        assert_eq!(parse_title("WhatsApp"), u(0, 0));
        assert_eq!(parse_title("broken (5"), u(0, 0));
        assert_eq!(parse_title("(1) first (2) second"), u(1, 0));
        assert_eq!(
            parse_title("(99999999999999999999999) huge"),
            u(MAX_COUNT, 0)
        );
        assert_eq!(parse_title(""), u(0, 0));
    }

    #[test]
    fn clamping() {
        assert_eq!(Unread::clamped(-5, 3), u(0, 3));
        assert_eq!(Unread::clamped(i64::MAX, i64::MIN), u(MAX_COUNT, 0));
    }

    #[test]
    fn totals_respect_prefs() {
        let all = BadgePrefs::default();
        let excluded = BadgePrefs {
            include_in_total: false,
            ..all
        };
        let no_indirect = BadgePrefs {
            indirect: false,
            ..all
        };
        let t = total([
            (u(2, 5), &all),
            (u(10, 0), &excluded),
            (u(1, 7), &no_indirect),
        ]);
        assert_eq!(t, u(3, 5));
    }

    #[test]
    fn overlay_and_labels() {
        assert_eq!(overlay(u(0, 0)), Overlay::None);
        assert_eq!(overlay(u(0, 4)), Overlay::Activity);
        assert_eq!(overlay(u(7, 4)), Overlay::Count(7));
        assert_eq!(overlay(u(100, 0)), Overlay::Many);
        assert_eq!(sidebar_label(u(0, 0)), "");
        assert_eq!(sidebar_label(u(0, 2)), "\u{2022}");
        assert_eq!(sidebar_label(u(42, 0)), "42");
        assert_eq!(sidebar_label(u(100, 0)), "99+");
    }
}
