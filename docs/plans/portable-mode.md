# Portable mode: run from a folder, no installer

Not in the original spec; requested by the owner after M6. Needs a spec change before any code
(step 1): new section "Portable mode", an extra column in "Data model and storage", and acceptance
boxes. This plan is the proposal for that change.

> **Naming.** "Portable" already means the config export/import file in this repo
> (`pingilot-core::portable`, `src-tauri/src/portability.rs`, `docs/plans/config-portability.md`).
> To avoid a second meaning in code, this feature is called **portable mode** / **portable build**
> in docs and UI, and its code uses `app_dirs` / `AppPaths` / `DataMode`, never `portable`.

## Goal

Unzip a folder anywhere you can write (Documents, a USB stick, `D:\Tools`) and run
`Pingilot.exe`. No installer, no admin rights. Config, user recipes, WebView2 profiles (logins)
and window state live in a `data\` folder next to the exe. Deleting the folder removes the app;
moving or copying it moves the app with its settings.

The installed (NSIS) build must not change at all: same paths, same identity, same behaviour.
Existing users must not be logged out or lose settings because of this work.

## Definition of "portable" (what we promise)

1. Nothing Pingilot itself creates is written outside the folder, except the three items in
   "Unavoidable machine footprint" below, each documented, each removable from Settings.
2. Works without admin rights and without running any installer.
3. Survives being moved to another path or drive letter (USB stick on a different letter).
4. Runs side by side with an installed Pingilot on the same machine.
5. Refuses clearly (no silent fallback to `%APPDATA%`) when the folder is not writable.
6. Same exe as the installer ships: portable mode is chosen at runtime by a marker file, so there
   is one build, one set of tests and one binary to sign.

### Unavoidable machine footprint (documented, removable)

| What | Where | Why | When written |
| --- | --- | --- | --- |
| Notification identity (AUMID) | `HKCU\Software\Classes\AppUserModelId\dev.pingilot.portable` | Unpackaged apps without a Start-menu shortcut need it for toasts | On the first toast of each run (lazy), so a PC that never shows a toast stays clean |
| Start with Windows | `HKCU\...\CurrentVersion\Run` and `HKCU\...\Explorer\StartupApproved\Run`, value `Pingilot (portable)` | Only if the user turns it on, on this PC | When toggled on |
| WebView2 runtime | system-wide Evergreen runtime | Pingilot does not ship its own browser engine | Never by us; already present on Windows 11 and most Windows 10 |

Windows itself also keeps toast history, jump lists and taskbar pins keyed by the AUMID. Those are
OS-owned and outside our control; the README says so.

### Known limitation: logins do not travel between Windows users or PCs

WebView2 (Chromium) encrypts cookies with a key protected by Windows DPAPI for the current user.
Copying the folder to another PC, or another Windows account, keeps config, services, recipes and
window state, but every service is signed out there. Same PC + same user (any path or drive letter)
keeps logins. This is a property of WebView2, not something we can fix; the README and the
first-run note say so plainly. Manual test P-9 confirms nothing breaks beyond being signed out.

## Current state (what touches the machine today)

Inventory from the code as of `9e921c0`. Every row must be routed through the new `AppPaths`
(step 4) or handled explicitly.

| # | What | Code | Today (installed) |
| --- | --- | --- | --- |
| 1 | `config.json`, `.bak`, `config.old-*.json` | `src-tauri/src/portability.rs:48` (`init_state`) via `location::resolve` | `app_data_dir()` = `%APPDATA%\dev.pingilot.app\` |
| 2 | `location.json` pointer | `src-tauri/src/location.rs` (`read_pointer`/`write_pointer`) | same folder as 1 |
| 3 | User recipes | `portability.rs:55` (`default_dir.join("recipes")`), `ui_api.rs:687` (`open_recipes_folder`) | `%APPDATA%\dev.pingilot.app\recipes\` |
| 4 | Toast icon (`toast-icon.png`) + AUMID registry key | `src-tauri/src/notify.rs:205` (`ensure_aumid_registered`), `pingilot-win::host::register_aumid` | debug builds only; release relies on the installer's Start-menu shortcut |
| 5 | WebView2 user data folder | not set: Tauri's default for the `sidebar` webview (`app.rs:119`); services reuse that environment (`pingilot-win` host); `recreate_environment` reads it back (`host.rs:681`) | Tauri forces `resolve(identifier, LocalData)` = `%LOCALAPPDATA%\dev.pingilot.app\` and creates it (tauri 2.11.6 `manager/webview.rs`); WebView2 is expected to add `EBWebView\` inside (live check pending). SPEC's `WebView2\` is wrong |
| 6 | Window size/position | `tauri-plugin-window-state` (`lib.rs:35`, `app.rs:76`) | `app_config_dir()\.window-state.json`; the plugin's save always runs `create_dir_all(app_config_dir())` and also saves on `RunEvent::Exit` |
| 7 | Start with Windows | `pingilot-core::autostart` + `pingilot-win::run_key::RegistryRunKey` (`settings.rs:106` `set_autostart`, `app.rs:91` `requote_legacy_autostart`); `tauri-plugin-autostart` was removed in `0c9a083` | HKCU Run value named after `productName` (`Pingilot`) holding the **quoted** exe path + `--minimized`, plus a `StartupApproved\Run` value; turning it off deletes both; an old unquoted value is requoted at startup |
| 8 | Single instance | `tauri-plugin-single-instance` (`lib.rs:28`) | named mutex/window class derived from `identifier` |
| 9 | Process AUMID | `pingilot_win::host::set_process_aumid(identifier)` (`notify.rs:212`) | `dev.pingilot.app` |
| 10 | Logs | not implemented (`app.rs:29` TODO); SPEC wants `app_local_data_dir()/logs/` | stderr only |
| 11 | Absolute paths stored in config | `Settings.download_dir` (`config.rs:400` requires `X:\`), `onepassword.op_path` (`credentials.rs:443` requires `X:\...\op.exe`) | absolute only |
| 12 | `op` discovery | `onepassword.rs:59` reads `%LOCALAPPDATA%` (read-only) | read only: fine |
| 13 | Uninstall cleanup | `src-tauri/windows/hooks.nsh` deletes Run value + AUMID key | n/a for portable: Settings button replaces it (step 11) |

Bundled recipes, inject scripts, icons, the badge font and the licence text are all embedded with
`include_str!`/`include_bytes!`, and the UI is embedded by Tauri in release builds. So the exe is
self-contained: a portable zip needs only the exe plus the marker file.

## Decisions

Confirmed by the owner on 2026-11-23 (see "Owner decisions").

- **D-P1. One exe, runtime switch.** Portable mode is on when a file named `Pingilot.portable`
  sits next to the running exe (`std::env::current_exe()`'s parent, with symlinks resolved). Its
  contents are ignored in v1 (reserved for future keys). A marker separate from `data\` means that
  deleting `data\` to reset the app keeps it portable instead of silently writing to `%APPDATA%`.
- **D-P2. Folder layout.**
  ```
  Pingilot\                      any folder the user picks
    Pingilot.exe
    Pingilot.portable            marker (empty)
    README-portable.txt
    THIRD_PARTY_LICENSES.txt     (also embedded; shipped so the licences are visible)
    data\                        created on first run
      config.json, config.json.bak, config.old-*.json
      recipes\                   user recipes (override bundled by id)
      window-state.json
      toast-icon.png
      WebView2\                  WebView2 user data folder (profiles svc-<uuid>)
      logs\                      when file logging lands (not part of this work)
  ```
  `data\` rather than files loose next to the exe: WebView2 alone creates dozens of entries, and a
  single folder is easy to back up, sync or wipe.
- **D-P3. Separate identity.** In portable mode the Tauri `identifier` becomes
  `dev.pingilot.portable` (set on the `Context` before `Builder::run`). That separates the
  single-instance mutex, the AUMID and toast history from the installed app, so both can run at
  once. Two portable copies in different folders share that identity: the second launch focuses
  the first, as with the installed app. (Rejected: a per-folder hash in the identifier; it would
  leave one AUMID registry key per folder ever used.)
- **D-P4. No silent fallback.** If `data\` cannot be created or written, show a native message box
  saying where and why, then exit 1. Never fall back to `%APPDATA%`; a user who chose portable
  usually does so to keep the host PC clean.
- **D-P5. Installed mode untouched.** Installed mode keeps calling the Tauri path resolver and
  does not set a WebView2 data directory explicitly, so no existing profile moves. Only portable
  mode sets `data_directory`.
- **D-P6. Evergreen WebView2 required.** No Fixed Version runtime in the zip (it would add
  ~150 MB and make us responsible for browser security updates). Portable mode checks for the
  runtime before creating any webview and explains how to get it if missing.
- **D-P7. Machine-local settings stay machine-local.** "Start with Windows" in portable mode
  shows and changes the Run value on this PC; `settings.autostart` in `config.json` is ignored in
  portable mode, so carrying the folder to another PC never adds a Run entry there. If the Run
  value exists but points at an old path (folder moved), it is rewritten at startup. Both modes
  use the app's own registry code (`pingilot-core::autostart` for the rules,
  `pingilot-win::run_key` for the registry calls), which replaced `tauri-plugin-autostart` in
  `0c9a083`: the plugin (auto-launch 0.5.0) wrote the exe path unquoted, couldn't report which
  path was registered, and left its `StartupApproved\Run` value behind on disable (step 0).
  Portable mode only changes the value name to `Pingilot (portable)` and adds the moved-folder
  repair.
- **D-P11. Window state without the plugin in portable mode.** `tauri-plugin-window-state` always
  creates `app_config_dir()` (`%APPDATA%\dev.pingilot.portable`) when it saves, even with an
  absolute filename, and saves on every exit. Portable mode therefore does not register the plugin
  and saves the window geometry itself to `data\window-state.json` (step 6). Installed mode keeps
  the plugin.
- **D-P8. Config location pointer off in portable mode.** The "Change location" UI and
  `location.json` are disabled: the config lives in `data\`. `--config <path>` still works; a
  relative path resolves against the portable root, not the current directory. Export/import keep
  working (they are file dialogs).
- **D-P9. Relative paths inside the folder.** In portable mode, `download_dir` and `op_path` may be
  stored relative to the portable root (`.\Downloads`, `.\tools\op.exe`) when the user picks a
  location inside it, so they survive drive-letter changes. Paths outside the root stay absolute.
  Installed mode keeps today's "absolute only" rules.
- **D-P10. Distribution.** `Pingilot-<version>-portable-x64.zip` built from the same
  `pnpm tauri build` as the installer, same 20 MiB budget, uploaded by the existing CI job.
  CI artefact only: not published on a release page until the release-checklist code-signing
  decision is made. The README explains the SmartScreen/"Unblock" step.

## Owner decisions (2026-11-23)

The four open questions were answered by the owner; all match the recommendations above.

1. **Layout:** marker `Pingilot.portable` and everything in the `data\` subfolder (D-P1, D-P2).
2. **Side by side:** portable and installed copies may run at the same time, with separate
   identities (D-P3). A global hotkey conflict between them is reported by the existing hotkey
   status in Settings.
3. **Start with Windows:** kept in portable mode, machine-local (D-P7).
4. **Distribution:** the portable zip stays a CI artefact only, and is not offered on a release
   page until the code-signing decision in `docs/release-checklist.md` is made (D-P10).

## Steps

Each step is one or more small Conventional Commits that build and pass the full gate
(`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace`, `pnpm --dir ui check`, `pnpm --dir ui test`). Tick each box here as it
lands, as with the other plans.

### Step 0: Confirm the platform facts this plan relies on

No product code. Results go into a new ADR, `docs/decisions/0004-portable-mode.md`.

Source answers were read on 2026-11-23 from docs.rs/GitHub for the versions in `Cargo.lock`
(tauri 2.11.6, tauri-runtime-wry 2.11.4, wry 0.55.1, tauri-plugin-window-state 2.4.1,
tauri-plugin-autostart 2.5.1, auto-launch 0.5.0, tauri-plugin-single-instance 2.4.5,
@tauri-apps/cli 2.12.5). Details and quotes are in ADR 0004. The live boxes need a Windows machine
with the toolchain.

- [x] **Default WebView2 data folder (source).** `WebviewManager::prepare_webview`
      (`tauri/src/manager/webview.rs`) forces `data_directory = resolve(identifier, LocalData)`
      on Windows when none is set, and creates it. Installed mode = `%LOCALAPPDATA%\dev.pingilot.app\`.
      It "respects user-specification", so an explicit `data_directory` stops that folder being
      created at all (D-P5 holds; portable never touches `%LOCALAPPDATA%`).
- [ ] **Default WebView2 data folder (live).** Run `pnpm tauri dev`, log
      `pingilot_win::host::user_data_folder` once at startup (or read it in Diagnostics after
      step 12) and list the folder. Expected: `%LOCALAPPDATA%\dev.pingilot.app\EBWebView\` with
      the `svc-<uuid>` profiles inside. Fix the SPEC row to the observed path.
- [x] **`Context::config_mut()` and `package_info_mut()`** both exist on `Context<R>`
      (`tauri/src/lib.rs`).
- [x] **Single instance** reads `app.config().identifier` in its `setup` and derives
      `{id}-sic` / `{id}-siw` / `{id}-sim` from it (plus `_<semver>` with the `semver` feature),
      so overriding the identifier on the `Context` separates portable and installed (D-P3).
- [x] **`WebviewBuilder::data_directory(PathBuf)`** exists. Services and popups already share the
      sidebar's environment, and `recreate_environment` reads the folder back from that
      environment (`host.rs:681`), so one call on the sidebar covers everything.
- [x] **`tauri-plugin-window-state`:** `with_filename` exists and joins onto `app_config_dir()`, so
      an absolute name would work, but `save_window_state` always runs
      `create_dir_all(app_config_dir())` and the plugin saves on `RunEvent::Exit`. That would
      create `%APPDATA%\dev.pingilot.portable\`. Outcome: D-P11, step 6 takes the
      "own `window_state.rs`" branch.
- [x] **`tauri-plugin-autostart`:** `Builder::app_name`/`args` exist; the path is `current_exe()`.
      auto-launch 0.5.0 writes `"{app_path} {args}"` **unquoted** to `HKCU\...\Run`, also writes
      `...\Explorer\StartupApproved\Run`, `enable()` overwrites, `is_enabled()` checks existence
      only (no path), and `disable()` leaves the `StartupApproved` value. Outcome: the plugin was
      replaced in both modes by `pingilot-core::autostart` + `pingilot-win::run_key` (`0c9a083`);
      step 8 builds on that.
- [x] **`tauri build --no-bundle`** exists in CLI 2.12.5 (`crates/tauri-cli/src/build.rs`).
- [ ] **Same exe with and without `--no-bundle`** (live): compare hashes of
      `target/release/pingilot.exe` from both builds (expected identical;
      if they differ, `package` must zip the exe from the bundled build).
- [ ] **Toasts from an unpackaged exe** with only `HKCU\...\AppUserModelId\<id>` registered (no
      shortcut) show and route clicks on Windows 10 22H2 and Windows 11 (the dev build already
      does this, so this is a confirmation, not new research).

Done when the ADR lists each answer with the crate version and file it came from. If any answer
contradicts a decision above, update this plan before step 1.

### Step 1: Spec change and ADR (owner approval gate)

Files: `docs/SPEC.md`, `docs/decisions/0004-portable-mode.md`, `docs/decisions/README.md`.

- [x] Add SPEC section **"Portable mode"** after "Config portability": D-P1 to D-P11, the folder
      layout, the footprint table, the DPAPI limitation.
- [x] Extend the **"Paths"** table in "Data model and storage" with a "Portable mode" column
      (every row maps to `data\...`), and fix the WebView2 row from step 0.
- [x] Add acceptance boxes under a new heading **"Portable mode"** in "Milestones" (copy from
      "Acceptance" at the end of this plan).
- [x] ADR 0004: context (step 0 facts), decision, rejected options (per-folder identity, Fixed
      Version runtime, silent fallback, config next to exe vs `data\`), consequences.
- [x] Owner answers the open questions (see "Owner decisions", 2026-11-23).

Commit: `docs: propose portable mode (spec section, ADR 0004)`.

### Step 2: `pingilot-core::app_dirs`: pure path logic

`crates/pingilot-core/src/app_dirs.rs` already exists (`0c9a083`): it holds `run_command` (the
quoted `Run` command line) and `classify_run_value`, and its doc comment reserves the module for
the portable path helpers. Add the items below next to them. No Tauri, no Win32: only
`std::path` and plain values passed in, so it runs on Linux CI.

```rust
pub const PORTABLE_MARKER: &str = "Pingilot.portable";
pub const PORTABLE_IDENTIFIER: &str = "dev.pingilot.portable";
pub const PORTABLE_AUTOSTART_NAME: &str = "Pingilot (portable)";

