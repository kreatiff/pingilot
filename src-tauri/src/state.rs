//! `AppState`: the loaded config, recipe catalog, and each service's runtime state.
//!
//! SPEC "Data model and storage": persisted config lives in `config.json`;
//! runtime state (lifecycle, unread, titles) is never persisted. Config
//! writes here are synchronous and immediate rather than the spec's 500 ms
//! debounce — M1/M2 writes (add/activate a service) are user-driven and
//! infrequent, so there's nothing yet worth debouncing. Revisit once
//! something writes on every tick (M3 zoom).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use pingilot_core::ServiceId;
use pingilot_core::badges::{Unread, parse_title, total as total_badges};
use pingilot_core::config::{
    self, Config, Decision, LoadSource, NotificationPrefs, PermissionKind,
};
use pingilot_core::lifecycle::Lifecycle;
use serde::Serialize;

use crate::recipes::RecipeCatalog;

/// If no `badge` bridge message arrives within this window after
/// `NavigationCompleted`, fall back to parsing `DocumentTitleChanged` (SPEC).
pub const TITLE_FALLBACK_DELAY: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingPermissionPrompt {
    pub request_id: u64,
    pub service_id: ServiceId,
    pub service_name: String,
    pub kind: PermissionKind,
    pub origin: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceRuntime {
    pub state: Lifecycle,
    pub unread: Unread,
    pub dialog_title: Option<String>,
    pub page_title: Option<String>,
    /// Once a recipe posts a `badge` message, title fallback stays off for good.
    pub has_recipe_badge: bool,
    pub navigated_at: Option<Instant>,
    pub audible: bool,
    pub capturing_media: bool,
    /// When the user last had this service active; `None` if never (preloaded).
    pub last_active: Option<Instant>,
    /// When the service entered its current lifecycle state.
    pub state_entered: Instant,
    pub fullscreen: bool,
    /// Renderer reported `RenderProcessUnresponsive` and the user has not answered yet.
    pub unresponsive: bool,
    /// Crashes seen this run (Diagnostics).
    pub crash_count: u32,
    /// Auto-reload budget used up (3 in 10 minutes): the user must press Reload.
    pub crash_limited: bool,
    /// Approximate private bytes attributed to this service by the last snapshot.
    pub approx_memory_bytes: Option<u64>,
    /// Do not retry `TrySuspend` before this instant.
    pub suspend_retry_at: Option<Instant>,
}

impl ServiceRuntime {
    pub fn new(state: Lifecycle) -> Self {
        Self {
            state,
            unread: Unread::ZERO,
            dialog_title: None,
            page_title: None,
            has_recipe_badge: false,
            navigated_at: None,
            audible: false,
            capturing_media: false,
            last_active: None,
            state_entered: Instant::now(),
            fullscreen: false,
            unresponsive: false,
            crash_count: 0,
            crash_limited: false,
            approx_memory_bytes: None,
            suspend_retry_at: None,
        }
    }
}

pub struct AppState {
    config_path: PathBuf,
    config: RwLock<Config>,
    runtime: RwLock<HashMap<ServiceId, ServiceRuntime>>,
    pending_prompts: RwLock<Vec<PendingPermissionPrompt>>,
    /// The currently active service, kept here (not only in the
    /// UI-thread-only `ServiceManager`) so read-only commands like
    /// `list_services` can answer from any thread without a main-thread
    /// round trip.
    active: RwLock<Option<ServiceId>>,
    recipes: RecipeCatalog,
}

impl AppState {
    /// Load `config.json` (falling back to `.bak`, then to fresh, per
    /// `pingilot_core::config::load`), load bundled + user recipes, and seed
    /// runtime state for every configured service.
    pub fn load(config_path: PathBuf) -> Self {
        let loaded = match config::load(&config_path) {
            Ok(loaded) => loaded,
            Err(err) => {
                tracing::error!(
                    ?err,
                    "config.json exists but could not be read at all; starting empty"
                );
                config::Loaded {
                    config: Config::default(),
                    source: LoadSource::Fresh,
                }
            }
        };
        match &loaded.source {
            LoadSource::Primary | LoadSource::Fresh => {}
            LoadSource::Backup => {
                tracing::warn!("config.json was corrupt; recovered from config.json.bak");
            }
            LoadSource::Recovered { broken_file } => {
                tracing::warn!(
                    ?broken_file,
                    "config.json and its backup were both corrupt; started fresh, broken file kept for inspection"
                );
            }
        }
        let runtime = loaded
            .config
            .services
            .iter()
            .map(|svc| {
                let state = if svc.enabled {
                    Lifecycle::Unloaded
                } else {
                    Lifecycle::Disabled
                };
                (svc.id, ServiceRuntime::new(state))
            })
            .collect();
        let user_recipes_dir = config_path.parent().map(|dir| dir.join("recipes"));
        let recipes = RecipeCatalog::load(user_recipes_dir.as_deref());
        Self {
            config_path,
            config: RwLock::new(loaded.config),
            runtime: RwLock::new(runtime),
            pending_prompts: RwLock::new(Vec::new()),
            active: RwLock::new(None),
            recipes,
        }
    }

    pub fn recipes(&self) -> &RecipeCatalog {
        &self.recipes
    }

    pub fn read_config(&self) -> RwLockReadGuard<'_, Config> {
        recover(self.config.read())
    }

    /// Mutate the config, then save it. Logs (never panics) if the save fails.
    pub fn write_config<R>(&self, f: impl FnOnce(&mut Config) -> R) -> R {
        let mut guard: RwLockWriteGuard<'_, Config> = recover(self.config.write());
        let result = f(&mut guard);
        if let Err(err) = config::save(&self.config_path, &guard) {
            tracing::error!(?err, "failed to save config.json");
        }
        result
    }

    pub fn runtime(&self, id: ServiceId) -> ServiceRuntime {
        recover(self.runtime.read())
            .get(&id)
            .cloned()
            .unwrap_or_else(|| ServiceRuntime::new(Lifecycle::Unloaded))
    }

    pub fn lifecycle(&self, id: ServiceId) -> Lifecycle {
        recover(self.runtime.read())
            .get(&id)
            .map_or(Lifecycle::Unloaded, |rt| rt.state)
    }

    pub fn set_lifecycle(&self, id: ServiceId, state: Lifecycle) {
        let mut guard = recover(self.runtime.write());
        let entry = guard
            .entry(id)
            .or_insert_with(|| ServiceRuntime::new(state));
        let changed = entry.state != state;
        if changed {
            let now = Instant::now();
            if entry.state == Lifecycle::Active {
                entry.last_active = Some(now);
            }
            entry.state_entered = now;
            entry.suspend_retry_at = None;
        }
        entry.state = state;
        if state != Lifecycle::Crashed && changed {
            entry.unresponsive = false;
            entry.crash_limited = false;
        }
        if matches!(state, Lifecycle::Unloaded | Lifecycle::Disabled) {
            entry.has_recipe_badge = false;
            entry.navigated_at = None;
            entry.audible = false;
            entry.capturing_media = false;
            entry.fullscreen = false;
            entry.approx_memory_bytes = None;
        }
        if state == Lifecycle::Disabled {
            entry.unread = Unread::ZERO;
            entry.dialog_title = None;
            entry.page_title = None;
        }
    }

    /// Drop a removed service's runtime entry.
    pub fn forget_runtime(&self, id: ServiceId) {
        recover(self.runtime.write()).remove(&id);
    }

    /// Ids of every service that currently has a webview.
    pub fn loaded_service_ids(&self) -> Vec<ServiceId> {
        recover(self.runtime.read())
            .iter()
            .filter(|(_, rt)| rt.state.has_webview())
            .map(|(id, _)| *id)
            .collect()
    }

    /// Update one runtime field under the write lock; no-op for unknown ids.
    pub fn update_runtime(&self, id: ServiceId, f: impl FnOnce(&mut ServiceRuntime)) {
        if let Some(entry) = recover(self.runtime.write()).get_mut(&id) {
            f(entry);
        }
    }

    pub fn mark_navigated(&self, id: ServiceId, now: Instant) {
        let mut guard = recover(self.runtime.write());
        let entry = guard
            .entry(id)
            .or_insert_with(|| ServiceRuntime::new(Lifecycle::Unloaded));
        entry.navigated_at = Some(now);
    }

    /// Record a direct/indirect count sent by a recipe's `setBadge` call.
    /// Permanently disables the title fallback for this service until unload.
    pub fn set_recipe_badge(&self, id: ServiceId, unread: Unread) -> bool {
        let mut guard = recover(self.runtime.write());
        let entry = guard
            .entry(id)
            .or_insert_with(|| ServiceRuntime::new(Lifecycle::Unloaded));
        entry.has_recipe_badge = true;
        let changed = entry.unread != unread;
        entry.unread = unread;
        changed
    }

    pub fn set_dialog_title(&self, id: ServiceId, title: &str) -> bool {
        let trimmed = title.trim();
        let next = (!trimmed.is_empty()).then(|| trimmed.to_string());
        let mut guard = recover(self.runtime.write());
        let entry = guard
            .entry(id)
            .or_insert_with(|| ServiceRuntime::new(Lifecycle::Unloaded));
        if entry.dialog_title != next {
            entry.dialog_title = next;
            true
        } else {
            false
        }
    }

    /// Handle `DocumentTitleChanged`, applying the title fallback rule if no
    /// recipe `badge` message has arrived and the service is eligible.
    pub fn on_title_changed(&self, id: ServiceId, title: String, now: Instant) -> bool {
        let recipe_id = {
            let cfg = self.read_config();
            cfg.services
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.recipe_id.clone())
        };
        let Some(recipe_id) = recipe_id else {
            return false;
        };
        let badge_from_title = recipe_id == "custom"
            || self
                .recipes
                .get(&recipe_id)
                .is_some_and(|r| r.manifest.badge_from_title());

        let mut guard = recover(self.runtime.write());
        let entry = guard
            .entry(id)
            .or_insert_with(|| ServiceRuntime::new(Lifecycle::Unloaded));
        entry.page_title = Some(title.clone());
        if entry.has_recipe_badge {
            return false;
        }
        let fallback_elapsed = entry
            .navigated_at
            .is_some_and(|t| now.saturating_duration_since(t) >= TITLE_FALLBACK_DELAY);
        if !badge_from_title && !fallback_elapsed {
            return false;
        }
        let parsed = parse_title(&title);
        if entry.unread != parsed {
            entry.unread = parsed;
            true
        } else {
            false
        }
    }

    /// Total unread across all enabled services respecting `badges` prefs.
    pub fn total_unread(&self) -> Unread {
        let prefs: Vec<(ServiceId, pingilot_core::config::BadgePrefs)> = {
            let cfg = self.read_config();
            cfg.services
                .iter()
                .filter(|s| s.enabled)
                .map(|s| (s.id, s.badges))
                .collect()
        };
        let rt = recover(self.runtime.read());
        total_badges(prefs.iter().map(|(id, bp)| {
            let u = rt.get(id).map_or(Unread::ZERO, |r| r.unread);
            (u, bp)
        }))
    }

    pub fn active(&self) -> Option<ServiceId> {
        *recover(self.active.read())
    }

    pub fn set_active(&self, id: Option<ServiceId>) {
        *recover(self.active.write()) = id;
    }

    pub fn set_audible(&self, id: ServiceId, audible: bool) -> bool {
        let mut guard = recover(self.runtime.write());
        let entry = guard
            .entry(id)
            .or_insert_with(|| ServiceRuntime::new(Lifecycle::Unloaded));
        if entry.audible != audible {
            entry.audible = audible;
            true
        } else {
            false
        }
    }

    pub fn set_capturing_media(&self, id: ServiceId, capturing: bool) -> bool {
        let mut guard = recover(self.runtime.write());
        let entry = guard
            .entry(id)
            .or_insert_with(|| ServiceRuntime::new(Lifecycle::Unloaded));
        if entry.capturing_media != capturing {
            entry.capturing_media = capturing;
            true
        } else {
            false
        }
    }

    pub fn push_permission_prompt(&self, prompt: PendingPermissionPrompt) {
        let mut guard = recover(self.pending_prompts.write());
        if !guard.iter().any(|p| p.request_id == prompt.request_id) {
            guard.push(prompt);
        }
    }

    pub fn take_permission_prompt(&self, request_id: u64) -> Option<PendingPermissionPrompt> {
        let mut guard = recover(self.pending_prompts.write());
        guard
            .iter()
            .position(|p| p.request_id == request_id)
            .map(|idx| guard.remove(idx))
    }

    pub fn list_permission_prompts(&self) -> Vec<PendingPermissionPrompt> {
        recover(self.pending_prompts.read()).clone()
    }

    pub fn remove_prompts_for_service(&self, id: ServiceId) -> Vec<PendingPermissionPrompt> {
        let mut guard = recover(self.pending_prompts.write());
        let mut removed = Vec::new();
        let mut i = 0;
        while i < guard.len() {
            if guard[i].service_id == id {
                removed.push(guard.remove(i));
            } else {
                i += 1;
            }
        }
        removed
    }

    pub fn set_dnd_enabled(&self, enabled: bool) {
        self.write_config(|cfg| {
            cfg.settings.dnd.enabled = enabled;
        });
    }

    pub fn set_service_notifications(&self, id: ServiceId, prefs: NotificationPrefs) -> bool {
        self.write_config(|cfg| {
            let Some(svc) = cfg.services.iter_mut().find(|s| s.id == id) else {
                return false;
            };
            svc.notifications = prefs;
            true
        })
    }

    pub fn set_permission_decision(
        &self,
        id: ServiceId,
        kind: PermissionKind,
        decision: Decision,
    ) -> bool {
        self.write_config(|cfg| {
            let Some(svc) = cfg.services.iter_mut().find(|s| s.id == id) else {
                return false;
            };
            svc.permissions.insert(kind, decision);
            true
        })
    }

    pub fn reset_service_permissions(&self, id: ServiceId) -> bool {
        self.write_config(|cfg| {
            let Some(svc) = cfg.services.iter_mut().find(|s| s.id == id) else {
                return false;
            };
            svc.permissions.clear();
            true
        })
    }
}

