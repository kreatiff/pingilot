//! Windows glue for Pingilot.
//!
//! All `unsafe` code in the project lives in this crate, behind safe wrappers,
//! and every `unsafe` block carries a `// SAFETY:` comment. All WebView2 COM
//! calls must run on the main UI thread. See `docs/SPEC.md`.
//!
//! Planned modules (filled in from M0 onwards):
//!
//! | Module | Milestone | Responsibility |
//! | --- | --- | --- |
//! | `host` | M0/M1 | `WebView2Host`: implements `pingilot_core::host::WebviewHost` |
//! | `profiles` | M0 | Named WebView2 profiles, one shared environment, profile delete |
//! | `events` | M1-M3 | `WebMessageReceived`, `NotificationReceived`, `PermissionRequested`, `NewWindowRequested`, `ProcessFailed`, `DocumentTitleChanged` |
//! | `memory` | M4 | `TrySuspend`, `Resume`, `MemoryUsageTargetLevel`, process memory |
//! | `toast` | M3 | Windows toasts with activation callbacks |
//! | `overlay` | M2 | Taskbar overlay badge rendering |
//! | `run_key` | M5 | `HKCU` `Run` and `StartupApproved` values for "Start with Windows" |
//! | `window_icon` | M5 | The main window's large (taskbar) icon from the exe's icon resource |
//!
//! On non-Windows targets this crate compiles to nothing, so `cargo test`
//! on Linux CI still covers the rest of the workspace.

#![cfg_attr(not(windows), allow(unused))]
#![deny(clippy::unwrap_used, clippy::expect_used)]

/// Re-exported so callers depend on one path for the host trait.
pub use pingilot_core::host::WebviewHost;

#[cfg(windows)]
pub mod host;
#[cfg(windows)]
pub mod run_key;
#[cfg(windows)]
pub mod window_icon;
