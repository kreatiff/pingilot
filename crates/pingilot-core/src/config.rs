//! Persisted configuration (`config.json`) and its load/save rules.
//!
//! SPEC: "Data model and storage". Runtime state (unread counts, lifecycle,
//! titles) is never persisted here.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::ServiceId;
use crate::appearance::Appearance;

/// Current schema version. Bump it and add a migration for every schema change.
pub const SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub schema_version: u32,
    pub settings: Settings,
    /// Order = sidebar order.
    pub workspaces: Vec<Workspace>,
    pub services: Vec<ServiceConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            settings: Settings::default(),
            workspaces: Vec::new(),
            services: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub id: Uuid,
    pub name: String,
    /// A single emoji, or `None` for the first-letter fallback. Added in schema v2.
    pub icon: Option<String>,
    /// PNG/JPEG/WebP data URL shown instead of `icon` (a rasterised brand logo or
    /// picture). Added with schema v2.
    pub image: Option<String>,
    /// Chip background as `#rrggbb`. Added with schema v2.
    pub color: Option<String>,
    pub service_ids: Vec<ServiceId>,
    /// SPEC "Startup": the service to show when this workspace is shown,
    /// provided it's still in `service_ids` and enabled. Added in M1; not in
    /// the original spec table (see `docs/plans/M1.md`).
    pub last_active_service_id: Option<ServiceId>,
}