/// D-P7: the `Run` value name. Installed: the product name (what `hooks.nsh` deletes);
/// portable: `PORTABLE_AUTOSTART_NAME`, so the two never overwrite each other.
pub fn autostart_name<'a>(mode: &DataMode, product_name: &'a str) -> &'a str;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataMode { Installed, Portable { root: PathBuf } }

/// `exe_dir` is the folder of the running exe. `marker_is_file` is injected so tests need no disk.
pub fn detect(exe_dir: &Path, marker_is_file: impl Fn(&Path) -> bool) -> DataMode;

/// Every folder/file the app uses. Built by `PortableLayout::new(root)` or, in installed mode,
/// from the Tauri resolver's dirs (step 3) so both modes share one struct.
pub struct Layout {
    pub data_dir: PathBuf,        // config, location.json, recipes, window state, toast icon
    pub local_data_dir: PathBuf,  // installed: app_local_data_dir; portable: same as data_dir
    pub config_file: PathBuf,
    pub user_recipes_dir: PathBuf,
    pub window_state_file: Option<PathBuf>,   // None = plugin default (installed)
    pub webview_data_dir: Option<PathBuf>,    // None = Tauri default (installed, D-P5)
    pub toast_icon_file: PathBuf,
    pub logs_dir: PathBuf,
}
impl Layout { pub fn portable(root: &Path) -> Self; pub fn installed(data: PathBuf, local: PathBuf) -> Self; }

