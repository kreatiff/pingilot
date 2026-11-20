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
        match links {
            LinkHandling::AlwaysExternal => NewWindowAction::OpenExternal(target_url.to_string()),
            LinkHandling::BlockPopups => NewWindowAction::Block,
            LinkHandling::Default | LinkHandling::AlwaysInternal => NewWindowAction::InAppPopup,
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

/// A service's own link setting, or the app-wide default when it says `Default`.
pub fn effective_links(service: LinkHandling, app_default: LinkHandling) -> LinkHandling {
    if service == LinkHandling::Default {
        app_default
    } else {
        service
    }
}

const MAX_LINK_PATTERN_CHARS: usize = 200;

/// Split `scheme://host[/rest]` without parsing as a URL (patterns hold `*`).
fn split_link_pattern(pattern: &str) -> Option<(&str, &str, &str)> {
    let (scheme, after) = pattern.split_once("://")?;
    let (host, rest) = match after.find('/') {
        Some(i) => (&after[..i], &after[i..]),
        None => (after, ""),
    };
    Some((scheme, host, rest))
}

/// Link-rule pattern syntax: `http://` or `https://`, a host where `*` matches any
/// characters except `/`, then an optional path where `*` matches anything. No path (or
/// only `/`) matches every path. Examples: `https://*.slack.com`, `https://github.com/acme/*`.
///
/// A rule cannot capture everything: the host must keep at least one letter or digit and a dot
/// (or be `localhost`).
pub fn validate_link_pattern(pattern: &str) -> Result<(), String> {
    let bad = |reason: &str| Err(reason.to_string());
    if pattern.is_empty() || pattern.chars().count() > MAX_LINK_PATTERN_CHARS {
        return bad("must be 1 to 200 characters");
    }
    if pattern.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return bad("must not contain spaces");
    }
    let Some((scheme, host, _)) = split_link_pattern(pattern) else {
        return bad("must start with http:// or https://");
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return bad("must start with http:// or https://");
    }
    let name = host.split(':').next().unwrap_or(host);
    let literal: String = name.chars().filter(|c| *c != '*').collect();
    let has_word = literal.chars().any(|c| c.is_ascii_alphanumeric());
    // `localhost` only counts when it is written out, so `localhost*` cannot match
    // `localhost.evil.com`.
    let plausible = literal.contains('.') || name.eq_ignore_ascii_case("localhost");
    if !has_word || !plausible {
        return bad("the address must name a site, for example *.example.com");
    }
    if host.contains('@') {
        return bad("the address must not contain @");
    }
    Ok(())
}

