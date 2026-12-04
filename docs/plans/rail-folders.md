# Plan: workspace folders in the rail

Branch `feat/rail-workspace-folders`, cut from `feat/settings-panel-layout` after committing that
branch's work-in-progress. Decision: `docs/decisions/0005-rail-workspace-folders.md`.

## Differences from the brief (reality wins)

- There was no `WorkspaceMenu.svelte`. The rail had a chip plus `WorkspaceRail.svelte` (an in-rail
  list); that file is deleted instead.
- `.ws-chip`, the chevron and the footer "Manage workspaces" button are gone; Manage workspaces
  moved into the "+" menu.
- **Tooltips:** the overlay investigation found no existing hover-overlay mechanism. Modals hide the
  whole service `HWND`, which flickers on hover. Owner chose native `title` tooltips, so there is no
  `RailTooltip.svelte`, no 300 ms delay and no styled card.
- No rail-wide "+" menu: a dashed "+" tile ends each open folder instead.
- Single-workspace case (the owner's addition): plain list, no folder chrome.
- No UI-state persistence exists, so `openWorkspaceId` is not persisted.

## Steps

1. [x] `rail.ts` row model, focus order, account letters, tooltip text; tint helpers in `appearance.ts`.
2. [x] `RailFolder.svelte`, `RailServiceTile.svelte`, rail markup and CSS in `App.svelte`.
3. [x] Remove `WorkspaceRail.svelte` and the dead chip CSS.
4. [x] SPEC rail section, decision 0005, manual checks (`docs/testing/rail-folders.md`).
5. [ ] Manual checks on real Windows.

## Risks

- Badges (18 px, offset -6) overlap neighbouring tiles by a pixel or two at the 5 px tile gap.
- `Ctrl+Alt+N` and toast clicks change the active workspace behind the UI's back; an effect keeps
  `openWorkspaceId` on the active workspace.
- Drag-to-reorder uses the `.service` tiles of the open folder only; the open folder is always the
  active one, which is what `reorderService` expects.
- Stretch goals (drop onto a folder, reorder folders): left out.
