# Pingilot: working rules

Pingilot is a fast, Windows-first workspace browser in Rust (Tauri 2 + WebView2).
The full spec is `docs/SPEC.md`. Read it before changing anything.

## Where things stand

- `pingilot-core` has real, tested logic (config, lifecycle, badges, bridge
  validation, recipe manifest, scheduler policy, `WebviewHost` + `FakeHost`).
- **M0 (platform spike) is done.** Toolchain and
  Tauri/webview2-com/windows versions are pinned; `pingilot-win::spike`
  proves profile isolation (one shared browser process), the IPC lockout,
  raw `ICoreWebView2` access (`TrySuspend`, `MemoryUsageTargetLevel`), and
  native `NotificationReceived`, all logged from a real `pnpm tauri dev`
  run. `docs/decisions/0001-profiles.md` records the decision and two
  follow-ups for later milestones (`TrySuspend` can legitimately fail on a
  busy page; `NotificationReceived` needs `IsVisible = true`, which M3 must
  solve for real before it can notify from a `Background` service). The one
  box nothing here can check — two Google accounts surviving a restart —
  needs a human; see `docs/testing/M0.md`.
- **M1 (core shell) is complete.** `pingilot-win::host::Host` implements
  `WebviewHost` with per-service child `HWND`s, named profiles on the shared
  WebView2 environment, and DPI-aware bounds conversion; `ServiceManager` and
  `AppState` manage service lifecycle and config persistence; `ui_api` +
  Svelte rail UI support listing, adding custom-URL services, and activating
  services; tray icon, close-to-tray, single-instance focus, and
  `tauri-plugin-window-state` are wired and verified live on Windows.
- **M2 (recipes and badges) is complete.**
  `cargo xtask import-ferdium` / `check-recipes` and the 10 bundled v1 recipes live under `recipes/`; `src-tauri/src/recipes.rs` loads bundled + user recipes and builds `init_scripts`; `pingilot-win::host::Host` hooks `WebMessageReceived`, `DocumentTitleChanged`, and `accounts.google.com` default-UA restoration; `bridge.rs` + `badges.rs` enforce rate limiting, 250 ms badge coalescing, the 20 s title fallback, `tiny-skia` + `ab_glyph` taskbar overlay icons, tray/window titles, and staggered notifications-on preloading; `ui/` shows recipe SVG icons, unread badges, and the searchable Add Service catalog.
- **M3 (notifications, permissions, navigation) is complete.**
  `pingilot-core::{notify, navigation}` implement notification evaluation/DND/dedup/privacy and permission/top-level navigation/new-window classification; `inject/{media,notification-shim}.js` track live `MediaStreamTrack`s and cover background/SW notifications; `pingilot-win::host::Host` hooks `NotificationReceived` (native + close tracking), deferred `PermissionRequested` (`SetSavesInProfile(false)`), `NavigationStarting`, `NewWindowRequested` (in-profile `"PingilotPopupHost"` windows preserving `window.opener`), and `IsDocumentPlayingAudioChanged`; `src-tauri/src/notify.rs` + `services/manager.rs` + `ui_api.rs` + `App.svelte` add WinRT toasts, `tauri-plugin-opener` external handoff, rail DND toggle, permission prompt modal, and per-service notifications/permissions settings.
- **M4 (resource management) is implemented; live WebView2 checks are pending.** Scheduler tick, suspend results, crash/unresponsive/browser-exit recovery, blank-page watchdog, memory cap, `--debug-timers`, `scripts/measure.ps1`, Diagnostics and recovery UI are in. Orchestration lives in `src-tauri/src/services/manager/resource.rs`. Remaining: the manual checks in `docs/testing/M4.md`, then tick the M4 boxes in `docs/SPEC.md`.
- **M5 (polish and packaging), M5.1 (settings gaps) and M6 (1Password) are built; live verification is pending.** Shortcuts, workspaces, quick switcher, settings, theme, autostart, global hotkey, NSIS installer + licence file + installer CI job, link rules/downloads/quit confirm, and the `op` fill flow (fill bar, picker, popups, no-secrets log tests) are in. Remaining is human work on real Windows: manual checks in `docs/testing/{M4,M5,M6}.md` and `docs/plans/M5.1.md`, the clean Windows 10 VM install, perf CSVs, and release decisions (app identifier, code signing). **Next task: work through `docs/release-checklist.md`, ticking the spec boxes as each passes.**
- **Notification inbox (post-v1) is built; focus checks on a real desktop are pending.** `pingilot-core::inbox` (memory only, never log or save it), `Inbox.svelte`, four commands in `ui_api.rs`. See `docs/plans/notification-inbox.md` and `docs/testing/notification-inbox.md`.
- **CI.** `ci.yml` runs the Linux jobs (core tests, `cargo deny`, `pnpm audit`, zizmor) on every
  push and PR, and the Windows jobs on PRs, `main`, manual runs and release tags; the installer
  build runs only on manual runs and tags. The check commands live in `xtask/src/ci.rs`
  (`cargo xtask ci`); change them there, not in the workflow. `release.yml` calls `ci.yml` and publishes nothing
  unless it passes. Actions are pinned to commit hashes; Dependabot bumps them weekly.
  `v0.1.2` and `v0.1.3` shipped with a stale `THIRD_PARTY_LICENSES.txt` (it still listed
  `zip`) because CI then ran only on tags and did not gate the release.

## Rules

- Work one milestone at a time, in order. Before starting a milestone, write
  `docs/plans/Mx.md` (steps, files, risks) and keep it updated.
- A milestone is done only when every acceptance box in the spec is ticked and
  these all pass: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`, `pnpm --dir ui check`, `pnpm --dir ui test`.
- WebView2/COM code only in `crates/pingilot-win`. All WebView2 calls on the UI thread.
  Never create webviews in a synchronous Tauri command (WebView2 deadlocks).
- Pure logic goes in `crates/pingilot-core` with unit tests. It must not depend
  on Tauri or Win32, so CI can test it on Linux.
- Library crates deny `clippy::unwrap_used` and `clippy::expect_used`. Typed errors
  with `thiserror`; `anyhow` only in the app binary.
- Every `unsafe` block lives in `pingilot-win` behind a safe wrapper with a `// SAFETY:` comment.
- Service pages are untrusted. Never grant Tauri capabilities to remote URLs, and
  scope capabilities by webview label (`sidebar`), never by window
  (service webviews share the `main` window).
- Never log notification text, titles, URL queries, cookies, or anything
  from `op` (1Password CLI). Hold its secrets in `Zeroizing<String>` only.
- Clean room: never copy code from Rambox or any GPL project. Ferdium recipes
  (MIT) may be imported only through `cargo xtask import-ferdium`.
- New dependencies beyond the spec's Tech stack table need a one-line reason in
  the commit message.
- If the spec is wrong or unclear, stop and propose a spec change; don't guess.
  When code and spec disagree, update `docs/SPEC.md` in the same commit.
- Conventional Commits. Small commits that each build and pass tests.

## Commands (run from the repo root)

```sh
pnpm install                     # JS deps for ui/ and the Tauri CLI
pnpm tauri dev                   # run the app (Windows)
cargo test -p pingilot-core      # fast logic tests, any OS
cargo xtask ci                   # the CI checks, locally (Windows-only steps skipped elsewhere)
cargo clippy --workspace --all-targets -- -D warnings
pnpm --dir ui check              # svelte-check
cargo xtask help                 # repo automation
```

Dev setup and Windows prerequisites: `docs/dev-setup.md`.
