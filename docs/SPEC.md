# Pingilot: Technical Spec

A fast, Windows-first workspace browser in Rust, inspired by Rambox. The name blends "ping" with Vingilot, the ship that carries Eärendil's star across the sky in The Silmarillion.

Last synced from the Claude Docs spec: 18 Nov 2026

## Overview

Pingilot is a Windows-first desktop app that hosts many web apps (Slack, WhatsApp, Gmail, Teams and so on) in one window. Each one runs in its own isolated, persistent browser profile, with unified unread badges, native notifications and aggressive resource management. It is built in Rust on Tauri 2 and Microsoft WebView2.

This spec is written for Claude Code to implement milestone by milestone. Each milestone ships a working app, and its acceptance criteria are the definition of done. When the code and this spec disagree, update the spec in the same commit.

**Goals for v1**

- Host up to 30 services in one window. Each one gets isolated cookies, storage and cache that survive restarts.
- Show an unread count per service and aggregate the counts into the taskbar overlay icon and the tray icon.
- Show native Windows toast notifications per service, with per-service mute, global do-not-disturb and content privacy.
- Use less memory and CPU than Rambox: no bundled Chromium, and background services are throttled, suspended and hibernated on a schedule.
- Run local-only: no account, no cloud sync, no telemetry, no analytics. (Keeping the config in a folder another tool syncs is allowed; see "Config portability".)
- Define services as data (recipes), so adding a service needs no Rust changes.
- Fill logins and one-time codes from 1Password on demand, and use 1Password passkeys through Windows 11.

**Non-goals for v1**

- Cloud accounts, sync or licensing.
- macOS and Linux builds. Keep platform code behind a trait so they can be added later.
- Chrome extensions, AI features, cross-service search, ad-blocking, a built-in password vault (Pingilot fills from 1Password but stores no secrets).
- An auto-update server. Updates come straight from GitHub Releases: the Tauri updater (`src-tauri/src/updater.rs`) checks `latest.json` on the latest release 30 s after start and every 6 h, shows a ribbon, and on click downloads, verifies (minisign key in `tauri.conf.json`) and runs the NSIS installer in passive mode, which relaunches the app. Releases are cut by pushing a `vX.Y.Z` tag (`.github/workflows/release.yml`).

## Key decisions

Pingilot is a Tauri 2 app on Windows, and every service runs in its own named WebView2 profile inside one shared WebView2 environment. These decisions are fixed for v1 unless Milestone 0 proves one unworkable.