/// D-P9: how a user-picked path is stored. Inside `root` -> relative (`.\sub\dir`), else absolute.
pub fn to_stored(root: &Path, picked: &Path) -> PathBuf;
/// The inverse; rejects relative paths that escape `root` (`..`) and absolute ones are returned as-is.
pub fn resolve_stored(root: &Path, stored: &Path) -> Option<PathBuf>;
/// D-P8: `--config` relative to the portable root.
pub fn resolve_config_arg(mode: &DataMode, arg: &Path) -> PathBuf;

/// Non-blocking storage warnings (step 10). `onedrive_roots` come from env vars, `is_remote` from Win32.
pub enum StorageWarning { NetworkDrive, SyncedFolder }
pub fn storage_warnings(data_dir: &Path, is_remote: bool, onedrive_roots: &[PathBuf]) -> Vec<StorageWarning>;
```

Path comparisons are case-insensitive and treat `/` and `\` alike (Windows semantics) but are
written as pure string logic, like `download_dir_acceptable`.

Tests (unit, in the module):
- [ ] marker absent -> `Installed`; marker present -> `Portable { root }`; marker is a directory
      -> `Installed` (the closure gets the real check in step 3).
- [ ] `Layout::portable("E:\\Pingilot")` gives every path under `E:\Pingilot\data\`;
      `Layout::installed` leaves `window_state_file` and `webview_data_dir` as `None`.
- [ ] `to_stored`: inside root -> relative; root itself -> `.`; other drive -> absolute;
      case-insensitive prefix (`e:\pingilot` vs `E:\Pingilot`); sibling with shared prefix
      (`E:\Pingilot2\x`) is *outside*.
- [ ] `resolve_stored`: `.\Downloads` round-trips; `..\x` and `.\a\..\..\x` -> `None`; absolute kept.
- [ ] `resolve_config_arg`: relative + portable -> under root; absolute -> unchanged; installed ->
      unchanged (today's behaviour, relative to the current dir).
- [ ] `autostart_name`: installed -> the product name passed in; portable -> `Pingilot (portable)`.
- [ ] `storage_warnings`: UNC/remote -> `NetworkDrive`; under a OneDrive root -> `SyncedFolder`.

Commit: `feat(core): app_dirs path layout for installed and portable mode`.

### Step 3: `src-tauri/src/paths.rs`: resolve once, before Tauri starts

New module `paths.rs` (registered in `lib.rs`). Owns the *only* calls to the Tauri path resolver.

1. In `lib.rs::run()`, before `tauri::Builder::default()`:
   ```rust
   let mode = paths::detect_mode();            // current_exe -> canonicalize -> parent -> app_dirs::detect
   let mut context = tauri::generate_context!();
   if let DataMode::Portable { root } = &mode {
       context.config_mut().identifier = app_dirs::PORTABLE_IDENTIFIER.into();   // D-P3
       if let Err(err) = paths::prepare_portable(root) {                         // D-P4
           pingilot_win::dialog::error_box("Pingilot", &err.user_message());     // step 3a
           std::process::exit(1);
       }
   }
   ```
   `prepare_portable` creates `data\` and probes writability by creating and deleting
   `data\.write-test-<pid>`. Its error type is `thiserror` and names the folder and the OS error.
2. In `.setup`, build `AppPaths { mode, layout }` (`Layout::portable(root)` or
   `Layout::installed(app.path().app_data_dir()?, app.path().app_local_data_dir()?)`) and
   `app.manage(...)` it **before** `create_main_window` (which reads it).
3. **Step 3a**, `crates/pingilot-win/src/dialog.rs`: `pub fn error_box(title, text)` and
   `pub fn yes_no_box(title, text) -> bool`, safe wrappers over `MessageBoxW` with `// SAFETY:`
   comments. They run before any window exists, so no owner `HWND`.