/// Whether `url` (an http(s) link) matches a link-rule `pattern`. Invalid patterns never match.
pub fn link_rule_matches(pattern: &str, url: &str) -> bool {
    if validate_link_pattern(pattern).is_err() {
        return false;
    }
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    let Some((scheme, host_pat, path_pat)) = split_link_pattern(pattern) else {
        return false;
    };
    if !parsed.scheme().eq_ignore_ascii_case(scheme) {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host_port = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    let host_ok = if host_pat.contains(':') {
        glob_match(
            &host_pat.to_ascii_lowercase(),
            &host_port.to_ascii_lowercase(),
        )
    } else {
        // Without a port in the pattern, any port matches.
        glob_match(&host_pat.to_ascii_lowercase(), &host.to_ascii_lowercase())
    };
    if !host_ok {
        return false;
    }
    if path_pat.is_empty() || path_pat == "/" {
        return true;
    }
    let mut path = parsed.path().to_string();
    if let Some(query) = parsed.query() {
        path.push('?');
        path.push_str(query);
    }
    glob_match(path_pat, &path)
}

/// First rule whose pattern matches `url`.
pub fn route_link(rules: &[crate::config::LinkRule], url: &str) -> Option<crate::ServiceId> {
    rules
        .iter()
        .find(|rule| link_rule_matches(&rule.pattern, url))
        .map(|rule| rule.service_id)
}

/// `*` matches any run of characters (including none); everything else is literal.
/// Callers keep `*` out of the host's `/` by matching the host and path separately.
fn glob_match(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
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

#[cfg(test)]
mod link_rule_tests {
    use super::*;
    use crate::config::LinkRule;
    use uuid::Uuid;

    #[test]
    fn patterns_are_validated() {
        for ok in [
            "https://*.slack.com",
            "http://localhost:3000",
            "https://github.com/acme/*",
            "HTTPS://Example.com/",
        ] {
            assert!(validate_link_pattern(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "*",
            "https://*",
            "https://*.*",
            "ftp://example.com",
            "example.com",
            "https://exa mple.com",
            "https://user@example.com",
            "https://localhost*",
            "javascript:alert(1)",
        ] {
            assert!(validate_link_pattern(bad).is_err(), "{bad}");
        }
        assert!(validate_link_pattern(&format!("https://{}.com", "a".repeat(300))).is_err());
    }

    #[test]
    fn host_wildcards_never_cross_into_the_path() {
        let p = "https://*.slack.com";
        assert!(link_rule_matches(p, "https://acme.slack.com/archives/C1"));
        assert!(link_rule_matches(p, "https://a.b.slack.com/"));
        assert!(link_rule_matches(p, "https://ACME.Slack.com:8443/x?y=1"));
        // The lookalikes a naive whole-URL glob would accept.
        assert!(!link_rule_matches(p, "https://evil.com/.slack.com"));
        assert!(!link_rule_matches(p, "https://evil.com/?q=.slack.com"));
        assert!(!link_rule_matches(p, "https://slack.com.evil.com/"));
        assert!(!link_rule_matches(p, "https://notslack.com/"));
        // Scheme must agree.
        assert!(!link_rule_matches(p, "http://acme.slack.com/"));
        assert!(!link_rule_matches(p, "mailto:a@slack.com"));
    }

    #[test]
    fn paths_and_ports() {
        let p = "https://github.com/acme/*";
        assert!(link_rule_matches(p, "https://github.com/acme/repo/pull/1"));
        assert!(link_rule_matches(p, "https://github.com/acme/"));
        assert!(!link_rule_matches(p, "https://github.com/other/repo"));
        assert!(link_rule_matches(
            "https://github.com/acme/*",
            "https://GitHub.com/acme/x"
        ));
        assert!(link_rule_matches(
            "http://localhost:3000",
            "http://localhost:3000/a"
        ));
        assert!(!link_rule_matches(
            "http://localhost:3000",
            "http://localhost:4000/a"
        ));
        // No port in the pattern: any port.
        assert!(link_rule_matches(
            "http://localhost",
            "http://localhost:4000/a"
        ));
        // Query strings take part in the path match.
        assert!(link_rule_matches(
            "https://example.com/watch?v=*",
            "https://example.com/watch?v=abc"
        ));
        assert!(!link_rule_matches("not a pattern", "https://example.com"));
    }

    #[test]
    fn first_matching_rule_wins() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let rules = vec![
            LinkRule {
                pattern: "https://*.example.com/docs/*".into(),
                service_id: a,
            },
            LinkRule {
                pattern: "https://*.example.com".into(),
                service_id: b,
            },
        ];
        assert_eq!(route_link(&rules, "https://x.example.com/docs/1"), Some(a));
        assert_eq!(route_link(&rules, "https://x.example.com/other"), Some(b));
        assert_eq!(route_link(&rules, "https://elsewhere.org/"), None);
        assert_eq!(route_link(&[], "https://x.example.com/"), None);
    }

    #[test]
    fn block_popups_blocks_internal_windows_but_not_sign_in_or_other_sites() {
        let internal = vec!["*.slack.com".to_string()];
        let classify = |url: &str| {
            classify_new_window(
                url,
                "https://acme.slack.com",
                LinkHandling::BlockPopups,
                &internal,
                &[],
            )
        };
        assert_eq!(
            classify("https://files.slack.com/share/1"),
            NewWindowAction::Block
        );
        assert_eq!(
            classify("https://accounts.google.com/o/oauth2/v2/auth"),
            NewWindowAction::AuthPopup
        );
        assert_eq!(
            classify("https://external.example/a"),
            NewWindowAction::OpenExternal("https://external.example/a".into())
        );
    }

    #[test]
    fn a_service_setting_beats_the_app_default() {
        use LinkHandling::*;
        assert_eq!(effective_links(Default, BlockPopups), BlockPopups);
        assert_eq!(effective_links(AlwaysExternal, BlockPopups), AlwaysExternal);
        assert_eq!(effective_links(Default, Default), Default);
    }
}
