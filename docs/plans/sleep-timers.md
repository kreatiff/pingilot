# Sleep timers (global and per service)

Goal: a global default for when background services sleep, a per-service override, and a way to
turn sleeping off globally or for one service. Decided with the owner: "sleep" means both the
suspend and unload timers; the global setting also gets an on/off switch.

## Starting point

The backend already had `Settings.suspend_after_min` / `hibernate_after_min` and
`ServiceConfig.resources` (`Default | KeepAlive | Custom`), all honoured by
`scheduler::decide_with_config`. There was no UI for the per-service part and no way to switch
sleeping off globally.

## Changes

- `pingilot-core::config`: `Settings.sleep_enabled` (serde default true, so old configs keep
  sleeping); `ResourcePolicy::validated()` (suspend 1..=1440, unload from suspend to 10080).
- `pingilot-core::scheduler`: `PolicyInput.sleep_enabled`. Off stops the notifications-off timers
  for `Default` services only. `Custom` still applies; battery saver is unaffected.
- `portable`: `sleep_enabled` is a general (portable) setting. Per-service resources are not
  exported today and still are not.
- `src-tauri`: `update_service_resources` command (validates), `resources` in the service
  settings DTO, `sleep_enabled` passed into the policy input.
- `ui`: Settings > Performance toggle (minute fields disabled when off); Service settings > Sleep
  (global / own timers / never).

## Decisions

- Global off does not disable battery saver or the memory cap: both are separate, explicit
  settings.
- Notification services never use the timers (existing rule), so the dialog says so instead of
  offering controls that would do nothing.

## Manual checks (needs `pnpm tauri dev -- --debug-timers`)

- [ ] Global on, default service with notifications off: suspends then unloads on schedule.
- [ ] Global off: the same service stays Background indefinitely (Diagnostics).
- [ ] Global off + service set to "Use its own timers": that service still suspends/unloads.
- [ ] Global on + service set to "Never sleep": it never suspends or unloads.
- [ ] Own timers with 0 or unload < suspend: the dialog shows the error and nothing is saved.
- [ ] Settings survive a restart; the dialog reopens showing the saved mode and minutes.
