# Missed notifications inbox

Goal: a list of the notifications that arrived while you were not looking at that service,
including the ones do not disturb held back. Click one to go to its service.

Status: built on `feat/notification-inbox`; the checks that need the window in front are open, see
`docs/testing/notification-inbox.md`. Post-v1 feature: `docs/SPEC.md` gets a new "Notification inbox"
part under "Notifications" in the same commit as the first behaviour change.

## Starting point (checked in the code)

- Every notification passes through `ServiceManager::evaluate_notification`
  (`src-tauri/src/services/manager.rs`), then `NotificationManager::handle_incoming`
  (`src-tauri/src/notify.rs`), then the pure rules in `pingilot-core::notify`. One place to record.
- Do not disturb returns `Suppress` and the title and body are dropped.
- Hidden services do not raise WebView2's native event, so most missed notifications arrive through
  the JS fallback, with an optional `tag`.
- A service with notifications off has the web permission denied, so there is usually nothing to
  record for it.
- A toast stays clickable for 10 minutes (`ACTIVE_TTL`), then its entry is gone.
- Service webviews cover everything right of the rail. A screen there must go through
  `syncModalState` / `setModalOpen`, like the quick switcher and Settings.

## Behaviour

**What is recorded**

| Case | In the inbox? |
| --- | --- |
| Toast shown | Yes, unless the service was on screen |
| Held back by do not disturb | Yes, unless the service was on screen; marked "Held by do not disturb" |
| Service notifications off | No |
| Same service and same non-empty tag as an existing entry | Replaces its text, moves it to the top, marks it unread, adds one to its count |
| No tag, same text from the same service within 2 s | Skipped as a duplicate |
| No tag, different text | Always its own entry |

"On screen" means: the window is focused, the service is active, and no Pingilot screen covers it.

**Read and removed**

- Clicking an entry marks it read and opens its service.
- Opening a service, or focusing the window while it is on screen, marks its entries read. They stay
  in the list, dimmed.
- Each entry has a dismiss button. "Clear all" empties the list.
- A page closing its own notification does not remove the entry: many pages close them on a timer,
  so it does not mean the message was read.
- Removing or disabling a service deletes its entries.

**Privacy**

- Memory only. Never written to disk, exported or logged. Quitting clears it.
- With "show content" off, only the service name and "New message" are stored; the real text is
  never kept. Turning "show content" off also scrubs that service's existing entries.
- `InboxEntry` gets a hand-written `Debug` that redacts title, body and tag, so a stray `?entry` in
  a log line cannot leak them.
- Events carry the unread count only. The sidebar fetches entries with a command.
- The UI renders titles and bodies as text, never `{@html}`. They come from untrusted pages.

**Limits**: 200 entries, at most 50 per service so one noisy page cannot push the others out, title
cut to 100 characters and body to 200. The oldest entry goes first.

## Design

**`crates/pingilot-core/src/inbox.rs`** (new, pure)

```rust
pub struct InboxEntry {
    pub id: u64,
    pub service_id: ServiceId,
    pub title: String,
    pub body: String,
    pub tag: Option<String>,
    pub received_at_ms: u64, // Unix time, passed in by the caller
    pub count: u32,
    pub held_by_dnd: bool,
    pub read: bool,
    pub toast_id: Option<u64>,
}
```

`Inbox`: `record`, `get`, `list` (newest first), `mark_read`, `mark_service_read`, `dismiss`,
`clear`, `remove_service`, `scrub_service`, `unread_count`.

**`crates/pingilot-core/src/notify.rs`**: move the privacy and truncation step into a shared
`display_text(prefs, service_name, title, body)`, used by both the toast and the inbox, so the two
cannot disagree. `Suppress` gains a reason (`Muted` or `Dnd`).

**`src-tauri`**

- `state.rs`: `inbox: Mutex<Inbox>` on `AppState`, next to `pending_prompts`, so commands can read
  it without a trip to the UI thread.
- `services/manager.rs`: record in `evaluate_notification`; mark read in `activate`. Set a
  "changed" flag that `flush_side_effects` turns into one `inbox-changed` event.