/// `RwLock` only poisons if a holder panics mid-access; recovering the
/// guard anyway (rather than propagating the panic) keeps one bad command
/// from taking the whole app state down with it.
fn recover<T>(result: Result<T, std::sync::PoisonError<T>>) -> T {
    result.unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use pingilot_core::config::ServiceConfig;

    use super::*;

    #[test]
    fn load_seeds_runtime_from_services() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let mut config = Config::default();
        let mut enabled = ServiceConfig::new("custom", "A", "https://a.example");
        let mut disabled = ServiceConfig::new("custom", "B", "https://b.example");
        disabled.enabled = false;
        enabled.id = uuid::Uuid::now_v7();
        disabled.id = uuid::Uuid::now_v7();
        config.services.push(enabled.clone());
        config.services.push(disabled.clone());
        config::save(&path, &config).expect("save");

        let state = AppState::load(path);
        assert_eq!(state.lifecycle(enabled.id), Lifecycle::Unloaded);
        assert_eq!(state.lifecycle(disabled.id), Lifecycle::Disabled);
    }

    #[test]
    fn write_config_persists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let state = AppState::load(path.clone());
        let id = uuid::Uuid::now_v7();
        state.write_config(|c| {
            c.services
                .push(ServiceConfig::new("custom", "X", "https://x.example"));
            c.services[0].id = id;
        });

        let reloaded = AppState::load(path);
        assert_eq!(reloaded.read_config().services[0].id, id);
    }

    #[test]
    fn runtime_media_audio_and_permissions_work() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let state = AppState::load(path.clone());
        let id = uuid::Uuid::now_v7();
        state.write_config(|c| {
            let mut svc = ServiceConfig::new("custom", "Meet", "https://meet.example");
            svc.id = id;
            c.services.push(svc);
        });

        assert!(state.set_audible(id, true));
        assert!(!state.set_audible(id, true));
        assert!(state.set_capturing_media(id, true));
        assert!(state.runtime(id).audible);
        assert!(state.runtime(id).capturing_media);

        state.set_lifecycle(id, Lifecycle::Unloaded);
        assert!(!state.runtime(id).audible);
        assert!(!state.runtime(id).capturing_media);

        state.set_dnd_enabled(true);
        assert!(state.read_config().settings.dnd.enabled);
        assert!(state.set_permission_decision(id, PermissionKind::Microphone, Decision::Allow));
        assert_eq!(
            state.read_config().services[0]
                .permissions
                .get(&PermissionKind::Microphone),
            Some(&Decision::Allow)
        );
        assert!(state.reset_service_permissions(id));
        assert!(state.read_config().services[0].permissions.is_empty());

        state.push_permission_prompt(PendingPermissionPrompt {
            request_id: 7,
            service_id: id,
            service_name: "Meet".into(),
            kind: PermissionKind::Camera,
            origin: "https://meet.example".into(),
        });
        assert_eq!(state.list_permission_prompts().len(), 1);
        assert_eq!(
            state.take_permission_prompt(7).map(|p| p.request_id),
            Some(7)
        );
        assert!(state.list_permission_prompts().is_empty());
    }
}
