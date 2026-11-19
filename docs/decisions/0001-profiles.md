# 0001: WebView2 profile isolation

## Context

SPEC "Key decisions" (D3) requires one shared WebView2 environment with one
named profile per service, so every service's cookies/storage/cache are
isolated while the whole app still shares one browser process. The spec's
fallback order (M0) was:

1. Tauri's `WebviewBuilder` sets a WebView2 profile name directly.
2. Build each service webview with wry, using
   `WebViewBuilderExtWindows::with_profile_name`, in the same environment.
3. Give each service its own `data_directory` (separate environment, and so
   a separate browser process per service — measure the extra memory).

## Options tried

- **Option 1** — Tauri 2.11's `WebviewBuilder` has no profile-name method at
  all; it only exposes `data_directory` (`webview/mod.rs`, `tauri` 2.11.6).
  Ruled out by inspection, no build needed.
- **Option 2** — `wry` 0.55.1 (what `tauri-runtime-wry` 2.11.4 resolves) has
  no `with_profile_name` or any other profile API (checked its WebView2
  backend source; no match for `profile` anywhere in `wry-0.55.1/src`). The
  risk the spec flagged ("`with_profile_name` landed in wry after 0.55.x")
  is real for this exact version.
- **Option 2, modified** — the underlying COM API webview2-com-sys 0.38.2
  exposes it anyway: `ICoreWebView2Environment10::CreateCoreWebView2ControllerOptions`
  returns an `ICoreWebView2ControllerOptions` with `SetProfileName`, and
  `CreateCoreWebView2ControllerWithOptions(hwnd, options, handler)` creates a
  controller with that profile directly in an existing environment. So
  instead of extending wry, M0's spike (`pingilot-win::spike`) pulls the
  *existing* shared environment out of the sidebar's own controller
  (`ICoreWebView2Controller::CoreWebView2()` → `.cast::<ICoreWebView2_2>()`
  → `.Environment()`, cast up to `ICoreWebView2Environment10`) and creates
  each service's controller against it directly, bypassing wry/Tauri's
  webview builder only for these service webviews. The sidebar keeps using
  Tauri's normal path untouched.

## Decision

**Option 2, modified**: service webviews are created directly against the
shared `ICoreWebView2Environment` with `webview2-com`, each with its own
named profile (`svc-<id>`), as children of the main window's `HWND`. This
needs no `data_directory` split and keeps the whole app in one browser
process (see Evidence). All of this lives in `crates/pingilot-win/src/spike.rs`
for M0; `pingilot_win::spike::run` is the only thing `app.rs` calls, so no
Win32/COM type crosses into the app crate.

This is a real architectural commitment, not just a spike detail: M1's
`ServiceManager`/`WebviewHost` implementation should keep driving WebView2
this way (own child `HWND` + `CreateCoreWebView2ControllerWithOptions`)
rather than trying again to coax wry into it, unless a future Tauri/wry
minor adds a real profile API — re-check this ADR before upgrading either.

## Evidence

Versions (pinned in `Cargo.toml`/`rust-toolchain.toml`):

- Rust 1.100.0 (`rustc 1.100.0 (0ef1bc386 2026-11-09)`)
- `tauri` 2.11.6, `tauri-runtime-wry` 2.11.4, `wry` 0.55.1
- `webview2-com` / `webview2-com-sys` 0.38.2, `windows` 0.61.3
- WebView2 runtime (Evergreen) 157.0.4341.60

Ran on Windows 11 (`pnpm tauri dev`), four probe webviews: `svc-whatsapp`
(visible), `svc-gmail` (hidden), `svc-test-notify-hidden` (hidden, local
test page), `svc-test-notify-visible` (visible, same local test page).

- **Shared browser process** — `ICoreWebView2Environment8::GetProcessInfos`
  right after all three controllers were created:
  `browser_processes=1, total_processes=5` (1 Browser, 1 GPU, 2 Utility, 1
  Renderer — one shared browser process across all three profiles, as D3
  requires).
