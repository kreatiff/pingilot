# Workspaces — Feature Spec

**Status**: Built, live verification pending (2026-12-03)

**Differences from the design below** (what shipped):

- Backend: `WorkspaceId` alias in `pingilot-core`; `AppState::active_workspace` follows `set_active`, so toast clicks need no special case (the separate `click_toast` fix is unnecessary); `list_all_services` added for the quick switcher; `switch_workspace` lives in `manager/shortcuts.rs` and also backs `Ctrl+Alt+1-9`, which now works for empty workspaces. No `workspace-updated` / `workspace-removed` events: one `workspaces-changed` event makes the sidebar refetch.
- Chip badge counts unread in the *other* workspaces (the active one is already visible on the service icons), instead of the active workspace's.
- The workspace list opens inside the rail, under the chip (a tile per workspace, with edit and add buttons at the bottom of that section), instead of a floating dropdown. Edit opens the workspace settings screen on the on-screen workspace; add opens it on a new one. Because it sits in the rail, it no longer hides the service webview.
- Workspaces are reordered by dragging a grip in the workspace settings list, or Alt+Up/Down on a focused row (see `docs/plans/workspace-settings-redesign.md`). Dragging a service onto the chip is not built; use "Move to workspace" in the service's context menu, or the Services card on the workspace settings screen.
- The rail has no expanded (220 px) mode today, so only the collapsed chip exists.
- Workspace marks are a picked icon or logo plus a colour (`docs/plans/icons.md`); the emoji picker is gone and `Workspace.icon` is dormant.
- Removing the on-screen service's workspace, or moving the on-screen service, moves the rail to follow it.
- Not built: first-visit staggered preload on switch (startup already preloads every notification-on service), tray menu workspace headers.

**Last updated**: 2026-12-03

---

## What workspaces are

A workspace is a named, ordered group of services. Users create workspaces to separate concerns — Work, Personal, Clients — and switch between them to change which services are visible in the rail. Services belong to exactly one workspace. The active workspace is a runtime concept; it is not persisted directly (the last active service inside each workspace is).

The core logic (`pingilot-core::workspace`) is complete and tested. This spec covers the data model extension, the new UI, and the new API surface.

---

## Design decisions (from brainstorm session, 2026-12-03)

| Question | Decision |
|---|---|
| Rail layout | Dropdown selector — a chip at the top of the rail opens a popover list |
| Quick switcher scope | All workspaces — `Ctrl+Shift+K` searches every service |
| Workspace icon | Dedicated `icon` field, emoji for v1 |
| Taskbar badge scope | All workspaces always |

---

## Data model changes

### `Workspace` (pingilot-core)

Add an `icon` field. `schema_version` bumps to 2 and a migration function is added.

```rust
pub struct Workspace {
    pub id: Uuid,
    pub name: String,
    pub icon: Option<String>,   // NEW: a single emoji grapheme cluster, or None
    pub service_ids: Vec<Uuid>,
    pub last_active_service_id: Option<Uuid>,
}
```

**Validation rules (enforced by `add_workspace` and `rename_workspace` in `workspace.rs`)**

- `name`: 1–50 characters after trimming whitespace.
- `icon`: `None` (no icon) or exactly one Unicode grapheme cluster that is in one of these categories: Emoji, Emoji_Presentation, Emoji_Modifier_Base. Reject everything else with `WorkspaceError::InvalidIcon`. An empty string is treated as `None`.

**Migration `migrate_v1_to_v2`**: set `icon = None` on every workspace. No other changes.

### Runtime state

Add `active_workspace_id: Uuid` to `AppState`. It is not in `Config` (not persisted). On startup it is set to the workspace that contains `last_active_service_id` (from the startup logic in `services::manager`). When no services exist, it defaults to the first workspace's id.

---

## New API commands (`ui_api.rs`)

### Types

```rust
/// Sent to the sidebar for each workspace in the list.
pub struct WorkspaceSummary {
    pub id: Uuid,
    pub name: String,
    pub icon: Option<String>,
    pub service_count: usize,       // all services (enabled and disabled)
    pub enabled_count: usize,       // enabled only
    pub unread_direct: u32,         // sum of direct unread across enabled services
    pub unread_indirect: u32,       // sum of indirect unread across enabled services
    pub is_active: bool,            // this is the currently visible workspace
}
```

### Commands

