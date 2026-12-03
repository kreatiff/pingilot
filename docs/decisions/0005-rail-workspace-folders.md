# 0005: Workspace folders in the rail

Status: decided (owner, 2026-12-04). Supersedes the "dropdown selector chip at top of rail"
decision of 2026-12-03. Plan: `docs/plans/rail-folders.md`.

## Context

The rail showed a chip for the current workspace that opened a list of the others. Switching took
two clicks and the other workspaces' services were invisible. Service pages are child `HWND`s that
start at x = 64 (`RAIL_WIDTH`), so the rail webview cannot draw anything past 64 px.

## Options

1. Keep the chip, restyle it. Rejected: still two clicks.
2. **Discord-style folders**: one per workspace, one open at a time, the rest collapsed to a tile
   with a 2x2 preview and an unread total. Chosen.
3. Custom tooltip cards. Rejected for now (below).

## Decision

Folders as in the SPEC. Tooltips use the native `title` attribute: WebView2 draws it in its own
topmost popup, so it shows over the service `HWND`. A custom card would need either a transient
`SetWindowRgn` clip of the service `HWND`, a separate popup window, or a shifted service area.
Each means new Win32 work; the owner chose the native tooltip instead.

The "+" menu is a dialog, not a popover, for the same reason: it follows the existing modal path
(the service area hides while it is open).

## Consequences

- Tooltips are plain text: no styled card, no instant switching between tiles.
- Account letters are derived from names (`rail.ts`); no schema field. A name that does not
  contain the recipe name falls back to its own first letter, then to 1, 2, ...
- Not built: dropping a service on a collapsed folder, and reordering folders by drag. Workspace
  order is still edited in the workspace settings screen.
- `openWorkspaceId` is UI state only and follows the active workspace; it is not persisted.