- **IPC lockout** — `ExecuteScript("typeof window.__TAURI_INTERNALS__")` on
  a service webview returned `"undefined"` on every probe. The sidebar's
  `core:default` capability is scoped to the `sidebar` webview label only
  (`src-tauri/capabilities/default.json`), and these webviews were never
  built through Tauri's webview manager at all, so they were never given a
  Tauri IPC bridge to begin with.
- **Raw `ICoreWebView2` access** —
  `ICoreWebView2_19::SetMemoryUsageTargetLevel(Low)` returned `Ok`.
  `ICoreWebView2_3::TrySuspend`, called immediately after `Navigate()`,
  **failed on a real service** (Gmail) — WebView2 requires the page to
  actually be idle, and Gmail never fully quiets down. Moved the probe to
  fire from `NavigationCompleted` against the hidden local test page
  instead (no polling scripts, genuinely idle once loaded); `TrySuspend` on
  it returns `succeeded=true`. **Follow-up for M1/M4**: `ServiceManager`'s
  suspend timer must expect `TrySuspend` to legitimately return `false` for
  busy real-world services and retry later (the spec's own lifecycle table
  already says "If it returns false, stay Background and retry in 5 min" —
  this is exactly why).
- **`NotificationReceived`** — registered `ICoreWebView2_24::add_NotificationReceived`
  on a test-page probe, requested Notifications permission (granted by a
  `PermissionRequested` handler scoped to that one origin/kind — see below)
  and called `new Notification(...)` once `NavigationCompleted` fired.
  **It never fired while that probe's controller had `IsVisible = false`**;
  the identical script on the same page with `IsVisible = true` fires it
  reliably. **Follow-up for M3/M4**: SPEC "Service lifecycle and isolation"
  says a `Background` (hidden) service must still deliver notifications —
  that needs a real fix before M3, not just "keep it visible". Candidates to
  try first: `ICoreWebView2CompositionController` (renders off-screen while
  still "shown" to the engine) or keeping `IsVisible = true` with the
  controller's bounds collapsed to zero/off-window instead of toggling
  visibility itself. Record whichever works in a follow-up ADR before M3
  implements notifications for real.
- **Permission scoping** — the `PermissionRequested` handler grants
  `COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS` only, and only when the
  request's own `Uri()` matches the service's own address; every other
  kind/origin is left at `COREWEBVIEW2_PERMISSION_STATE_DEFAULT`. An
  earlier draft granted every permission kind unconditionally, which would
  have handed camera/mic/geolocation to the real Gmail/WhatsApp probes —
  caught by code review before merging, not something to repeat in M3's
  real permission rules.
- **Two Google accounts surviving a restart** — not automatable from here;
  see `docs/testing/M0.md` for the manual steps. Each profile's WebView2
  user-data folder lives under `app_local_data_dir()/WebView2/` (keyed by
  profile name), so persistence across restarts is a property of the
  profile, not of the spike code — it only needs a human to actually sign
  in twice and relaunch.

## Consequences

- `pingilot-win` owns a small amount of extra Win32 plumbing M1 didn't
  originally plan for: registering a plain child-window class to host each
  controller (`RegisterClassExW`/`CreateWindowExW`), since we no longer get
  a webview-hosting window for free from wry. This is a few dozen lines, not
  a new dependency.
- `tauri`'s minor version is now load-bearing for this ADR, not just for the
  `unstable` multi-webview API: it's pinned to `~2.11` so `pingilot-win`'s
  COM calls keep matching the exact `webview2-com`/`windows` versions
  `tauri-runtime-wry` resolves. Bumping it means re-running `cargo tree -i
  webview2-com -i windows` and re-pinning `crates/pingilot-win/Cargo.toml`
  before anything else.
- `ServiceManager`'s suspend policy (M4) must tolerate `TrySuspend` failing
  on a loaded-but-busy page and retry, per the finding above.
- M3's notification pipeline cannot simply hide `Background` services the
  way this spike does (`IsVisible = false`): that silently drops
  `NotificationReceived`. M3 needs its own spike for whichever alternative
  (composition controller, zero-size bounds, something else) keeps both
  "hidden from the user" and "still gets notifications" true at once.