4. **Enforce it.** Add `clippy.toml` at the repo root:
   ```toml
   disallowed-methods = [
     { path = "tauri::path::PathResolver::app_data_dir",       reason = "use crate::paths::AppPaths (portable mode)" },
     { path = "tauri::path::PathResolver::app_local_data_dir", reason = "use crate::paths::AppPaths (portable mode)" },
     { path = "tauri::path::PathResolver::app_config_dir",     reason = "use crate::paths::AppPaths (portable mode)" },
     { path = "tauri::path::PathResolver::app_cache_dir",      reason = "use crate::paths::AppPaths (portable mode)" },
     { path = "tauri::path::PathResolver::app_log_dir",        reason = "use crate::paths::AppPaths (portable mode)" },
   ]
   ```
   with `#[allow(clippy::disallowed_methods)]` only on the installed-mode builder in `paths.rs`.
   The existing `clippy -D warnings` gate then stops anyone adding a new `%APPDATA%` write later.
   (Confirm clippy matches the generic `PathResolver<R>` path; if not, fall back to a unit test in
   `paths.rs` that scans `src-tauri/src/**/*.rs` for those method names.)

Tests:
- [ ] `prepare_portable` on a temp dir succeeds and leaves no probe file.
- [ ] `prepare_portable` where `data` already exists as a *file* fails with a message naming it.
- [ ] `detect_mode` is covered through `app_dirs::detect`; `paths.rs` adds only the
      `canonicalize`/`current_exe` glue.

