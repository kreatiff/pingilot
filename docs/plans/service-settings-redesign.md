# Service settings redesign

Status: built; live verification pending (checked in a browser harness with a mocked backend: all four tabs, dirty state, Save calls only the changed group). Frontend only; no Rust changes.

## Goal

Make the per-service settings screen match the workspace settings screen and the supplied
mock: a left nav (service tile, name, "In the X workspace", tabs with a one-word summary, a
footnote) and a right pane of cards with a page title, subtitle and a sticky footer
("All changes saved" or "Unsaved changes", Discard, Save changes). Toggles are switches.

## Decisions

- The screen is its own component, `ServiceSettings.svelte`, taken out of `App.svelte`. App
  keeps only open/close and passes the loaded `ServiceSettings`, the workspace name and the
  recipe icon.
- One draft for Notifications, Sleep and Appearance, compared with a saved copy
  (`serviceSettings.ts`). Save calls only the changed groups through the existing commands
  (`update_service_notifications`, `update_service_badge`, `update_service_resources`,
  `update_service_appearance`). No autosave.
- Permissions: "Reset permissions" stays immediate, since it is an action, not a field.
- Appearance reuses the workspace pattern: Default, Text, Icon, Logo and Upload modes,
  Background colour and Icon colour side by side, the shared `IconPicker`.
- Nav summaries: Notifications On/Off, Sleep Global/Custom/Never, Appearance Default/Custom,
  Permissions count of saved decisions.
- Escape discards when dirty and closes when clean; closing with edits asks "Discard changes?".
- Test ids kept: `service-settings-dialog`, `service-settings-tab-*`, `show-badge`,
  `sleep-mode`, `sleep-suspend`, `sleep-hibernate`, `appearance-section`, `icon-text`,
  `reset-permissions`. Added `service-settings-save` and `service-settings-discard`.

## Files

`ui/src/lib/ServiceSettings.svelte` (new), `serviceSettings.ts` (new, tested), `App.svelte`
(remove the old tab markup, sleep and appearance state, and unused CSS).

## Manual checks (Windows)

- [ ] Open a service's settings from the rail menu; every tab renders and the nav summaries are right.
- [ ] Toggle notifications; Save applies, Discard reverts, closing with edits asks first.
- [ ] Sleep: switch modes, custom timers validate (backend message shows on error).
- [ ] Appearance: each mode, both colour pickers, Reset; the rail icon updates after Save.
- [ ] Permissions: Reset permissions clears the list immediately.
- [ ] Light and dark themes.
