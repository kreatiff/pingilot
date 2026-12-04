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
