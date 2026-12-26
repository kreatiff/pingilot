//! Pure, platform-independent logic for Pingilot.
//!
//! Nothing in this crate touches Tauri, WebView2 or Win32, so everything here
//! is unit-testable on any OS (CI runs it on Linux). See `docs/SPEC.md`.

#![deny(clippy::unwrap_used, clippy::expect_used)]

pub mod app_dirs;
pub mod appearance;
pub mod autostart;
pub mod badges;
pub mod bridge;
pub mod config;
pub mod credentials;
pub mod downloads;
pub mod host;
pub mod inbox;
pub mod lifecycle;
pub mod navigation;
pub mod notify;
pub mod portable;
pub mod recipe;
pub mod scheduler;
pub mod shortcuts;
pub mod switcher;
pub mod workspace;
pub mod zoom;

/// Service ids are UUID v7 (time-ordered).
pub type ServiceId = uuid::Uuid;
pub type WorkspaceId = uuid::Uuid;
