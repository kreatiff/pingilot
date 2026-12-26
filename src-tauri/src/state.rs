//! `AppState`: the loaded config, recipe catalog, and each service's runtime state.
//!
//! SPEC "Data model and storage": persisted config lives in `config.json`;
//! runtime state (lifecycle, unread, titles) is never persisted. Config
//! writes here are synchronous and immediate rather than the spec's 500 ms
//! debounce — M1/M2 writes (add/activate a service) are user-driven and
//! infrequent, so there's nothing yet worth debouncing. Revisit once
//! something writes on every tick (M3 zoom).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant, SystemTime};

use pingilot_core::ServiceId;
use pingilot_core::badges::{Unread, parse_title, total as total_badges};
use pingilot_core::config::{
    self, Config, Decision, LoadSource, NotificationPrefs, PermissionKind, ResourcePolicy,
};
use pingilot_core::inbox::Inbox;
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

/// Modified time and size of the config file, to tell our own writes from edits made by
/// another program (a sync client, another Pingilot).
type Fingerprint = (SystemTime, u64);

fn fingerprint(path: &Path) -> Option<Fingerprint> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

pub struct AppState {
    config_path: RwLock<PathBuf>,
    /// Fingerprint after our last read or write of the file.
    last_seen: Mutex<Option<Fingerprint>>,
    config: RwLock<Config>,
    runtime: RwLock<HashMap<ServiceId, ServiceRuntime>>,
    pending_prompts: RwLock<Vec<PendingPermissionPrompt>>,
    /// Missed notifications. Memory only: never save or log it.
    inbox: Mutex<Inbox>,
    /// The currently active service, kept here (not only in the
    /// UI-thread-only `ServiceManager`) so read-only commands like
    /// `list_services` can answer from any thread without a main-thread
    /// round trip.
    active: RwLock<Option<ServiceId>>,
    /// The workspace the rail shows. Follows the active service (so toast clicks,
    /// the quick switcher and link rules all land in the right workspace) and is
    /// set directly when the user picks an empty workspace.
    active_workspace: RwLock<Option<pingilot_core::WorkspaceId>>,
    recipes: RecipeCatalog,
}

impl AppState {
    /// Load `config.json` (falling back to `.bak`, then to fresh, per
    /// `pingilot_core::config::load`), load bundled + user recipes, and seed
    /// runtime state for every configured service.
    #[cfg(test)]
    pub fn load(config_path: PathBuf) -> Self {
        let user_recipes_dir = config_path.parent().map(|dir| dir.join("recipes"));
        Self::load_with_recipes(config_path, user_recipes_dir)
    }

    /// Like [`AppState::load`] with the user recipes folder given explicitly (it stays in the
    /// app data folder when the config file lives somewhere else).
    pub fn load_with_recipes(config_path: PathBuf, user_recipes_dir: Option<PathBuf>) -> Self {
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
        let recipes = RecipeCatalog::load(user_recipes_dir.as_deref());
        Self {
            last_seen: Mutex::new(fingerprint(&config_path)),
            config_path: RwLock::new(config_path),
            config: RwLock::new(loaded.config),
            runtime: RwLock::new(runtime),
            pending_prompts: RwLock::new(Vec::new()),
            inbox: Mutex::new(Inbox::default()),
            active: RwLock::new(None),
            active_workspace: RwLock::new(None),
            recipes,
        }
    }

    pub fn recipes(&self) -> &RecipeCatalog {
        &self.recipes
    }

    /// Read or change the inbox. Call `take_inbox_change` afterwards to tell the UI.
    pub fn with_inbox<R>(&self, f: impl FnOnce(&mut Inbox) -> R) -> R {
        let mut inbox = recover(self.inbox.lock());
        f(&mut inbox)
    }

    /// The unread count, if the inbox changed since the last call.
    pub fn take_inbox_change(&self) -> Option<usize> {
        self.with_inbox(|inbox| inbox.take_changed().then(|| inbox.unread_count()))
    }

