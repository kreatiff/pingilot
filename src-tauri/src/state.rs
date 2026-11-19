//! `AppState`: the loaded config and each service's runtime lifecycle.
//!
//! SPEC "Data model and storage": persisted config lives in `config.json`;
//! runtime state (lifecycle, unread, titles) is never persisted. Config
//! writes here are synchronous and immediate rather than the spec's 500 ms
//! debounce — M1's own writes (add/activate a service) are user-driven and
//! infrequent, so there's nothing yet worth debouncing. Revisit once
//! something writes on every tick (M2 badges, M3 zoom).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use pingilot_core::ServiceId;
use pingilot_core::config::{self, Config, LoadSource};
use pingilot_core::lifecycle::Lifecycle;

pub struct AppState {
    config_path: PathBuf,
    config: RwLock<Config>,
    runtime: RwLock<HashMap<ServiceId, Lifecycle>>,
    /// The currently active service, kept here (not only in the
    /// UI-thread-only `ServiceManager`) so read-only commands like
    /// `list_services` can answer from any thread without a main-thread
    /// round trip.
    active: RwLock<Option<ServiceId>>,
}

impl AppState {
    /// Load `config.json` (falling back to `.bak`, then to fresh, per
    /// `pingilot_core::config::load`) and seed runtime state for every
    /// configured service.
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
                (svc.id, state)
            })
            .collect();
        Self {
            config_path,
            config: RwLock::new(loaded.config),
            runtime: RwLock::new(runtime),
            active: RwLock::new(None),
        }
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

    pub fn lifecycle(&self, id: ServiceId) -> Lifecycle {
        recover(self.runtime.read())
            .get(&id)
            .copied()
            .unwrap_or(Lifecycle::Unloaded)
    }

    pub fn set_lifecycle(&self, id: ServiceId, state: Lifecycle) {
        recover(self.runtime.write()).insert(id, state);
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
