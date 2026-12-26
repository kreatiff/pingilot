# Notification inbox: testing

## Checked on 2026-12-26

Debug build with its own app identifier, two local test pages, driven over the WebView2 debugging port:

- A background service's notification, and one held by do not disturb, are listed within 300 ms.
- A repeated tag folds into one entry with a count.
- Clicking an entry opens its service and fires that notification's own handler. After the page
  reloaded, clicking an entry from before the reload fires nothing.
- 300 notifications from one page leave its newest 50 and keep the other service's entry.
- Turning "show content" off rewrites existing entries; new ones only say "New message". None of the
  text is in the `RUST_LOG=debug` output or the config folder.
- Removing a service drops its entries. Quitting clears the list.
- Arrows, Home, End, Delete and Esc work. HTML in a message shows as plain text. Dark theme.

## To check by hand

The PC was locked during that run, so nothing that needs the window in front could be checked live
(unit tests cover the rules).

- [ ] With Pingilot in front and a service showing, its own notification is **not** added.
- [ ] Switch to another app, let the showing service notify, then return with Alt+Tab, the taskbar
      and a click on the page: each time the entry is marked read within a few seconds.
- [ ] Close the inbox or Settings while a service is showing: its entries are marked read.
- [ ] Click an entry from a service in another workspace: the rail opens that workspace.
- [ ] Click a Windows toast while the inbox is open: the service shows and the inbox closes.
- [ ] Open and close the inbox during a call: the call keeps running.
- [ ] A real service (Slack, WhatsApp): clicking an entry opens the right conversation.
