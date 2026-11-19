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
use pingilot_core::config::{self, Config, LoadSource};
use pingilot_core::lifecycle::Lifecycle;

use crate::recipes::RecipeCatalog;

/// If no `badge` bridge message arrives within this window after
/// `NavigationCompleted`, fall back to parsing `DocumentTitleChanged` (SPEC).
pub const TITLE_FALLBACK_DELAY: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceRuntime {
    pub state: Lifecycle,
    pub unread: Unread,
    pub dialog_title: Option<String>,
    pub page_title: Option<String>,
    /// Once a recipe posts a `badge` message, title fallback stays off for good.
    pub has_recipe_badge: bool,
    pub navigated_at: Option<Instant>,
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
        }
    }
}

pub struct AppState {
    config_path: PathBuf,
    config: RwLock<Config>,
    runtime: RwLock<HashMap<ServiceId, ServiceRuntime>>,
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
        entry.state = state;
        if matches!(state, Lifecycle::Unloaded | Lifecycle::Disabled) {
            entry.has_recipe_badge = false;
            entry.navigated_at = None;
        }
        if state == Lifecycle::Disabled {
            entry.unread = Unread::ZERO;
            entry.dialog_title = None;
            entry.page_title = None;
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
}