    pub fn read_config(&self) -> RwLockReadGuard<'_, Config> {
        recover(self.config.read())
    }

    /// Mutate the config, then save it. Logs (never panics) if the save fails.
    pub fn write_config<R>(&self, f: impl FnOnce(&mut Config) -> R) -> R {
        let mut guard: RwLockWriteGuard<'_, Config> = recover(self.config.write());
        let result = f(&mut guard);
        let path = self.config_path();
        if let Err(err) = config::save(&path, &guard) {
            tracing::error!(?err, "failed to save config.json");
        }
        *recover(self.last_seen.lock()) = fingerprint(&path);
        result
    }

    pub fn config_path(&self) -> PathBuf {
        recover(self.config_path.read()).clone()
    }

    /// Save the current config to `new_path` and use that file from now on. Refuses to overwrite
    /// an existing file (`replace_existing` moves it aside first instead). The old file is left
    /// where it is.
    pub fn move_config_to(&self, new_path: &Path, replace_existing: bool) -> Result<(), String> {
        if new_path.exists() {
            if !replace_existing {
                return Err(format!("{} already exists", new_path.display()));
            }
            let secs = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or_default();
            let aside = new_path.with_file_name(format!("config.old-{secs}.json"));
            std::fs::rename(new_path, aside).map_err(|err| err.to_string())?;
        }
        let guard = recover(self.config.read());
        config::save(new_path, &guard).map_err(|err| err.to_string())?;
        *recover(self.config_path.write()) = new_path.to_path_buf();
        *recover(self.last_seen.lock()) = fingerprint(new_path);
        Ok(())
    }

    /// The config file changed on disk since we last read or wrote it, and its content differs
    /// from what is in memory. Returns the path once per change.
    pub fn poll_external_change(&self) -> Option<PathBuf> {
        let path = self.config_path();
        let now = fingerprint(&path)?;
        if *recover(self.last_seen.lock()) == Some(now) {
            return None;
        }
        // A half-written file fails to parse: leave `last_seen` alone and look again next time.
        let on_disk = config::read_file(&path).ok()?;
        *recover(self.last_seen.lock()) = Some(now);
        (on_disk != *recover(self.config.read())).then_some(path)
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
            drop(guard);
            self.with_inbox(|inbox| inbox.remove_service(id));
        }
    }

    /// Drop a removed service's runtime entry and its inbox entries.
    pub fn forget_runtime(&self, id: ServiceId) {
        recover(self.runtime.write()).remove(&id);
        self.with_inbox(|inbox| inbox.remove_service(id));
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

    /// Set the active service. Activating one also moves the rail to its workspace;
    /// clearing it leaves the rail where it is.
    pub fn set_active(&self, id: Option<ServiceId>) {
        *recover(self.active.write()) = id;
        if let Some(id) = id {
            let ws = pingilot_core::workspace::workspace_of(&self.read_config(), id);
            if ws.is_some() {
                *recover(self.active_workspace.write()) = ws;
            }
        }
    }

    /// The workspace the rail shows: the chosen one while it still exists, else the
    /// first.
    pub fn active_workspace(&self) -> Option<pingilot_core::WorkspaceId> {
        let chosen = *recover(self.active_workspace.read());
        let config = self.read_config();
        chosen
            .filter(|id| config.workspaces.iter().any(|w| w.id == *id))
            .or_else(|| config.workspaces.first().map(|w| w.id))
    }

    pub fn set_active_workspace(&self, id: pingilot_core::WorkspaceId) {
        *recover(self.active_workspace.write()) = Some(id);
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

    pub fn set_service_resources(&self, id: ServiceId, resources: ResourcePolicy) -> bool {
        self.write_config(|cfg| {
            let Some(svc) = cfg.services.iter_mut().find(|s| s.id == id) else {
                return false;
            };
            svc.resources = resources;
            true
        })
    }

    /// Rename a service. The caller has already validated `name`.
    pub fn set_service_name(&self, id: ServiceId, name: String) -> bool {
        self.write_config(|cfg| {
            let Some(svc) = cfg.services.iter_mut().find(|s| s.id == id) else {
                return false;
            };
            svc.name = name;
            true
        })
    }

    /// Show or hide a service's unread count and dot. Keeps `include_in_total` as it was.
    pub fn set_service_badge_visible(&self, id: ServiceId, show: bool) -> bool {
        self.write_config(|cfg| {
            let Some(svc) = cfg.services.iter_mut().find(|s| s.id == id) else {
                return false;
            };
            svc.badges.direct = show;
            svc.badges.indirect = show;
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

    #[test]
    fn moving_the_config_copies_it_and_refuses_to_overwrite() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = AppState::load(dir.path().join("config.json"));
        state.write_config(|c| {
            c.services
                .push(ServiceConfig::new("custom", "A", "https://a.example"))
        });

        let target = dir.path().join("elsewhere").join("mine.json");
        state.move_config_to(&target, false).expect("move");
        assert_eq!(state.config_path(), target);
        assert!(config::read_file(&target).expect("read").services.len() == 1);

        // Later saves go to the new file.
        state.write_config(|c| {
            c.services
                .push(ServiceConfig::new("custom", "B", "https://b.example"))
        });
        assert_eq!(config::read_file(&target).expect("read").services.len(), 2);

        // An existing file is never overwritten, unless it is set aside first.
        let other = dir.path().join("other.json");
        std::fs::write(&other, "keep me").expect("write");
        assert!(state.move_config_to(&other, false).is_err());
        assert_eq!(std::fs::read_to_string(&other).expect("read"), "keep me");
        assert_eq!(state.config_path(), target);
        state.move_config_to(&other, true).expect("replace");
        assert_eq!(config::read_file(&other).expect("read").services.len(), 2);
        let aside = std::fs::read_dir(dir.path())
            .expect("dir")
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("config.old-"));
        assert!(aside, "the replaced file was kept");
    }

    #[test]
    fn external_edits_are_detected_but_our_own_writes_are_not() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let state = AppState::load(path.clone());
        assert_eq!(state.poll_external_change(), None);

        state.write_config(|c| {
            c.services
                .push(ServiceConfig::new("custom", "A", "https://a.example"))
        });
        assert_eq!(state.poll_external_change(), None, "own write");

        // Another program changes the file.
        let mut other = state.read_config().clone();
        other.services.push(ServiceConfig::new(
            "custom",
            "From elsewhere",
            "https://x.example",
        ));
        config::save(&path, &other).expect("save");
        assert_eq!(state.poll_external_change(), Some(path.clone()));
        assert_eq!(state.poll_external_change(), None, "reported once");

        // A half-written file is not reported and is looked at again later.
        std::fs::write(&path, "{ \"services\": [").expect("write");
        assert_eq!(state.poll_external_change(), None);
        config::save(&path, &other).expect("save");
        let _ = state.poll_external_change();
        // Same content as memory after we adopt it: touching the file is not a change.
        state.write_config(|c| *c = other.clone());
        assert_eq!(state.poll_external_change(), None);
    }
}
