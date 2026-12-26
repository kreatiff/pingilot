//! Missed-notifications inbox: what arrived while the user was not looking.
//!
//! SPEC: "Notification inbox". Memory only: entries hold message text from
//! untrusted pages, so this type is never serialized or written to disk, and
//! `Debug` redacts the text (CLAUDE.md: never log notification text).

use std::collections::VecDeque;
use std::fmt;

use crate::ServiceId;
use crate::notify::{DEDUP_WINDOW_MS, MAX_BODY_CHARS, truncate_chars};

pub const MAX_ENTRIES: usize = 200;
/// One noisy page must not push the other services' entries out.
pub const MAX_ENTRIES_PER_SERVICE: usize = 50;
pub const MAX_TITLE_CHARS: usize = 100;

/// A notification to record. `title` and `body` must already have gone through
/// `notify::display_text`, so hidden content never gets here.
pub struct NewEntry {
    pub service_id: ServiceId,
    pub title: String,
    pub body: String,
    pub tag: Option<String>,
    /// Unix time in milliseconds.
    pub received_at_ms: u64,
    pub held_by_dnd: bool,
    pub toast_id: Option<u64>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct InboxEntry {
    pub id: u64,
    pub service_id: ServiceId,
    pub title: String,
    pub body: String,
    pub tag: Option<String>,
    pub received_at_ms: u64,
    /// How many notifications with the same tag this entry stands for.
    pub count: u32,
    pub held_by_dnd: bool,
    pub read: bool,
    pub toast_id: Option<u64>,
}

impl fmt::Debug for InboxEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Title, body and tag come from the page: never print them.
        f.debug_struct("InboxEntry")
            .field("id", &self.id)
            .field("service_id", &self.service_id)
            .field("received_at_ms", &self.received_at_ms)
            .field("count", &self.count)
            .field("held_by_dnd", &self.held_by_dnd)
            .field("read", &self.read)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
pub struct Inbox {
    /// Newest first.
    entries: VecDeque<InboxEntry>,
    last_id: u64,
    changed: bool,
}

impl Inbox {
    /// Add a notification, or fold it into the entry it repeats.
    pub fn record(&mut self, new: NewEntry) {
        let title = truncate_chars(&new.title, MAX_TITLE_CHARS);
        let body = truncate_chars(&new.body, MAX_BODY_CHARS);
        let tag = new.tag.filter(|t| !t.is_empty());

        // The same notification can arrive twice (native event and JS fallback).
        let repeated = self.entries.iter_mut().find(|e| {
            e.service_id == new.service_id
                && e.tag == tag
                && e.title == title
                && e.body == body
                && new.received_at_ms.saturating_sub(e.received_at_ms) < DEDUP_WINDOW_MS
        });
        if let Some(entry) = repeated {
            entry.toast_id = new.toast_id.or(entry.toast_id);
            return;
        }

        self.changed = true;
        let previous = tag.as_ref().and_then(|tag| {
            let pos = self
                .entries
                .iter()
                .position(|e| e.service_id == new.service_id && e.tag.as_ref() == Some(tag))?;
            self.entries.remove(pos)
        });
        let (id, count, old_toast) = match previous {
            Some(old) => (old.id, old.count.saturating_add(1), old.toast_id),
            None => {
                self.last_id = self.last_id.saturating_add(1);
                (self.last_id, 1, None)
            }
        };
        self.entries.push_front(InboxEntry {
            id,
            service_id: new.service_id,
            title,
            body,
            tag,
            received_at_ms: new.received_at_ms,
            count,
            held_by_dnd: new.held_by_dnd,
            read: false,
            toast_id: new.toast_id.or(old_toast),
        });
        self.enforce_limits(new.service_id);
    }