Commit: `feat(app): resolve data paths once, with portable mode detection`.

### Step 4: Route every existing path through `AppPaths`

Inventory rows 1-4 and 10. Each is a mechanical change; installed mode must produce exactly the
same paths as today (the tests below pin that).

- [ ] `portability::init_state` (`portability.rs:47`): take `default_dir` and the recipes dir from
      `AppPaths`, and pass the mode into `location::resolve` so `--config` uses
      `app_dirs::resolve_config_arg` (D-P8).
- [ ] `location::resolve`: in portable mode ignore `location.json` (D-P8); `Source` gains nothing
      new, the UI learns the mode from step 12.
- [ ] `portability::{choose_config_location, set_config_location}`: return
      `Err("The config location cannot be changed in portable mode")` in portable mode.
- [ ] `ui_api::open_recipes_folder` (`ui_api.rs:682`): use `layout.user_recipes_dir`.
- [ ] `notify::ensure_aumid_registered` (`notify.rs:205`): icon path from
      `layout.toast_icon_file` (step 7 changes the rest of this function).
- [ ] `app.rs:29` TODO comment: point it at `layout.logs_dir` and note that file logging must
      start after mode detection. (File logging itself stays out of scope.)

Tests:
- [ ] `location` tests: portable mode ignores a pointer file; relative `--config` resolves under
      the root.
