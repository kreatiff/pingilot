//! Receives `WebMessageReceived` from service pages (M2) and routes
//! validated `pingilot_core::bridge::PageMessage`s to the sender's runtime state.
//! Applies `RateLimiter` and 250 ms badge coalescing per service.
//!
//! The injected scripts live in `src-tauri/inject/` and are embedded at compile time.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use pingilot_core::ServiceId;
use pingilot_core::badges::Unread;
use pingilot_core::bridge::{BADGE_COALESCE_MS, PageMessage, RateLimiter, parse};

use crate::state::AppState;

/// Injected first: defines `window.__pingilot`.
pub const BRIDGE_JS: &str = include_str!("../inject/bridge.js");
/// Ferdium recipe API on top of the bridge.
pub const FERDIUM_SHIM_JS: &str = include_str!("../inject/ferdium-shim.js");
/// Template that wraps a recipe's `webview.js` (placeholders replaced in Rust).
pub const RECIPE_WRAPPER_JS: &str = include_str!("../inject/recipe-wrapper.js");
pub const MEDIA_JS: &str = include_str!("../inject/media.js");
pub const NOTIFICATION_SHIM_JS: &str = include_str!("../inject/notification-shim.js");
pub const LOGIN_DETECT_JS: &str = include_str!("../inject/login-detect.js");
/// 1Password fill: one function expression, called by Rust with the payload.
pub const FILL_JS: &str = include_str!("../inject/fill.js");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeEffect {
    BadgesChanged,
    TitleChanged,
    ScheduleBadgeFlush {
        delay: Duration,
    },
    ExecuteScript(String),
    MediaChanged(bool),
    Notification {
        title: String,
        body: String,
        tag: Option<String>,
        silent: bool,
    },
    /// A visible password or one-time-code field appeared or went away.
    LoginForm {
        password: bool,
        otp: bool,
    },
    /// `Ctrl+\` was pressed in a sign-in popup window.
    PopupFillRequested,
    /// A recipe finished starting on a page: send it the current dark-mode state.
    RecipeReady,
}

#[derive(Debug, Default)]
struct ServiceBridgeState {
    limiter: RateLimiter,
    last_badge_ms: Option<u64>,
    pending_badge: Option<Unread>,
    flush_scheduled: bool,
}

#[derive(Debug)]
pub struct BridgeTracker {
    epoch: Instant,
    per_service: HashMap<ServiceId, ServiceBridgeState>,
}

impl Default for BridgeTracker {
    fn default() -> Self {
        Self {
            epoch: Instant::now(),
            per_service: HashMap::new(),
        }
    }
}

impl BridgeTracker {
    pub fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    pub fn handle_raw(&mut self, state: &AppState, id: ServiceId, raw: &str) -> Vec<BridgeEffect> {
        let now_ms = self.now_ms();
        self.handle_raw_at(state, id, raw, now_ms)
    }

    pub fn handle_raw_at(
        &mut self,
        state: &AppState,
        id: ServiceId,
        raw: &str,
        now_ms: u64,
    ) -> Vec<BridgeEffect> {
        let entry = self.per_service.entry(id).or_default();
        if !entry.limiter.allow(now_ms) {
            tracing::debug!(?id, "bridge: rate limit exceeded, dropping message");
            return Vec::new();
        }
        let msg = match parse(raw) {
            Ok(msg) => msg,
            Err(err) => {
                tracing::debug!(?id, kind = err.kind(), "bridge: rejected message");
                return Vec::new();
            }
        };

        let mut effects = Vec::new();
        match msg {
            PageMessage::Badge(unread) => {
                let can_apply_now = entry
                    .last_badge_ms
                    .is_none_or(|prev| now_ms.saturating_sub(prev) >= BADGE_COALESCE_MS);
                if can_apply_now {
                    entry.last_badge_ms = Some(now_ms);
                    entry.pending_badge = None;
                    entry.flush_scheduled = false;
                    if state.set_recipe_badge(id, unread) {
                        effects.push(BridgeEffect::BadgesChanged);
                    }
                } else {
                    entry.pending_badge = Some(unread);
                    if !entry.flush_scheduled {
                        entry.flush_scheduled = true;
                        let elapsed = now_ms.saturating_sub(entry.last_badge_ms.unwrap_or(0));
                        let delay_ms = BADGE_COALESCE_MS.saturating_sub(elapsed).max(1);
                        effects.push(BridgeEffect::ScheduleBadgeFlush {
                            delay: Duration::from_millis(delay_ms),
                        });
                    }
                }
            }
            PageMessage::DialogTitle(title) => {
                if state.set_dialog_title(id, &title) {
                    effects.push(BridgeEffect::TitleChanged);
                }
            }
            PageMessage::Ready {
                recipe,
                recipe_version,
            } => {
                tracing::debug!(?id, %recipe, %recipe_version, "bridge: recipe ready");
                effects.push(BridgeEffect::RecipeReady);
            }
            PageMessage::Log { level, msg: _ } => {
                // Never log raw message text from untrusted pages (CLAUDE.md).
                tracing::debug!(?id, ?level, "bridge: recipe log");
            }
            PageMessage::InjectJs { file } => {
                if let Some(code) = lookup_recipe_asset(state, id, &file) {
                    effects.push(BridgeEffect::ExecuteScript(code));
                } else {
                    tracing::debug!(?id, %file, "bridge: injectJs asset not found");
                }
            }
            PageMessage::Media { capturing } => {
                effects.push(BridgeEffect::MediaChanged(capturing));
            }
            PageMessage::Notification {
                title,
                body,
                tag,
                silent,
            } => {
                effects.push(BridgeEffect::Notification {
                    title,
                    body,
                    tag,
                    silent,
                });
            }
            PageMessage::LoginForm { password, otp } => {
                effects.push(BridgeEffect::LoginForm { password, otp });
            }
        }
        effects
    }

