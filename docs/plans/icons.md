# Icon library and workspace colours

Status: built; live verification pending. `ui/dist` gains two lazy chunks (four lazy chunks, about 17 MB raw and 5.7 MB gzipped in total).

## Goal

- Workspaces get a colour (chip background) and can use a brand logo, not just an emoji.
- Services and workspaces share one big, searchable icon picker.

## Decisions

- Icon sets: `@iconify-json/logos` (SVG Logos, full colour, ~2,300) and
  `@iconify-json/simple-icons` (mono, ~3,700). Both are CC0-1.0. Logos are still
  trademarks of their owners; Pingilot only offers them as user-chosen icons.
- General icons: `@iconify-json/tabler` (bodies) plus `@tabler/icons` (categories and tags),
  both MIT. Tabler's own `Brand` category is left out because the logo sets cover it.
  The picker has a category select (Logos first) and searches names and tags.
- The workspace emoji picker was removed; a workspace now takes a picked icon and a colour.
  `Workspace.icon` (emoji) is still in the schema but nothing sets it.
- Offline: both JSON files are bundled by Vite as lazy chunks, imported only when the
  picker opens. Nothing is fetched at runtime.
- Storage: a picked logo is rasterised in the UI to a 96 px PNG data URL and stored in
  the existing image field. Services already have `appearance.image`. Workspaces gain
  `image` and `color`. No icon id is stored, so removing or renaming an icon in a later
  package version cannot break a saved config.
- Mono icons (Simple Icons) are tinted when rasterised. The picker has a tint swatch row;
  the default is the readable ink for the chosen background.
- Schema: v2 has not shipped, so `Workspace.image` and `Workspace.color` extend v2 in
  place (`serde(default)`; the v1 -> v2 migration also inserts them as null). No v3.
- Validation reuses `appearance::{clean_image, clean_color}`.

## Steps

1. Core: `Workspace.image/color`, `WorkspaceStyle`, validation, tests, spec.
2. App: `add_workspace` / `update_workspace` take a style; `WorkspaceSummary` carries it.
3. UI: `brands.ts` (lazy index, search, rasterise) and `IconPicker.svelte`.
4. UI: use the picker and a colour row in the workspace editor, and the service
   Appearance tab. Chip and rows render image and colour.
5. Checks, commit.

## Risks

- Bundle size: the two JSON files are about 13 MB raw. They load lazily, but they are
  embedded in the binary. Measure `ui/dist` and the installer after the build.
- Rasterising SVGs needs `Image` + canvas; jsdom cannot, so only the pure parts are
  unit-tested and the rest is checked live.
- 150 KB image cap: a 96 px PNG is well under it.