```rust
// Returns all workspaces in sidebar order with live unread counts.
#[tauri::command]
pub fn list_workspaces(state: State<AppState>) -> Vec<WorkspaceSummary>

// Create a new workspace. Returns the new id.
// Error: "empty name", "name too long", "invalid icon"
#[tauri::command]
pub async fn add_workspace(
    name: String,
    icon: Option<String>,
    state: State<AppState>,
) -> Result<Uuid, String>

// Rename and/or change the icon of an existing workspace.
#[tauri::command]
pub async fn update_workspace(
    id: Uuid,
    name: String,
    icon: Option<String>,
    state: State<AppState>,
) -> Result<(), String>

// Remove a workspace. Services move to the adjacent workspace.
// Returns the id of the workspace that received the services.
// Error: "last workspace", "not found"
#[tauri::command]
pub async fn remove_workspace(
    id: Uuid,
    state: State<AppState>,
) -> Result<Uuid, String>

// Move a workspace to a new position (0-based).
#[tauri::command]
pub async fn reorder_workspace(
    id: Uuid,
    new_index: usize,
    state: State<AppState>,
) -> Result<(), String>

// Switch the active workspace. Activates the workspace's initial_service
// (last_active_service_id if still valid, else first enabled service).
// Returns the id of the service that was activated, or null if the workspace
// is empty.
#[tauri::command]
pub async fn switch_workspace(
    id: Uuid,
    state: State<AppState>,
) -> Result<Option<Uuid>, String>

// Move a service to another workspace (or reposition within the same one).
// index: where to insert in the destination workspace (None = end).
#[tauri::command]
pub async fn move_service_to_workspace(
    service_id: Uuid,
    workspace_id: Uuid,
    index: Option<usize>,
    state: State<AppState>,
) -> Result<(), String>
```

### Events

The existing `service-updated` event already fires on every badge change. The sidebar rebuilds workspace summaries from it reactively (by recalculating unread across its in-memory service list). No new Rust-to-sidebar events are needed unless a workspace itself is renamed or removed.

Add two lightweight events emitted alongside the workspace mutations:

```rust
// Emitted after add_workspace, update_workspace, reorder_workspace.
emit("workspace-updated", WorkspaceSummary)

// Emitted after remove_workspace.
emit("workspace-removed", { removed_id: Uuid, received_id: Uuid })
```

---

## Changes to existing API commands

### `list_services`

Currently returns all services in the first workspace's order. Change it to return only the active workspace's services, in that workspace's order. Services not in any workspace (should not happen after `repair`, but be defensive) are excluded.

