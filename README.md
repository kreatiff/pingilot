# Pingilot

A fast, Windows-first workspace browser: Slack, WhatsApp, Gmail, Teams and the
rest in one window, each in its own isolated profile, with unified badges,
native notifications and aggressive background resource management.

Built in Rust on [Tauri 2](https://tauri.app) and Microsoft WebView2.

The name blends "ping" with Vingilot, the ship that carries Eärendil's star
across the sky in *The Silmarillion*.

## Download

Get the installer from the [latest release](https://github.com/kreatiff/pingilot-releases/releases/latest)
(Windows 10 or 11; download the `*-setup.exe` file). Once installed, Pingilot
checks for new releases itself and offers to update in place.

## Status

Early scaffold. See [`docs/SPEC.md`](docs/SPEC.md) for the full technical spec
and [`docs/plans/M0.md`](docs/plans/M0.md) for the current milestone.

## Layout

| Path | What |
| --- | --- |
| `crates/pingilot-core` | Pure logic: config, lifecycle, badges, bridge, recipes, scheduler policy. Tested on any OS. |
| `crates/pingilot-win` | WebView2 and Win32 glue. All `unsafe` lives here. |
| `src-tauri` | The Tauri app: window, sidebar webview, service manager, commands. |
| `src-tauri/inject` | JS injected into service pages (bridge, Ferdium shim, recipe wrapper). |
| `ui` | Svelte 5 sidebar and dialogs. |
| `recipes` | Bundled service recipes (Ferdium format). |
| `xtask` | `cargo xtask` automation. |
| `docs` | Spec, milestone plans, decisions, perf results. |

## Development

Windows prerequisites and commands: [`docs/dev-setup.md`](docs/dev-setup.md).

```sh
pnpm install
pnpm tauri dev
```

## License

No license yet (private repository). See the open decisions in the spec.

Not affiliated with any of the services it displays.
