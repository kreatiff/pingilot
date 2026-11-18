//! `ServiceManager` (M1): owns one `ServiceRuntime` per service, applies
//! `pingilot_core::lifecycle::transition` and performs the resulting effects
//! through a `WebviewHost` (real: `pingilot_win`, tests: `FakeHost`).
//!
//! Responsibilities (SPEC "Service lifecycle and isolation"):
//! - create service webviews in their named profile, inside the single shared environment;
//! - keep bounds right of the rail on resize, DPI change and rail width change;
//! - hidden webviews set `IsVisible = false` (required for `TrySuspend`);
//! - startup: last active service first, then notifications-on services every 500 ms.