- `services/manager/edit.rs`: drop entries on remove and disable.
- `app.rs`: handle `WindowEvent::Focused` (not handled before) to mark the on-screen service read.
  Focus is read with `GetForegroundWindow` in `pingilot-win`, and again on each scheduler tick.
- `ui_api.rs`, registered in `lib.rs`: `list_inbox`, `open_inbox_entry`, `dismiss_inbox_entry`,
  `clear_inbox`. `update_service_notifications` scrubs when content is turned off.

**Opening an entry**

1. If its native WebView2 notification is still alive, report the click to it.
2. Otherwise activate the service. If the entry has a tag and the webview was already loaded, also
   send `notificationClick` with `strict: true`, so the page can open the right conversation.
3. Otherwise only the service opens.

`strict` is needed because `fireClick` in `inject/notification-shim.js` falls back to the latest
notification when a tag is unknown. For an old entry that could open the wrong conversation. Strict
mode does nothing instead. Toast clicks keep today's behaviour.

**`ui`**

- `lib/Inbox.svelte` (new): newest-first list with service icon, service name, title, body, relative
  time, count, "Held by do not disturb" label, dismiss, Clear all, and an empty state that says the
  list clears when Pingilot quits.
- `App.svelte`: a new `'inbox'` screen in `Screen`, `closeOverlays` and `syncModalState`, opened
  through `afterEditors` so unsaved settings are not lost.
- Rail button above do not disturb, with an unread badge (99+ cap). Use an **inbox tray icon**, not
  a bell: do not disturb already uses the bell.
- Keyboard: arrows move, Enter opens, Delete dismisses, Esc closes. The badge count is in the
  button's accessible name.
- `lib/api.ts`: types, commands, `onInboxChanged`.

## Steps (each builds, passes tests and is one commit)

1. **Core inbox.** `inbox.rs` with unit tests: replace by tag, untagged duplicates, both caps, read
   rules, scrub, redacted `Debug`.
2. **Shared text and suppress reason.** Refactor `notify.rs`; toast behaviour does not change.
3. **Record and expire.** State, manager, focus event, remove/disable, spec text. Tests with
   `FakeHost`: do not disturb records, muted does not, on-screen does not, activate marks read.
4. **Commands and opening.** The four commands, the scrub, strict click in the shim, tests in
   `inject.test.ts` including "unknown tag in strict mode fires nothing".
5. **UI.** Screen, rail button, badge, api tests.
6. **Verify and document.** `docs/testing/notification-inbox.md`, then the manual checks below.

## Risks

| Risk | Mitigation |
| --- | --- |
| Notification text leaks into logs | Redacted `Debug`, count-only event, and a test on the `Debug` output |
| Opening an old entry lands in the wrong conversation | Strict tag matching |
| Screen hides the active service and does not restore it | Reuse `syncModalState`; check opening and closing over a live call |
| Focus events are noisy when focus moves between the sidebar and a service | Marking read is idempotent; emit only when the count changes |
| Entries for services that never notify in the background | Out of our hands: the page must raise a notification. The unread badges still cover them |

## Not in this version

- Saving the inbox across restarts, search, filters, snooze, replying.
- Focus sessions and their end summary. They build on this and get their own plan.
- A keyboard shortcut. It would be taken from every service page, so pick one after using it.
- Changing toast deduplication. Today two different untagged notifications from one service within
  2 s show only one toast, because the key is service plus "no tag". The inbox keeps both; whether
  toasts should too is a separate fix.

## Acceptance

- [x] With do not disturb on, a background service's notification shows no toast and appears in the
      inbox within 1 s.
- [ ] A notification from the service on screen is not added.
- [ ] Clicking an entry opens the right service, across workspaces.
- [x] Clicking an old tagged entry never fires a different notification's click handler.
- [x] With "show content" off, neither the inbox nor a `RUST_LOG=debug` log has the real text.
- [x] Removing or disabling a service removes its entries; quitting clears everything.
- [x] 300 notifications from one test page (sent below the bridge's 20 messages per second) leave at most 50 entries, and other services' entries stay.
- [x] The whole screen works by keyboard.
- [ ] `cargo xtask ci` passes.