- [ ] A `paths` test asserting `Layout::installed(a, b)` yields `a\config.json`, `a\recipes`,
      `a\location.json` (today's values), so installed users see no change.

Commit: `refactor(app): read data paths from AppPaths`.

### Step 5: WebView2 data folder in `data\WebView2`

- [ ] `app.rs:119`: when `layout.webview_data_dir` is `Some`, call
      `.data_directory(dir)` on the sidebar `WebviewBuilder`. Installed mode: no call (D-P5).
- [ ] Nothing changes in `pingilot-win`: services, popups (`PingilotPopupHost`) and
      `recreate_environment` all use the sidebar's environment (step 0 confirmed).
- [ ] Diagnostics shows the folder the environment reports (`user_data_folder`), so a wrong
      location is visible without a debugger (wired in step 12).

Manual check now (fully covered by P-1 later): in portable mode, `data\WebView2\` fills up and
`%LOCALAPPDATA%\dev.pingilot.portable` is never created.

Commit: `feat(app): keep WebView2 profiles in the portable data folder`.

### Step 6: Window state inside the folder

Decided by step 0 (D-P11): `with_filename` with an absolute path is not enough, because the
plugin still creates `%APPDATA%\dev.pingilot.portable\` on every save.

- [ ] `lib.rs`: register `tauri_plugin_window_state` only in installed mode (the `mode` is known in
      `run()` before the Builder, step 3).
- [ ] `src-tauri/src/window_state.rs` (portable mode): save size, position and maximized as JSON
      to `layout.window_state_file` at the two places `save_window_state` is called today
      (`app.rs:260` close, `app.rs:273` quit). Restore in `create_main_window` where
      `restore_state` is called (`app.rs:76`). Installed mode keeps calling the plugin there, so
      `app.rs` calls a `window_state::save(app)` / `restore(window)` that picks by mode.
- [ ] Clamp the restored rectangle to a monitor that exists now (the folder moved to a PC with
      fewer or smaller screens). The clamp is pure: `pingilot-core::window_geometry::clamp(saved,
      monitors) -> Rect` with tests (fully on-screen, off to the right, monitor gone, larger than
      every monitor, negative coordinates on a left-hand secondary monitor).
- [ ] Unreadable or missing file -> default size, no error (same as the plugin).

Commit: `feat(app): store window state in the portable data folder`.

### Step 7: Notifications (AUMID) in portable mode

Today: release builds only call `set_process_aumid` and rely on the installer's Start-menu
shortcut; dev builds also write the HKCU key. A portable copy has no shortcut.

- [ ] Split `ensure_aumid_registered` into:
  - `set_identity(app)`: at startup, `set_process_aumid(identifier)` (taskbar grouping and pins
    need it before the window exists). Identifier is `dev.pingilot.portable` in portable mode.
  - `ensure_toast_registration(app)`: called from `show_os_toast` only, once per process. Writes
    the HKCU key with `DisplayName = "Pingilot (portable)"` and `IconUri` = the toast icon in
    `data\` when `debug || portable`. Rewriting it every run keeps the icon path right after a
    move.
- [ ] Keep the existing PowerShell-AUMID fallback in `show_os_toast` unchanged.
- [ ] Toast clicks already route through `click_toast` + `focus_main`; verify in P-6.

Tests: the decision "register the key?" as a pure fn of `(debug, mode)` with a table test.

Commit: `feat(notify): register the toast identity lazily in portable mode`.

### Step 8: Start with Windows in portable mode (D-P7)

Step 0 showed `tauri-plugin-autostart` can't do this well (unquoted path, no way to read the
registered path, `StartupApproved` value left behind). Commit `0c9a083` (the installed-mode fix)
already replaced it in both modes, so this step only adds the portable name, the moved-folder
repair and the machine-local setting.

Already in place from `0c9a083`:

- [x] `crates/pingilot-win/src/run_key.rs`: `RegistryRunKey` implements
      `pingilot_core::autostart::StartupRegistry` over `HKCU` (`run_value`, `set_run_value`,
      `delete_run_value`, `set_startup_approved_enabled`, `delete_startup_approved`), with
      `// SAFETY:` comments; missing values are not errors. `with_subkeys` lets its tests use
      scratch keys under `HKCU\Software\Pingilot\Tests`.
- [x] `pingilot-core::app_dirs::run_command(exe, args)` quotes the exe path
      (`"E:\My Tools\Pingilot\Pingilot.exe" --minimized`); `classify_run_value(value, exe)`
      returns `Quoted`, `Unquoted { fixed }` or `Other`.
- [x] `pingilot-core::autostart::{enable, disable, requote_legacy}`: `enable` writes the Run and
      `StartupApproved` values, `disable` deletes both, `requote_legacy` quotes an old unquoted
      value for this exe. Tested against an in-memory `FakeRegistry`.
- [x] `settings.rs::set_autostart` and `requote_legacy_autostart` (called at startup,
      `app.rs:91`) use them with the name from `settings.rs::autostart_name`.

To do:

- [ ] `pingilot-core::autostart::repoint(registry, name, exe, args) -> Result<bool, _>`: if a Run
      value exists under `name` and `classify_run_value` is not `Quoted` for `exe`, overwrite it
      with `run_command(exe, args)` and return `true`. It writes only the Run value, never
      `StartupApproved` (a Task Manager "Disabled" must survive, like `requote_legacy`). Only used
      with the portable name: every value under it is ours, so `Other` means "the folder moved".
- [ ] `settings.rs::autostart_name`: return `app_dirs::autostart_name(&paths.mode, product_name)`
      (`AppPaths` from step 3), so `set_autostart` writes `Pingilot (portable)` in portable mode
      with no other change.
- [ ] Startup (`app.rs:91`): in portable mode call `autostart::repoint` instead of
      `requote_legacy` (no older portable build ever wrote an unquoted value); installed mode
      unchanged.
- [ ] `set_settings` in portable mode applies the registry change but does **not** store
      `settings.autostart` in the config; `get_settings` reports `autostart` as
      `registry.run_value(name)?.is_some()`. It does not read the `StartupApproved` flags: if the
      user disabled it in Task Manager, Task Manager is where they turn it back on (say so in the
      help text).
- [ ] The entry keeps passing `--minimized` (unchanged, `app.rs:85` reads it).
- [ ] Settings UI: in portable mode, the toggle's help text says "On this PC only".

Tests: `repoint` against the existing `FakeRegistry` in `autostart.rs` (missing value -> no
write; quoted for this exe -> no write; other path -> rewritten; `StartupApproved` untouched),
and a `RegistryRunKey` scratch-key test in `run_key.rs` for a moved folder. The
`get_settings`/`set_settings` mode split goes through `&dyn StartupRegistry`; the core
`FakeRegistry` is private to `autostart.rs` tests, so `src-tauri` gets its own small fake.

Commit: `feat(settings): machine-local start with Windows in portable mode`.

### Step 9: Paths stored relative to the portable root (D-P9)

- [ ] `pingilot-core::config`: `download_dir_acceptable` and `credentials::op_path_acceptable`
      gain a portable variant that also accepts `.\...` relative paths with no `..`. Installed
      mode keeps the current functions untouched (call sites pick by mode).
- [ ] `portability::choose_download_folder` and the 1Password `op` path picker: run the picked
      path through `app_dirs::to_stored` in portable mode.
- [ ] Every reader (`downloads` handling in the service manager, `onepassword::discover`) runs the
      stored value through `app_dirs::resolve_stored`. Missing folder -> existing "folder not
      available" behaviour, not a crash.
- [ ] Config export: relative paths are exported as-is; importing a relative path into an
      installed copy fails the existing validation and is reported in the review (no silent
      change). Add a test for that.

Tests: validation tables for both variants; a downloads test with `.\Downloads` under a temp root.

Commit: `feat(config): allow paths relative to the portable folder`.

### Step 10: Startup checks: WebView2 runtime and storage warnings

- [ ] `pingilot-win`: `pub fn webview2_runtime_version() -> Option<String>` wrapping
      `GetAvailableCoreWebView2BrowserVersionString(None)`.
- [ ] In `run()`, portable mode only (D-P6), before the Builder: if `None`, `yes_no_box`
      "Pingilot needs the Microsoft Edge WebView2 Runtime, which is not installed on this PC.
      Open the download page?" Yes -> open Microsoft's WebView2 page with `ShellExecuteW`
      (`pingilot-win` wrapper), then exit 1. Opening a page in the user's browser on their click
      is not a network call of ours (D10 stands).
- [ ] `pingilot-win`: `pub fn is_remote_path(path) -> bool` (`GetDriveTypeW` == `DRIVE_REMOTE`,
      or a UNC path).
- [ ] At startup in portable mode compute `app_dirs::storage_warnings` (OneDrive roots from the
      `OneDrive`, `OneDriveConsumer`, `OneDriveCommercial` env vars) and keep them in `AppPaths`.
      Shown in Settings > Data (step 12) and once as a warning in the log. Never blocking:
      WebView2 on a network share or a synced folder works badly (locks, huge sync traffic), but
      it is the user's choice.

Commit: `feat(app): check for WebView2 and warn about network or synced folders`.

### Step 11: "Remove from this PC" (replaces the uninstaller's cleanup)

Portable mode only, in Settings > Data.

- [ ] Command `portable_remove_traces`: deletes the `Pingilot (portable)` Run value and its
      `StartupApproved\Run` value (`autostart::disable` with `RegistryRunKey::current_user()`), and
      `HKCU\Software\Classes\AppUserModelId\dev.pingilot.portable` (new `pingilot-win` wrapper
      `unregister_aumid`, mirroring `register_aumid`). Returns what it removed.
- [ ] The UI confirms first, lists what will be removed, and then says: "Quit Pingilot and delete
      the folder to finish. Your data is in <root>\data."
- [ ] Does not delete `data\`: the running app holds it open, and deleting a user's logins needs
      an explicit file-manager action.

Tests: command logic with fakes: the `src-tauri` fake `StartupRegistry` from step 8 for the Run
values, and a small trait for the AUMID key (like `onepassword::Runner`).

Commit: `feat(settings): remove portable registry entries from this PC`.

### Step 12: UI: show the mode and the data folder

Files: `src-tauri/src/ui_api.rs`, `ui/src/lib/api.ts`, `ui/src/App.svelte`, tests next to them.

- [ ] `app_info` gains `mode: "installed" | "portable"` and `dataDir: string`.
- [ ] Settings > Data (where the config location lives today, `App.svelte:1823`):
  - portable: "Portable mode. Everything is stored in <dataDir>." + "Open data folder" button,
    storage warnings (step 10), "Remove from this PC" (step 11). The change-location buttons are
    hidden (D-P8); export/import stay.
  - installed: unchanged.
- [ ] About: version line says "(portable)" in portable mode.
- [ ] Diagnostics: mode, data folder, WebView2 user data folder as reported by the environment.
- [ ] `open_data_folder` command (portable only), same pattern as `open_recipes_folder`.
- [ ] Window title stays "Pingilot"; tray tooltip "Pingilot (portable)" so two running copies are
      distinguishable.

Tests: `api.test.ts` for the new fields' mock shape; a small helper (e.g.
`ui/src/lib/dataLocation.ts`, `describeDataLocation(info)`) with unit tests for both modes;
`svelte-check` clean.

Commit: `feat(ui): show portable mode and its data folder`.

### Step 13: Packaging: `cargo xtask package` builds the zip too

Files: `xtask/src/main.rs`, new `packaging/portable/README-portable.txt`.

- [ ] Refactor `run_package`: after `pnpm tauri build` (unchanged, still makes the installer),
      call `stage_portable(root, version)`:
      1. `target/portable/Pingilot/` (wiped first).
      2. Copy `target/release/pingilot.exe` -> `Pingilot.exe`.
      3. Write an empty `Pingilot.portable`.
      4. Copy `packaging/portable/README-portable.txt` and
         `src-tauri/resources/THIRD_PARTY_LICENSES.txt`.
      5. Zip with Windows' built-in `tar.exe -a -c -f <zip> -C target/portable Pingilot`
         (bsdtar; present on Windows 10 1803+ and `windows-latest`), so no new dependency.
      6. Output `target/release/bundle/portable/Pingilot-<version>-portable-x64.zip`, version from
         `tauri.conf.json`.
- [ ] Size check: the zip goes through the same 20 MiB budget (`check_installer_size`, renamed
      `check_size(kind, bytes)`).
- [ ] `cargo xtask package --portable-only` runs `pnpm tauri build --no-bundle` and only stages
      the zip (fast local iteration).
- [ ] Update `cargo xtask help`.
- [ ] README-portable.txt (plain text, short): what portable mode is; how to start; where data
      lives; logins don't travel across PCs/users (DPAPI); WebView2 requirement; SmartScreen and
      "Unblock" on a downloaded zip; how to update (replace `Pingilot.exe`, keep `data\`); how to
      remove (Settings > Data > Remove from this PC, then delete the folder); don't run it from a
      network share or a OneDrive folder.

Tests: `stage_portable` on a temp dir with a fake exe produces exactly the expected file list;
the marker is empty; the version string is parsed from a sample `tauri.conf.json`.

Commit: `build(xtask): build a portable zip alongside the installer`.

### Step 14: CI

`.github/workflows/ci.yml`, `installer` job:

- [ ] Rename to `package`; after `cargo xtask package`, upload a second artifact
      `pingilot-portable` from `target/release/bundle/portable/*.zip`.
- [ ] Smoke test on the runner: unzip to `$RUNNER_TEMP\p\`, run
      `Pingilot.exe --check-paths` (new hidden flag, handled in `run()` before the Builder: prints
      the resolved mode and layout to a file given by `--check-paths <out>`, creates `data\`,
      exits 0; the exe is a GUI-subsystem binary, so it writes a file instead of stdout). Assert
      with PowerShell that the mode is portable and every path is under `$RUNNER_TEMP\p\`.
      This catches a missing marker or a regression in detection without needing WebView2 UI.

Commit: `ci: upload the portable zip and smoke-test its path detection`.

### Step 15: Docs and status

- [ ] `docs/testing/portable.md`: the manual matrix below, with result columns like the other
      testing docs.
- [ ] `README.md`: "Portable" paragraph and link to the zip artefact.
- [ ] `docs/dev-setup.md`: how to try portable mode from a dev build: create an empty
      `Pingilot.portable` next to `target/debug/pingilot.exe` (the dev exe), run it directly.
      Note `pnpm tauri dev` runs the same exe, so the marker affects dev runs too; delete it after.
- [ ] `docs/release-checklist.md`: add "Portable zip from CI under 20 MiB; P-1..P-12 pass".
- [ ] `CLAUDE.md` "Where things stand": portable mode status.
- [ ] Tick this plan's boxes and the SPEC boxes as manual checks pass.

Commit: `docs: portable mode testing, README and status`.

## Manual verification (`docs/testing/portable.md`)

Run on Windows 11 and on a Windows 10 22H2 VM. For the footprint checks use Process Monitor with
filters: Process Name is `Pingilot.exe` or `msedgewebview2.exe`; Operation is `CreateFile`
(write access), `WriteFile`, `SetRenameInformationFile`, `RegCreateKey`, `RegSetValue`; Path does
not begin with the portable folder. Record anything that remains and either fix it or list it in
the ADR.

| # | Check | Expected |
| --- | --- | --- |
| P-1 | Unzip to `Documents\Pingilot`, run, add two services, sign in, quit | `data\` holds config, `WebView2\`, window state; ProcMon shows no writes outside the folder except the footprint table; `%APPDATA%\dev.pingilot.*` and `%LOCALAPPDATA%\dev.pingilot.*` not created |
| P-2 | Relaunch | Same services, still signed in, window where it was |
| P-3 | Move the folder to another path, then to a USB stick (exFAT) on another drive letter | Starts, settings and logins kept, window state restored (clamped if needed) |
| P-4 | Put the folder in `C:\Program Files\Pingilot` (no admin) | Message box names the folder and says it is not writable; exit; nothing written anywhere |
| P-5 | Installed Pingilot running, start portable | Both run; separate tray icons ("Pingilot" / "Pingilot (portable)"); second one reports the global hotkey conflict in Settings |
| P-6 | Trigger a notification on a PC that never had Pingilot | Toast shows "Pingilot (portable)" with the icon; click focuses the portable window and the right service; AUMID key now exists |
| P-7 | Start with Windows on, with the folder in a path containing spaces (`Documents\My Tools\Pingilot`), sign out/in | Starts minimised to tray; the Run value holds the quoted path. Move the folder, start once by hand, sign out/in: starts from the new path. Turn it off: both the Run and `StartupApproved\Run` values are gone |
| P-8 | Copy the folder (autostart on) to a second PC | No Run value created there; toggle shows off |
| P-9 | Same folder on a different Windows user or PC | Config and services present; services signed out; no profile-error dialogs; signing in again works |
| P-10 | Settings > Data > Remove from this PC | Run value and AUMID key gone (`reg query`); folder untouched |
| P-11 | Windows 10 VM without the WebView2 runtime | Message box offers the download page; no crash, no partial `data\WebView2` |
| P-12 | Replace `Pingilot.exe` with a newer build | Data kept, config migrated if the schema changed. Put the old exe back: it refuses the newer config without overwriting it (existing `config.rs:592` behaviour) |
| P-13 | Run from a OneDrive folder and from a network share | Non-blocking warning in Settings > Data; app works |
| P-14 | Pin to taskbar, launch from the pin | Single taskbar button (grouped by AUMID), pin survives restarts |
| P-15 | Download the zip from CI in a browser, extract with Explorer, run | SmartScreen as described in the README; after "Unblock" it runs |
| P-16 | Installed build after all steps | Same paths as before (`%APPDATA%\dev.pingilot.app`), still signed in, autostart and toasts unchanged |

## Acceptance (copy into SPEC "Milestones" in step 1)

- [ ] The portable zip from CI runs on a clean Windows 10 (with WebView2) and Windows 11 without
      installing anything or needing admin rights.
- [ ] Everything Pingilot writes lives under the folder, apart from the documented footprint
      (P-1 ProcMon audit recorded in ADR 0004).
- [ ] Moving the folder (other path or drive letter) keeps settings, logins and window state.
- [ ] Portable and installed copies run side by side; toasts and tray identify which is which.
- [ ] An unwritable folder or missing WebView2 runtime gives a clear message and no partial state.
- [ ] Settings > Data shows the mode and folder, and "Remove from this PC" removes the footprint.
- [ ] The installed build's paths, profiles and behaviour are unchanged (P-16).
- [ ] The portable zip is under 20 MiB.

## Risks

- **Changing the installed WebView2 location by accident** would sign every existing user out.
  Mitigated by D-P5 (no `data_directory` call in installed mode), the installed-layout test in
  step 4 and P-16.
- **A Tauri plugin quietly writing to `app_*_dir`.** The clippy `disallowed-methods` rule only
  covers our code. P-1's ProcMon audit is the real check; repeat it after any Tauri or plugin bump
  (add that to the bump note in `src-tauri/Cargo.toml`).
- **`identifier` override not reaching a plugin** (it read the identifier before we changed it).
  Step 0 checks; P-5 proves it.
- **exFAT/FAT32 sticks.** Chromium profiles work but are slow and lose data on unsafe eject; the
  atomic save in `config.rs` (temp + rename) is fine on FAT. README advises "Quit before
  unplugging".
- **Antivirus / SmartScreen** on an unsigned exe from a zip is worse than for the installer
  (MOTW on every extracted file). Ties to the release-checklist signing decision.
- **Two portable copies of the same version in different folders** share an identity: the second
  only focuses the first. Documented; per-folder identity rejected in D-P3.
- **Global hotkey and `Ctrl+\` fill shortcut** conflict when installed and portable both run.
  Existing status reporting covers the global hotkey. The fill shortcut goes through
  `pingilot_win::host::set_fill_shortcut_enabled`; confirm during P-5 that it is per-process, not global.

## Out of scope

- Rolling file logs (SPEC row exists; separate work). This plan only reserves `data\logs\`.
- Auto-update (D10: no network calls of our own).
- ARM64 zip.
- Fixed Version WebView2 runtime in the folder (D-P6).
- Migrating an installed user's data into a portable folder. Export/import already moves services
  and settings; logins can't move safely (DPAPI is per user anyway, and copying a live profile is
  unsafe). If wanted later: a "Copy from installed Pingilot" button that copies `config.json` and
  the WebView2 folder while the installed app is not running, same user only.