| # | Decision | Why |
| --- | --- | --- |
| D1 | Target Windows 10 (1809+) and 11, x64 only. Keep platform code behind a `Platform` trait. | The user is on Windows. WebView2 is Chromium, so Teams, Meet and WhatsApp calls work as in Edge. |
| D2 | Tauri 2 with the `unstable` feature for the shell: main window, sidebar UI, tray, plugins, bundling. | Multi-webview windows need `unstable` ([docs](https://tauri.app/reference/javascript/api/namespacewebview/)). |
| D3 | One WebView2 environment, one named profile per service. | Profiles isolate cookies, storage, IndexedDB and cache while sharing one browser process ([wry changelog](https://v2.tauri.app/release/wry/all-versions/)). |
| D4 | Rust owns all state. The sidebar UI is a view that sends commands and renders events. | One source of truth, testable without a UI. |
| D5 | Use native WebView2 events (notifications, permissions, new windows, process failures) through `webview2-com`, not JS monkey-patching. | Tauri exposes the raw `ICoreWebView2Controller` and environment on Windows ([source](https://docs.rs/tauri/2.11.1/src/tauri/webview/mod.rs.html)). JS shims are the fallback only. |
| D6 | Sidebar UI in Svelte 5 + TypeScript + Vite. | Small compiled output, no runtime framework cost. |
| D7 | Config as versioned JSON files with atomic writes. No database in v1. | Small data, easy to back up and diff. |
| D8 | Recipes are data folders. Pingilot runs most Ferdium `webview.js` recipes through a compatibility shim. | Dozens of working recipes on day one, MIT licensed. |
| D9 | Background throttling stays ON. Background services drop to low memory, then suspend, then hibernate. | Rambox disables throttling. This is the main performance win. |
| D10 | No network calls of Pingilot's own except opening links. | Local-only goal. |
| D11 | Fill passwords and one-time codes from 1Password through its CLI. Passkeys go through Windows 11's passkey provider. | Works on Windows today with Windows Hello. There is no Rust SDK, and the browser extension can't connect to the desktop app from WebView2. |

**Profile isolation fallback order (decided in M0).** Try each in order and record the result in `docs/decisions/0001-profiles.md`:

1. Tauri's `WebviewBuilder` sets a WebView2 profile name. Use it.
2. Otherwise, build each service webview directly with wry as a child of the main window's HWND, using `WebViewBuilderExtWindows::with_profile_name` and the same environment.
3. Otherwise, give each service its own `data_directory`. This starts one browser process per service, so measure and record the extra memory.

## Architecture

One Rust process (the core) owns all state and drives one main window. The window holds a sidebar webview and one child webview per running service, all in one WebView2 environment. WebView2 runs its own browser, renderer and GPU processes, shared across profiles.

```mermaid
flowchart LR
  subgraph core["Rust core (pingilot.exe)"]
    state["state + config"]
    ui_api["ui_api"]
    mgr["ServiceManager"]
    sched["scheduler"]
    win["pingilot-win: WebView2 + Win32 glue"]
    notify["notify + badges"]
    bridge["bridge"]
  end
  subgraph window["Main window"]
    sidebar["Sidebar UI (Svelte)"]
    services["Service webviews<br/>one per service, own WebView2 profile,<br/>bridge + recipe injected"]
  end
  shell["Windows: toasts, taskbar overlay, tray"]
  runtime["WebView2 runtime (Edge engine): one browser process, renderer and GPU processes, shared by every profile"]
  ui_api <-- "commands, events" --> sidebar
  win -- "create, suspend, scripts" --> services
  services -- "postMessage" --> bridge
  notify --> shell
  services -- "runs on" --> runtime
```

Service pages reach Rust only through `postMessage` into the bridge. The sidebar talks through Tauri commands and events.

**Rust modules**

| Module | Responsibility |
| --- | --- |
| `app` | Tauri setup, single instance, main window, close-to-tray, shutdown. |
| `state` | `AppState` (workspaces, services, settings, runtime status) behind `Arc<RwLock<_>>`. Emits `StateEvent`s. |
| `config` | Load and save JSON, schema migrations, atomic writes, backups. |
| `services::manager` | `ServiceManager`: create and destroy service webviews, bounds, visibility, the lifecycle state machine. |
| `services::webview2` | Windows glue: profiles, event handlers, `TrySuspend` and `Resume`, `MemoryUsageTargetLevel`, process failure handling. |
| `recipes` | Load and validate recipes, assemble injected scripts, serve recipe assets on `pingilot://`. |
| `bridge` | Receive and validate messages from injected scripts. Treat every message as untrusted. |
| `badges` | Aggregate unread counts. Render the taskbar overlay icon and set the tray icon state. |
| `notify` | Turn web notifications into Windows toasts. Apply mute, do-not-disturb and privacy. Route clicks. |
| `scheduler` | Idle timers, the background, suspend and hibernate policy, blank-page watchdog. |
| `ui_api` | Tauri commands and events for the sidebar UI. |
| `platform` | `Platform` trait plus the Windows impl: overlay icon, flash frame, toasts, autostart. |
| onepassword | Find and run op, match logins to the page URL, fill through ExecuteScript. |

**Key flows**

1. **Unread count.** Recipe JS in the service page posts `{type: "badge", direct, indirect}` through `chrome.webview.postMessage`. `bridge` validates it and updates the service's unread state. `badges` recomputes the total, updates the overlay and tray, and emits `service-updated` to the sidebar.
2. **Notification.** The page calls `new Notification()`. WebView2 raises `NotificationReceived`. `notify` applies mute, DND and privacy, then shows a toast. A toast click activates the service and calls `ReportClicked`.
3. **Activation.** A sidebar click sends `activate_service`. The manager resumes the service if suspended, or creates it if hibernated. It shows it, sets bounds, and moves the previous service to Background, which starts its timers.

**Threading rules**

- All WebView2 COM calls run on the main UI thread. Use Tauri's `run_on_main_thread` or `with_webview`.
- Never block the UI thread. Long work goes on Tokio tasks.
- Never create webviews inside a synchronous Tauri command. It deadlocks on Windows ([Tauri docs](https://docs.rs/tauri/2.2.0/tauri/webview/struct.WebviewBuilder.html)). Use `async` commands.

## Tech stack

Use the latest stable release of each crate unless a version is pinned below. Pin `webview2-com` and `windows` to exactly the versions `tauri-runtime-wry` uses (check with `cargo tree -i webview2-com`), otherwise the COM types won't match Tauri's.

**Rust crates**

| Crate | Use |
| --- | --- |
| `tauri` 2.x, features `unstable`, `tray-icon`, `image-png` | Shell, child webviews, tray |
| `tauri-plugin-single-instance` | Focus the running instance on second launch |
| `tauri-plugin-window-state` | Remember window size and position |
| `windows` (`Win32_System_Registry`) | Start with Windows: `pingilot-win::run_key` writes the `HKCU` `Run` value with the exe path quoted, plus the `StartupApproved` value, and removes both on disable. `tauri-plugin-autostart` is not used: auto-launch (0.5 and 0.6) writes the path unquoted and leaves `StartupApproved` behind |
| `tauri-plugin-global-shortcut` | Global show/hide hotkey |
| `tauri-plugin-opener` | Open external links in the default browser |
| `webview2-com`, `windows` | Native WebView2 and Win32 calls |
| `tauri-winrt-notification` | Windows toasts with an activation callback |
| `serde`, `serde_json`, `schemars` | Config and recipe files, JSON Schema for recipes |
| `thiserror`, `anyhow` | Typed errors in libraries, `anyhow` only at the app edge |
| `tracing`, `tracing-subscriber`, `tracing-appender` | Structured logs, rolling daily log files |
| `uuid` (v7) | Service and workspace ids |
| `url`, `globset` | URL parsing and navigation rules |
| `tiny-skia`, `ab_glyph` | Render the taskbar overlay badge (bundle an OFL-licensed font) |
| `notify` (dev feature only) | Hot-reload recipes during development |
| `tempfile`, `insta` (dev) | Tests |
| psl | Registrable-domain matching for 1Password logins |
| zeroize | Wipe 1Password secrets from memory after each fill |

**Frontend (sidebar UI)**

- Svelte 5, TypeScript (strict), Vite, `@tauri-apps/api` v2.
- No CSS framework. Use CSS custom properties for light and dark themes.
- Vitest for component logic.

**Toolchain**

- Rust stable, pinned in `rust-toolchain.toml`. MSVC build tools and the Windows SDK.
- Node LTS and pnpm. Tauri CLI v2.
- WebView2 Evergreen runtime. It ships with Windows 11, and the installer bootstraps it on Windows 10.

## Repository layout

A Cargo workspace splits pure logic (`pingilot-core`, testable on any OS) from Windows glue (`pingilot-win`) and the Tauri app.

```text
pingilot/
  Cargo.toml                 # workspace
  rust-toolchain.toml
  CLAUDE.md                  # working rules for Claude Code (see Conventions)
  docs/
    SPEC.md                  # this spec, exported
    decisions/               # ADRs, e.g. 0001-profiles.md
  crates/
    pingilot-core/             # state, config, migrations, recipe model,
                             # scheduler policy, badge math. No Tauri, no Win32.
    pingilot-win/              # webview2-com glue, toasts, overlay icon, autostart
  src-tauri/
    tauri.conf.json
    capabilities/default.json  # sidebar only, never remote URLs
    src/
      main.rs  lib.rs  app.rs  ui_api.rs
      services/manager.rs  services/lifecycle.rs
      bridge.rs  notify.rs  badges.rs  scheduler.rs  onepassword.rs
    inject/                  # JS injected into service pages
      bridge.js  ferdium-shim.js  recipe-wrapper.js
      media.js  notification-shim.js  login-detect.js
    icons/
  ui/                        # Svelte 5 sidebar and dialogs
    src/App.svelte  src/lib/...
  recipes/                   # bundled recipes, one folder each
    whatsapp/  slack/  gmail/  ...
  scripts/measure.ps1        # samples memory and CPU of a process tree to CSV
  xtask/                     # cargo xtask: import-ferdium, check-recipes, package
  tests/                     # integration tests
```

Injected JS lives in plain `.js` files and is embedded with `include_str!`, so it can be linted and unit-tested on its own.

## Data model and storage

All persistent state lives in one versioned `config.json`. Runtime state (unread counts, lifecycle, titles) is never persisted.

**Paths** (installed: Tauri path resolver; portable: the folder next to the exe, see "Portable mode")

| What | Installed | Portable mode |
| --- | --- | --- |
| `config.json`, `config.json.bak` | `app_data_dir()` (roaming) | `data\` |
| User recipes (override bundled ones by id) | `app_data_dir()/recipes/` | `data\recipes\` |
| Window size and position | `app_config_dir()/.window-state.json` (`tauri-plugin-window-state`) | `data\window-state.json` |
| WebView2 user data folder | `app_local_data_dir()` (Tauri's forced default; WebView2 keeps its data in `EBWebView\` inside it; local, it gets large) | `data\WebView2\` |
| Logs, 7 daily files kept | `app_local_data_dir()/logs/` | `data\logs\` |

Code reads every path from one `AppPaths` value resolved at startup, never from the Tauri resolver directly.

Each service's WebView2 profile is named `svc-<uuid>`. Removing a service deletes its profile through the WebView2 profile `Delete` API.

**Persisted types** (`pingilot-core`, serde, `#[serde(default)]` on every optional field)

```rust
pub struct Config {
    pub schema_version: u32,          // starts at 1
    pub settings: Settings,
    pub workspaces: Vec<Workspace>,   // order = sidebar order
    pub services: Vec<ServiceConfig>,
}

pub struct Workspace {
    pub id: Uuid,
    pub name: String,
    pub icon: Option<String>,         // schema v2: one emoji, or None for a first-letter mark
    pub image: Option<String>,        // schema v2: PNG/JPEG/WebP data URL (a rasterised logo); wins over icon
    pub color: Option<String>,        // schema v2: chip background `#rrggbb`, None = generated colour
    pub service_ids: Vec<Uuid>,
    pub last_active_service_id: Option<Uuid>, // M1: shown first on restart/switch
}

pub struct ServiceConfig {
    pub id: Uuid,
    pub recipe_id: String,            // "whatsapp", or "custom" for a bare URL
    pub name: String,
    pub url: String,                  // final URL, {teamId} already substituted
    pub team_id: Option<String>,
    pub enabled: bool,
    pub profile: ProfileRef,          // Own (default) | Shared(String)
    pub notifications: NotificationPrefs, // enabled, sound, show_content
    pub badges: BadgePrefs,           // direct, indirect, include_in_total
    pub resources: ResourcePolicy,    // Default | KeepAlive | Custom { suspend_min, hibernate_min }
    pub user_agent: Option<String>,
    pub custom_css: Option<String>,
    pub custom_js: Option<String>,
    pub zoom: f64,                    // 1.0 = 100%
    pub permissions: BTreeMap<PermissionKind, Decision>, // Allow | Deny
    pub links: LinkHandling,          // Default | AlwaysInternal | AlwaysExternal | BlockPopups
    pub autofill: bool,               // 1Password fill bar and Ctrl+\, default true
}

pub struct Settings {
    pub start_minimized: bool, pub close_to_tray: bool, pub autostart: bool,
    pub theme: Theme,                 // System | Light | Dark
    pub dnd: Dnd,                     // enabled + optional daily schedule + hide_badges
    pub sleep_enabled: bool,          // default true; false stops the idle timers for Default-policy services
    pub suspend_after_min: u32,       // default 5
    pub hibernate_after_min: u32,     // default 60
    pub battery_saver: BatterySaver,  // Off | On | OnBattery (default Off)
    pub memory_cap_mb: Option<u32>,   // optional cap in MB; None = off
    pub global_hotkey: Option<String>,// default "Ctrl+Alt+Space"
    pub badge_style: BadgeStyle,      // Count | Dot
    pub flash_taskbar: bool,          // default true
    pub onepassword: OnePassword,     // enabled, op_path, account_id, submit_after_fill
    // Added in M5.1 (docs/plans/M5.1.md)
    pub default_links: LinkHandling,  // used when a service's `links` is Default
    pub link_rules: Vec<LinkRule>,    // { pattern, service_id }, first match wins, max 100
    pub confirm_quit: bool,           // ask before Ctrl+Q quits, default false
    pub always_on_top: bool,          // default false
    pub show_in_taskbar: bool,        // false = tray only, default true
    pub window_title_follows_service: bool, // default false
    pub hardware_acceleration: bool,  // false = --disable-gpu, machine-specific, needs restart, default true
    pub media_keys: bool,             // false = disable HardwareMediaKeyHandling, machine-specific, needs restart, default true
    pub downloads: Downloads,         // dir: Option<PathBuf> (None = ask), open_folder_on_finish, open_file_on_finish
}
```

**Runtime type (not persisted)**: `ServiceRuntime { state: Lifecycle, unread: Unread { direct, indirect }, title, favicon, last_active, audible, capturing_media, crash_count }`.

**Write rules**

- Debounce saves by 500 ms. Write to a temp file, flush, then rename over `config.json`. Copy the previous good file to `config.json.bak` first.
- On a parse failure, load `.bak`. If that fails too, rename the broken file to `config.broken-<timestamp>.json`, start empty, and tell the user.
- Each schema change bumps `schema_version` and adds a `migrate_vN_to_vN1` function with a test.

## Service lifecycle and isolation

Each service is a state machine owned by `ServiceManager`. Only one service is Active at a time. Hidden services keep running at low memory until policy suspends or unloads them.

```mermaid
stateDiagram-v2
  [*] --> Unloaded
  Unloaded --> Loading: activate / preload
  Loading --> Active: loaded (selected)
  Loading --> Background: loaded (preload)
  Active --> Background: switch away
  Background --> Active: activate
  Background --> Suspended: suspend timer
  Suspended --> Background: battery-saver wake
  Suspended --> Active: activate
  Background --> Unloaded: unload timer
  Suspended --> Unloaded: unload timer
  Loading --> Crashed: renderer exits
  Active --> Crashed: renderer exits
  Background --> Crashed: renderer exits
  Suspended --> Crashed: renderer exits
  Crashed --> Loading: auto-reload (max 3 in 10 min)
```

Disabled sits outside this cycle: disabling destroys the webview, and enabling returns the service to Unloaded. Preloaded services go from Loading straight to Background.

**States**

| State | Webview | Scripts run | Badges and notifications |
| --- | --- | --- | --- |
| `Unloaded` | none | no | none (last known count shown greyed) |
| `Loading` | created, navigating | yes | start once the recipe loads |
| `Active` | visible, memory target Normal | yes | yes |
| `Background` | hidden, memory target Low | yes | yes |
| `Suspended` | hidden, `TrySuspend` succeeded | no | paused until resumed |
| `Crashed` | renderer process gone (child HWND hidden) | no | none, overlay with Reload |
| `Disabled` | none | no | none, icon greyed |

**Transitions**

| From | Event | To | Actions |
| --- | --- | --- | --- |
| Unloaded | activate, or startup preload | Loading | Create webview in its profile, register handlers, add init scripts, navigate |
| Loading | `NavigationCompleted` | Active or Background | Depends on whether it is the selected service |
| Active | another service activated | Background | Hide, set memory target Low, start idle timers |
| Background | activate | Active | Set memory target Normal, set bounds, show, focus |
| Background | suspend timer and policy allows | Suspended | `TrySuspend`. If it returns false, stay Background and retry in 5 min |
| Suspended | activate | Active | `Resume`, then as Background to Active |
| Suspended | battery-saver tick | Background, then Suspended | `Resume` for 30 s so badges sync, then `TrySuspend` |
| Background or Suspended | hibernate timer and policy allows | Unloaded | Close the controller and drop the webview |
| any loaded state | `ProcessFailed` (renderer exited) | Crashed | Hide child HWND (`SetVisible(false)` on crash and `(Crashed, Activate)`), auto-reload after 2 s, at most 3 times in 10 min |
| any | disable | Disabled | Destroy the webview |
| Disabled | enable | Unloaded | none |

**Resource policy defaults** (per service, overridable)

- Notifications ON: stay Background. Never auto-suspend unless the global battery-saver setting is on, which duty-cycles as above.
- Notifications OFF: suspend after `suspend_after_min` (5), unload after `hibernate_after_min` (60).
- Global `sleep_enabled = false` stops those two timers for every service on the `Default` policy. A service's own `Custom` timers still apply, and Battery saver (its own setting) still duty-cycles notification services.
- Per service, Service settings > Sleep picks one of: use the global timers (`Default`), its own suspend and unload minutes (`Custom`, suspend 1 min to 24 h, unload from the suspend value to 7 days), or `KeepAlive` ("Never sleep"). Notification services ignore the timers whichever is chosen, as above.
- `KeepAlive`: never suspend or unload.
- Never suspend or unload while the page is playing audio, using the camera, mic or screen capture, or is fullscreen.

**Startup**

1. Load the last active service first and show it (`Workspace::last_active_service_id`,
   falling back to the first enabled service if it's gone or disabled).
2. Preload services with notifications ON in Background, one every 500 ms, so startup doesn't spike.
3. Leave every other service Unloaded until it's opened.

**Isolation**

- Create exactly one WebView2 environment at startup, for the user data folder in Data model. Every webview uses it, because environments with different options can't share a folder.
- `ProfileRef::Own` uses profile `svc-<uuid>`. `ProfileRef::Shared(name)` uses `shared-<name>`, so for example Gmail and Calendar can share one Google login.
- Two instances of the same recipe get separate profiles, so two Slack workspaces or WhatsApp accounts just work.
- "Clear data" for a service deletes and recreates its profile, then reloads.

**Layout**

- Service webviews fill the window to the right of the sidebar. Recompute bounds on resize, DPI change and sidebar width change.
- Hidden webviews set the controller's `IsVisible` to false. This is required for `TrySuspend`, and WebView2 resumes automatically when the webview becomes visible ([docs](https://docs.rs/webview2-sys/0.1.0/webview2_sys/trait.ICoreWebView2_3.html)).

## Injection layer and bridge

Pingilot injects a small bridge, the Ferdium shim and the recipe into each service's main frame before page scripts run. Pages talk back only through `chrome.webview.postMessage`, received natively in Rust. Service pages never get Tauri IPC.

**Injection order** (`AddScriptToExecuteOnDocumentCreated`, main frame only, via Tauri's `initialization_script`)

1. `bridge.js` defines a non-writable, non-configurable `window.__pingilot` with `setBadge(direct, indirect)`, `setDialogTitle(title)`, `log(level, ...args)` and `_receive(msg)`.
2. `ferdium-shim.js` defines the `Ferdium` object on top of `__pingilot` (see Recipes). Then media.js, notification-shim.js (see Notifications) and login-detect.js (see Password manager).
3. `recipe-wrapper.js` wraps the recipe's `webview.js` in a CommonJS function `(module, exports, require, __dirname)` and calls `module.exports(Ferdium, settings)` on `DOMContentLoaded`.
4. The service's `custom_js`, if any, runs after the recipe. Recipe CSS and `custom_css` are injected on `DOMContentLoaded`.

The title fallback and the blank-page watchdog run in Rust (see Unread counts and Resource management), not as injected JS.

**Messages from page to Rust** (JSON string, `chrome.webview.postMessage(JSON.stringify(msg))`)

```json
{ "ch": "pingilot", "v": 1, "type": "badge", "direct": 3, "indirect": 12 }
{ "ch": "pingilot", "v": 1, "type": "dialogTitle", "title": "Alice" }
{ "ch": "pingilot", "v": 1, "type": "ready", "recipe": "whatsapp", "recipeVersion": "1.2.0" }
{ "ch": "pingilot", "v": 1, "type": "log", "level": "warn", "msg": "selector not found" }
{ "ch": "pingilot", "v": 1, "type": "injectJs", "file": "extra.js" }
{ "ch": "pingilot", "v": 1, "type": "media", "capturing": true }
{ "ch": "pingilot", "v": 1, "type": "notification", "title": "Alice", "body": "hi", "tag": "c1", "silent": false }
{ "ch": "pingilot", "v": 1, "type": "loginForm", "password": true, "otp": false }
```

**Messages from Rust to page** (`ExecuteScript` calling `window.__pingilot._receive(msg)`)

- `{ "type": "darkMode", "enabled": true }`
- `{ "type": "settings", "teamId": "acme" }`

**Receiving rules** (`bridge.rs`)

- Register `WebMessageReceived` on each service's `ICoreWebView2` through `webview2-com`. Read with `TryGetWebMessageAsString`.
- Accept messages from the main frame only. Ignore anything without `ch: "pingilot"` and `v: 1`.
- Reject messages over 16 KB. Clamp counts to 0 to 99,999.
- Coalesce badge updates: apply the latest one per service at most every 250 ms. Drop anything over 20 messages per second per service.
- Treat every message as untrusted. The page shares the main world with the bridge, so it can forge messages. The worst it can do is change its own badge or title.

**Tauri IPC lockout**: grant capabilities only to the sidebar's local origin, never to remote URLs. M0 must include a test showing that `window.__TAURI_INTERNALS__.invoke(...)` called from a service page is rejected.

## Recipes

A recipe is a folder that tells Pingilot how to load a service and read its unread count. Pingilot uses Ferdium's recipe format as is, plus an optional `pingilot` block, so most Ferdium recipes ([MIT](https://github.com/orgs/ferdium/repositories?type=all)) import without edits.

**Folder contents**

| File | Required | Use |
| --- | --- | --- |
| `package.json` | yes | Manifest, Ferdium schema plus optional `pingilot` block |
| `webview.js` | yes | Runs in the page. Exports `(Ferdium, settings) => {...}` |
| `icon.svg` | yes | Sidebar icon |
| `service.css`, `darkmode.css`, other `.css` or `.js` | no | Loaded through `injectCSS` and `injectJSUnsafe` |
| `index.js` | ignored | Ferdium's Node-side class. Pingilot never runs it (see importer) |
| `LICENSE`, `SOURCE` | for imports | Original MIT notice, upstream repo and commit |

**Manifest fields used** ([Ferdium docs](https://github.com/ferdium/ferdium-recipes/blob/main/docs/configuration.md)): `id` (must match the folder), `name`, `version` (semver), `license`, `aliases`, `defaultIcon`, and `config.serviceURL` (with `{teamId}`), `hasTeamId`, `urlInputPrefix`, `urlInputSuffix`, `hasCustomUrl`, `hasHostedOption`, `hasNotificationSound`, `hasDirectMessages`, `hasIndirectMessages`, `message`. `disablewebsecurity: true` is unsupported, and the importer rejects it.

**Pingilot extension block** (all optional)

```json
"pingilot": {
  "userAgent": "Mozilla/5.0 ... Edg/142.0.0.0",
  "internalHosts": ["*.slack.com", "slack-edge.com"],
  "authPopupHosts": ["accounts.google.com", "login.microsoftonline.com"],
  "authPopupReturnsToService": true,
  "badgeFromTitle": true,
  "defaultResources": "KeepAlive"
}
```

**Ferdium shim** (`ferdium-shim.js`, backed by `window.__pingilot`)

| API | Pingilot behaviour |
| --- | --- |
| `setBadge(direct, indirect = 0)` | Post a `badge` message |
| `setDialogTitle(title)` | Post a `dialogTitle` message |
| `loop(fn)` | `setInterval(fn, 1000)`, each call in try/catch, errors logged once per minute |
| `safeParseInt(text)` | Number, or 0 for null, undefined or NaN |
| `isImage(url)` | True for common image extensions |
| `injectCSS(...paths)` | Look up the file in the embedded asset map. Apply it as a constructable stylesheet (`document.adoptedStyleSheets`), so a strict page CSP can't block it |
| `injectJSUnsafe(...paths)` | Post `injectJs`. Rust runs the file with `ExecuteScript`, which page CSP doesn't block |
| `onNotify(fn)` | Wrap `window.Notification` so `fn` can rewrite title and options before the real constructor runs |
| `handleDarkMode(cb)` | Store `cb`. Call it on `darkMode` messages with helpers that apply or remove `darkmode.css` |
| `clearStorageData`, `releaseServiceWorkers` | No-op with a debug log. Profiles handle storage |
| anything else | A `Proxy` returns a no-op and logs `unsupported Ferdium API: <name>` once |

`require` inside the wrapper supports only `require('path')` (with `join`). `__dirname` is a virtual root that maps to the asset map. Rust builds the asset map at injection time by embedding every `.css` and `.js` file in the recipe folder as strings.

**Importer** (`cargo xtask import-ferdium <ferdium-recipes-path> <id>...`)

1. Copy the folder and add `LICENSE` and `SOURCE` (repo URL and commit hash).
2. Validate `package.json` against the JSON Schema generated by `schemars`.
3. Fail if `webview.js` uses `require('electron')`, `ipcRenderer` or any Ferdium API outside the table above.
4. Warn if `index.js` does more than `module.exports = Ferdium => Ferdium`, for example `overrideUserAgent`. Port that by hand into `pingilot.userAgent`.

**Bundled set for v1**: WhatsApp, Slack, Gmail, Google Calendar, Outlook, Microsoft Teams, Discord, Telegram, Messenger, Google Chat. A `custom` recipe covers any other URL, with badges read from the title only.

User recipes in `app_data_dir()/recipes/` override bundled ones with the same `id`. In debug builds, the `notify` crate watches that folder and reloads affected services when files change.

## Unread counts, badges and tray

Each service reports a direct count (DMs, mentions) and an indirect count (other activity). Pingilot sums direct counts into the taskbar overlay and the tray icon. Indirect-only activity shows as a dot.

**Count sources, in priority order**

1. Recipe `setBadge(direct, indirect)`.
2. Title fallback in Rust on `DocumentTitleChanged`. It's used when the recipe sets `pingilot.badgeFromTitle: true`, for `custom` services, or when no `badge` message arrives within 20 s of `NavigationCompleted`. It stops for good once a `badge` message arrives.

**Title fallback rule** (unit-tested in `pingilot-core`)

- Match the first `\(([^)]+)\)` in the title.
- If the group is `•`, set indirect = 1 and direct = 0.
- Otherwise join all digits in the group: "(1,234)" gives 1234. No digits gives 0.
- No match gives 0, 0.

**Badge display**

| Where | Shows |
| --- | --- |
| Sidebar service icon | Direct count ("99+" above 99), or a dot for indirect only, respecting `badges.direct` and `badges.indirect` |
| Sidebar workspace | Sum of its services' direct counts |
| Taskbar overlay (`Window::set_overlay_icon`) | Total direct count across services with `include_in_total`. 1 to 99 as digits, 100+ as a filled dot. Indirect only: a small dot. Zero: no overlay |
| Tray icon | Three images: normal, unread, do-not-disturb. Tooltip "Pingilot: 5 unread" |
| Window title | `Pingilot`, or `(5) Pingilot: WhatsApp, Alice` with the active service and dialog title |

**Overlay rendering**: draw a red circle with white digits using `tiny-skia` and `ab_glyph` at 16, 20, 24 or 32 px depending on the DPI scale. Cache images by `(count_label, size)`.

**Tray menu**: Show or hide, Do not disturb (off, 1 hour, until tomorrow 8:00, on), a list of services with unread counts (click opens), Settings, Quit. Left click toggles the window.

**Do not disturb** can optionally hide the overlay and tray unread state. It never stops counts updating in the sidebar.

## Notifications

Pingilot handles web notifications natively through WebView2's `NotificationReceived` event (`ICoreWebView2_24`) and shows its own Windows toasts. A JS shim covers older runtimes and service-worker notifications created from the page.

**Native pipeline** (`notify.rs`)

1. On webview creation, `QueryInterface` for `ICoreWebView2_24` and add a `NotificationReceived` handler. If that fails, log it and use the JS fallback for this service.
2. In the handler, set `Handled = true` so WebView2 shows nothing itself. Copy title, body, tag and silent flag, then return fast: page scripts are blocked until the handler returns ([docs](https://learn.microsoft.com/en-us/dotnet/api/microsoft.web.webview2.core.corewebview2.notificationreceived)).
3. Apply the rules below. If the toast is suppressed, call `ReportClosed`.
4. Show the toast with `tauri-winrt-notification`, then call `ReportShown`.
5. On toast activation: show and focus the window, activate the service, call `ReportClicked`.
6. On the notification's `CloseRequested` (the page called `close()`), remove the toast if possible and drop the reference.

Keep each `ICoreWebView2Notification` in a map keyed by toast id. Drop entries on close, or after 10 minutes. All `Report*` calls run on the UI thread.

**Rules, in order**

| Check | Result |
| --- | --- |
| Service notifications off | Suppress |
| Do not disturb active | Suppress. Optionally flash the taskbar once |
| Same service and tag within 2 s | Replace the earlier toast, or skip if replacement isn't supported |
| `show_content` off | Title = service name, body = "New message" |
| `sound` off, or the recipe has `hasNotificationSound` | Silent toast |
| Window not focused and "flash taskbar" on | `request_user_attention(Informational)` |

**Toast content**: title, body (truncated to 200 characters), and the service's recipe icon as the app logo. Rasterize it once to PNG and cache it under `app_local_data_dir()/icons/`. Per-notification icon URLs are ignored in v1, because fetching them from Rust has no cookies.

**JS fallback** (`notification-shim.js`: the `Notification` replacement only when the native event is unavailable, the `showNotification` override always)

- Replace `window.Notification` with a class that posts `{type: "notification", title, body, tag, silent}`. Make `permission` return "granted".
- Always override `ServiceWorkerRegistration.prototype.showNotification` from the page side to post the same message. Native `NotificationReceived` covers non-persistent notifications only.
- On a fallback toast click, activate the service and run `ExecuteScript` to dispatch a `click` event on the stored shim instance.

**Toast identity**: toasts need an AppUserModelID. The installer creates a Start menu shortcut with the app's identifier. In dev builds, set the AUMID explicitly and document the one-time shortcut setup in `CLAUDE.md`.

### Notification inbox

A list of the notifications that arrived while the user was not looking at that service, opened from the rail. Rules live in `pingilot-core::inbox`.

- **Recorded**: every toast shown, and everything do not disturb held back, unless the service was on screen (window focused, service active, no Pingilot screen covering it). Services with notifications off are not recorded.
- **Repeats**: same service and same non-empty tag replaces the entry, moves it to the top, marks it unread and adds one to its count. The same text from the same service and tag within 2 seconds is one notification.
- **Read**: opening the service, or bringing it back on screen, marks its entries read. They stay listed until dismissed or cleared. Disabling or removing the service deletes them.
- **Opening an entry** activates the service and passes the click to the page only when it still has that exact notification (matched by tag, or the live native object), never a different one.
- **Privacy**: memory only, gone when Pingilot quits, never written, exported or logged. With `show_content` off only the service name and "New message" are stored, and turning it off rewrites the entries already there. Events to the sidebar carry the unread count only.
- **Limits**: 200 entries, 50 per service, title 100 characters, body 200. The oldest goes first.

## Permissions, navigation and user agent

Pingilot decides every permission, popup and outside link itself, per service, and stores the decisions in `config.json`. Nothing is persisted in WebView2 profiles.

**Permissions** (`PermissionRequested`)

| Kind | Default |
| --- | --- |
| Notifications | Allow if the service's notifications are on, otherwise Deny |
| Camera, Microphone, Geolocation, ClipboardRead, other sensors | Use the stored decision. If none, take a deferral and show a Pingilot prompt: "Slack wants to use your microphone" with Allow, Deny and "Remember" |
| Autoplay | Allow |
| MultipleAutomaticDownloads, FileReadWrite, LocalFonts, MIDI, WindowManagement | Deny |

Set `SavesInProfile` to false where the runtime supports it. A Settings page lists stored decisions per service, with Reset.

**Media tracking**: `media.js` wraps `getUserMedia` and `getDisplayMedia`, tracks live tracks, and posts `{type: "media", capturing: true | false}` on change. Combine it with `IsDocumentPlayingAudioChanged` to set `audible` and `capturing_media`, which block suspend and unload. Screen sharing uses WebView2's built-in picker.

**New windows** (`window.open`, `target=_blank`, middle and Ctrl clicks)

| URL matches | Result |
| --- | --- |
| `authPopupHosts` (recipe) or the default list: `accounts.google.com`, `login.microsoftonline.com`, `login.live.com`, `appleid.apple.com`, `github.com/login`, `*.okta.com` | Popup window in the same environment and profile, set as the request's `NewWindow` so `window.opener` works (Tauri `on_new_window` with `NewWindowResponse::Create`) |
| `internalHosts` (recipe) or the service's own host | Popup window in the same profile, unless the effective `links` is `AlwaysExternal` (opens in the default browser) or `BlockPopups` (blocked) |
| anything else | Default browser via `tauri-plugin-opener`, unless the effective `links` is `AlwaysInternal` |

The effective `links` is the service's own value, or `Settings.default_links` when the service's is `Default`. `BlockPopups` never blocks the auth popups above, because sign-in would break, and never blocks links to other sites (those still go to the default browser).

**Link rules** (`Settings.link_rules`, Settings > Links). Before a link is handed to the default browser, the manager checks the rules in order. The first rule whose pattern matches and whose service still exists and is enabled wins: that service is activated and loads the URL (a service with no webview starts on it). A pattern is `http://` or `https://`, a host where `*` matches any characters except `/`, then an optional path where `*` matches anything; no path matches every path; a port in the pattern must match, otherwise any port does. The host must keep a letter or digit and a dot (or be written out as `localhost`), so a rule cannot capture every link. Only `http` and `https` links are routed. Rules for removed services are dropped when settings are saved. The link itself is never logged.

`authPopupReturnsToService` (recipe, default false; set for Gmail, Google Calendar and Google Chat): when an auth popup navigates to the service's own host (Google's "Sign in" link ends on `mail.google.com`), the host cancels that navigation, closes the popup and loads the URL in the service webview, so the signed-in app appears in the service instead of a stray window. Leave it off for OAuth popups that talk to `window.opener`.

**Top-level navigation** (`NavigationStarting`)

- Allow `http` and `https` anywhere. Auth flows redirect across domains.
- Hand `mailto:`, `tel:`, `msteams:`, `slack:`, `zoommtg:` and other app schemes to the OS, then cancel.
- Cancel `file:`, `data:` and `javascript:` at the top level.

**Downloads** use WebView2's default download UI until the user picks a folder in Settings > General. With a folder set (`Settings.downloads.dir`, an absolute local path with no `..` and no UNC share), `DownloadStarting` saves there without asking: the suggested name is reduced to a safe file name (no folders, no characters Windows rejects, no device names such as `CON`) and a number is added (`name (2).ext`) rather than overwriting. If the folder cannot be created, WebView2's own dialog takes over. "Show in folder" and "Open file" run when the download completes; only documents, images, audio, video and archives are ever opened (`pingilot_core::downloads::safe_to_open`), never programs or scripts, because a page chooses the file name. Paths are never logged.

**User agent**

- Precedence: the service's `user_agent`, then the recipe's `pingilot.userAgent`, then WebView2's default (a real Edge UA, which most services accept).
- Apply it with Tauri's `user_agent()` on the builder.
- If a service uses a custom UA, add a `WebResourceRequested` filter for `accounts.google.com` and restore the default `User-Agent` header there. Google sign-in rejects mismatched agents. This replaces Rambox's "Google Login Fix" extension.

## Password manager: 1Password

Pingilot fills logins and one-time codes from 1Password on demand, through the 1Password CLI (`op`). The 1Password desktop app approves each session with Windows Hello. Passkeys need no Pingilot code: Windows 11 routes them to 1Password when it's the system passkey provider.

**Options considered**

| Option | Verdict | Why |
| --- | --- | --- |
| 1Password CLI with desktop app integration | Use | Supported on Windows with Windows Hello sign-in through the desktop app ([docs](https://developer.1password.com/docs/cli/get-started)). Rust calls it as a subprocess |
| 1Password SDKs with desktop app auth | Fallback only | No Rust SDK. During beta, desktop auth was Mac and Linux only, with Windows promised at GA ([docs](https://www.1password.dev/sdks/desktop-app-integrations)). Would need a Node sidecar |
| 1Password browser extension inside WebView2 | Rejected for v1 | The desktop app only connects to verified browsers or ones the user adds ([support](https://support.1password.com/additional-browsers/)). Otherwise the extension runs standalone, without desktop unlock |
| Universal Autofill | Not available | Mac only. On Windows, Ctrl+\\ autofills in browsers only ([community](https://1password.community/discussion/135143/1p8-for-desktop-app-autofill-not-working)) |

**Setup**

1. The user installs the CLI (`winget install AgileBits.1Password.CLI`) and turns on Settings > Developer > Integrate with 1Password CLI in the 1Password app.
2. In Pingilot, Settings > Passwords > 1Password: Pingilot finds `op.exe` on `PATH`, in the WinGet links folder, or at a path the user picks. It requires `op --version` 2.x, runs `op account list --format json`, and the user picks an account. Store only the `op` path and account ID.
3. "Test connection" runs `op item list --categories Login --format json --account <id>`, which triggers the first Windows Hello prompt.

**Triggers** (never automatic)

- **Ctrl+\\** in any service or auth popup, the same shortcut 1Password uses in browsers.
- **Fill bar**: `login-detect.js` watches for a visible password or one-time-code field (`MutationObserver`, debounced 500 ms) and posts `{type: "loginForm", password, otp}`. If items match, the manager shrinks the service webview 36 px from the top, and the UI shows "1Password: 2 logins for slack.com \[Fill\] \[×\]" in that strip. Dismissed bars stay hidden until the next page load.

**Matching**

- Use the top-level URL from `ICoreWebView2::Source` in Rust, never a URL the page reports.
- Cache `op item list` metadata (id, title, URLs, username) in memory for 10 minutes. Never write it to disk.
- Match order: exact host, then same registrable domain (eTLD+1 via `psl`).
- Require `https` unless the item's URL is `http`.
- One match fills directly. Several open a picker with titles and usernames, last used first.

**Fill**

1. Re-read `Source`. Abort if the host changed since the trigger.
2. Run `op item get <id> --fields label=username,label=password --reveal --format json --account <id>`. For a code, run `op item get <id> --otp` separately, because `--otp` can't be combined with `--fields` ([community](https://1password.community/discussion/145348/retrieve-password-and-otp-in-a-single-cli-command)). Confirm the exact flags against `op item get --help` in the M6 spike.
3. Hold secrets in `zeroize::Zeroizing<String>`. Escape them with `serde_json::to_string` into a fill script, run it with `ExecuteScript` on the main frame, then drop them.
4. The fill script finds the visible username field (`autocomplete=username`, `type=email`, or the text input before the password field) and the password field. It sets values through the native `value` setter and dispatches `input` and `change`, so React and Vue forms register them. It never submits unless `submit_after_fill` is on (default off).
5. Multi-step logins (Google, Microsoft): fill whatever fields exist. Remember the chosen item per service for 2 minutes, so the next step's Ctrl+\\ fills without the picker.

**Process handling**: `tokio::process::Command` with no shell and `CREATE_NO_WINDOW` (no console flash), with a 60 s timeout for the Windows Hello prompt. The bar shows "Waiting for 1Password" meanwhile. Map exit codes and stderr patterns to: not installed, integration off, locked or denied, timed out, item not found.

**Passkeys**: nothing to build. Since the November 2025 Windows update, the MSIX build of 1Password shows up as a passkey provider under Settings > Accounts > Passkeys > Advanced options ([1Password](https://www.1password.community/announcements-52/official-release-1password-now-supports-windows-11-passkeys-23422)), for any app that supports passkeys. M6 verifies that WebView2 WebAuthn reaches it.

**Security rules**

- Secrets never cross the bridge or reach the UI webview. The picker gets titles and usernames only.
- Only user actions trigger fills. A page can make the bar appear, nothing more.
- Log the exit status and error class only. Never log `op` output, stderr text or item titles.
- At most one fill per 2 s per service.
- Don't bundle or redistribute `op.exe`.

**Extensibility**: the feature sits behind a `CredentialProvider` trait (`list_logins(host)`, `get_login(id)`, `get_otp(id)`), so the Bitwarden CLI (`bw`) can be added later.

## Resource management

Pingilot's speed advantage comes from leaving Chromium's background throttling on and stepping hidden services down through low memory, suspend and unload. A 30-second scheduler tick in Rust drives every step.

**Throttling**: pass no flags that disable background timer throttling. Hidden webviews (`IsVisible = false`) report `document.hidden`, so Chromium throttles their timers. After a few minutes hidden, chained timers may run only about once a minute, so a long-hidden service's badge can lag by up to a minute. That's accepted.

**Scheduler tick** (every 30 s, `scheduler.rs`, policy as pure functions in `pingilot-core`; shortened via `--debug-timers` or `PINGILOT_DEBUG_TIMERS=1` for testing)

1. For each Background or Suspended service, compute idle time from `last_active`.
2. Skip it if `audible`, `capturing_media`, fullscreen, or `KeepAlive`.
3. Apply the policy from Service lifecycle: suspend, duty-cycle in battery saver, or unload.
4. Battery saver turns on with the setting, or automatically on battery power if "Battery saver on battery" is set (`GetSystemPowerStatus`).

**Memory cap** (setting, default off, for example 3 GB)

- Every 60 s, sum the private working set of all WebView2 processes from `GetProcessExtendedInfos` and `GetProcessMemoryInfo`.
- Over the cap: unload eligible `Background` services in this order until estimated memory is under the cap. First notifications-off services, then least recently used (`last_active` oldest first). Never `Active`, `Suspended` (already suspended until the hibernate timer fires), `Loading`, `Crashed`, `Unloaded`, `Disabled`, `KeepAlive`, `audible`, `capturing_media`, or `fullscreen` services.
- Per-service memory is approximate, since renderer processes can be shared. Show it as approximate in diagnostics.

**Blank-page watchdog**: 15 s after `NavigationCompleted`, and every 5 minutes while Background, run `ExecuteScript("document.body ? document.body.childElementCount : -1")`. Two results of 0 or -1 in a row trigger a reload. It never runs on Suspended services.

**Process failures** (`ProcessFailed`)

| Kind | Action |
| --- | --- |
| Render process exited | That service goes to Crashed, then auto-reload per the lifecycle table |
| Render process unresponsive | Show "Not responding" with Wait and Reload |
| Browser process exited | Every webview is dead. Recreate the environment, reload loaded services in startup order, show a banner |

**Resume from sleep** (`WM_POWERBROADCAST`, `PBT_APMRESUMEAUTOMATIC`): wait 5 s, then run the watchdog on every loaded, non-suspended service.

## UI shell

The Svelte UI webview fills the whole window and sits under the service webviews, which cover the area right of the rail. Modals, `Crashed` state (`PingilotServiceHost` child `HWND`s remain hidden via `SetVisible(false)` on entry and `(Crashed, Activate)`), and `"Not responding"` prompts hide the active service webview so the UI can draw overlays without `HWND` occlusion; top banners (such as the browser-process-exited banner and 1Password fill bar) shrink the service webview's `top_inset` instead.

**Layout**

- Native title bar in v1. Minimum window size 800 × 600.
- Left rail 64 px wide, expandable to 220 px with labels. Top to bottom: one folder per workspace (see Workspaces), a divider, then buttons: do-not-disturb, Manage workspaces and Settings.
- A service icon shows its badge and state: dimmed when Unloaded, a small moon when Suspended, a warning mark when Crashed, greyed when Disabled.
- Drag to reorder services and workspaces.
- Empty state: "Add your first service" with the catalog.

**Workspaces**: a named, ordered group of services (name up to 50 characters, optional picked icon or logo, optional chip colour, at most 20 workspaces). Each service belongs to exactly one workspace. Switching workspace activates that workspace's last active service, or shows an empty service area when it has none. Icons come from the bundled SVG Logos and Simple Icons (CC0) and Tabler (MIT) sets through a searchable, category-filtered picker shared with the service Appearance tab; see `docs/plans/icons.md`. The workspace settings screen is master and detail with a Save / Discard footer and drag-to-reorder (`docs/plans/workspace-settings-redesign.md`). Full design and open items: `docs/plans/workspaces.md`.

- **Workspace folders** (decision 0005, supersedes the dropdown chip): the rail shows one folder per workspace, in workspace order, as an accordion with one folder open at a time. The open folder is a tinted container (the workspace colour at 16% alpha) with a header showing only the workspace glyph, then its service tiles. Every other folder is one tile with a 2x2 preview of its first four services, its name, and an unread total. Clicking a collapsed folder activates that workspace and opens it; clicking the open folder's header collapses it without changing the active service (the collapsed tile keeps the active marker). With a single workspace the rail shows a plain service list and no folder chrome. Every open folder (and the plain list) ends with a dashed "+" tile that adds a service to that workspace; an empty workspace shows only its header and that tile. The Manage workspaces button in the footer opens the settings screen, where new, rename, icon, order and remove live. Tooltips are native `title` tooltips (name, " · "-joined state, shortcut); a custom card cannot draw over the service `HWND`s. Badges: unread count pill top right (99+ cap), attention dot, moon (Suspended) or warning (Crashed) top left, bell-off (muted) or mic/speaker bottom left.
- The workspace on screen follows the active service: a toast click, quick switcher pick or link rule that activates a service in another workspace moves the rail there. Moving the service that is on screen to another workspace moves the rail with it.
- The rail lists every workspace's services (the open folder in full, the others as previews). The quick switcher searches every workspace and labels each result with its workspace when there are two or more. The service context menu has "Move to workspace". Add Service has a Workspace field (default: the current one, or create a new one).
- Deleting a workspace that has services asks first: move them to a chosen workspace (default: the previous one, or the next when it was first) or delete them with it. The services are moved or removed one by one before the workspace goes, so deleting never takes services along unasked.
- Startup preloads notification-on services in every workspace, not only the first, so toasts arrive from workspaces that are not on screen.

**Service context menu** (right-click): Reload, Mute notifications, Hibernate now, Clear data, Disable, Settings, Remove.

**Dialogs**

| Dialog | Contents |
| --- | --- |
| Add service | Two full-area screens (no dialog). Step 1: a searchable, category-filtered grid of recipes with an "N added" count and a Custom website card. Step 2 reuses the service settings screen: General (name, team id with prefix and suffix, custom URL, workspace, new workspace), Notifications, Sleep, Appearance, Permissions (informational), with Cancel and Add service in the footer. The service is created first, then the changed settings are applied to it. The Workspace field defaults to the workspace whose "+" opened the screen. Categories come from a UI-side table (`catalog.ts`), not the recipe. |
| Service settings | Notifications, Sleep, Appearance and Permissions tabs with a Save / Discard footer (no autosave), plus stored permission decisions with Reset; see `docs/plans/service-settings-redesign.md` |
| Settings screen (global) | Same layout as service settings: full-area screen, tab list on the left with a summary per tab, cards on the right. Edits go into a draft; a footer shows Unsaved changes with Discard and Save changes, and leaving with unsaved edits asks first. Diagnostics, About and the config file section act immediately and are not part of the draft |
| Settings: General | Start minimized, close to tray, autostart, theme, global hotkey, show in taskbar, always on top, service name in the window title, ask before quitting, download folder and what to do when a download finishes, config export and import |
| Settings: Links | Default pop-up and link handling, link rules (pattern to service) |
| Settings: Notifications | Do-not-disturb schedule, flash taskbar |
| Settings: Performance | Sleep on/off, suspend and unload defaults, battery saver, memory cap |
| Settings: Recipes | Installed recipes with versions and source, Open recipes folder |
| About | Version, licenses, Ferdium MIT notices |
| Settings: Diagnostics | Per service: state, approximate memory, unread, last active, crash count, plus a Copy diagnostics button |
| Settings: Passwords | 1Password on or off, op path, account, Test connection, submit after fill |

**Keyboard shortcuts**: intercept them on every service controller with `AcceleratorKeyPressed`, setting `Handled = true` so the page never sees them.

| Keys | Action |
| --- | --- |
| Ctrl+Shift+K | Quick switcher, fuzzy search, unread first. Not Ctrl+K, which Slack, Discord and Teams use |
| Ctrl+1 to 9 | Nth service in the current workspace |
| Ctrl+Tab, Ctrl+Shift+Tab | Next and previous service |
| Ctrl+Alt+1 to 9 | Nth workspace |
| Ctrl+R or F5, Ctrl+Shift+R | Reload, hard reload |
| Alt+Left, Alt+Right | Back, forward |
| Ctrl+=, Ctrl+-, Ctrl+0 | Zoom the service, saved per service |
| Ctrl+Shift+M | Toggle do not disturb |
| Ctrl+, | Settings |
| Ctrl+Q | Quit Pingilot, after a confirmation when "Ask before quitting" is on (the tray's Quit never asks) |
| Ctrl+Alt+Space (global, configurable) | Show or hide Pingilot |
| F12 (debug builds) | DevTools for the active service |
| Ctrl+\\ | Fill login or one-time code from 1Password (same shortcut as 1Password in browsers) |

**Theme**: System, Light or Dark. Set each profile's `PreferredColorScheme` to match, so sites that follow `prefers-color-scheme` switch too. Also send `darkMode` to recipes that registered `handleDarkMode`.

## Security

Every service page is untrusted third-party code, and so is any recipe it runs. A compromised page must not be able to reach the filesystem, other services, Pingilot's config, or Tauri commands.

**Rules**

- **No Tauri IPC for remote origins.** Capabilities apply to the sidebar's local origin only (see the M0 test in Injection layer).
- **Sidebar UI** loads only bundled assets, under the CSP `default-src 'self' ipc: http://ipc.localhost; img-src 'self' data:; style-src 'self' 'unsafe-inline'` (the `ipc:` sources are Tauri's own IPC channel). It never loads remote content.
- **Bridge surface is minimal.** A message can only change the sender's own runtime state: badge, dialog title, media flag, a notification, or `injectJs` of a file in its own recipe's asset map. Reject any `injectJs` name with path separators or `..`.
- **Profiles stay isolated.** Services share cookies only through an explicit `Shared` profile.
- **Web security is never disabled.** Recipes with `disablewebsecurity` are rejected.
- **External links**: open only `http`, `https`, `mailto` and allow-listed app schemes. Ask "Open in Zoom?" for any other scheme on first use. Never open `file:` paths or executables.
- **DevTools** are disabled in release builds (`AreDevToolsEnabled = false`) unless the user turns on Developer mode.
- **Password autosave** is off by default (`IsPasswordAutosaveEnabled`), with a setting to enable it.
- **Logging never records** notification text, page titles, URL query strings, cookies or message contents. `tracing` fields go through a redaction helper with unit tests.
- **Supply chain**: `cargo deny` in CI (advisories, and licenses that allow no GPL or AGPL), plus `pnpm audit`.
- 1Password secrets follow the extra rules in Password manager: 1Password. They never cross the bridge, reach the UI webview, or appear in logs.

Out of scope for v1: app lock with a master password, encrypted config, and protection against local malware that can already read the user's profile folder.

## Config portability

Added after M5 (see `docs/plans/config-portability.md`). Pingilot makes no network calls for this.

- **Export / import**: a JSON file with `format: "pingilot-config"`, `version`, the services (ids kept) and the settings. Never sessions. `dnd` and `onepassword` are never included. Export can leave out machine-specific settings (start with Windows, start hidden, global hotkey, memory cap).
- **Import** shows what will change before anything is applied. The user chooses which services (new and changed are listed), whether to apply general settings, and whether to also overwrite machine-specific settings (off by default, each changed value shown as old and new). Existing services with the same id are updated; others are added; nothing is deleted.
- **Location**: `--config <path>` overrides a `location.json` pointer in the default data folder, which overrides the default. Changing it copies the current config to a new path. If a file is already at the chosen path (including when going back to the default), nothing happens until the user picks: **use that file** (it must be a real config, not an export; Pingilot restarts and loads it whole, and the current config stays where it was as a backup) or **replace it with the current config** (the old file is kept as `config.old-<time>.json`), or cancel. In portable mode the pointer and the "Change location" UI are off; `--config` still works and a relative path resolves against the portable folder.
- **Folder sync**: pointing the location at a folder synced by another tool is the supported "sync". Pingilot polls the file every 5 s and, when it changed outside the app, offers the import review for it.

## Portable mode

Added after M6 (see `docs/plans/portable-mode.md` and `docs/decisions/0004-portable-mode.md`). The same exe as the installer; no separate build.

- **Switch**: portable mode is on when a file named `Pingilot.portable` sits next to the running exe. Its contents are ignored.
- **Layout**: everything Pingilot keeps lives in `data\` next to the exe (see the Paths table). The zip ships `Pingilot.exe`, `Pingilot.portable`, `README-portable.txt` and `THIRD_PARTY_LICENSES.txt`; `data\` is created on first run.
- **Identity**: the Tauri identifier is `dev.pingilot.portable`, so the single-instance lock, AUMID and toast history are separate from the installed app and both can run at once. Two portable copies share that identity: the second launch focuses the first.
- **Not writable**: if `data\` cannot be created or written, a message box names the folder and the app exits. It never falls back to `%APPDATA%`.
- **WebView2**: the Evergreen runtime is required. If it is missing, a message box offers Microsoft's download page and the app exits.
- **Machine footprint**, all under HKCU and all removed by Settings > Data > "Remove from this PC": the toast AUMID key (`Software\Classes\AppUserModelId\dev.pingilot.portable`, written on the first toast of a run) and, only when the user turns it on, the Start with Windows values `Pingilot (portable)` in `...\CurrentVersion\Run` and `...\Explorer\StartupApproved\Run`.
- **Start with Windows** is per PC: in portable mode it reflects the Run value on this PC, not `config.json`, and the Run value holds the quoted exe path. If the folder has moved, the value is repointed at startup.
- **Window state** is saved by Pingilot itself (not `tauri-plugin-window-state`, which writes under `%APPDATA%`) and clamped to the monitors present at restore.
- **Relative paths**: in portable mode the download folder and the `op` path may be stored relative to the folder (`.\Downloads`) when they are inside it, so they survive drive-letter changes.
- **Storage warnings**: a network drive or a OneDrive folder gets a non-blocking warning in Settings > Data.
- **Logins** move with the folder on the same PC and Windows user only. WebView2 encrypts cookies with a per-user DPAPI key, so on another user or PC the services are present but signed out.
- **Distribution**: `Pingilot-<version>-portable-x64.zip`, built by `cargo xtask package` with the installer, 20 MB or less, a CI artefact until code signing is decided.

## Performance budgets

These are targets to measure against, not promises. Each milestone records its numbers in `docs/perf/<milestone>.csv`, and any regression over 10% needs a note in the commit.

| Metric | Target | How measured |
| --- | --- | --- |
| Installer size (without WebView2 bootstrapper) | 20 MB or less | File size of the NSIS installer |
| Cold start to sidebar visible | 800 ms or less | `tracing` span from `main` to the UI's first `ready` event |
| `pingilot.exe` private memory, idle, 10 services | 40 MB or less | `scripts/measure.ps1` |
| Sidebar UI renderer memory | 60 MB or less | `GetProcessExtendedInfos` |
| `pingilot.exe` CPU, 10 services in Background, window hidden, 10 min average | 0.5% of one core or less | `scripts/measure.ps1` |
| Switch: Background to Active | 100 ms or less to visible | `tracing` span |
| Switch: Suspended to Active | 500 ms or less to visible | `tracing` span |
| Toast shown after `NotificationReceived` | 500 ms or less | `tracing` span |
| Badge update, active or recently hidden service | 2 s or less after the DOM changes | Manual test with a test page |
| Badge update, service hidden over 5 min | 70 s or less | Manual test, see Throttling |
| UI-thread work | No single task over 50 ms | `tracing` warning when exceeded |

**Rambox comparison**: `scripts/measure.ps1` samples private working set and CPU for a process tree every 5 s for 10 minutes and writes CSV. Run it on Rambox and on Pingilot with the same 10 services, logged in, window hidden. Record total memory and CPU for both. Expect the biggest gains in background CPU and shell overhead. Per-service memory will be similar, because both render with Chromium.

## Milestones

Build in seven milestones. M0 is a throwaway spike that settles the risky platform questions; each later milestone ends with a working app. A milestone is done when every box is ticked and CI is green.

### M0: Platform spike

A minimal Tauri app with a sidebar and two child webviews (WhatsApp Web and Gmail) in separate named profiles.

- [x] Two different Google accounts logged into two Gmail services, both still logged in after restart (manual, see `docs/testing/M0.md`).
- [x] Both profiles share one WebView2 browser process (checked with `ICoreWebView2Environment8::GetProcessInfos`).
- [x] `window.__TAURI_INTERNALS__.invoke(...)` from a service page is rejected.
- [x] Raw `ICoreWebView2` access works. `TrySuspend` on a hidden, idle webview returns true. `MemoryUsageTargetLevel` can be set.
- [x] `NotificationReceived` fires for `new Notification("x")` on a local test page (only while that webview is visible — see the ADR; M3 needs a real fix for hidden services).
- [x] `docs/decisions/0001-profiles.md` records which profile option was chosen and why.

### M1: Core shell

`pingilot-core` (config, migrations, state), the rail UI, adding custom-URL services, `ServiceManager` (Unloaded, Loading, Active, Background), layout, tray basics, close to tray, single instance, window state.

- [x] Ten custom-URL services survive a restart in order, and the last active one shows first.
- [x] Resizing and switching between 100% and 150% DPI keep webviews aligned with the rail.
- [x] A second launch focuses the running window.
- [x] A corrupted `config.json` falls back to `.bak`, with a test.
- [x] Unit tests cover migrations and state changes.

### M2: Recipes and badges

Recipe loader, Ferdium shim and wrapper, asset map, `import-ferdium` and `check-recipes`, the 10 bundled recipes, bridge, title fallback, badges (rail, overlay, tray), the Add service catalog, user-agent handling.

- [x] `cargo xtask check-recipes` passes for all bundled recipes.
- [x] WhatsApp, Slack and Gmail show the correct direct count within 2 s while Active (manual with signed-in accounts, see `docs/testing/M2.md`; recipes unit-tested against mock DOMs).
- [x] A custom service titled "(3) Inbox" shows 3.
- [x] The taskbar overlay shows the total, clears at 0, and renders correctly at 150% DPI.
- [x] `injectCSS` works on a page with a strict `style-src` CSP.
- [x] Unit tests cover the title parser and bridge validation, including malformed and oversized messages.

### M3: Notifications, permissions, navigation

Native notification pipeline, JS fallback, rules, do not disturb, permission prompts, media tracking, new-window and external-link rules.

- [x] A test-page notification shows a toast within 500 ms. Clicking it focuses the service and fires the page's `onclick` (live-verified at ~11 ms via `notify.html` + `simulate_toast_click`; physical Action Center click in `docs/testing/M3.md`).
- [x] Mute, do not disturb and privacy each behave as specified (unit-tested and live-verified on `notify.html`).
- [x] Google sign-in works in Gmail and Google Chat. Microsoft sign-in works in Teams and Outlook (manual with live accounts, see `docs/testing/M3.md`; `PingilotPopupHost` + `window.opener` verified live on `popup.html`).
- [x] External links open in the default browser. `mailto:` opens the mail client (cancellation + `tauri-plugin-opener` handoff verified in unit tests and `RUST_LOG`; OS launcher handoff in `docs/testing/M3.md`).
- [x] A microphone prompt appears once, "Remember" persists, and Reset clears it (live-verified on `media.html`).

### M4: Resource management

Scheduler, memory target, suspend, battery-saver duty cycle, unload, watchdog, crash and browser-process recovery, memory cap, resume from sleep, diagnostics, `measure.ps1`.

- [ ] With timers shortened by a debug flag (`--debug-timers` or `PINGILOT_DEBUG_TIMERS=1`), a notifications-off service suspends and then unloads on schedule.
- [ ] A service with a live `getUserMedia` track never suspends.
- [ ] Killing a renderer in Task Manager shows Crashed, then auto-reloads.
- [ ] Killing the WebView2 browser process recreates the environment and reloads services.
- [ ] `docs/perf/M4.csv` records Pingilot and Rambox with the same 10 services.

### M5: Polish and packaging

Settings and link-handling gaps found afterwards (default link handling, link rules, downloads folder, quit confirmation, window options) are tracked in `docs/plans/M5.1.md`; they do not change M5's acceptance boxes.

Workspaces, quick switcher, all shortcuts, theme, settings pages, About and licenses, autostart, global hotkey, NSIS installer with the WebView2 bootstrapper and an AUMID shortcut, and CI on `windows-latest` (fmt, clippy, tests, `cargo deny`, installer build).

- [ ] Every shortcut works while focus is inside a service page.
- [ ] A fresh Windows 10 VM installs and runs it, bootstrapping WebView2.
- [ ] Uninstall removes the app and asks before deleting user data.
- [ ] Performance budgets are met, or each miss is documented.

### M6: 1Password

`CredentialProvider` trait, `op` discovery and setup, `login-detect.js`, the fill bar, picker, fill script, one-time codes, error mapping.

- [ ] Spike first: count Windows Hello prompts across 10 fills in 10 minutes, and record the result in `docs/decisions/0002-1password.md`.
- [ ] Ctrl+\\ fills Slack's login when one item matches, and opens the picker when two match.
- [ ] Google's two-step login (email, then password) fills both steps from one pick.
- [ ] A one-time code fills into a 2FA field.
- [ ] No fill happens when the host changes between trigger and fill (test page that redirects).
- [ ] Logs from a full session contain no secrets, item titles or `op` output (automated grep test).
- [ ] With 1Password as the Windows passkey provider, a passkey sign-in works in a service webview.
- [ ] With `op` missing or the integration off, Settings shows a clear fix and nothing else breaks.

### Portable mode

Added after M6; see "Portable mode" and `docs/plans/portable-mode.md`.

- [ ] The portable zip from CI runs on a clean Windows 10 (with WebView2) and Windows 11 without installing anything or needing admin rights.
- [ ] Everything Pingilot writes lives under the folder, apart from the documented footprint (Process Monitor audit recorded in `docs/decisions/0004-portable-mode.md`).
- [ ] Moving the folder (other path or drive letter) keeps settings, logins and window state.
- [ ] Portable and installed copies run side by side; toasts and tray identify which is which.
- [ ] An unwritable folder or a missing WebView2 runtime gives a clear message and leaves no partial state.
- [ ] Settings > Data shows the mode and folder, and "Remove from this PC" removes the footprint.
- [ ] The installed build's paths, profiles and behaviour are unchanged.
- [ ] The portable zip is 20 MB or less.

## Conventions and testing

The service lifecycle runs against a `WebviewHost` trait, so almost all logic is testable without WebView2. Only `pingilot-win` touches COM.

**Testability seam**

```rust
pub trait WebviewHost {
    fn create(&mut self, id: ServiceId, spec: &WebviewSpec) -> Result<(), HostError>;
    fn set_visible(&mut self, id: ServiceId, visible: bool) -> Result<(), HostError>;
    fn set_bounds(&mut self, id: ServiceId, rect: Rect) -> Result<(), HostError>;
    fn set_memory_low(&mut self, id: ServiceId, low: bool) -> Result<(), HostError>;
    fn try_suspend(&mut self, id: ServiceId) -> Result<bool, HostError>;
    fn resume(&mut self, id: ServiceId) -> Result<(), HostError>;
    fn execute_script(&mut self, id: ServiceId, js: &str) -> Result<(), HostError>;
    fn close(&mut self, id: ServiceId) -> Result<(), HostError>;
}
```

*(The snippet above is an illustrative core summary; `crates/pingilot-core/src/host.rs` is authoritative for the full `WebviewHost` trait, event types, and signatures.)*

`pingilot-win` implements it for real. Tests use a `FakeHost` that records calls, and the scheduler takes an injectable clock.

**Test layers**

| Layer | Tool | Covers |
| --- | --- | --- |
| `pingilot-core` unit | `cargo test` (also on Linux CI) | Config, migrations, state, lifecycle transitions, scheduler policy, badge math, title parser, bridge validation |
| App integration | `cargo test` with `FakeHost` | `ServiceManager` flows: activate, background, suspend, unload, crash |
| Injected JS | Vitest + jsdom | `bridge.js`, `ferdium-shim.js`, `media.js`, `notification-shim.js` |
| Local test pages | `cargo xtask serve-test-pages` | `badge.html` (title and setBadge), `notify.html`, `strict-csp.html`, `popup.html`, `media.html` |
| Manual | `docs/testing/Mx.md` checklist | Real services, sign-in flows, DPI, installer |

**Code rules**

- Rust 2024 edition. `cargo fmt` and `cargo clippy --all-targets -- -D warnings` must pass.
- Library crates deny `clippy::unwrap_used` and `clippy::expect_used`. Typed errors with `thiserror`, and `anyhow` only in the app binary.
- All `unsafe` lives in `pingilot-win` behind safe wrappers. Each block has a `// SAFETY:` comment.
- Injected JS is plain ES2020 with no build step, linted with ESLint.
- New dependencies beyond the Tech stack table need a one-line reason in the commit message.
- Conventional Commits. Small commits that each build and pass tests.

**Starter `CLAUDE.md`** (put at the repo root)

```markdown
# Pingilot: working rules

- Spec: docs/SPEC.md. Work one milestone at a time, in order. Before starting a
  milestone, write docs/plans/Mx.md (steps, files, risks) and keep it updated.
- A milestone is done only when every acceptance box in the spec is ticked and
  fmt, clippy -D warnings, cargo test and vitest all pass.
- WebView2/COM code only in crates/pingilot-win. All WebView2 calls on the UI thread.
  Never create webviews in a synchronous Tauri command.
- Service pages are untrusted. Never grant Tauri capabilities to remote URLs.
- Never log notification text, titles, URL queries, cookies, or anything
  from op (1Password CLI). Hold its secrets in Zeroizing<String> only.
- Clean room: never copy code from Rambox or any GPL project. Ferdium recipes
  (MIT) may be imported only through cargo xtask import-ferdium.
- If the spec is wrong or unclear, stop and propose a spec change; don't guess.
- Dev toasts need an AUMID shortcut: see docs/dev-setup.md.
```

## Clean-room and licensing rules

Pingilot reuses ideas, not code. This spec describes features and behaviour only. Implementations must be written from it, not from any other app's source. This is not legal advice.

- **Ferdium recipes** are MIT. Import them only through `cargo xtask import-ferdium`, which keeps each `LICENSE` and records the upstream commit in `SOURCE`. List them on the About page.
- **Ferdium app** is Apache-2.0. Prefer not to copy from it. If any code is adapted, keep its notice and add a `NOTICE` file.
- **Dependencies**: `cargo deny` allows MIT, Apache-2.0, BSD-2/3, ISC, Zlib, MPL-2.0, Unicode-3.0, and OFL-1.1 for the bundled font. It denies GPL, AGPL and LGPL.
- **Service logos** in recipes are third-party trademarks, used only to identify the service. If Pingilot is published, add "Not affiliated with any of the services it displays" to the About page and the README.
- **Service terms**: Pingilot only displays services the user signs into. Recipes read unread counts from the page and do nothing else: no scraping, no automation, no message sending.

## Open decisions and risks

The name is settled: Pingilot. Confirm the identifier before the first installer, because it fixes the data folder and the toast AUMID. Everything else has a default Claude Code can build with.

**Open decisions**

| Decision | Default until decided | Needed by |
| --- | --- | --- |
| App identifier (name decided: Pingilot) | `dev.pingilot.app` | M5 installer |
| Project license | MIT OR Apache-2.0 | Only if published |
| Code signing certificate | Unsigned (SmartScreen will warn) | Only if distributed |
| Config export and import | Not in v1. Add in v1.1 as two buttons | v1.1 |
| App lock (master password) | Not in v1 | v2 |
| Chrome extensions (WebView2 supports some) | Not in v1 | v2 |
| macOS and Linux | Not in v1. Keep the `Platform` trait clean | v2 |
| Remote recipe catalog and updates | None. Manual import only | v2 |
| Other password managers | 1Password only. Bitwarden CLI next, behind CredentialProvider | v1.1 |
| Spell checker | Decided in `docs/decisions/0003-spellcheck.md`: WebView2 checks one language (the Windows display language) and has no API to choose or switch it, so Settings has no control. Optional later: an on/off setting through a `spellcheck="false"` init script | Only if asked |
| Hardware acceleration and media keys toggles | Built (M5.1-D): `Settings::browser_arguments()` is passed to the sidebar webview, which creates the shared environment; wry's own defaults are repeated because any argument replaces them. Relaunch needed | M5.1 |
| Global proxy | None. WebView2 shares one environment, so it can only be global, never per service | v1.1 |
| Density, rail position, address bar | Not planned | Only if wanted |

**Risks**

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Tauri multi-webview is behind `unstable` and can change between minor versions | Build breaks on upgrade | Pin the Tauri minor version. Keep webview calls behind `WebviewHost`. Fallback: wry directly |
| Tauri may not expose WebView2 profile names | No shared browser process | Fallback order in Key decisions, settled in M0 |
| `NotificationReceived` covers non-persistent notifications only | Some services may not notify | Page-side `showNotification` override. Test every bundled service in M3 |
| Timer throttling in long-hidden pages | Badges lag up to about a minute | Accepted. Later: recipes based on `MutationObserver` |
| Google or Microsoft block sign-in in embedded webviews | Can't log in | Default Edge UA, auth popups with a working `opener`, the UA restore filter. Test in M3 |
| Strict page CSP blocks injected CSS | Recipe styling missing | Constructable stylesheets. Test in M2 |
| Toasts need an AUMID | No toasts in dev | `docs/dev-setup.md` documents the shortcut |
| WebView2 Evergreen updates change behaviour | Regressions without a code change | Test against the Beta channel before major Edge releases ([Microsoft advice](https://learn.microsoft.com/en-nz/Microsoft-edge/webview2/concepts/performance)) |
| Memory savings smaller than hoped | Pingilot feels no lighter | Measure in M4. The real levers are suspend and unload, so tune those first |
| Each op process may need its own Windows Hello approval | A prompt on every fill | Measure in the M6 spike. Cache metadata and keep a fill to one or two calls. Fallback: the 1Password SDK in a Node sidecar, if its desktop auth works on Windows |
| op flags or JSON output change between CLI versions | Matching or filling breaks | Require op 2.x, parse with serde defaults, keep recorded JSON fixtures in tests |
| Passkeys need Windows 11 with the November 2025 update and the MSIX build of 1Password | Passkey prompts go to Windows Hello or a phone instead | State the requirement on Settings > Passwords |