    fn enforce_limits(&mut self, service_id: ServiceId) {
        let of_service = |e: &InboxEntry| e.service_id == service_id;
        if self.entries.iter().filter(|e| of_service(e)).count() > MAX_ENTRIES_PER_SERVICE
            && let Some(oldest) = self.entries.iter().rposition(of_service)
        {
            self.entries.remove(oldest);
        }
        self.entries.truncate(MAX_ENTRIES);
    }

    pub fn get(&self, id: u64) -> Option<&InboxEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Newest first.
    pub fn list(&self) -> impl Iterator<Item = &InboxEntry> {
        self.entries.iter()
    }

    pub fn unread_count(&self) -> usize {
        self.entries.iter().filter(|e| !e.read).count()
    }

    pub fn mark_read(&mut self, id: u64) {
        self.mark_read_where(|e| e.id == id);
    }

    pub fn mark_service_read(&mut self, service_id: ServiceId) {
        self.mark_read_where(|e| e.service_id == service_id);
    }

    fn mark_read_where(&mut self, matches: impl Fn(&InboxEntry) -> bool) {
        for entry in self.entries.iter_mut().filter(|e| !e.read && matches(e)) {
            entry.read = true;
            self.changed = true;
        }
    }

    pub fn dismiss(&mut self, id: u64) {
        self.remove_where(|e| e.id == id);
    }

    pub fn clear(&mut self) {
        self.remove_where(|_| true);
    }

    pub fn remove_service(&mut self, service_id: ServiceId) {
        self.remove_where(|e| e.service_id == service_id);
    }

    fn remove_where(&mut self, matches: impl Fn(&InboxEntry) -> bool) {
        let before = self.entries.len();
        self.entries.retain(|e| !matches(e));
        self.changed |= self.entries.len() != before;
    }

    /// "Show content" was turned off: replace the text of the entries already
    /// here with `title` and `body` (from `notify::display_text`).
    pub fn scrub_service(&mut self, service_id: ServiceId, title: &str, body: &str) {
        for entry in self
            .entries
            .iter_mut()
            .filter(|e| e.service_id == service_id)
        {
            entry.title = truncate_chars(title, MAX_TITLE_CHARS);
            entry.body = body.to_string();
            self.changed = true;
        }
    }

    /// Whether anything changed since the last call.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_entry(service_id: ServiceId, tag: Option<&str>, body: &str, at: u64) -> NewEntry {
        NewEntry {
            service_id,
            title: "Alice".into(),
            body: body.into(),
            tag: tag.map(str::to_owned),
            received_at_ms: at,
            held_by_dnd: false,
            toast_id: None,
        }
    }

    fn bodies(inbox: &Inbox) -> Vec<&str> {
        inbox.list().map(|e| e.body.as_str()).collect()
    }

    #[test]
    fn same_tag_replaces_moves_to_top_and_counts() {
        let (a, b) = (ServiceId::from_u128(1), ServiceId::from_u128(2));
        let mut inbox = Inbox::default();
        let mut first = new_entry(a, Some("dm"), "one", 0);
        first.toast_id = Some(7);
        inbox.record(first);
        inbox.record(new_entry(b, Some("dm"), "other service", 10));
        inbox.mark_service_read(a);
        inbox.record(new_entry(a, Some("dm"), "two", 20));

        assert_eq!(bodies(&inbox), ["two", "other service"]);
        let top = inbox
            .get(1)
            .map(|e| (e.count, e.read, e.toast_id, e.received_at_ms));
        // It keeps the toast it can still open.
        assert_eq!(top, Some((2, false, Some(7), 20)));
    }

    #[test]
    fn identical_text_within_two_seconds_is_one_entry() {
        let a = ServiceId::from_u128(1);
        for tag in [None, Some("dm")] {
            let mut inbox = Inbox::default();
            inbox.record(new_entry(a, tag, "hi", 0));
            inbox.record(new_entry(a, tag, "hi", 1_999));
            assert_eq!(inbox.list().map(|e| e.count).collect::<Vec<_>>(), [1]);
        }
    }

