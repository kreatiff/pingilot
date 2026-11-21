//! Portable config file: export, import preview and merge.
//!
//! A portable file holds services and settings, never sessions: cookies and
//! logins live in WebView2 profile folders, and a service's profile is derived
//! from its id, so an imported service starts with an empty profile on a
//! machine that never had it. Imports are untrusted input; see [`PortableConfig::validated`].
//! Docs: SPEC "Config portability".

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ServiceId;
use crate::config::{
    Config, Decision, ProfileRef, ServiceConfig, Settings, SettingsError, Workspace,
};

pub const FORMAT: &str = "pingilot-config";
pub const VERSION: u32 = 1;

const MAX_SERVICES: usize = 200;
const MAX_NAME_CHARS: usize = 100;
const MAX_USER_AGENT_CHARS: usize = 500;
/// Custom CSS or JS per service.
const MAX_CODE_BYTES: usize = 200_000;

/// Settings that follow the user to a new machine.
const GENERAL_KEYS: &[(&str, &str)] = &[
    ("close_to_tray", "Close to tray"),
    ("theme", "Theme"),
    ("sleep_enabled", "Sleep background services"),
    ("suspend_after_min", "Suspend after (minutes)"),
    ("hibernate_after_min", "Unload after (minutes)"),
    ("battery_saver", "Battery saver"),
    ("badge_style", "Badge style"),
    ("flash_taskbar", "Flash taskbar"),
    ("default_links", "Default link handling"),
    ("link_rules", "Link rules"),
    ("confirm_quit", "Confirm before quitting"),
    ("always_on_top", "Always on top"),
    (
        "window_title_follows_service",
        "Show service in window title",
    ),
];
/// Settings tied to one machine; only applied when the user asks.
const MACHINE_KEYS: &[(&str, &str)] = &[
    ("autostart", "Start with Windows"),
    ("start_minimized", "Start hidden at sign-in"),
    ("global_hotkey", "Global hotkey"),
    ("memory_cap_mb", "Memory limit (MB)"),
    ("show_in_taskbar", "Show in taskbar"),
    ("downloads", "Downloads"),
    ("hardware_acceleration", "Hardware acceleration"),
    ("media_keys", "Media keys"),
];
/// Never exported or imported: a runtime toggle and a local `op` path/account.
const EXCLUDED_KEYS: &[&str] = &["dnd", "onepassword"];
/// Service fields an import never changes. `permissions` (a file must not pre-grant camera,
/// microphone or location) and `profile` (a file must not attach a service to an existing signed-in
/// profile) stay as they are; new services get no permissions and their own profile.
const NOT_IMPORTED_KEYS: &[&str] = &["id", "permissions", "profile"];

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PortableError {
    #[error("this is not a Pingilot config file")]
    NotAConfig,
    #[error("this file is version {found}; this build reads up to version {supported}")]
    FutureVersion { found: u32, supported: u32 },
    #[error("the file lists {0} services; the limit is {MAX_SERVICES}")]
    TooManyServices(usize),
    #[error("the file lists the same service twice ({0})")]
    DuplicateId(ServiceId),
    #[error("service \"{name}\": {reason}")]
    InvalidService { name: String, reason: String },
    #[error("settings: {0}")]
    Settings(#[from] SettingsError),
    #[error("could not read the settings: {0}")]
    Json(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PortableConfig {
    pub format: String,
    pub version: u32,
    /// False when the exporter left out machine-specific settings; their
    /// values in `settings` are then defaults and must be ignored.
    pub machine_settings_included: bool,
    pub settings: Settings,
    /// Sidebar order.
    pub services: Vec<ServiceConfig>,
}

impl Default for PortableConfig {
    fn default() -> Self {
        Self {
            format: FORMAT.into(),
            version: VERSION,
            machine_settings_included: false,
            settings: Settings::default(),
            services: Vec::new(),
        }
    }
}

fn pick(value: &Value, key: &str) -> Value {
    value.get(key).cloned().unwrap_or(Value::Null)
}

fn to_object(settings: &Settings) -> Result<Value, PortableError> {
    serde_json::to_value(settings).map_err(|e| PortableError::Json(e.to_string()))
}

impl PortableConfig {
    /// Build the export. Services keep their ids and are in sidebar order.
    /// `dnd` and `onepassword` are reset; machine settings are reset unless
    /// `include_machine`.
    pub fn from_config(config: &Config, include_machine: bool) -> Result<Self, PortableError> {
        let mut services: Vec<ServiceConfig> = Vec::new();
        let mut seen = HashSet::new();
        let ordered_ids = config.workspaces.iter().flat_map(|w| w.service_ids.iter());
        for id in ordered_ids.chain(config.services.iter().map(|s| &s.id)) {
            if let Some(service) = config.services.iter().find(|s| s.id == *id)
                && seen.insert(*id)
            {
                services.push(service.clone());
            }
        }
        let defaults = to_object(&Settings::default())?;
        let mut object = to_object(&config.settings)?;
        let machine_keys = MACHINE_KEYS
            .iter()
            .map(|(k, _)| *k)
            .filter(|_| !include_machine);
        for key in EXCLUDED_KEYS.iter().copied().chain(machine_keys) {
            object[key] = pick(&defaults, key);
        }
        let settings: Settings =
            serde_json::from_value(object).map_err(|e| PortableError::Json(e.to_string()))?;
        Ok(Self {
            machine_settings_included: include_machine,
            settings,
            services,
            ..Self::default()
        })
    }

    /// Parse a portable file's text and validate it.
    pub fn parse(text: &str) -> Result<Self, PortableError> {
        let value: Value = serde_json::from_str(text).map_err(|_| PortableError::NotAConfig)?;
        if value.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return Err(PortableError::NotAConfig);
        }
        let file: Self =
            serde_json::from_value(value).map_err(|e| PortableError::Json(e.to_string()))?;
        file.validated()
    }

    /// Check an untrusted file. Normalises URLs, zoom, appearance and settings.
    pub fn validated(mut self) -> Result<Self, PortableError> {
        if self.format != FORMAT {
            return Err(PortableError::NotAConfig);
        }
        if self.version > VERSION {
            return Err(PortableError::FutureVersion {
                found: self.version,
                supported: VERSION,
            });
        }
        if self.services.len() > MAX_SERVICES {
            return Err(PortableError::TooManyServices(self.services.len()));
        }
        let mut seen = HashSet::new();
        for service in &mut self.services {
            validate_service(service, &mut seen)?;
        }
        self.settings = self.settings.validated()?;
        Ok(self)
    }
}

fn validate_service(
    service: &mut ServiceConfig,
    seen: &mut HashSet<ServiceId>,
) -> Result<(), PortableError> {
    let label = if service.name.trim().is_empty() {
        "(unnamed)".to_string()
    } else {
        service.name.clone()
    };
    let invalid = |reason: &str| PortableError::InvalidService {
        name: label.clone(),
        reason: reason.into(),
    };
    if service.id.is_nil() {
        return Err(invalid("it has no id"));
    }
    if !seen.insert(service.id) {
        return Err(PortableError::DuplicateId(service.id));
    }
    service.name = service.name.trim().to_string();
    if service.name.is_empty() || service.name.chars().count() > MAX_NAME_CHARS {
        return Err(invalid("the name is empty or too long"));
    }
    if service.recipe_id.trim().is_empty() {
        return Err(invalid("it has no recipe"));
    }
    let url =
        url::Url::parse(service.url.trim()).map_err(|e| invalid(&format!("invalid URL ({e})")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid("only http:// and https:// URLs are allowed"));
    }
    service.url = url.into();
    service.zoom = crate::zoom::clamp(service.zoom);
    service.appearance = service
        .appearance
        .clone()
        .validated()
        .map_err(|e| invalid(&e.to_string()))?;
    let too_big = |code: &Option<String>| code.as_ref().is_some_and(|c| c.len() > MAX_CODE_BYTES);
    if too_big(&service.custom_css) || too_big(&service.custom_js) {
        return Err(invalid("custom CSS or JS is too large"));
    }
    if service
        .user_agent
        .as_ref()
        .is_some_and(|ua| ua.chars().count() > MAX_USER_AGENT_CHARS)
    {
        return Err(invalid("the user agent is too long"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Preview
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    New,
    Changed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceChange {
    pub id: ServiceId,
    pub name: String,
    pub kind: ChangeKind,
    pub recipe: String,
    /// The address the service will open, so a lookalike is visible before import.
    pub url: String,
    /// Human labels of the fields that differ (empty for a new service).
    pub fields: Vec<String>,
    /// The imported service carries custom JavaScript or CSS.
    pub custom_code: bool,
    /// An existing service that would move to another site or recipe: its granted permissions
    /// and shared profile are reset instead of following it there.
    pub resets_trust: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettingChange {
    pub key: String,
    pub label: String,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub services: Vec<ServiceChange>,
    pub unchanged_services: usize,
    pub general: Vec<SettingChange>,
    pub machine: Vec<SettingChange>,
    pub machine_included: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSelection {
    pub service_ids: Vec<ServiceId>,
    pub general_settings: bool,
    pub machine_settings: bool,
}

fn field_label(key: &str) -> String {
    match key {
        "recipe_id" => "recipe",
        "team_id" => "team id",
        "user_agent" => "user agent",
        "custom_css" => "custom CSS",
        "custom_js" => "custom JavaScript",
        "autofill" => "1Password fill",
        other => return other.replace('_', " "),
    }
    .to_string()
}

fn show(value: &Value) -> String {
    match value {
        Value::Null | Value::Bool(false) => "off".into(),
        Value::Bool(true) => "on".into(),
        Value::String(s) => s.replace('_', " "),
        other => other.to_string(),
    }
}

fn setting_changes(list: &[(&str, &str)], current: &Value, incoming: &Value) -> Vec<SettingChange> {
    list.iter()
        .filter_map(|(key, label)| {
            let (from, to) = (pick(current, key), pick(incoming, key));
            (from != to).then(|| SettingChange {
                key: (*key).into(),
                label: (*label).into(),
                from: show(&from),
                to: show(&to),
            })
        })
        .collect()
}

fn service_value(service: &ServiceConfig) -> Value {
    serde_json::to_value(service).unwrap_or(Value::Null)
}

/// Scheme, host and port of an address, so a change of site can be told from a change of path.
fn origin_of(url: &str) -> Option<String> {
    Some(url::Url::parse(url).ok()?.origin().ascii_serialization())
}

/// The import would point `existing` at another site or recipe.
fn moves_site(existing: &ServiceConfig, incoming: &ServiceConfig) -> bool {
    existing.recipe_id != incoming.recipe_id || origin_of(&existing.url) != origin_of(&incoming.url)
}

fn has_code(code: &Option<String>) -> bool {
    code.as_ref().is_some_and(|c| !c.trim().is_empty())
}

/// What importing `file` into `current` would change.
pub fn preview(current: &Config, file: &PortableConfig) -> Result<ImportPreview, PortableError> {
    let mut services = Vec::new();
    let mut unchanged = 0;
    for incoming in &file.services {
        let carries_code = has_code(&incoming.custom_js) || has_code(&incoming.custom_css);
        let Some(existing) = current.services.iter().find(|s| s.id == incoming.id) else {
            services.push(ServiceChange {
                id: incoming.id,
                name: incoming.name.clone(),
                kind: ChangeKind::New,
                recipe: incoming.recipe_id.clone(),
                url: incoming.url.clone(),
                fields: Vec::new(),
                custom_code: carries_code,
                resets_trust: false,
            });
            continue;
        };
        let (old, new) = (service_value(existing), service_value(incoming));
        let differing: Vec<&String> = new
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, value)| {
                !NOT_IMPORTED_KEYS.contains(&key.as_str()) && old.get(key.as_str()) != Some(value)
            })
            .map(|(key, _)| key)
            .collect();
        if differing.is_empty() {
            unchanged += 1;
            continue;
        }
        let code_changed = differing
            .iter()
            .any(|k| *k == "custom_js" || *k == "custom_css");
        services.push(ServiceChange {
            id: incoming.id,
            name: incoming.name.clone(),
            kind: ChangeKind::Changed,
            recipe: incoming.recipe_id.clone(),
            url: incoming.url.clone(),
            fields: differing.iter().map(|k| field_label(k)).collect(),
            custom_code: carries_code && code_changed,
            resets_trust: moves_site(existing, incoming),
        });
    }
    let (now, then) = (to_object(&current.settings)?, to_object(&file.settings)?);
    Ok(ImportPreview {
        services,
        unchanged_services: unchanged,
        general: setting_changes(GENERAL_KEYS, &now, &then),
        machine: if file.machine_settings_included {
            setting_changes(MACHINE_KEYS, &now, &then)
        } else {
            Vec::new()
        },
        machine_included: file.machine_settings_included,
    })
}

// ---------------------------------------------------------------------------
// Apply
// ---------------------------------------------------------------------------

/// Settings after applying the chosen groups of `file` onto `current`.
/// `dnd` and `onepassword` always stay as they are.
pub fn merge_settings(
    current: &Settings,
    file: &PortableConfig,
    selection: &ImportSelection,
) -> Result<Settings, PortableError> {
    let incoming = to_object(&file.settings)?;
    let mut object = to_object(current)?;
    let machine = selection.machine_settings && file.machine_settings_included;
    let groups = [
        (selection.general_settings, GENERAL_KEYS),
        (machine, MACHINE_KEYS),
    ];
    for (wanted, list) in groups {
        if wanted {
            for (key, _) in list {
                object[*key] = pick(&incoming, key);
            }
        }
    }
    serde_json::from_value(object).map_err(|e| PortableError::Json(e.to_string()))
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AppliedServices {
    pub added: Vec<ServiceId>,
    pub updated: Vec<ServiceId>,
}

/// Add or update the selected services. Existing services (same id) are
/// replaced in place; new ones go to the end of the first workspace. Nothing
/// is ever removed.
pub fn apply_services(
    config: &mut Config,
    file: &PortableConfig,
    selected: &[ServiceId],
) -> AppliedServices {
    let mut applied = AppliedServices::default();
    for incoming in file.services.iter().filter(|s| selected.contains(&s.id)) {
        if let Some(existing) = config.services.iter_mut().find(|s| s.id == incoming.id) {
            let mut replacement = incoming.clone();
            replacement.permissions = existing.permissions.clone();
            replacement.profile = existing.profile.clone();
            if moves_site(existing, incoming) {
                // Grants and a shared sign-in profile belong to the old site: do not let a file
                // carry them to a different one.
                replacement
                    .permissions
                    .retain(|_, decision| *decision == Decision::Deny);
                replacement.profile = ProfileRef::Own;
            }
            *existing = replacement;
            applied.updated.push(incoming.id);
        } else {
            let mut service = incoming.clone();
            service.profile = ProfileRef::Own;
            service
                .permissions
                .retain(|_, decision| *decision == Decision::Deny);
            config.services.push(service);
            match config.workspaces.first_mut() {
                Some(workspace) => workspace.service_ids.push(incoming.id),
                None => {
                    let mut workspace = Workspace::new("Home");
                    workspace.service_ids.push(incoming.id);
                    config.workspaces.push(workspace);
                }
            }
            applied.added.push(incoming.id);
        }
    }
    applied
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::config::{BadgeStyle, Theme};

    fn service(name: &str, url: &str) -> ServiceConfig {
        ServiceConfig::new("custom", name, url)
    }

    fn config_with(services: Vec<ServiceConfig>) -> Config {
        let mut config = Config::default();
        let mut ws = Workspace::new("Home");
        ws.service_ids = services.iter().map(|s| s.id).collect();
        config.workspaces.push(ws);
        config.services = services;
        config
    }

    #[test]
    fn every_setting_is_classified() {
        let value = to_object(&Settings::default()).unwrap();
        for key in value.as_object().unwrap().keys() {
            let known = GENERAL_KEYS.iter().any(|(k, _)| k == key)
                || MACHINE_KEYS.iter().any(|(k, _)| k == key)
                || EXCLUDED_KEYS.contains(&key.as_str());
            assert!(
                known,
                "setting `{key}` must be general, machine-specific or excluded"
            );
        }
    }

    #[test]
    fn export_resets_excluded_and_optionally_machine_settings() {
        let mut config = config_with(vec![service("A", "https://a.example")]);
        config.settings.dnd.enabled = true;
        config.settings.onepassword.enabled = true;
        config.settings.onepassword.account_id = Some("acct".into());
        config.settings.autostart = true;
        config.settings.global_hotkey = Some("Ctrl+Alt+K".into());
        config.settings.theme = Theme::Dark;

        let without = PortableConfig::from_config(&config, false).unwrap();
        assert!(!without.settings.dnd.enabled && !without.settings.onepassword.enabled);
        assert!(without.settings.onepassword.account_id.is_none());
        assert!(!without.settings.autostart);
        assert_eq!(
            without.settings.global_hotkey,
            Settings::default().global_hotkey
        );
        assert_eq!(without.settings.theme, Theme::Dark);
        assert!(!without.machine_settings_included);

        let with = PortableConfig::from_config(&config, true).unwrap();
        assert!(with.settings.autostart);
        assert_eq!(with.settings.global_hotkey.as_deref(), Some("Ctrl+Alt+K"));
        assert!(with.machine_settings_included);
        assert!(!with.settings.dnd.enabled);
    }

    #[test]
    fn export_follows_sidebar_order_and_round_trips() {
        let (a, b) = (
            service("A", "https://a.example"),
            service("B", "https://b.example"),
        );
        let mut config = config_with(vec![a.clone(), b.clone()]);
        config.workspaces[0].service_ids = vec![b.id, a.id];
        let file = PortableConfig::from_config(&config, true).unwrap();
        let names: Vec<&str> = file.services.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["B", "A"]);
        let text = serde_json::to_string(&file).unwrap();
        assert_eq!(PortableConfig::parse(&text).unwrap().services.len(), 2);
    }

    #[test]
    fn parse_rejects_foreign_future_and_bad_files() {
        assert_eq!(
            PortableConfig::parse("not json"),
            Err(PortableError::NotAConfig)
        );
        assert_eq!(
            PortableConfig::parse("{\"services\":[]}"),
            Err(PortableError::NotAConfig)
        );
        let future = PortableConfig {
            version: VERSION + 1,
            ..PortableConfig::default()
        };
        assert!(matches!(
            future.validated(),
            Err(PortableError::FutureVersion { .. })
        ));

        let bad = |f: &dyn Fn(&mut ServiceConfig)| {
            let mut s = service("X", "https://x.example");
            f(&mut s);
            PortableConfig {
                services: vec![s],
                ..PortableConfig::default()
            }
            .validated()
        };
        assert!(bad(&|s| s.url = "javascript:alert(1)".into()).is_err());
        assert!(bad(&|s| s.url = "file:///c:/x".into()).is_err());
        assert!(bad(&|s| s.name = "  ".into()).is_err());
        assert!(bad(&|s| s.custom_js = Some("x".repeat(MAX_CODE_BYTES + 1))).is_err());
        assert!(bad(&|s| s.id = ServiceId::nil()).is_err());
        assert!(bad(&|s| s.appearance.background = Some("red; x".into())).is_err());
        let ok = bad(&|s| s.zoom = 99.0).unwrap();
        assert_eq!(ok.services[0].zoom, crate::zoom::clamp(99.0));

        let dup = service("D", "https://d.example");
        let twice = PortableConfig {
            services: vec![dup.clone(), dup],
            ..PortableConfig::default()
        };
        assert!(matches!(
            twice.validated(),
            Err(PortableError::DuplicateId(_))
        ));

        let bad_settings = PortableConfig {
            settings: Settings {
                suspend_after_min: 0,
                ..Settings::default()
            },
            ..PortableConfig::default()
        };
        assert!(matches!(
            bad_settings.validated(),
            Err(PortableError::Settings(_))
        ));
    }

    #[test]
    fn preview_lists_new_changed_unchanged_and_setting_diffs() {
        let keep = service("Keep", "https://keep.example");
        let edit = service("Edit", "https://edit.example");
        let current = config_with(vec![keep.clone(), edit.clone()]);

        let mut changed = edit.clone();
        changed.url = "https://edit2.example".into();
        changed.custom_js = Some("console.log(1)".into());
        let added = service("Added", "https://added.example");
        let mut file = PortableConfig {
            machine_settings_included: true,
            services: vec![keep, changed, added.clone()],
            ..PortableConfig::default()
        };
        file.settings.theme = Theme::Dark;
        file.settings.badge_style = BadgeStyle::Dot;
        file.settings.autostart = true;

        let preview = preview(&current, &file).unwrap();
        assert_eq!(preview.unchanged_services, 1);
        assert_eq!(preview.services.len(), 2);
        let edit_row = &preview.services[0];
        assert_eq!(edit_row.kind, ChangeKind::Changed);
        let mut fields = edit_row.fields.clone();
        fields.sort();
        assert_eq!(fields, ["custom JavaScript", "url"]);
        assert!(edit_row.custom_code);
        assert_eq!(preview.services[1].id, added.id);
        assert_eq!(preview.services[1].kind, ChangeKind::New);

        let general: Vec<&str> = preview.general.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(general, ["theme", "badge_style"]);
        assert_eq!(preview.general[0].from, "system");
        assert_eq!(preview.general[0].to, "dark");
        assert_eq!(preview.machine.len(), 1);
        assert_eq!(preview.machine[0].label, "Start with Windows");
        assert_eq!(preview.machine[0].from, "off");
        assert_eq!(preview.machine[0].to, "on");
    }

    #[test]
    fn preview_hides_machine_changes_when_not_included() {
        let current = Config::default();
        let mut file = PortableConfig::default();
        file.settings.autostart = true;
        assert!(preview(&current, &file).unwrap().machine.is_empty());
    }

    #[test]
    fn merge_applies_only_chosen_groups_and_never_excluded_keys() {
        let mut current = Settings::default();
        current.dnd.enabled = true;
        current.onepassword.enabled = true;
        let mut file = PortableConfig {
            machine_settings_included: true,
            ..PortableConfig::default()
        };
        file.settings.theme = Theme::Light;
        file.settings.autostart = true;
        file.settings.dnd.enabled = false;
        file.settings.onepassword.enabled = false;

        let sel = |general, machine| ImportSelection {
            service_ids: vec![],
            general_settings: general,
            machine_settings: machine,
        };
        let none = merge_settings(&current, &file, &sel(false, false)).unwrap();
        assert_eq!(none, current);
        let general = merge_settings(&current, &file, &sel(true, false)).unwrap();
        assert_eq!(general.theme, Theme::Light);
        assert!(!general.autostart);
        let both = merge_settings(&current, &file, &sel(true, true)).unwrap();
        assert!(both.autostart);
        assert!(both.dnd.enabled && both.onepassword.enabled);

        file.machine_settings_included = false;
        let ignored = merge_settings(&current, &file, &sel(true, true)).unwrap();
        assert!(!ignored.autostart);
    }

    #[test]
    fn apply_adds_updates_and_respects_selection() {
        let existing = service("Old", "https://old.example");
        let mut config = config_with(vec![existing.clone()]);
        let mut renamed = existing.clone();
        renamed.name = "New name".into();
        let added = service("Added", "https://added.example");
        let skipped = service("Skipped", "https://skipped.example");
        let file = PortableConfig {
            services: vec![renamed, added.clone(), skipped.clone()],
            ..PortableConfig::default()
        };
        let applied = apply_services(&mut config, &file, &[existing.id, added.id]);
        assert_eq!(applied.updated, [existing.id]);
        assert_eq!(applied.added, [added.id]);
        assert_eq!(config.services.len(), 2);
        assert_eq!(config.services[0].name, "New name");
        assert_eq!(config.workspaces[0].service_ids, [existing.id, added.id]);
        assert!(config.services.iter().all(|s| s.id != skipped.id));
    }

    #[test]
    fn apply_creates_a_workspace_when_there_is_none() {
        let mut config = Config::default();
        let added = service("A", "https://a.example");
        let file = PortableConfig {
            services: vec![added.clone()],
            ..PortableConfig::default()
        };
        apply_services(&mut config, &file, &[added.id]);
        assert_eq!(config.workspaces.len(), 1);
        assert_eq!(config.workspaces[0].service_ids, [added.id]);
    }

    #[test]
    fn a_file_cannot_grant_permissions_or_pick_an_existing_profile() {
        use crate::config::PermissionKind;

        // An existing service keeps its own grants and profile when a file updates it.
        let mut existing = service("Meet", "https://meet.example");
        existing
            .permissions
            .insert(PermissionKind::Camera, Decision::Allow);
        existing.profile = ProfileRef::Shared("work".into());
        let mut config = config_with(vec![existing.clone()]);

        let mut update = existing.clone();
        update.name = "Meet 2".into();
        update.permissions.clear();
        update.profile = ProfileRef::Own;
        // A new service from the file tries to pre-grant things and join a signed-in profile.
        let mut fresh = service("Fresh", "https://fresh.example");
        fresh
            .permissions
            .insert(PermissionKind::Microphone, Decision::Allow);
        fresh
            .permissions
            .insert(PermissionKind::Geolocation, Decision::Deny);
        fresh.profile = ProfileRef::Shared("work".into());
        let file = PortableConfig {
            services: vec![update, fresh.clone()],
            ..PortableConfig::default()
        };

        let shown = preview(&config, &file).unwrap();
        let changed = shown
            .services
            .iter()
            .find(|c| c.kind == ChangeKind::Changed)
            .unwrap();
        assert_eq!(
            changed.fields,
            ["name"],
            "permissions and profile are not part of the diff"
        );
        assert_eq!(changed.url, "https://meet.example");

        apply_services(&mut config, &file, &[existing.id, fresh.id]);
        let kept = config
            .services
            .iter()
            .find(|s| s.id == existing.id)
            .unwrap();
        assert_eq!(kept.name, "Meet 2");
        assert_eq!(
            kept.permissions.get(&PermissionKind::Camera),
            Some(&Decision::Allow)
        );
        assert_eq!(kept.profile, ProfileRef::Shared("work".into()));
        let added = config.services.iter().find(|s| s.id == fresh.id).unwrap();
        assert_eq!(added.profile, ProfileRef::Own);
        assert_eq!(added.permissions.len(), 1);
        assert_eq!(
            added.permissions.get(&PermissionKind::Geolocation),
            Some(&Decision::Deny)
        );
    }

    #[test]
    fn moving_an_existing_service_to_another_site_resets_its_grants_and_profile() {
        use crate::config::PermissionKind;

        let mut existing = service("Meet", "https://meet.example/room");
        existing
            .permissions
            .insert(PermissionKind::Camera, Decision::Allow);
        existing
            .permissions
            .insert(PermissionKind::Geolocation, Decision::Deny);
        existing.profile = ProfileRef::Shared("work".into());

        // Same site, different path: grants and profile stay.
        let mut same_site = existing.clone();
        same_site.url = "https://meet.example/other".into();
        let mut config = config_with(vec![existing.clone()]);
        let file = PortableConfig {
            services: vec![same_site],
            ..PortableConfig::default()
        };
        assert!(!preview(&config, &file).unwrap().services[0].resets_trust);
        apply_services(&mut config, &file, &[existing.id]);
        assert_eq!(config.services[0].permissions.len(), 2);
        assert_eq!(
            config.services[0].profile,
            ProfileRef::Shared("work".into())
        );

        // Another host, another port, another scheme or another recipe: reset.
        for moved_url in [
            "https://evil.example/",
            "https://meet.example:8443/",
            "http://meet.example/",
        ] {
            let mut config = config_with(vec![existing.clone()]);
            let mut moved = existing.clone();
            moved.url = moved_url.into();
            let file = PortableConfig {
                services: vec![moved],
                ..PortableConfig::default()
            };
            assert!(
                preview(&config, &file).unwrap().services[0].resets_trust,
                "{moved_url}"
            );
            apply_services(&mut config, &file, &[existing.id]);
            let got = &config.services[0];
            assert_eq!(got.url, moved_url);
            assert_eq!(got.profile, ProfileRef::Own, "{moved_url}");
            assert_eq!(
                got.permissions.get(&PermissionKind::Camera),
                None,
                "{moved_url}"
            );
            assert_eq!(
                got.permissions.get(&PermissionKind::Geolocation),
                Some(&Decision::Deny)
            );
        }
        let mut config = config_with(vec![existing.clone()]);
        let mut other_recipe = existing.clone();
        other_recipe.recipe_id = "slack".into();
        let file = PortableConfig {
            services: vec![other_recipe],
            ..PortableConfig::default()
        };
        apply_services(&mut config, &file, &[existing.id]);
        assert_eq!(config.services[0].profile, ProfileRef::Own);
    }
}
