# Workspace settings redesign ("Option A": master and detail)

Status: built; live verification pending (checked in a browser harness with a mocked backend: layout, dirty guard, Escape, drag reorder, icon search). Frontend only; the data model (name + `image` + `color`) is unchanged.

## Goal

Replace the cramped workspace editor with a full-screen master and detail screen:
left list (drag to reorder), right pane of cards (identity, appearance, services,
delete) and a sticky Save / Discard footer with a dirty state. No autosave.

## Steps

1. `iconlib.ts`: `IconScope` and `scopeIcons`. `IconPicker.svelte`: `scope` prop (default
   `'all'`, so the service Appearance tab is unchanged) and an `autofocus` prop (default on).
2. `workspaceEdit.ts` (pure): `isDirty`, `dropIndex`, `workspaceSubtitle`, `shortcutHint`,
   `initialMode`. Unit tests for these and for `scopeIcons`.
3. `WorkspaceSettings.svelte`: the new screen. `WorkspaceMenu.svelte` keeps the dropdown and
   renders the screen when a workspace is being edited.
4. Docs: `SPEC.md` and `workspaces.md` (drag reorder is now built), manual checks below.

## Decisions

- Logos have no categories: `@iconify-json/logos` and `simple-icons` expose no
  `categories` field (only `prefix, icons, aliases, lastModified, width, height`), so the
  Logo tab shows search only. The Icon tab uses Tabler's categories with counts.
- Added after the first build: an Upload tab (file picker, cropped square, 96 px PNG via
  `fileToIconDataUrl`, same as the service picture upload) next to Initial, Icon and Logo.
- Where an image came from is not stored, so on open: no image selects Initial, otherwise Icon.
- Reorder applies immediately through `reorder_workspace` and never touches the draft.
- Drag uses pointer events on a grip; keyboard reorder is Alt+ArrowUp/Down on a focused row.
- The dropdown that used to open this screen was replaced by a rail section (`WorkspaceRail.svelte`); `WorkspaceMenu.svelte` is gone and App opens the screen directly.
- Services in a workspace come from `list_all_services`, filtered by `workspaceId`.

## Files

- `ui/src/lib/WorkspaceSettings.svelte` (new), `WorkspaceMenu.svelte`, `IconPicker.svelte`
- `ui/src/lib/iconlib.ts`, `workspace.ts` (unchanged API), `workspaceEdit.ts` (new) + tests

## Risks

- Overlay hides the active service webview through the existing modal state; the screen
  keeps `left: var(--rail-width)` so the rail stays usable. Check on real Windows.
- The dirty guard sits in front of switching, "New workspace" and close; an Escape while the
  guard is showing cancels the guard rather than closing.
- Pointer drag needs `setPointerCapture`; verify it on WebView2.

## Manual checks (Windows)

- [ ] Open the screen from the dropdown pencil and from "New workspace".
- [ ] Rename, change colour, pick an icon, Save: the chip and rail update. Discard restores.
- [ ] Edit, then click another workspace: "Discard changes?" appears, both answers work.
- [ ] Escape: discards when dirty, closes when clean; Enter in the name saves.
- [ ] Drag a workspace by its grip; Alt+Up/Down moves the focused row; Ctrl+Alt+1..9 follows.
- [ ] Icon tab: category filter and search; Logo tab: search only; tint row for mono icons.
- [ ] Upload tab: choose a PNG/JPEG, preview updates, Remove image clears it, Save keeps it.
- [ ] Move a service to another workspace from the Services card.
- [ ] Delete with services shows the two-step confirm; the last workspace cannot be deleted.
- [ ] Light and dark themes both look right.
