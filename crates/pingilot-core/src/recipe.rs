//! Recipe manifests: Ferdium's `package.json` schema plus an optional `pingilot` block.
//!
//! SPEC: "Recipes". Loading files and assembling injected scripts happen in the
//! app crate; this module only models and validates the manifest.

use serde::{Deserialize, Serialize};

use crate::config::ResourcePolicy;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeManifest {
    /// Must match the folder name.
    pub id: String,
    pub name: String,
    /// Semver, e.g. "1.2.0".
    pub version: String,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub repository: Option<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub default_icon: Option<String>,
    pub config: RecipeConfig,
    #[serde(default)]
    pub pingilot: Option<PingilotExt>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecipeConfig {
    /// URL loaded into the webview. May contain `{teamId}`.
    #[serde(rename = "serviceURL")]
    pub service_url: String,
    pub has_team_id: bool,
    pub url_input_prefix: Option<String>,
    pub url_input_suffix: Option<String>,
    pub has_custom_url: bool,
    pub has_hosted_option: bool,
    /// The service plays its own sound, so Pingilot's toast stays silent.
    pub has_notification_sound: bool,
    pub has_direct_messages: bool,
    pub has_indirect_messages: bool,
    pub message: Option<String>,
    /// Unsupported. Recipes that set it are rejected.
    #[serde(rename = "disablewebsecurity")]
    pub disable_web_security: bool,
}

impl Default for RecipeConfig {
    fn default() -> Self {
        Self {
            service_url: String::new(),
            has_team_id: false,
            url_input_prefix: None,
            url_input_suffix: None,
            has_custom_url: false,
            has_hosted_option: false,
            has_notification_sound: false,
            has_direct_messages: true,
            has_indirect_messages: false,
            message: None,
            disable_web_security: false,
        }
    }
}

/// The optional `"pingilot": { ... }` block.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PingilotExt {
    pub user_agent: Option<String>,
    pub internal_hosts: Vec<String>,
    pub auth_popup_hosts: Vec<String>,
    /// The sign-in popup ends on the service's own host (Google's "Sign in"
    /// link): close it and load that page in the service webview instead.
    /// Leave off for OAuth popups that talk to `window.opener`.
    pub auth_popup_returns_to_service: bool,
    pub badge_from_title: bool,
    pub default_resources: Option<ResourcePolicyName>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResourcePolicyName {
    Default,
    KeepAlive,
}

impl From<ResourcePolicyName> for ResourcePolicy {
    fn from(name: ResourcePolicyName) -> Self {
        match name {
            ResourcePolicyName::Default => ResourcePolicy::Default,
            ResourcePolicyName::KeepAlive => ResourcePolicy::KeepAlive,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RecipeError {
    #[error("manifest is not valid: {0}")]
    Parse(String),
    #[error("recipe id {id:?} does not match folder {folder:?}")]
    IdMismatch { id: String, folder: String },
    #[error("recipe id {0:?} may only contain a-z, 0-9, '-' and '_'")]
    BadId(String),
    #[error("recipe version {0:?} is not semver (x.y.z)")]
    BadVersion(String),
    #[error("disablewebsecurity is not supported")]
    WebSecurityDisabled,
    #[error("this recipe needs a team id")]
    MissingTeamId,
    #[error("webview.js uses unsupported API: {0}")]
    UnsupportedWebviewJs(String),
}

/// Ferdium recipe APIs supported by `src-tauri/inject/ferdium-shim.js`.
pub const ALLOWED_FERDIUM_APIS: &[&str] = &[
    "setBadge",
    "setDialogTitle",
    "loop",
    "safeParseInt",
    "isImage",
    "injectCSS",
    "injectJSUnsafe",
    "onNotify",
    "handleDarkMode",
    "clearStorageData",
    "releaseServiceWorkers",
    "initialize",
];

/// Validate a recipe's `webview.js` against the supported Ferdium shim surface.
pub fn validate_webview_js(source: &str) -> Result<(), RecipeError> {
    if source.contains("require('electron')") || source.contains("require(\"electron\")") {
        return Err(RecipeError::UnsupportedWebviewJs(
            "require('electron')".into(),
        ));
    }
    if source.contains("ipcRenderer") {
        return Err(RecipeError::UnsupportedWebviewJs("ipcRenderer".into()));
    }
    for prefix in ["Ferdium.", "Ferdi."] {
        let mut offset = 0usize;
        while let Some(pos) = source[offset..].find(prefix) {
            let abs_pos = offset + pos;
            let prev_is_ident = abs_pos > 0 && {
                let b = source.as_bytes()[abs_pos - 1];
                b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
            };
            let after_dot = &source[abs_pos + prefix.len()..];
            if !prev_is_ident {
                let ident: String = after_dot
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !ident.is_empty() && !ALLOWED_FERDIUM_APIS.contains(&ident.as_str()) {
                    return Err(RecipeError::UnsupportedWebviewJs(ident));
                }
            }
            offset = abs_pos + prefix.len();
        }
    }
    Ok(())
}

impl RecipeManifest {
    pub fn from_json(json: &str) -> Result<Self, RecipeError> {
        serde_json::from_str(json).map_err(|e| RecipeError::Parse(e.to_string()))
    }

    /// Validate against the folder it was loaded from.
    pub fn validate(&self, folder_name: &str) -> Result<(), RecipeError> {
        if self.id != folder_name {
            return Err(RecipeError::IdMismatch {
                id: self.id.clone(),
                folder: folder_name.into(),
            });
        }
        let id_ok = !self.id.is_empty()
            && self
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
        if !id_ok {
            return Err(RecipeError::BadId(self.id.clone()));
        }
        if !is_semver(&self.version) {
            return Err(RecipeError::BadVersion(self.version.clone()));
        }
        if self.config.disable_web_security {
            return Err(RecipeError::WebSecurityDisabled);
        }
        Ok(())
    }

    /// The URL to load, with `{teamId}` substituted.
    pub fn resolve_url(&self, team_id: Option<&str>) -> Result<String, RecipeError> {
        let url = &self.config.service_url;
        if url.contains("{teamId}") {
            let team = team_id
                .filter(|t| !t.trim().is_empty())
                .ok_or(RecipeError::MissingTeamId)?;
            Ok(url.replace("{teamId}", team.trim()))
        } else {
            Ok(url.clone())
        }
    }

    /// Whether the title fallback should be used from the start.
    pub fn badge_from_title(&self) -> bool {
        self.pingilot.as_ref().is_some_and(|p| p.badge_from_title)
    }
}

fn is_semver(v: &str) -> bool {
    let core = v.split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const SLACK: &str = r#"{
        "id": "slack",
        "name": "Slack",
        "version": "1.4.2",
        "license": "MIT",
        "config": {
            "serviceURL": "https://{teamId}.slack.com",
            "hasTeamId": true,
            "urlInputSuffix": ".slack.com",
            "hasNotificationSound": true,
            "hasIndirectMessages": true
        },
        "pingilot": {
            "internalHosts": ["*.slack.com"],
            "defaultResources": "KeepAlive"
        }
    }"#;

    #[test]
    fn parses_ferdium_fields_and_extension() {
        let m = RecipeManifest::from_json(SLACK).unwrap();
        assert_eq!(m.config.service_url, "https://{teamId}.slack.com");
        assert!(
            m.config.has_team_id && m.config.has_direct_messages && m.config.has_indirect_messages
        );
        let ext = m.pingilot.unwrap();
        assert_eq!(ext.internal_hosts, vec!["*.slack.com"]);
        assert_eq!(
            ext.default_resources.map(ResourcePolicy::from),
            Some(ResourcePolicy::KeepAlive)
        );
    }

    #[test]
    fn validates() {
        let m = RecipeManifest::from_json(SLACK).unwrap();
        assert!(m.validate("slack").is_ok());
        assert!(matches!(
            m.validate("other"),
            Err(RecipeError::IdMismatch { .. })
        ));

        let mut bad = m.clone();
        bad.version = "1.2".into();
        assert!(matches!(
            bad.validate("slack"),
            Err(RecipeError::BadVersion(_))
        ));

        let mut insecure = m;
        insecure.config.disable_web_security = true;
        assert_eq!(
            insecure.validate("slack"),
            Err(RecipeError::WebSecurityDisabled)
        );
    }

    #[test]
    fn resolves_team_urls() {
        let m = RecipeManifest::from_json(SLACK).unwrap();
        assert_eq!(
            m.resolve_url(Some(" acme ")).unwrap(),
            "https://acme.slack.com"
        );
        assert_eq!(m.resolve_url(None), Err(RecipeError::MissingTeamId));
        assert_eq!(m.resolve_url(Some("  ")), Err(RecipeError::MissingTeamId));
    }

    #[test]
    fn semver_check() {
        assert!(is_semver("1.0.0") && is_semver("2.10.3-beta.1"));
        assert!(!is_semver("1.0") && !is_semver("v1.0.0") && !is_semver("1.0.x"));
    }

    #[test]
    fn webview_js_validation() {
        let ok_js = r#"
            const path = require('path');
            module.exports = (Ferdium) => {
                Ferdium.injectCSS(path.join(__dirname, 'service.css'));
                Ferdium.loop(() => {
                    const n = Ferdium.safeParseInt('3');
                    Ferdium.setBadge(n, 0);
                });
            };
        "#;
        assert!(validate_webview_js(ok_js).is_ok());

        assert_eq!(
            validate_webview_js("const e = require('electron');"),
            Err(RecipeError::UnsupportedWebviewJs(
                "require('electron')".into()
            ))
        );
        assert_eq!(
            validate_webview_js("ipcRenderer.send('ping');"),
            Err(RecipeError::UnsupportedWebviewJs("ipcRenderer".into()))
        );
        assert_eq!(
            validate_webview_js("Ferdium.openNewWindow('https://x');"),
            Err(RecipeError::UnsupportedWebviewJs("openNewWindow".into()))
        );
    }
}