Add `workspace_id: Uuid` to `ServiceSummary` so the UI knows which workspace each service belongs to (needed for the quick switcher, which shows all workspaces' services).

### `add_service`

The `add_service` command currently places new services in `workspaces.first()`. Change it to accept a `workspace_id: Option<Uuid>` parameter. When `None`, use the active workspace.

The Add Service dialog gains a "Workspace" dropdown. It defaults to the active workspace.

### `reorder_service`

Already operates within a service's current workspace. No change needed. For cross-workspace reordering (drag from one workspace to another), use `move_service_to_workspace`.

---

## UI — The workspace chip and dropdown

### Collapsed rail (64 px)

A compact 48 × 36 px chip sits at the very top of the rail, above all service icons, below the window drag area.

```
┌──────────┐
│  🏢  ▾  │  ← chip (collapsed: icon or first letter + chevron)
├──────────┤
│  [svc]   │
│  [svc]   │
│    +     │
│  ───     │
│  🔕  ⚙  │
└──────────┘
```

- When a workspace has an icon set: shows the emoji + a small chevron.
- When no icon: shows the first letter of the name in a coloured circle, using a consistent hash-to-colour derived from the workspace id. Same palette as service appearance swatches.
- The chip is always shown, including with a single workspace (e.g. the default "Home"), so users can discover that workspaces exist and where to create one. With one workspace the chip is styled muted (reduced contrast, no unread badge, since the count is already visible on the service icons and the taskbar), and the dropdown lists that one workspace plus "+ New workspace". It returns to the normal style once a second workspace exists.
- An unread badge dot appears on the chip if the workspace has any unread direct messages (not a count — just a dot, to keep the chip readable at 64 px).

### Expanded rail (220 px)

```
┌──────────────────────┐
│  🏢  Work     5  ▾  │  ← chip (expanded: icon + name + direct count + chevron)
├──────────────────────┤
│  [icon]  Slack   3  │
│  [icon]  Teams   0  │
│    + Add service    │
│  ──────────────────  │
│  🔕 DND    ⚙ Sett.  │
└──────────────────────┘
```

- Shows workspace name (truncated to ~16 chars) and direct unread count (or a dot for indirect-only).

### The dropdown popover

Clicking the chip opens a popover anchored below the chip. It closes on Escape, on a click outside, or when a workspace is activated.

```
┌──────────────────────────┐
│ ✓ 🏢  Work          5   │  ← active workspace (checkmark)
│   🏠  Personal       0   │
│   🤝  Client: Acme   2   │
│  ──────────────────────  │
│  + New workspace         │
└──────────────────────────┘
```

- Each row: icon (or letter circle) + name + direct unread count.
- Active workspace has a checkmark on the left.
- Clicking a row calls `switch_workspace`.
- Rows can be dragged to reorder workspaces.
- Right-clicking (or hovering a row to reveal a `•••` button) opens a context menu:
  - **Rename** — opens an inline edit field in the row
  - **Change icon** — opens a small emoji picker popover
  - **Remove** — confirmation only when the workspace has services ("Remove 'Work'? Its 3 services will move to 'Personal'.")

The "+ New workspace" row:
- Clicking opens an inline creation row at the bottom of the list: `[emoji picker] [name input] [✓] [✗]`
- Pressing Enter confirms, Escape cancels.
- Max 20 workspaces. When this limit is reached the "+ New workspace" row is hidden.

### Switching workspace animation

No slide or fade. The service list simply swaps — services of the new workspace replace the old list. Fast, predictable. Any previously loading or background services of the new workspace are already running.

---

## UI — Moving services between workspaces

**Service context menu** (right-click a service icon in the rail): add a "Move to workspace" submenu. The submenu lists all other workspaces. Clicking one calls `move_service_to_workspace` and the service disappears from the current list.

**Drag and drop**: drag a service icon and drop it onto the workspace chip or onto an open dropdown row to move it. This is a secondary gesture; the context menu is primary. Dropping on the chip itself moves to the first available target that is not the current workspace (or opens the dropdown if there is more than one other workspace).

---

## Quick switcher — all workspaces

`Ctrl+Shift+K` opens the quick switcher. With the "all workspaces" decision, it now searches every service regardless of workspace.

Changes to the quick switcher:
- Each result row shows the workspace name as a secondary label to the right of the service name: `Slack   Work`.
- When a service from a different workspace is activated, the app first switches the active workspace, then activates the service. The workspace chip updates to reflect the new workspace.
- Unread-count sort still applies globally (most unread first within the ranked list).

---

## Keyboard shortcuts

Already in the spec; clarified here:

| Keys | Action | Notes |
|---|---|---|
| `Ctrl+Alt+1` to `9` | Activate the Nth workspace | Calls `switch_workspace` for `nth_workspace(config, n)` |
| `Ctrl+1` to `9` | Activate the Nth **service** in the **active** workspace | Unchanged |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next/previous service in the **active** workspace | Unchanged; does not cross workspace boundaries |
| `Ctrl+Shift+K` | Quick switcher — all workspaces | Now also shows workspace name in results |

There is no keyboard shortcut to create or delete workspaces. Those are mouse-only operations.

---

## Badge summary

| Location | Shows | Change from before |
|---|---|---|
| Workspace chip (collapsed rail) | A dot if direct unread > 0 in this workspace | New |
| Workspace chip (expanded rail) | Direct unread count for this workspace | New |
| Dropdown row per workspace | Direct unread count | New |
| Rail service icon | Unchanged | — |
| Taskbar overlay | Total direct across **all workspaces** | Was already intended; no change to logic |
| Tray icon | Total direct across all workspaces | Unchanged |

---

## Service lifecycle when switching workspaces

Switching workspace is exactly equivalent to activating the workspace's `initial_service`. The service manager does not need workspace-level awareness:

1. `switch_workspace(id)` resolves `initial_service(config, id)`.
2. If the new workspace has no enabled services, the active service goes to Background and the sidebar shows the empty state for that workspace.
3. Services of the **outgoing** workspace stay in whatever lifecycle state they are in (Background, Suspended, etc.). Switching workspaces does not suspend or unload them. The scheduler's existing timers drive their lifecycle.
4. Preloading on workspace switch: the first time a workspace is switched to (i.e., its services are all Unloaded), stagger-preload its notification-on services at 500 ms intervals (same as startup preloading). This avoids a spike on first switch.

## Notifications from inactive workspaces

**Notifications work the same regardless of workspace.** A service with notifications ON is kept in `Background` (the lifecycle policy is workspace-agnostic), so it runs scripts, receives notification events, and fires toasts whether or not its workspace is active.

### Bug: `preload_targets` only reads `workspaces.first()`

`manager.rs::preload_targets` currently hardcodes `cfg.workspaces.first()`. This means only notification-on services in the **first workspace** are preloaded at startup. Services in every other workspace stay `Unloaded` until the user visits that workspace, delivering no notifications until then.

**Fix** (required before the workspace UI ships): iterate all workspaces in `preload_targets`:

```rust
// Before (broken):
let Some(ws) = cfg.workspaces.first() else { return Vec::new(); };
ws.service_ids.iter().copied().filter(|id| { ... }).collect()

// After:
cfg.workspaces
    .iter()
    .flat_map(|ws| ws.service_ids.iter().copied())
    .filter(|id| {
        self.active != Some(*id)
            && state.lifecycle(*id) == Lifecycle::Unloaded
            && cfg.services.iter().any(|s| s.id == *id && s.enabled && s.notifications.enabled)
    })
    .collect()
```

This is a one-line logical change. Add a test: two workspaces, notifications-on services in both; assert both appear in `preload_targets`.

### Bug: `click_toast` does not switch the active workspace

`manager.rs::click_toast` calls `self.activate(state, service_id, on_event)` directly. When the activated service belongs to an inactive workspace, the service's webview appears but `active_workspace_id` is not updated, so the workspace chip shows the wrong workspace.

**Fix**: after `activate`, look up which workspace the service belongs to and update `active_workspace_id`. Emit a `workspace-switched` event so the sidebar chip updates. The fix lives in the `simulate_toast_click` / `click_toast` call site in `manager.rs::handle_toast_activated`:

```rust
let service_id = manager.click_toast(state, toast_id, sink);
if let Some(id) = service_id {
    let ws_id = pingilot_core::workspace::workspace_of(&state.read_config(), id);
    if let Some(ws_id) = ws_id {
        state.set_active_workspace(ws_id);
        let _ = app_handle.emit("workspace-switched", ws_id);
    }
}
```

This applies equally to any other activation path that could reach a service in a non-active workspace (e.g., a link rule routing a URL to a service in another workspace).

---

## Empty workspace behaviour

When the active workspace has no enabled services:
- The service area shows the standard empty state: "This workspace is empty. Add a service to get started."
- The Add Service button in the empty state pre-selects this workspace in the workspace dropdown.
- Keyboard shortcuts `Ctrl+1–9` and `Ctrl+Tab` are no-ops in an empty workspace.

---

## Validation and error handling

| Scenario | Behaviour |
|---|---|
| Remove the last workspace | Error: "The last workspace cannot be removed." Refuse, no change. |
| Rename to an empty string | Error: "A workspace needs a name." |
| Name longer than 50 characters | Error: "Name must be 50 characters or fewer." |
| Icon is not a single emoji | Error: "Choose a single emoji as the icon." |
| `switch_workspace` with unknown id | Error logged, no-op in the UI. |
| Remove a workspace with services | Confirm with service count. Services move to the adjacent workspace (the previous one; the next one if it was first). The UI switches to the receiving workspace and shows a brief toast: "3 services moved to Personal." |

---

## Add Service dialog — workspace field

The Add Service dialog already has a workspace step in the spec. Formalising it here:

- The dialog shows a "Workspace" field (a compact dropdown).
- It defaults to the currently active workspace.
- The list shows all workspaces with their icons.
- "+ New workspace" at the bottom of the dropdown creates one inline (same flow as the chip's new-workspace row).

---

## Implementation order

1. **Config migration**: add `icon: Option<String>` to `Workspace`, bump `schema_version` to 2, write `migrate_v1_to_v2`, add test.
2. **Core validation**: extend `add_workspace` and `rename_workspace` in `workspace.rs` to validate the icon field.
3. **Runtime state**: add `active_workspace_id` to `AppState`.
4. **New API commands**: `list_workspaces`, `add_workspace`, `update_workspace`, `remove_workspace`, `reorder_workspace`, `switch_workspace`, `move_service_to_workspace`.
5. **Change existing commands**: `list_services` returns active-workspace services only; `add_service` accepts `workspace_id`.
6. **Quick switcher**: update to fetch all services and show workspace label.
7. **UI — workspace chip and dropdown**: the selector chip, the popover list, rename/icon/remove flows.
8. **UI — service context menu**: "Move to workspace" submenu.
9. **UI — Add Service dialog**: workspace field.
10. **Keyboard shortcut wiring**: `Ctrl+Alt+1–9` calls `switch_workspace`.

---

## Open questions

| Question | Default until decided |
|---|---|
| Should `Ctrl+Tab`/`Ctrl+Shift+Tab` optionally cycle across workspace boundaries? | No. Stays within the active workspace. |
| Emoji picker: custom picker or the browser's native one (`contenteditable` with `inputmode="none"`)? | Use the OS picker via `window.showOpenFilePicker` is wrong; the simplest option is a small grid of common emojis in the popover, with a "More…" option that focuses a text input that the user pastes into. |
| Should service drag-and-drop across workspaces work by dragging to the chip (while the dropdown is open)? | Yes, as described. Implement after the basic context-menu move. |
| Should workspace names be shown in the tray menu's service list? | Not in v1; add as a section header when there are 2+ workspaces in a later pass. |
