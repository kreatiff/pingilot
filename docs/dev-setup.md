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
installer creates it. For dev builds, M3 documents a one-time shortcut setup here.
