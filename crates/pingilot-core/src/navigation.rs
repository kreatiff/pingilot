//! Pure permission, top-level navigation, and new-window classification rules.
//!
//! SPEC: "Permissions, navigation and user agent".

use std::collections::BTreeMap;

use url::Url;

use crate::config::{Decision, LinkHandling, PermissionKind};

pub const ALLOWED_APP_SCHEMES: &[&str] = &["mailto", "tel", "msteams", "slack", "zoommtg"];

pub const DEFAULT_AUTH_POPUP_HOSTS: &[&str] = &[
    "accounts.google.com",
    "login.microsoftonline.com",
    "login.live.com",
    "appleid.apple.com",
    "github.com/login",
    "*.okta.com",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionResolution {
    Allow,
    Deny,
    Prompt,
}

/// Decide a WebView2 `PermissionRequested` without persisting in the profile.
pub fn resolve_permission(
    kind: PermissionKind,
    notifications_enabled: bool,
    stored: &BTreeMap<PermissionKind, Decision>,
) -> PermissionResolution {
    match kind {
        PermissionKind::Notifications => {
            if notifications_enabled {
                PermissionResolution::Allow
            } else {
                PermissionResolution::Deny
            }
        }
        PermissionKind::Autoplay => PermissionResolution::Allow,
        PermissionKind::MultipleAutomaticDownloads
        | PermissionKind::FileReadWrite
        | PermissionKind::LocalFonts
        | PermissionKind::Midi
        | PermissionKind::WindowManagement => PermissionResolution::Deny,
        PermissionKind::Camera
        | PermissionKind::Microphone
        | PermissionKind::Geolocation
        | PermissionKind::ClipboardRead
        | PermissionKind::OtherSensors => match stored.get(&kind) {
            Some(Decision::Allow) => PermissionResolution::Allow,
            Some(Decision::Deny) => PermissionResolution::Deny,
            None => PermissionResolution::Prompt,
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TopLevelNavAction {
    Allow,
    Cancel,
    OpenExternal(String),
}

/// Classify a top-level `NavigationStarting` URL.
pub fn classify_top_level_navigation(raw_url: &str) -> TopLevelNavAction {
    if raw_url == "about:blank" || raw_url.starts_with("about:blank#") {
        return TopLevelNavAction::Allow;
    }
    let Ok(parsed) = Url::parse(raw_url) else {
        return TopLevelNavAction::Cancel;
    };
    match parsed.scheme() {
        "http" | "https" => TopLevelNavAction::Allow,
        "file" | "data" | "javascript" => TopLevelNavAction::Cancel,
        scheme if ALLOWED_APP_SCHEMES.contains(&scheme) => {
            TopLevelNavAction::OpenExternal(raw_url.to_string())
        }
        _ => TopLevelNavAction::Cancel,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewWindowAction {
    AuthPopup,
    InAppPopup,
    OpenExternal(String),
    Block,
}

/// Classify a `NewWindowRequested` target URL.
pub fn classify_new_window(
    target_url: &str,
    service_url: &str,
    links: LinkHandling,
    recipe_internal_hosts: &[String],
    recipe_auth_popup_hosts: &[String],
) -> NewWindowAction {
    let Ok(parsed) = Url::parse(target_url) else {
        return NewWindowAction::Block;
    };
    match parsed.scheme() {
        "http" | "https" => {}
        scheme if ALLOWED_APP_SCHEMES.contains(&scheme) => {
            return NewWindowAction::OpenExternal(target_url.to_string());
        }
        _ => return NewWindowAction::Block,
    }

    if DEFAULT_AUTH_POPUP_HOSTS
        .iter()
        .any(|pat| url_matches_pattern(&parsed, pat))
        || recipe_auth_popup_hosts
            .iter()
            .any(|pat| url_matches_pattern(&parsed, pat))
    {
        return NewWindowAction::AuthPopup;
    }

    let service_host = Url::parse(service_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string));
    let is_internal = service_host.as_deref().is_some_and(|sh| {
        parsed
            .host_str()
            .is_some_and(|th| th.eq_ignore_ascii_case(sh))
    }) || recipe_internal_hosts
        .iter()
        .any(|pat| url_matches_pattern(&parsed, pat));

    if is_internal {
        if links == LinkHandling::AlwaysExternal {
            NewWindowAction::OpenExternal(target_url.to_string())
        } else {
            NewWindowAction::InAppPopup
        }
    } else if links == LinkHandling::AlwaysInternal {
        NewWindowAction::InAppPopup
    } else {
        NewWindowAction::OpenExternal(target_url.to_string())
    }
}

/// Whether a navigation inside a sign-in popup has reached the service itself
/// (its own host or a recipe internal host, and not an auth host). The host then
/// closes the popup and loads the URL in the service webview.
pub fn auth_popup_landing(
    target_url: &str,
    service_url: &str,
    recipe_internal_hosts: &[String],
    recipe_auth_popup_hosts: &[String],
) -> bool {
    let Ok(parsed) = Url::parse(target_url) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    if DEFAULT_AUTH_POPUP_HOSTS
        .iter()
        .copied()
        .chain(recipe_auth_popup_hosts.iter().map(String::as_str))
        .any(|pat| url_matches_pattern(&parsed, pat))
    {
        return false;
    }
    let service_host = Url::parse(service_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string));
    service_host.as_deref().is_some_and(|sh| {
        parsed
            .host_str()
            .is_some_and(|th| th.eq_ignore_ascii_case(sh))
    }) || recipe_internal_hosts
        .iter()
        .any(|pat| url_matches_pattern(&parsed, pat))
}

fn url_matches_pattern(url: &Url, pattern: &str) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return false;
    }
    if let Some((pat_host, pat_path)) = pattern.split_once('/') {
        if !host_matches(host, pat_host) {
            return false;
        }
        let wanted = format!("/{pat_path}");
        let path = url.path();
        return path == wanted || path.starts_with(&format!("{wanted}/"));
    }
    host_matches(host, pattern)
}

fn host_matches(host: &str, pattern: &str) -> bool {
    if let Some(suffix) = pattern.strip_prefix("*.") {
        if host.eq_ignore_ascii_case(suffix) {
            return true;
        }
        let dot_suffix = format!(".{suffix}");
        return host.len() > dot_suffix.len()
            && host[host.len() - dot_suffix.len()..].eq_ignore_ascii_case(&dot_suffix);
    }
    host.eq_ignore_ascii_case(pattern)
}

#[cfg(test)]
mod landing_tests {
    use super::auth_popup_landing as landing;

    const SVC: &str = "https://mail.google.com";

    #[test]
    fn lands_on_the_service_host_but_not_on_auth_hosts() {
        let none: &[String] = &[];
        assert!(landing(
            "https://mail.google.com/mail/u/0/",
            SVC,
            none,
            none
        ));
        assert!(landing("HTTPS://MAIL.GOOGLE.COM/", SVC, none, none));
        // Still signing in: accounts.google.com is an auth host.
        assert!(!landing(
            "https://accounts.google.com/v3/signin",
            SVC,
            none,
            none
        ));
        // Other hosts, non-web schemes and junk never count.
        assert!(!landing("https://example.com/", SVC, none, none));
        assert!(!landing("javascript:alert(1)", SVC, none, none));
        assert!(!landing("about:blank", SVC, none, none));
        assert!(!landing("not a url", SVC, none, none));
    }

    #[test]
    fn recipe_hosts_are_honoured() {
        let internal = vec!["*.google.com".to_string()];
        let auth = vec!["sso.example.com".to_string()];
        assert!(landing(
            "https://www.google.com/gmail/",
            SVC,
            &internal,
            &auth
        ));
        assert!(!landing(
            "https://sso.example.com/login",
            "https://sso.example.com",
            &internal,
            &auth
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_defaults_and_stored_decisions() {
        let mut stored = BTreeMap::new();
        assert_eq!(
            resolve_permission(PermissionKind::Notifications, true, &stored),
            PermissionResolution::Allow
        );
        assert_eq!(
            resolve_permission(PermissionKind::Notifications, false, &stored),
            PermissionResolution::Deny
        );
        assert_eq!(
            resolve_permission(PermissionKind::Autoplay, false, &stored),
            PermissionResolution::Allow
        );
        for denied in [
            PermissionKind::MultipleAutomaticDownloads,
            PermissionKind::FileReadWrite,
            PermissionKind::LocalFonts,
            PermissionKind::Midi,
            PermissionKind::WindowManagement,
        ] {
            assert_eq!(
                resolve_permission(denied, true, &stored),
                PermissionResolution::Deny
            );
        }
        assert_eq!(
            resolve_permission(PermissionKind::Microphone, true, &stored),
            PermissionResolution::Prompt
        );
        stored.insert(PermissionKind::Microphone, Decision::Allow);
        assert_eq!(
            resolve_permission(PermissionKind::Microphone, true, &stored),
            PermissionResolution::Allow
        );
        stored.insert(PermissionKind::Camera, Decision::Deny);
        assert_eq!(
            resolve_permission(PermissionKind::Camera, true, &stored),
            PermissionResolution::Deny
        );
    }

    #[test]
    fn top_level_navigation_rules() {
        assert_eq!(
            classify_top_level_navigation("https://mail.google.com/mail/u/0"),
            TopLevelNavAction::Allow
        );
        assert_eq!(
            classify_top_level_navigation("mailto:alice@example.com"),
            TopLevelNavAction::OpenExternal("mailto:alice@example.com".into())
        );
        assert_eq!(
            classify_top_level_navigation("msteams://l/chat"),
            TopLevelNavAction::OpenExternal("msteams://l/chat".into())
        );
        assert_eq!(
            classify_top_level_navigation("file:///C:/Windows/System32/calc.exe"),
            TopLevelNavAction::Cancel
        );
        assert_eq!(
            classify_top_level_navigation("javascript:alert(1)"),
            TopLevelNavAction::Cancel
        );
        assert_eq!(
            classify_top_level_navigation("data:text/html,hi"),
            TopLevelNavAction::Cancel
        );
    }

    #[test]
    fn new_window_classification_handles_auth_internal_and_external() {
        let internal = vec!["*.slack.com".to_string()];
        assert_eq!(
            classify_new_window(
                "https://accounts.google.com/o/oauth2/v2/auth",
                "https://mail.google.com",
                LinkHandling::Default,
                &[],
                &[]
            ),
            NewWindowAction::AuthPopup
        );
        assert_eq!(
            classify_new_window(
                "https://login.microsoftonline.com/common/oauth2",
                "https://teams.microsoft.com",
                LinkHandling::AlwaysExternal,
                &[],
                &[]
            ),
            NewWindowAction::AuthPopup
        );
        assert_eq!(
            classify_new_window(
                "https://dev.okta.com/app",
                "https://acme.slack.com",
                LinkHandling::Default,
                &internal,
                &[]
            ),
            NewWindowAction::AuthPopup
        );
        assert_eq!(
            classify_new_window(
                "https://github.com/login/oauth/authorize",
                "https://acme.slack.com",
                LinkHandling::Default,
                &[],
                &[]
            ),
            NewWindowAction::AuthPopup
        );
        assert_eq!(
            classify_new_window(
                "https://files.slack.com/share/1",
                "https://acme.slack.com",
                LinkHandling::Default,
                &internal,
                &[]
            ),
            NewWindowAction::InAppPopup
        );
        assert_eq!(
            classify_new_window(
                "https://external.example/article",
                "https://acme.slack.com",
                LinkHandling::Default,
                &internal,
                &[]
            ),
            NewWindowAction::OpenExternal("https://external.example/article".into())
        );
        assert_eq!(
            classify_new_window(
                "https://external.example/article",
                "https://acme.slack.com",
                LinkHandling::AlwaysInternal,
                &internal,
                &[]
            ),
            NewWindowAction::InAppPopup
        );
        assert_eq!(
            classify_new_window(
                "file:///C:/secret.txt",
                "https://acme.slack.com",
                LinkHandling::AlwaysInternal,
                &internal,
                &[]
            ),
            NewWindowAction::Block
        );
    }
}
