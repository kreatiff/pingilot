//! Quick switcher (`Ctrl+Shift+K`): fuzzy match and rank services.

use crate::ServiceId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: ServiceId,
    pub name: String,
    pub unread: u32,
}

/// Rank candidates for `query`.
///
/// - Empty query: every candidate, services with unread messages first (more
///   unread first), the rest in their original order.
/// - Otherwise only candidates whose name contains the query's letters in order
///   (case-insensitive, spaces in the query ignored), best match first. Ties go
///   to unread, then to original order, so the result is stable.
pub fn rank(query: &str, candidates: &[Candidate]) -> Vec<ServiceId> {
    let q: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();

    let mut rows: Vec<(usize, i64, &Candidate)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let score = if q.is_empty() { 0 } else { score(&q, &c.name)? };
            Some((i, score, c))
        })
        .collect();

    rows.sort_by(|(ia, sa, a), (ib, sb, b)| {
        sb.cmp(sa)
            .then_with(|| (b.unread > 0).cmp(&(a.unread > 0)))
            .then_with(|| {
                if q.is_empty() {
                    b.unread.cmp(&a.unread)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| ia.cmp(ib))
    });
    rows.into_iter().map(|(_, _, c)| c.id).collect()
}

/// Subsequence score, or `None` when `q` is not a subsequence of `name`.
fn score(q: &[char], name: &str) -> Option<i64> {
    let n: Vec<char> = name.chars().flat_map(char::to_lowercase).collect();
    let mut qi = 0;
    let mut score: i64 = 0;
    let mut prev: Option<usize> = None;
    for (i, c) in n.iter().enumerate() {
        if qi < q.len() && *c == q[qi] {
            score += 10;
            if i == 0 {
                score += 40;
            } else if !n[i - 1].is_alphanumeric() {
                score += 30;
            }
            if prev.is_some_and(|p| p + 1 == i) {
                score += 20;
            }
            prev = Some(i);
            qi += 1;
        }
    }
    if qi < q.len() {
        return None;
    }
    // A contiguous match beats a scattered one with the same letters.
    if contains(&n, q) {
        score += 50;
    }
    // Prefer shorter names on otherwise equal scores.
    Some(score * 100 - i64::try_from(n.len()).unwrap_or(i64::MAX / 200))
}

fn contains(hay: &[char], needle: &[char]) -> bool {
    needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use uuid::Uuid;

    fn c(name: &str, unread: u32) -> Candidate {
        Candidate {
            id: Uuid::now_v7(),
            name: name.into(),
            unread,
        }
    }

    fn names<'a>(order: &[ServiceId], list: &'a [Candidate]) -> Vec<&'a str> {
        order
            .iter()
            .map(|id| list.iter().find(|c| c.id == *id).unwrap().name.as_str())
            .collect()
    }

    #[test]
    fn empty_query_puts_unread_first_then_original_order() {
        let list = [
            c("Gmail", 0),
            c("Slack", 3),
            c("Notion", 0),
            c("WhatsApp", 12),
            c("Linear", 3),
        ];
        let got = rank("", &list);
        assert_eq!(
            names(&got, &list),
            ["WhatsApp", "Slack", "Linear", "Gmail", "Notion"]
        );
        assert_eq!(rank("   ", &list), got, "whitespace is an empty query");
        assert!(rank("", &[]).is_empty());
    }

    #[test]
    fn filters_to_subsequence_matches_case_insensitively() {
        let list = [c("Gmail", 0), c("Google Calendar", 0), c("Slack", 0)];
        assert_eq!(names(&rank("gml", &list), &list), ["Gmail"]);
        assert_eq!(names(&rank("GCAL", &list), &list), ["Google Calendar"]);
        assert!(rank("zzz", &list).is_empty());
        // Letters must appear in order.
        assert!(rank("lmg", &list).is_empty());
    }

    #[test]
    fn prefix_and_word_starts_beat_scattered_matches() {
        let list = [
            c("Whatsapp Business", 0),
            c("Slack", 0),
            c("Sales Calendar", 0),
            c("Disk Panel", 0),
        ];
        // "sl" is a prefix of Slack, a word start plus a letter in Sales Calendar,
        // and scattered in Disk Panel.
        let got = names(&rank("sl", &list), &list);
        assert_eq!(got[0], "Slack");
        assert_eq!(got.len(), 3);
        assert!(!got.contains(&"Whatsapp Business"));
    }

    #[test]
    fn contiguous_beats_scattered_and_shorter_beats_longer() {
        let list = [c("Task Manager", 0), c("Mail", 0), c("Gmail Admin", 0)];
        let got = names(&rank("mail", &list), &list);
        assert_eq!(got, ["Mail", "Gmail Admin"]);
        let tie = [c("Mailbox Pro", 0), c("Mailbox", 0)];
        assert_eq!(
            names(&rank("mailbox", &tie), &tie),
            ["Mailbox", "Mailbox Pro"]
        );
    }

    #[test]
    fn unread_breaks_score_ties_and_order_is_stable() {
        let list = [
            c("Chat A", 0),
            c("Chat B", 5),
            c("Chat C", 0),
            c("Chat D", 0),
        ];
        let got = names(&rank("chat", &list), &list);
        assert_eq!(got, ["Chat B", "Chat A", "Chat C", "Chat D"]);
        // Ranking twice gives the same answer.
        assert_eq!(rank("chat", &list), rank("chat", &list));
    }

    #[test]
    fn a_much_better_match_beats_unread() {
        let list = [c("Slack", 0), c("Stack Overflow", 9)];
        let got = names(&rank("slack", &list), &list);
        assert_eq!(got, ["Slack"]);
        let list = [c("Gmail", 0), c("Google Mail Archive", 9)];
        let got = names(&rank("gmail", &list), &list);
        assert_eq!(got[0], "Gmail");
    }

    #[test]
    fn handles_unicode_and_spaces_in_the_query() {
        let list = [c("Épicerie", 0), c("Google Drive", 0)];
        assert_eq!(names(&rank("épi", &list), &list), ["Épicerie"]);
        assert_eq!(names(&rank("goo dri", &list), &list), ["Google Drive"]);
        assert_eq!(names(&rank("ÉPI", &list), &list), ["Épicerie"]);
    }
}