    #[test]
    fn untagged_entries_stay_separate() {
        let a = ServiceId::from_u128(1);
        let mut inbox = Inbox::default();
        inbox.record(new_entry(a, None, "one", 0));
        inbox.record(new_entry(a, Some(""), "two", 100));
        inbox.record(new_entry(a, None, "one", 3_000));
        assert_eq!(bodies(&inbox), ["one", "two", "one"]);
    }

    #[test]
    fn a_noisy_service_only_drops_its_own_entries() {
        let (noisy, quiet) = (ServiceId::from_u128(1), ServiceId::from_u128(2));
        let mut inbox = Inbox::default();
        inbox.record(new_entry(quiet, None, "keep me", 0));
        for i in 0..300 {
            inbox.record(new_entry(noisy, None, &i.to_string(), i));
        }
        assert_eq!(inbox.list().count(), MAX_ENTRIES_PER_SERVICE + 1);
        assert_eq!(bodies(&inbox)[0], "299");
        assert_eq!(bodies(&inbox)[MAX_ENTRIES_PER_SERVICE], "keep me");
    }

    #[test]
    fn total_is_capped_and_text_is_cut() {
        let mut inbox = Inbox::default();
        for service in 0..10 {
            for i in 0..40 {
                let mut e = new_entry(ServiceId::from_u128(service), None, &i.to_string(), i);
                e.title = "é".repeat(300);
                e.body.push_str(&"x".repeat(300));
                inbox.record(e);
            }
        }
        assert_eq!(inbox.list().count(), MAX_ENTRIES);
        for e in inbox.list() {
            assert_eq!(e.title.chars().count(), MAX_TITLE_CHARS);
            assert_eq!(e.body.chars().count(), MAX_BODY_CHARS);
        }
    }

    #[test]
    fn read_dismiss_clear_and_change_flag() {
        let (a, b) = (ServiceId::from_u128(1), ServiceId::from_u128(2));
        let mut inbox = Inbox::default();
        inbox.record(new_entry(a, None, "one", 0));
        inbox.record(new_entry(a, None, "two", 0));
        inbox.record(new_entry(b, None, "three", 0));
        assert!(inbox.take_changed());
        assert!(!inbox.take_changed());

        inbox.mark_read(1);
        assert_eq!(inbox.unread_count(), 2);
        inbox.mark_service_read(a);
        assert_eq!(inbox.unread_count(), 1);
        assert_eq!(inbox.list().count(), 3, "read entries stay in the list");
        assert!(inbox.take_changed());
        inbox.mark_service_read(a);
        inbox.dismiss(99);
        assert!(!inbox.take_changed(), "nothing happened");

        inbox.dismiss(1);
        assert!(inbox.get(1).is_none());
        inbox.remove_service(a);
        assert_eq!(bodies(&inbox), ["three"]);
        inbox.clear();
        assert_eq!(inbox.list().count(), 0);
        assert!(inbox.take_changed());
    }

    #[test]
    fn scrub_replaces_text_of_that_service_only() {
        let (a, b) = (ServiceId::from_u128(1), ServiceId::from_u128(2));
        let mut inbox = Inbox::default();
        inbox.record(new_entry(a, None, "secret", 0));
        inbox.record(new_entry(b, None, "public", 0));
        inbox.scrub_service(a, "Slack", "New message");
        assert_eq!(bodies(&inbox), ["public", "New message"]);
        assert_eq!(inbox.get(1).map(|e| e.title.as_str()), Some("Slack"));
    }

    #[test]
    fn debug_output_has_no_page_text() {
        let mut inbox = Inbox::default();
        let mut e = new_entry(
            ServiceId::from_u128(1),
            Some("tag-secret"),
            "body-secret",
            0,
        );
        e.title = "title-secret".into();
        inbox.record(e);
        let out = format!("{inbox:?}");
        assert!(out.contains("InboxEntry"));
        assert!(!out.contains("secret"), "{out}");
    }
}
