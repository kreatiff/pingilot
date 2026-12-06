# Dev setup (Windows)

## Prerequisites

1. **Rust** via [rustup](https://rustup.rs), MSVC toolchain (`stable-x86_64-pc-windows-msvc`).
   `rust-toolchain.toml` selects the version.
2. **Visual Studio 2022 Build Tools** with the "Desktop development with C++" workload.
3. **WebView2 Runtime**: ships with Windows 11. On Windows 10, install the Evergreen runtime.
4. **Node.js LTS** and **pnpm** (`corepack enable`, which picks up `packageManager` from `package.json`).

## Commands

```sh
pnpm install          # once, from the repo root
pnpm tauri dev        # run the app with hot reload for the UI
pnpm tauri build      # release build and NSIS installer
```

`pnpm tauri dev` must be run from the repo root: `tauri.conf.json` runs
`pnpm --dir ui dev` relative to it.

## Logs

`RUST_LOG=debug pnpm tauri dev` for verbose logs. File logging arrives in M1.

## Toasts in dev builds (M3)

Windows toasts need an AppUserModelID backed by a Start menu shortcut. The
installer creates it. Debug builds register the AUMID in `HKCU\Software\Classes\AppUserModelId` at startup instead, so no shortcut is needed; release builds rely on the installer's shortcut.

## Running CI locally

`cargo xtask ci` runs the same checks as GitHub Actions, from `xtask/src/ci.rs`. The workflow
calls this command too, so a local pass means the CI jobs will pass (apart from `cargo deny`
and the zizmor workflow lint, which need their own tools).

```sh
cargo xtask ci        # everything that applies to this OS (run before pushing)
cargo xtask ci core   # the Linux job: rustfmt, clippy and tests for the pure crates
cargo xtask ci app    # the Windows job: pnpm install, UI check/test/build,
                      # workspace clippy and tests, licence file check
```

On Linux and macOS the workspace clippy and tests are skipped (the app only builds on
Windows) and listed at the end, so you can see what the run did not cover.

## Installer and licences (M5)

```sh
cargo xtask licenses          # regenerate src-tauri/resources/THIRD_PARTY_LICENSES.txt
cargo xtask licenses --check  # CI: fails if it is stale (run after any dependency change)
cargo xtask package           # pnpm tauri build + 20 MiB size check (Windows)
```