impl Workspace {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::now_v7(),
            name: name.into(),
            icon: None,
            image: None,
            color: None,
            service_ids: Vec::new(),
            last_active_service_id: None,
        }
    }

    /// Record `id` as the one to show next time, pushing it into
    /// `service_ids` first if it isn't there yet.
    pub fn touch_active(&mut self, id: ServiceId) {
        if !self.service_ids.contains(&id) {
            self.service_ids.push(id);
        }
        self.last_active_service_id = Some(id);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServiceConfig {
    pub id: ServiceId,
    /// Recipe id such as "whatsapp", or "custom" for a bare URL.
    pub recipe_id: String,
    pub name: String,
    /// Final URL, with `{teamId}` already substituted.
    pub url: String,
    pub team_id: Option<String>,
    pub enabled: bool,
    pub profile: ProfileRef,
    pub notifications: NotificationPrefs,
    pub badges: BadgePrefs,
    pub resources: ResourcePolicy,
    pub user_agent: Option<String>,
    pub custom_css: Option<String>,
    pub custom_js: Option<String>,
    /// 1.0 = 100%.
    pub zoom: f64,
    pub permissions: BTreeMap<PermissionKind, Decision>,
    pub links: LinkHandling,
    /// 1Password fill bar and Ctrl+\.
    pub autofill: bool,
    /// Custom rail icon and box background.
    pub appearance: Appearance,
}

impl Default for ServiceConfig {
    fn default() -> Self {
        Self {
            id: Uuid::nil(),
            recipe_id: "custom".into(),
            name: String::new(),
            url: String::new(),
            team_id: None,
            enabled: true,
            profile: ProfileRef::Own,
            notifications: NotificationPrefs::default(),
            badges: BadgePrefs::default(),
            resources: ResourcePolicy::Default,
            user_agent: None,
            custom_css: None,
            custom_js: None,
            zoom: 1.0,
            permissions: BTreeMap::new(),
            links: LinkHandling::Default,
            autofill: true,
            appearance: Appearance::default(),
        }
    }
}

impl ServiceConfig {
    pub fn new(
        recipe_id: impl Into<String>,
        name: impl Into<String>,
        url: impl Into<String>,
    ) -> Self {
        Self {
            id: Uuid::now_v7(),
            recipe_id: recipe_id.into(),
            name: name.into(),
            url: url.into(),
            ..Self::default()
        }
    }

    /// The WebView2 profile name for this service (SPEC: "Isolation").
    pub fn profile_name(&self) -> String {
        match &self.profile {
            ProfileRef::Own => format!("svc-{}", self.id),
            ProfileRef::Shared(name) => format!("shared-{}", sanitize_profile_part(name)),
        }
    }
}

/// WebView2 profile names allow a limited character set and at most 64 characters.
fn sanitize_profile_part(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    // "shared-" is 7 characters, leaving 57 for the name.
    cleaned.chars().take(57).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileRef {
    #[default]
    Own,
    Shared(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationPrefs {
    pub enabled: bool,
    pub sound: bool,
    /// Off = privacy mode: title is the service name, body "New message".
    pub show_content: bool,
}

impl Default for NotificationPrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            sound: true,
            show_content: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BadgePrefs {
    pub direct: bool,
    pub indirect: bool,
    pub include_in_total: bool,
}

impl Default for BadgePrefs {
    fn default() -> Self {
        Self {
            direct: true,
            indirect: true,
            include_in_total: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourcePolicy {
    #[default]
    Default,
    KeepAlive,
    Custom {
        suspend_min: u32,
        hibernate_min: u32,
    },
}

/// Longest suspend delay (minutes) a user may set, globally or per service.
pub const MAX_SUSPEND_MIN: u32 = 24 * 60;
/// Longest unload delay (minutes) a user may set, globally or per service.
pub const MAX_HIBERNATE_MIN: u32 = 7 * 24 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ResourcePolicyError {
    #[error("the suspend delay must be between 1 minute and 24 hours")]
    SuspendRange,
    #[error("the unload delay must be at least the suspend delay and at most 7 days")]
    HibernateRange,
}

impl ResourcePolicy {
    /// Range-check a policy sent by the UI. `Default` and `KeepAlive` always pass.
    pub fn validated(self) -> Result<Self, ResourcePolicyError> {
        if let Self::Custom {
            suspend_min,
            hibernate_min,
        } = self
        {
            if !(1..=MAX_SUSPEND_MIN).contains(&suspend_min) {
                return Err(ResourcePolicyError::SuspendRange);
            }
            if hibernate_min < suspend_min || hibernate_min > MAX_HIBERNATE_MIN {
                return Err(ResourcePolicyError::HibernateRange);
            }
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionKind {
    Notifications,
    Camera,
    Microphone,
    Geolocation,
    ClipboardRead,
    OtherSensors,
    Autoplay,
    MultipleAutomaticDownloads,
    FileReadWrite,
    LocalFonts,
    Midi,
    WindowManagement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Allow,
    Deny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkHandling {
    #[default]
    Default,
    AlwaysInternal,
    AlwaysExternal,
    /// Never open an in-app pop-up window (sign-in popups excepted); links to
    /// other sites still go to the system browser.
    BlockPopups,
}

/// "Open links matching this pattern in this service."
/// See `navigation::validate_link_pattern` for the pattern syntax.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRule {
    pub pattern: String,
    pub service_id: ServiceId,
}

pub const MAX_LINK_RULES: usize = 100;

/// Where downloads go and what happens when they finish.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Downloads {
    /// `None` = ask every time (the WebView2 default).
    pub dir: Option<PathBuf>,
    pub open_folder_on_finish: bool,
    pub open_file_on_finish: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub start_minimized: bool,
    pub close_to_tray: bool,
    pub autostart: bool,
    pub theme: Theme,
    pub dnd: Dnd,
    /// `false` stops the idle suspend and unload timers for every service that uses the
    /// default policy. A service's own `Custom` policy still applies. Battery saver is separate.
    pub sleep_enabled: bool,
    pub suspend_after_min: u32,
    pub hibernate_after_min: u32,
    pub battery_saver: BatterySaver,
    /// Optional cap on total WebView2 memory, in MB. `None` = off.
    pub memory_cap_mb: Option<u32>,
    pub global_hotkey: Option<String>,
    pub badge_style: BadgeStyle,
    pub flash_taskbar: bool,
    pub onepassword: OnePassword,
    /// Used when a service's own `links` is `Default`.
    pub default_links: LinkHandling,
    /// First matching rule wins.
    pub link_rules: Vec<LinkRule>,
    /// Ask before quitting with Ctrl+Q.
    pub confirm_quit: bool,
    pub always_on_top: bool,
    /// `false` = tray only (no taskbar button).
    pub show_in_taskbar: bool,
    /// Append the active service's name to the window title.
    pub window_title_follows_service: bool,
    pub downloads: Downloads,
    /// `false` passes `--disable-gpu`. Read once at launch (needs a restart).
    pub hardware_acceleration: bool,
    /// `false` stops sites from taking over the keyboard media keys. Read at launch.
    pub media_keys: bool,
}

impl Settings {
    /// Browser arguments for the shared WebView2 environment. Setting any argument replaces
    /// wry's defaults, so they are repeated here: the three disabled features wry always sets,
    /// and autoplay, which Tauri enables by default.
    pub fn browser_arguments(&self) -> String {
        let mut disabled = String::from("msWebOOUI,msPdfOOUI,msSmartScreenProtection");
        if !self.media_keys {
            disabled.push_str(",HardwareMediaKeyHandling");
        }
        let mut args =
            format!("--disable-features={disabled} --autoplay-policy=no-user-gesture-required");
        if !self.hardware_acceleration {
            args.push_str(" --disable-gpu");
        }
        args
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_minimized: false,
            close_to_tray: true,
            autostart: false,
            theme: Theme::System,
            dnd: Dnd::default(),
            sleep_enabled: true,
            suspend_after_min: 5,
            hibernate_after_min: 60,
            battery_saver: BatterySaver::Off,
            memory_cap_mb: None,
            global_hotkey: Some("Ctrl+Alt+Space".into()),
            badge_style: BadgeStyle::Count,
            flash_taskbar: true,
            onepassword: OnePassword::default(),
            default_links: LinkHandling::Default,
            link_rules: Vec::new(),
            confirm_quit: false,
            always_on_top: false,
            show_in_taskbar: true,
            window_title_follows_service: false,
            downloads: Downloads::default(),
            hardware_acceleration: true,
            media_keys: true,
        }
    }
}

/// A download folder must be an absolute path on a local drive (`C:\...`),
/// with no `..` and no UNC share. Pure string check so it also runs on Linux CI.
pub fn download_dir_acceptable(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    drive
        && path.len() <= 260
        && !path.contains('\0')
        && !path.split(['\\', '/']).any(|part| part == "..")
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    #[error("link rule `{pattern}`: {reason}")]
    LinkRule { pattern: String, reason: String },
    #[error("at most {MAX_LINK_RULES} link rules are allowed")]
    TooManyLinkRules,
    #[error(r"the download folder must be a local absolute path such as C:\Users\you\Downloads")]
    DownloadDir,
    #[error("the suspend delay must be between 1 minute and 24 hours")]
    SuspendRange,
    #[error("the hibernate delay must be at least the suspend delay and at most 7 days")]
    HibernateRange,
    #[error("the memory cap must be between 256 MB and 65536 MB")]
    MemoryCapRange,
    #[error("global hotkey: {0}")]
    Hotkey(String),
    #[error(r"the 1Password CLI path must be a local op.exe, for example C:\Program Files\1Password CLI\op.exe")]
    OnePasswordPath,
}

impl Settings {
    /// Range-check what the Settings dialog sent and normalise the hotkey
    /// (empty means off; anything else must parse as a safe accelerator).
    pub fn validated(mut self) -> Result<Self, SettingsError> {
        if !(1..=24 * 60).contains(&self.suspend_after_min) {
            return Err(SettingsError::SuspendRange);
        }
        if self.hibernate_after_min < self.suspend_after_min
            || self.hibernate_after_min > 7 * 24 * 60
        {
            return Err(SettingsError::HibernateRange);
        }
        if self
            .memory_cap_mb
            .is_some_and(|mb| !(256..=65_536).contains(&mb))
        {
            return Err(SettingsError::MemoryCapRange);
        }
        if let Some(path) = &self.onepassword.op_path
            && !crate::credentials::op_path_acceptable(&path.to_string_lossy())
        {
            return Err(SettingsError::OnePasswordPath);
        }
        if self.link_rules.len() > MAX_LINK_RULES {
            return Err(SettingsError::TooManyLinkRules);
        }
        for rule in &mut self.link_rules {
            rule.pattern = rule.pattern.trim().to_string();
            crate::navigation::validate_link_pattern(&rule.pattern).map_err(|reason| {
                SettingsError::LinkRule {
                    pattern: rule.pattern.clone(),
                    reason,
                }
            })?;
        }
        if let Some(dir) = &self.downloads.dir
            && !download_dir_acceptable(&dir.to_string_lossy())
        {
            return Err(SettingsError::DownloadDir);
        }
        self.global_hotkey = match self.global_hotkey.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(text) => Some(
                crate::shortcuts::parse_accelerator(text)
                    .map_err(|e| SettingsError::Hotkey(e.to_string()))?
                    .to_string(),
            ),
        };
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Dnd {
    pub enabled: bool,
    pub schedule: Option<DndSchedule>,
    pub hide_badges: bool,
}

/// Daily window in minutes after local midnight. `start > end` wraps past midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DndSchedule {
    pub start_minute: u16,
    pub end_minute: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatterySaver {
    #[default]
    Off,
    On,
    OnBattery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BadgeStyle {
    #[default]
    Count,
    Dot,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OnePassword {
    pub enabled: bool,
    pub op_path: Option<PathBuf>,
    pub account_id: Option<String>,
    pub submit_after_fill: bool,
}

// ---------------------------------------------------------------------------
// Load and save
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("config I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("config is not valid JSON for this schema: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("config schema version {found} is newer than this build supports ({supported})")]
    FutureVersion { found: u32, supported: u32 },
}

/// Where a loaded config came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadSource {
    /// `config.json` parsed fine.
    Primary,
    /// `config.json` was broken; `config.json.bak` was used.
    Backup,
    /// No config existed. A first run.
    Fresh,
    /// Both files were broken. The broken primary was renamed to this path
    /// and an empty config was started. The UI must tell the user.
    Recovered { broken_file: PathBuf },
}

#[derive(Debug)]
pub struct Loaded {
    pub config: Config,
    pub source: LoadSource,
}

pub fn backup_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".bak");
    path.with_file_name(name)
}

/// Load the config, falling back to the backup, then to a fresh config (SPEC: "Write rules").
pub fn load(path: &Path) -> Result<Loaded, ConfigError> {
    if !path.exists() {
        return Ok(Loaded {
            config: Config::default(),
            source: LoadSource::Fresh,
        });
    }
    match read_and_migrate(path) {
        Ok(config) => {
            return Ok(Loaded {
                config,
                source: LoadSource::Primary,
            });
        }
        // A newer schema is not corruption: refuse instead of overwriting the user's data.
        Err(e @ ConfigError::FutureVersion { .. }) => return Err(e),
        Err(_) => {}
    }
    let bak = backup_path(path);
    if bak.exists()
        && let Ok(config) = read_and_migrate(&bak)
    {
        return Ok(Loaded {
            config,
            source: LoadSource::Backup,
        });
    }
    let broken_file = broken_path(path);
    fs::rename(path, &broken_file)?;
    Ok(Loaded {
        config: Config::default(),
        source: LoadSource::Recovered { broken_file },
    })
}

fn broken_path(path: &Path) -> PathBuf {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    path.with_file_name(format!("config.broken-{secs}.json"))
}

/// Read and migrate a config file without touching it (no backup fallback, no
/// renaming). For reading a file that is not ours to repair.
pub fn read_file(path: &Path) -> Result<Config, ConfigError> {
    read_and_migrate(path)
}

fn read_and_migrate(path: &Path) -> Result<Config, ConfigError> {
    let text = fs::read_to_string(path)?;
    let value: Value = serde_json::from_str(&text)?;
    migrate(value)
}

/// Bring any older schema up to [`SCHEMA_VERSION`].
pub fn migrate(mut value: Value) -> Result<Config, ConfigError> {
    let found = value
        .get("schema_version")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(1);
    if found > SCHEMA_VERSION {
        return Err(ConfigError::FutureVersion {
            found,
            supported: SCHEMA_VERSION,
        });
    }
    if found < 2 {
        value = migrate_v1_to_v2(value);
    }
    if let Some(obj) = value.as_object_mut() {
        obj.insert("schema_version".into(), Value::from(SCHEMA_VERSION));
    }
    Ok(serde_json::from_value(value)?)
}

/// v1 -> v2: workspaces gain `icon`, `image` and `color` (null).
fn migrate_v1_to_v2(mut value: Value) -> Value {
    if let Some(list) = value.get_mut("workspaces").and_then(Value::as_array_mut) {
        for ws in list {
            if let Some(obj) = ws.as_object_mut() {
                obj.entry("icon").or_insert(Value::Null);
                obj.entry("image").or_insert(Value::Null);
                obj.entry("color").or_insert(Value::Null);
            }
        }
    }
    value
}

/// Save atomically: copy the current file to `.bak`, write a temp file, flush, rename over.
/// Callers debounce saves by 500 ms.
pub fn save(path: &Path, config: &Config) -> Result<(), ConfigError> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_vec_pretty(config)?;
    if path.exists() {
        fs::copy(path, backup_path(path))?;
    }
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&json)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn sample() -> Config {
        let mut config = Config::default();
        let mut slack = ServiceConfig::new("slack", "Slack", "https://acme.slack.com");
        slack
            .permissions
            .insert(PermissionKind::Microphone, Decision::Allow);
        let mut ws = Workspace::new("Work");
        ws.service_ids.push(slack.id);
        config.services.push(slack);
        config.workspaces.push(ws);
        config
    }

    #[test]
    fn browser_arguments_keep_wry_defaults_and_add_toggles() {
        let mut s = Settings::default();
        let base = s.browser_arguments();
        assert!(base.contains("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection "));
        assert!(base.contains("--autoplay-policy=no-user-gesture-required"));
        assert!(!base.contains("--disable-gpu") && !base.contains("HardwareMediaKeyHandling"));

        s.hardware_acceleration = false;
        s.media_keys = false;
        let off = s.browser_arguments();
        assert!(off.ends_with(" --disable-gpu"));
        // One --disable-features flag only: a second one would override the first.
        assert_eq!(off.matches("--disable-features").count(), 1);
        assert!(off.contains(",HardwareMediaKeyHandling "));
    }

    #[test]
    fn old_configs_get_the_new_settings_defaults() {
        let config = migrate(serde_json::json!({ "settings": { "theme": "dark" } })).unwrap();
        let s = &config.settings;
        assert_eq!(s.default_links, LinkHandling::Default);
        assert!(s.link_rules.is_empty() && !s.confirm_quit && !s.always_on_top);
        assert!(s.show_in_taskbar && !s.window_title_follows_service);
        assert_eq!(s.downloads, Downloads::default());
    }

    #[test]
    fn link_rules_and_download_dir_are_validated() {
        let rule = |pattern: &str| LinkRule {
            pattern: pattern.into(),
            service_id: Uuid::from_u128(7),
        };
        let with_rules = |rules: Vec<LinkRule>| Settings {
            link_rules: rules,
            ..Settings::default()
        };
        let ok = with_rules(vec![rule("  https://*.slack.com  ")])
            .validated()
            .unwrap();
        assert_eq!(ok.link_rules[0].pattern, "https://*.slack.com");
        assert!(matches!(
            with_rules(vec![rule("https://*")]).validated(),
            Err(SettingsError::LinkRule { .. })
        ));
        let many = (0..=MAX_LINK_RULES)
            .map(|i| rule(&format!("https://h{i}.example.com")))
            .collect();
        assert_eq!(
            with_rules(many).validated(),
            Err(SettingsError::TooManyLinkRules)
        );

        let dir = |path: &str| Settings {
            downloads: Downloads {
                dir: Some(PathBuf::from(path)),
                ..Downloads::default()
            },
            ..Settings::default()
        };
        assert!(dir(r"M:\Downloads").validated().is_ok());
        assert!(dir("D:/files").validated().is_ok());
        for bad in [
            "",
            "Downloads",
            r"\server\share",
            r"C:\..",
            "C:",
            "/home/me",
        ] {
            assert_eq!(
                dir(bad).validated(),
                Err(SettingsError::DownloadDir),
                "{bad}"
            );
        }
    }

    #[test]
    fn round_trips_through_json() {
        let config = sample();
        let json = serde_json::to_string(&config).unwrap();
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(config, back);
    }

    #[test]
    fn missing_fields_get_defaults() {
        let config = migrate(serde_json::json!({ "services": [{ "name": "X" }] })).unwrap();
        assert_eq!(config.schema_version, SCHEMA_VERSION);
        assert_eq!(config.settings.suspend_after_min, 5);
        let svc = &config.services[0];
        assert!(svc.enabled && svc.autofill);
        assert_eq!(svc.recipe_id, "custom");
        assert_eq!(svc.zoom, 1.0);
    }

    #[test]
    fn sleep_is_on_by_default_and_an_old_config_without_the_field_keeps_it_on() {
        assert!(Settings::default().sleep_enabled);
        let old: Settings = serde_json::from_str(r#"{"suspend_after_min": 10}"#).unwrap();
        assert!(old.sleep_enabled);
        assert_eq!(old.suspend_after_min, 10);
    }

    #[test]
    fn resource_policy_validation_checks_custom_ranges() {
        let custom = |s, h| ResourcePolicy::Custom {
            suspend_min: s,
            hibernate_min: h,
        };
        assert_eq!(
            ResourcePolicy::Default.validated(),
            Ok(ResourcePolicy::Default)
        );
        assert_eq!(
            ResourcePolicy::KeepAlive.validated(),
            Ok(ResourcePolicy::KeepAlive)
        );
        assert_eq!(custom(1, 1).validated(), Ok(custom(1, 1)));
        assert_eq!(
            custom(MAX_SUSPEND_MIN, MAX_HIBERNATE_MIN).validated(),
            Ok(custom(MAX_SUSPEND_MIN, MAX_HIBERNATE_MIN))
        );
        assert_eq!(
            custom(0, 10).validated(),
            Err(ResourcePolicyError::SuspendRange)
        );
        assert_eq!(
            custom(MAX_SUSPEND_MIN + 1, MAX_HIBERNATE_MIN).validated(),
            Err(ResourcePolicyError::SuspendRange)
        );
        assert_eq!(
            custom(30, 20).validated(),
            Err(ResourcePolicyError::HibernateRange)
        );
        assert_eq!(
            custom(5, MAX_HIBERNATE_MIN + 1).validated(),
            Err(ResourcePolicyError::HibernateRange)
        );
    }

    #[test]
    fn settings_validation_checks_ranges_and_normalises_the_hotkey() {
        let ok = Settings::default().validated().unwrap();
        assert_eq!(ok.global_hotkey.as_deref(), Some("Ctrl+Alt+Space"));

        let with = |f: &dyn Fn(&mut Settings)| {
            let mut s = Settings::default();
            f(&mut s);
            s.validated()
        };
        assert_eq!(
            with(&|s| s.suspend_after_min = 0),
            Err(SettingsError::SuspendRange)
        );
        assert_eq!(
            with(&|s| s.suspend_after_min = 1441),
            Err(SettingsError::SuspendRange)
        );
        assert_eq!(
            with(&|s| {
                s.suspend_after_min = 30;
                s.hibernate_after_min = 20;
            }),
            Err(SettingsError::HibernateRange)
        );
        assert_eq!(
            with(&|s| s.hibernate_after_min = 7 * 24 * 60 + 1),
            Err(SettingsError::HibernateRange)
        );
        assert_eq!(
            with(&|s| s.memory_cap_mb = Some(100)),
            Err(SettingsError::MemoryCapRange)
        );
        assert!(with(&|s| s.memory_cap_mb = Some(2048)).is_ok());
        assert!(with(&|s| s.memory_cap_mb = None).is_ok());

        assert_eq!(
            with(&|s| s.global_hotkey = Some("  ctrl + alt + K ".into()))
                .unwrap()
                .global_hotkey
                .as_deref(),
            Some("Ctrl+Alt+K")
        );
        assert_eq!(
            with(&|s| s.global_hotkey = Some("  ".into()))
                .unwrap()
                .global_hotkey,
            None
        );
        assert_eq!(
            with(&|s| s.global_hotkey = None).unwrap().global_hotkey,
            None
        );
        assert!(matches!(
            with(&|s| s.global_hotkey = Some("A".into())),
            Err(SettingsError::Hotkey(_))
        ));
    }

    #[test]
    fn settings_only_accept_a_local_op_exe_path() {
        let with = |path: &str| {
            let mut s = Settings::default();
            s.onepassword.op_path = Some(path.into());
            s.validated()
        };
        assert!(with(r"C:\Program FilesPassword CLI\op.exe").is_ok());
        for bad in [
            r"C:\Windows\System32\cmd.exe",
            r"\server\share\op.exe",
            "op.exe",
        ] {
            assert_eq!(with(bad), Err(SettingsError::OnePasswordPath), "{bad}");
        }
        assert!(Settings::default().validated().is_ok());
    }

    #[test]
    fn migrates_v1_workspaces_to_have_an_icon() {
        let v1 = serde_json::json!({
            "schema_version": 1,
            "workspaces": [{ "id": Uuid::now_v7(), "name": "Home" }],
        });
        let config = migrate(v1).unwrap();
        assert_eq!(config.schema_version, SCHEMA_VERSION);
        assert_eq!(config.workspaces[0].name, "Home");
        assert_eq!(config.workspaces[0].icon, None);
    }

    #[test]
    fn rejects_future_schema() {
        let err = migrate(serde_json::json!({ "schema_version": 999 })).unwrap_err();
        assert!(matches!(err, ConfigError::FutureVersion { found: 999, .. }));
    }

    #[test]
    fn touch_active_adds_and_records() {
        let mut ws = Workspace::new("Home");
        let id = Uuid::now_v7();
        ws.touch_active(id);
        assert_eq!(ws.service_ids, vec![id]);
        assert_eq!(ws.last_active_service_id, Some(id));

        let other = Uuid::now_v7();
        ws.service_ids.push(other);
        ws.touch_active(other);
        assert_eq!(ws.service_ids, vec![id, other]);
        assert_eq!(ws.last_active_service_id, Some(other));
    }

    #[test]
    fn profile_names() {
        let mut svc = ServiceConfig::new("gmail", "Gmail", "https://mail.google.com");
        assert_eq!(svc.profile_name(), format!("svc-{}", svc.id));
        svc.profile = ProfileRef::Shared("google work!".into());
        assert_eq!(svc.profile_name(), "shared-google-work-");
        svc.profile = ProfileRef::Shared("x".repeat(100));
        assert_eq!(svc.profile_name().len(), 64);
    }

    #[test]
    fn save_then_load_primary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let config = sample();
        save(&path, &config).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.source, LoadSource::Primary);
        assert_eq!(loaded.config, config);
    }

    #[test]
    fn fresh_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = load(&dir.path().join("config.json")).unwrap();
        assert_eq!(loaded.source, LoadSource::Fresh);
    }

    #[test]
    fn corrupt_primary_falls_back_to_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let config = sample();
        save(&path, &config).unwrap();
        save(&path, &config).unwrap(); // second save creates .bak
        fs::write(&path, "{ not json").unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.source, LoadSource::Backup);
        assert_eq!(loaded.config, config);
    }

    #[test]
    fn both_corrupt_recovers_and_keeps_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, "garbage").unwrap();
        fs::write(backup_path(&path), "also garbage").unwrap();
        let loaded = load(&path).unwrap();
        match loaded.source {
            LoadSource::Recovered { broken_file } => {
                assert!(broken_file.exists());
                assert!(!path.exists());
            }
            other => panic!("expected Recovered, got {other:?}"),
        }
        assert_eq!(loaded.config, Config::default());
    }
}
