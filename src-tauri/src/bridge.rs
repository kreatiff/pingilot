//! Receives `WebMessageReceived` from service pages (M1/M2) and routes
//! validated `pingilot_core::bridge::PageMessage`s to the sender's runtime state.
//! Applies `RateLimiter` and 250 ms badge coalescing per service.
//!
//! The injected scripts live in `src-tauri/inject/` and are embedded at compile time.

/// Injected first: defines `window.__pingilot`.
#[allow(dead_code)] // wired up in M1/M2
pub const BRIDGE_JS: &str = include_str!("../inject/bridge.js");
/// Ferdium recipe API on top of the bridge.
#[allow(dead_code)]
pub const FERDIUM_SHIM_JS: &str = include_str!("../inject/ferdium-shim.js");
/// Template that wraps a recipe's `webview.js` (placeholders replaced in Rust).
#[allow(dead_code)]
pub const RECIPE_WRAPPER_JS: &str = include_str!("../inject/recipe-wrapper.js");
#[allow(dead_code)]
pub const MEDIA_JS: &str = include_str!("../inject/media.js");
#[allow(dead_code)]
pub const NOTIFICATION_SHIM_JS: &str = include_str!("../inject/notification-shim.js");
#[allow(dead_code)]
pub const LOGIN_DETECT_JS: &str = include_str!("../inject/login-detect.js");