    /// Flush any badge update that was held back by the 250 ms coalesce window.
    pub fn flush_pending(&mut self, state: &AppState, id: ServiceId, now_ms: u64) -> bool {
        let Some(entry) = self.per_service.get_mut(&id) else {
            return false;
        };
        entry.flush_scheduled = false;
        let Some(unread) = entry.pending_badge.take() else {
            return false;
        };
        entry.last_badge_ms = Some(now_ms);
        state.set_recipe_badge(id, unread)
    }

    pub fn reset(&mut self, id: ServiceId) {
        self.per_service.remove(&id);
    }
}

fn lookup_recipe_asset(state: &AppState, id: ServiceId, file: &str) -> Option<String> {
    let recipe_id = {
        let cfg = state.read_config();
        cfg.services
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.recipe_id.clone())
    }?;
    state.recipes().get(&recipe_id)?.assets.get(file).cloned()
}

#[cfg(test)]
mod tests {
    use pingilot_core::config::{Config, ServiceConfig, save};

    use super::*;

    fn state_with_service(recipe_id: &str) -> (tempfile::TempDir, AppState, ServiceId) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let svc = ServiceConfig::new(recipe_id, "Test", "https://example.com");
        let id = svc.id;
        let mut cfg = Config::default();
        cfg.services.push(svc);
        save(&path, &cfg).expect("save");
        (dir, AppState::load(path), id)
    }

    #[test]
    fn badge_updates_and_coalesces_at_250ms() {
        let (_dir, state, id) = state_with_service("slack");
        let mut tracker = BridgeTracker::default();

        let fx1 = tracker.handle_raw_at(
            &state,
            id,
            r#"{"ch":"pingilot","v":1,"type":"badge","direct":2,"indirect":1}"#,
            1_000,
        );
        assert_eq!(fx1, vec![BridgeEffect::BadgesChanged]);
        assert_eq!(
            state.runtime(id).unread,
            Unread {
                direct: 2,
                indirect: 1
            }
        );

        // Within 250 ms window: held and flush scheduled.
        let fx2 = tracker.handle_raw_at(
            &state,
            id,
            r#"{"ch":"pingilot","v":1,"type":"badge","direct":5,"indirect":0}"#,
            1_050,
        );
        assert_eq!(
            fx2,
            vec![BridgeEffect::ScheduleBadgeFlush {
                delay: Duration::from_millis(200)
            }]
        );
        assert_eq!(
            state.runtime(id).unread,
            Unread {
                direct: 2,
                indirect: 1
            }
        );

        // Another burst within window overwrites pending without extra timer.
        let fx3 = tracker.handle_raw_at(
            &state,
            id,
            r#"{"ch":"pingilot","v":1,"type":"badge","direct":9,"indirect":0}"#,
            1_100,
        );
        assert!(fx3.is_empty());

        // Flush applies the latest coalesced count.
        assert!(tracker.flush_pending(&state, id, 1_250));
        assert_eq!(
            state.runtime(id).unread,
            Unread {
                direct: 9,
                indirect: 0
            }
        );
    }

    #[test]
    fn rate_limiter_drops_floods() {
        let (_dir, state, id) = state_with_service("slack");
        let mut tracker = BridgeTracker::default();
        let mut changed = 0usize;
        for i in 0..30 {
            let raw = format!(r#"{{"ch":"pingilot","v":1,"type":"dialogTitle","title":"T{i}"}}"#);
            changed += tracker.handle_raw_at(&state, id, &raw, 2_000).len();
        }
        assert_eq!(changed, 20);
    }

    #[test]
    fn title_fallback_stops_permanently_after_recipe_badge() {
        let (_dir, state, id) = state_with_service("custom");
        let now = Instant::now();
        assert!(state.on_title_changed(id, "(3) Inbox".into(), now));
        assert_eq!(
            state.runtime(id).unread,
            Unread {
                direct: 3,
                indirect: 0
            }
        );

        let mut tracker = BridgeTracker::default();
        let fx = tracker.handle_raw_at(
            &state,
            id,
            r#"{"ch":"pingilot","v":1,"type":"badge","direct":1,"indirect":0}"#,
            1_000,
        );
        assert_eq!(fx, vec![BridgeEffect::BadgesChanged]);
        assert!(state.runtime(id).has_recipe_badge);

        // Subsequent title change must not override the recipe badge.
        assert!(!state.on_title_changed(id, "(99) Inbox".into(), now));
        assert_eq!(
            state.runtime(id).unread,
            Unread {
                direct: 1,
                indirect: 0
            }
        );
    }

    #[test]
    fn non_custom_service_uses_title_fallback_only_after_20s() {
        let (_dir, state, id) = state_with_service("discord");
        let start = Instant::now();
        state.mark_navigated(id, start);

        // Before 20s without badgeFromTitle: ignored.
        assert!(!state.on_title_changed(id, "(4) Discord".into(), start + Duration::from_secs(5)));
        assert_eq!(state.runtime(id).unread, Unread::ZERO);

        // After 20s without any recipe badge message: applies fallback.
        assert!(state.on_title_changed(id, "(4) Discord".into(), start + Duration::from_secs(21)));
        assert_eq!(
            state.runtime(id).unread,
            Unread {
                direct: 4,
                indirect: 0
            }
        );
    }

    #[test]
    fn inject_js_loads_asset_from_user_recipe() {
        let dir = tempfile::tempdir().expect("tempdir");
        let recipe_dir = dir.path().join("recipes/customr");
        std::fs::create_dir_all(&recipe_dir).expect("mkdir");
        std::fs::write(
            recipe_dir.join("package.json"),
            r#"{"id":"customr","name":"CustomR","version":"1.0.0","config":{"serviceURL":"https://r.example"}}"#,
        )
        .expect("pkg");
        std::fs::write(recipe_dir.join("webview.js"), "module.exports = () => {};").expect("js");
        std::fs::write(recipe_dir.join("icon.svg"), "<svg/>").expect("svg");
        std::fs::write(recipe_dir.join("extra.js"), "window.__extra = 42;").expect("extra");

        let cfg_path = dir.path().join("config.json");
        let svc = ServiceConfig::new("customr", "R", "https://r.example");
        let id = svc.id;
        let mut cfg = Config::default();
        cfg.services.push(svc);
        save(&cfg_path, &cfg).expect("save");

        let state = AppState::load(cfg_path);
        let mut tracker = BridgeTracker::default();
        let fx = tracker.handle_raw_at(
            &state,
            id,
            r#"{"ch":"pingilot","v":1,"type":"injectJs","file":"extra.js"}"#,
            1_000,
        );
        assert_eq!(
            fx,
            vec![BridgeEffect::ExecuteScript("window.__extra = 42;".into())]
        );

        let traversal = tracker.handle_raw_at(
            &state,
            id,
            r#"{"ch":"pingilot","v":1,"type":"injectJs","file":"../secret.js"}"#,
            1_001,
        );
        assert!(traversal.is_empty());
    }

    #[test]
    fn media_and_notification_messages_emit_effects() {
        let (_dir, state, id) = state_with_service("custom");
        let mut tracker = BridgeTracker::default();

        let media_fx = tracker.handle_raw_at(
            &state,
            id,
            r#"{"ch":"pingilot","v":1,"type":"media","capturing":true}"#,
            1_000,
        );
        assert_eq!(media_fx, vec![BridgeEffect::MediaChanged(true)]);

        let notif_fx = tracker.handle_raw_at(
            &state,
            id,
            r#"{"ch":"pingilot","v":1,"type":"notification","title":"Ping","body":"Hello","tag":"t1","silent":true}"#,
            1_010,
        );
        assert_eq!(
            notif_fx,
            vec![BridgeEffect::Notification {
                title: "Ping".into(),
                body: "Hello".into(),
                tag: Some("t1".into()),
                silent: true,
            }]
        );
    }
}
