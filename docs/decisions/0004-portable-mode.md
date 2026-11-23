# 0004: Portable mode

Status: decided (owner, 2026-11-23). The evidence below is from reading the source of the locked
versions. Three live checks are still open; see "To verify". Plan: `docs/plans/portable-mode.md`.

## Context

The owner wants a build that runs without an installer, from its own folder, with its config
next to the executable. Today every path comes from the Tauri path resolver (`%APPDATA%` and
`%LOCALAPPDATA%` under `dev.pingilot.app`). Other parts of the app also write to the machine: the
window-state plugin writes to `app_config_dir()`, Start with Windows writes the HKCU Run key, and
toasts need an AUMID registration. The installed build must not change: its users must keep their profiles
(logins) and settings.

## Options

1. **A separate build flavour** (a second `tauri.conf.json`, a different exe). Rejected: two
   binaries to test and sign, and the only real difference is where files go, which a runtime
   switch handles.
2. **Portable when a `data\` folder sits next to the exe** (the VS Code convention). Rejected:
   deleting `data\` to reset the app would silently turn it into an installed-style app writing
   to `%APPDATA%`.
3. **Portable when a `Pingilot.portable` marker file sits next to the exe, with all state in
   `data\`.** Chosen.
4. **Config file directly next to the exe, WebView2 data in a subfolder.** Rejected by the owner
   in favour of one `data\` folder: WebView2 creates dozens of entries, and one folder is easier
   to back up, sync or wipe.
5. **Identity per folder** (identifier with a hash of the path, so any number of portable copies
   can run at once). Rejected: every folder ever used would leave its own AUMID registry key.
6. **Ship a Fixed Version WebView2 runtime in the zip.** Rejected: about 150 MB, and we would own
   browser security updates. The Evergreen runtime is required instead, with a clear message when
   it is missing.
7. **Fall back to `%APPDATA%` when the folder is not writable.** Rejected: users choose portable
   to keep the host PC clean. Show an error and exit instead.

## Decision

- One exe. Portable mode is on when `Pingilot.portable` is next to the running exe. All state
  lives in `<folder>\data\`, and the WebView2 user data folder is `data\WebView2\`.
- In portable mode, the Tauri `identifier` is overridden on the `Context` to
  `dev.pingilot.portable` before `Builder::run`. That separates the single-instance lock, the
  AUMID and the toast history from the installed app, so both can run at once (owner: yes).
- Installed mode does not change. It still calls the path resolver and does not set
  `data_directory`.
- Portable mode does not register `tauri-plugin-window-state`. It saves the window geometry
  itself to `data\window-state.json`.
- Start with Windows uses the app's own registry code in both modes: `pingilot-core::autostart`
  for the rules and `pingilot-win::run_key` for the registry calls. These replaced
  `tauri-plugin-autostart` in commit `0c9a083` (see Evidence for why). Portable mode writes the
  quoted Run value under the name `Pingilot (portable)`, so it never overwrites the installed
  app's `Pingilot` entry. The setting is machine-local (not stored in `config.json`), and the
  entry is repointed at startup when the folder has moved (owner: keep Start with Windows).
- The toast AUMID is registered in HKCU lazily, on the first toast of each run.
- Settings > Data has a "Remove from this PC" action that deletes the registry entries.
- The zip is a CI artefact only until code signing is decided (owner).

## Evidence

Read on 2026-11-23 from docs.rs and the GitHub tags of the versions in `Cargo.lock`.

- **WebView2 data folder default.** tauri 2.11.6, `src/manager/webview.rs`,
  `WebviewManager::prepare_webview`: "in `windows`, we need to force a data_directory but we do
  respect user-specification". If `data_directory` is `None`, it sets it to
  `manager.path().resolve(&config.identifier, BaseDirectory::LocalData)` and `create_dir_all`s it.
  The installed app therefore uses `%LOCALAPPDATA%\dev.pingilot.app\`. An explicit
  `WebviewBuilder::data_directory` stops that folder being created. wry 0.55.1
  (`src/webview2/mod.rs`) passes the folder to `CreateCoreWebView2EnvironmentWithOptions`.
- **Context overrides.** tauri 2.11.6, `src/lib.rs`: `Context::config_mut(&mut self) -> &mut
  Config` and `Context::package_info_mut(&mut self) -> &mut PackageInfo`.
- **Single instance.** tauri-plugin-single-instance 2.4.5,
  `src/platform_impl/windows.rs`: in `setup` it reads `app.config().identifier`, appends
  `_<semver>` when the `semver` feature is on, and names the window class `{id}-sic`, the window
  `{id}-siw` and the mutex `{id}-sim`.
- **Window state.** tauri-plugin-window-state 2.4.1, `src/lib.rs`: `Builder::with_filename`
  exists, and the path is `app_config_dir()?.join(filename)`. However, `save_window_state` always
  runs `create_dir_all(app_dir)` on `app_config_dir()`, and the plugin saves on `RunEvent::Exit`.
  An absolute filename would still create `%APPDATA%\<identifier>\`, so this option is rejected.
- **Autostart.** These findings are why the plugin was dropped in `0c9a083`; they are kept here
  as the record. tauri-plugin-autostart 2.5.1, `src/lib.rs`: `Builder::app_name` and `args`
  exist, and the path is `current_exe()`. auto-launch 0.5.0, `src/windows.rs`:
  - `enable()` writes `format!("{} {}", app_path, args)` to
    `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. The path is not quoted.
  - `enable()` also writes `...\Explorer\StartupApproved\Run`.
  - `is_enabled()` checks only that the value exists and the StartupApproved flag. It does not
    check the path.
  - `disable()` deletes the Run value only.
- **No-bundle build.** @tauri-apps/cli 2.12.5, `crates/tauri-cli/src/build.rs`: `--no-bundle`
  ("Skip the bundling step even if `bundle > active` is `true`").

## To verify (live, needs a Windows machine with the toolchain)

- The installed app's WebView2 data is in `%LOCALAPPDATA%\dev.pingilot.app\EBWebView\`.
  (`EBWebView` is WebView2's own subfolder. The Tauri source does not name it.)
- `target/release/pingilot.exe` is the same file with and without `--no-bundle`.
- Toasts from an unpackaged exe that has only the HKCU AUMID key show and route clicks on
  Windows 10 22H2 and Windows 11.
- The footprint audit with Process Monitor (plan, check P-1). Record anything found outside the
  folder here.

## Consequences

- `app.rs` and `lib.rs` branch on the data mode in three places: plugin registration, window-state
  save and restore, and the sidebar's `data_directory`. Everything else reads paths from
  `AppPaths`. A clippy `disallowed-methods` rule keeps new code off the Tauri resolver's `app_*_dir`
  methods.
- Any Tauri or plugin version bump must repeat the Process Monitor footprint audit, because a
  plugin can start writing to `app_*_dir` on its own.
- Logins do not move between Windows users or PCs. WebView2 encrypts cookies with a DPAPI key
  tied to the user, so a copied folder keeps settings but signs every service out. This is
  documented and tested (P-9).
- A side finding, outside portable mode: the installed app's Run value (auto-launch 0.5.0) held
  an unquoted path. The NSIS per-user install lives under `%LOCALAPPDATA%`, so a Windows user name
  with a space put a space in that path, the classic unquoted-path pattern. Fixed separately in
  `0c9a083`: the installed app now writes a quoted path, removes the `StartupApproved\Run` value
  when turned off, and requotes an old unquoted value at startup. Its manual checks are in
  `docs/testing/M5.md`. Portable mode reuses that code, so the plan's step 8 is smaller.
