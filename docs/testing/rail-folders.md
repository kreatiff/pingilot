# Manual checks: rail workspace folders

Run `pnpm tauri dev` on Windows with at least three workspaces, one empty, one with seven services.

- [ ] The open folder shows a tinted container, the glyph header, and its services; others are tiles
      with a 2x2 preview, name and unread total.
- [ ] Clicking a collapsed folder switches workspace (last active service shows) and opens it.
- [ ] Clicking the open folder's header collapses it; the page does not change; its tile keeps the
      active ring and left bar.
- [ ] Hovering tiles, headers and folders shows a native tooltip above the service page.
- [ ] Unread totals match the sum of the services; 99+ cap; attention dot when only indirect.
- [ ] Suspended (moon), muted (bell-off), crashed (warning), unloaded and disabled tiles look right.
- [ ] 100%, 125% and 150% DPI: nothing misaligned, service page still starts at the rail edge.
- [ ] 800x600 with a seven-service folder open: the middle scrolls, edges fade, nothing clipped.
- [ ] Single workspace: plain list, no container or header.
- [ ] Every open folder ends with a dashed "+" tile that opens Add service for that workspace;
      an empty workspace shows only the header and that tile; the plain single-workspace list has it too.
- [ ] The footer's Manage workspaces button opens the workspace settings screen.
- [ ] Right-clicking a workspace header or collapsed tile opens that workspace in the settings screen.
- [ ] Keyboard: Tab enters the rail once; Up/Down/Home/End move; Enter/Space activate; Ctrl+1..9,
      Ctrl+Alt+1..9 (also opens the folder), Ctrl+Shift+K still work.
- [ ] Dragging a service reorders it inside the open folder.
- [ ] Toast click into another workspace opens that folder.

## Add service screens

- [ ] The "+" tile of a folder opens a full-area catalog (no dialog); search, the category filter and
      "N added" counts work; Esc and Cancel close it.
- [ ] Picking a service opens step 2 with General, Notifications, Sleep, Appearance, Permissions; "All
      services" goes back; the Workspace field defaults to the folder whose "+" you used.
- [ ] Add service creates it and shows it; changed Notifications / Sleep / Appearance settings stick
      (open the service's settings to confirm).
- [ ] Team ID services (Slack) and Custom website ask for the missing fields with an inline message.
- [ ] "+ New workspace..." creates the workspace first.

## Service settings: General

- [ ] Opening a service's settings shows a General tab with Name and Workspace.
- [ ] Renaming and Save changes updates the rail tooltip and window title; an empty name is refused.
- [ ] Changing the workspace and saving moves the service (the rail follows if it is the one on screen).

## Global settings (same design as service settings)

- Open Settings from the rail footer: left tab list with summaries, cards on the right, close button top right.
- Change a switch on General: footer shows "Unsaved changes"; Discard reverts, Save changes persists (restart the app to confirm).
- With unsaved edits, press Esc, click a rail service, or switch workspace: a "Discard changes?" prompt appears; Keep editing stays, Discard leaves.
- Links: add and remove a rule, pick a download folder; both are only stored on Save.
- Passwords: Detect op fills the path into the draft; Test connection works before saving.
- Performance, Recipes (Open recipes folder), Diagnostics (Copy diagnostics) and About (Check for updates, licences) all work.
- Change the global hotkey to one another app owns: after Save the warning appears under the field.
- The Import review screen (File > Import) still looks as before.
