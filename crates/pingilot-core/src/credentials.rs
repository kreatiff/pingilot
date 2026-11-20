//! 1Password logic that needs no `op` process (M6-1): reading `op` JSON, matching logins to the
//! page's real address, classifying failures, building the fill script, and the per-service
//! guards. SPEC "Password manager: 1Password".
//!
//! Nothing here runs `op` or touches a webview. Secrets only ever live in `Zeroizing<String>`,
//! and no type here prints them.
//!
//! The `op` JSON shapes and error phrases below follow the CLI's documented output but were
//! written without a machine that has `op`; the M6 spike (docs/plans/M6.md) confirms them and
//! the fixtures in the tests get replaced by recorded ones.

use std::collections::HashMap;
use std::fmt;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::ServiceId;

/// At most one fill per service in this window.
pub const FILL_COOLDOWN: Duration = Duration::from_secs(2);
/// A login picked for a multi-step sign-in is reused for this long.
pub const REMEMBER_FOR: Duration = Duration::from_secs(120);
/// How long `op item list` metadata may be cached in memory.
pub const METADATA_TTL: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CredentialError {
    #[error("1Password returned something unexpected")]
    Parse,
    #[error("1Password returned no usable fields for this item")]
    NoFields,
}

// ---------------------------------------------------------------------------
// Items and parsing
// ---------------------------------------------------------------------------

/// A Login item as listed by `op item list`. The title and username are shown in the picker only,
/// never logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub id: String,
    pub title: String,
    pub username: Option<String>,
    pub urls: Vec<String>,
}

#[derive(Deserialize)]
struct RawUrl {
    #[serde(default)]
    href: String,
}

#[derive(Deserialize)]
struct RawItem {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    /// For Login items `op item list` puts the username here.
    #[serde(default)]
    additional_information: Option<String>,
    #[serde(default)]
    urls: Vec<RawUrl>,
}

/// Parse `op item list --categories Login --format json`.
pub fn parse_item_list(json: &str) -> Result<Vec<Login>, CredentialError> {
    let raw: Vec<RawItem> = serde_json::from_str(json).map_err(|_| CredentialError::Parse)?;
    Ok(raw
        .into_iter()
        .filter(|item| !item.id.is_empty())
        .map(|item| Login {
            id: item.id,
            title: item.title,
            username: item.additional_information.filter(|u| !u.is_empty()),
            urls: item
                .urls
                .into_iter()
                .map(|u| u.href)
                .filter(|h| !h.is_empty())
                .collect(),
        })
        .collect())
}

/// Username and password from one item. `Debug` hides both.
#[derive(Default)]
pub struct Credentials {
    pub username: Option<Zeroizing<String>>,
    pub password: Option<Zeroizing<String>>,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username.as_ref().map(|_| "<hidden>"))
            .field("password", &self.password.as_ref().map(|_| "<hidden>"))
            .finish()
    }
}

fn field_name(field: &Value) -> Option<String> {
    ["purpose", "label", "id"]
        .iter()
        .find_map(|key| field.get(*key).and_then(Value::as_str))
        .map(str::to_lowercase)
}

/// Parse `op item get <id> --fields label=username,label=password --reveal --format json`. With
/// two fields `op` prints an array; with one it prints a single object.
pub fn parse_fields(json: &str) -> Result<Credentials, CredentialError> {
    let value: Value = serde_json::from_str(json).map_err(|_| CredentialError::Parse)?;
    let fields: Vec<Value> = match value {
        Value::Array(list) => list,
        object @ Value::Object(_) => vec![object],
        _ => return Err(CredentialError::Parse),
    };
    let mut out = Credentials::default();
    for field in &fields {
        let Some(secret) = field.get("value").and_then(Value::as_str) else {
            continue;
        };
        if secret.is_empty() {
            continue;
        }
        match field_name(field).as_deref() {
            Some("username") => out.username = Some(Zeroizing::new(secret.to_string())),
            Some("password") => out.password = Some(Zeroizing::new(secret.to_string())),
            _ => {}
        }
    }
    if out.username.is_none() && out.password.is_none() {
        return Err(CredentialError::NoFields);
    }
    Ok(out)
}

/// Parse the output of `op item get <id> --otp`: the code, on one line.
pub fn parse_otp(stdout: &str) -> Option<Zeroizing<String>> {
    let code = stdout.trim();
    let valid = (4..=12).contains(&code.len()) && code.chars().all(|c| c.is_ascii_alphanumeric());
    valid.then(|| Zeroizing::new(code.to_string()))
}

// ---------------------------------------------------------------------------
// Matching
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchKind {
    ExactHost,
    SameDomain,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginMatch<'a> {
    pub login: &'a Login,
    pub kind: MatchKind,
}

struct Site {
    https: bool,
    host: String,
    /// eTLD+1, absent for IP addresses and single-label hosts.
    domain: Option<String>,
}

fn site(raw: &str) -> Option<Site> {
    let trimmed = raw.trim();
    let parsed = url::Url::parse(trimmed)
        .or_else(|_| url::Url::parse(&format!("https://{trimmed}")))
        .ok()?;
    let https = match parsed.scheme() {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    let (host, domain) = match parsed.host()? {
        url::Host::Domain(domain) => {
            let host = domain.trim_end_matches('.').to_lowercase();
            let registrable = psl::domain_str(&host).map(str::to_string);
            (host, registrable)
        }
        other => (other.to_string(), None),
    };
    Some(Site {
        https,
        host,
        domain,
    })
}

/// Logins whose address matches `page_url` (the top-level address Rust read from the webview,
/// never one the page reported): the same host first, then the same registrable domain. A page
/// on plain `http` only matches an item whose address is also `http`. Earlier entries of
/// `recent` (item ids, most recent first) come first within a kind, then the original order.
pub fn match_logins<'a>(
    page_url: &str,
    logins: &'a [Login],
    recent: &[String],
) -> Vec<LoginMatch<'a>> {
    let Some(page) = site(page_url) else {
        return Vec::new();
    };
    let mut found: Vec<(MatchKind, usize, usize, &Login)> = logins
        .iter()
        .enumerate()
        .filter_map(|(order, login)| {
            let kind = login
                .urls
                .iter()
                .filter_map(|raw| site(raw))
                .filter(|item| page.https || !item.https)
                .filter_map(|item| {
                    if item.host == page.host {
                        Some(MatchKind::ExactHost)
                    } else if page.domain.is_some() && item.domain == page.domain {
                        Some(MatchKind::SameDomain)
                    } else {
                        None
                    }
                })
                .min()?;
            let rank = recent
                .iter()
                .position(|id| *id == login.id)
                .unwrap_or(usize::MAX);
            Some((kind, rank, order, login))
        })
        .collect();
    found.sort_by_key(|(kind, rank, order, _)| (*kind, *rank, *order));
    found
        .into_iter()
        .map(|(kind, _, _, login)| LoginMatch { login, kind })
        .collect()
}

/// `scheme://host[:port]` of a page address in the form `location.origin` reports it.
pub fn origin_of(page_url: &str) -> Option<String> {
    let parsed = url::Url::parse(page_url.trim()).ok()?;
    matches!(parsed.scheme(), "http" | "https").then(|| parsed.origin().ascii_serialization())
}

/// The host of a page address, lower case, for the host-changed check.
pub fn host_of(page_url: &str) -> Option<String> {
    site(page_url).map(|s| s.host)
}

// ---------------------------------------------------------------------------
// Failures
// ---------------------------------------------------------------------------

/// Why an `op` call failed. This class is what gets logged and shown, never the stderr text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpFailure {
    NotInstalled,
    /// "Integrate with 1Password CLI" is off, or no account is set up.
    IntegrationOff,
    /// The 1Password app is locked or the Windows Hello prompt was dismissed.
    LockedOrDenied,
    TimedOut,
    ItemNotFound,
    Other,
}

impl OpFailure {
    /// What to tell the user, and how to fix it.
    pub fn advice(self) -> &'static str {
        match self {
            Self::NotInstalled => {
                "The 1Password CLI was not found. Install it with: winget install AgileBits.1Password.CLI"
            }
            Self::IntegrationOff => {
                "Turn on Settings > Developer > Integrate with 1Password CLI in the 1Password app, and make sure an account is signed in."
            }
            Self::LockedOrDenied => "1Password is locked or the approval was cancelled. Try again.",
            Self::TimedOut => "1Password did not answer in time. Unlock the app and try again.",
            Self::ItemNotFound => "That login is no longer in 1Password.",
            Self::Other => "1Password could not complete the request.",
        }
    }
}

/// Classify a failed `op` run from its stderr. The patterns are lower-case fragments; the text
/// itself is never kept.
pub fn classify_failure(stderr: &str) -> OpFailure {
    let text = stderr.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| text.contains(n));
    if has(&[
        "isn't an item",
        "could not be found",
        "no item found",
        "not found in vault",
    ]) {
        OpFailure::ItemNotFound
    } else if has(&[
        "authorization prompt dismissed",
        "authorization denied",
        "authorization timeout",
        "user cancelled",
        "locked",
    ]) {
        OpFailure::LockedOrDenied
    } else if has(&[
        "connect to desktop app",
        "desktop app",
        "integrat",
        "no accounts configured",
        "not signed in",
        "sign in",
    ]) {
        OpFailure::IntegrationOff
    } else {
        OpFailure::Other
    }
}

// ---------------------------------------------------------------------------
// Fill script
// ---------------------------------------------------------------------------

/// What to put into the page.
pub struct FillRequest<'a> {
    /// Origin (scheme, host, port) the fill was triggered on, from [`origin_of`]; the script
    /// refuses to run on any other origin or in a subframe.
    pub origin: &'a str,
    pub username: Option<&'a str>,
    pub password: Option<&'a str>,
    pub otp: Option<&'a str>,
    pub submit: bool,
}

/// `template` is `inject/fill.js`: a single function expression taking the payload. The payload
/// is JSON, so quotes, backslashes and `</script>` in a secret cannot break out of it. The result
/// holds secrets: run it once and drop it.
pub fn fill_script(template: &str, request: &FillRequest<'_>) -> Zeroizing<String> {
    let payload = Zeroizing::new(
        serde_json::json!({
            "origin": request.origin,
            "username": request.username,
            "password": request.password,
            "otp": request.otp,
            "submit": request.submit,
        })
        .to_string(),
    );
    Zeroizing::new(format!(
        "({})({});",
        template.trim().trim_end_matches(';'),
        *payload
    ))
}

// ---------------------------------------------------------------------------
// Guards
// ---------------------------------------------------------------------------

/// Rate limit and the short-lived "which login did the user pick" memory, per service.
#[derive(Debug, Default)]
pub struct FillGate {
    last_fill: HashMap<ServiceId, Instant>,
    picked: HashMap<ServiceId, (String, Instant)>,
}

impl FillGate {
    /// True when a fill may start now; records it. One fill per [`FILL_COOLDOWN`] per service.
    pub fn try_start(&mut self, id: ServiceId, now: Instant) -> bool {
        if self
            .last_fill
            .get(&id)
            .is_some_and(|last| now.saturating_duration_since(*last) < FILL_COOLDOWN)
        {
            return false;
        }
        self.last_fill.insert(id, now);
        true
    }

    /// Remember the login the user picked, for the next step of a multi-step sign-in.
    pub fn remember(&mut self, id: ServiceId, item_id: String, now: Instant) {
        self.picked.insert(id, (item_id, now));
    }

    /// The remembered login, while it is still fresh.
    pub fn recall(&self, id: ServiceId, now: Instant) -> Option<&str> {
        self.picked
            .get(&id)
            .filter(|(_, at)| now.saturating_duration_since(*at) < REMEMBER_FOR)
            .map(|(item, _)| item.as_str())
    }

    pub fn forget(&mut self, id: ServiceId) {
        self.last_fill.remove(&id);
        self.picked.remove(&id);
    }
}

/// In-memory copy of the login list so a fill does not list items every time. Never written to disk.
#[derive(Debug, Default)]
pub struct MetadataCache {
    entry: Option<(Instant, Vec<Login>)>,
}

impl MetadataCache {
    pub fn get(&self, now: Instant) -> Option<&[Login]> {
        self.entry
            .as_ref()
            .filter(|(at, _)| now.saturating_duration_since(*at) < METADATA_TTL)
            .map(|(_, logins)| logins.as_slice())
    }

    pub fn store(&mut self, logins: Vec<Login>, now: Instant) {
        self.entry = Some((now, logins));
    }

    pub fn clear(&mut self) {
        self.entry = None;
    }
}

// ---------------------------------------------------------------------------
// The `op` command line
// ---------------------------------------------------------------------------

/// Where logins come from. `op` is the only implementation for now; the Bitwarden CLI can be
/// added behind this later. Failures are classes, never the tool's own text.
pub trait CredentialProvider {
    /// Every Login item's metadata (no secrets). Callers cache it for [`METADATA_TTL`].
    fn list_logins(&self) -> Result<Vec<Login>, OpFailure>;
    /// Username and password of one item.
    fn get_login(&self, item_id: &str) -> Result<Credentials, OpFailure>;
    /// The current one-time code of one item.
    fn get_otp(&self, item_id: &str) -> Result<Zeroizing<String>, OpFailure>;
}

/// Whether `path` may be run as the 1Password CLI: a local absolute Windows path (drive letter,
/// not a network share) to a file named `op.exe`. Checked on text so it behaves the same on every
/// OS the tests run on.
pub fn op_path_acceptable(path: &str) -> bool {
    let path = path.trim();
    let bytes = path.as_bytes();
    let drive_absolute = bytes.len() > 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    let file = path.rsplit(['\\', '/']).next().unwrap_or("");
    drive_absolute && file.eq_ignore_ascii_case("op.exe") && !path.contains("..")
}

/// `op` 2.x is required (the JSON shapes and flags are not stable across majors).
pub const OP_MAJOR: u32 = 2;

fn with_account(mut args: Vec<String>, account: Option<&str>) -> Vec<String> {
    if let Some(account) = account.filter(|a| !a.is_empty()) {
        args.push("--account".into());
        args.push(account.into());
    }
    args
}

fn owned(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

pub fn args_version() -> Vec<String> {
    owned(&["--version"])
}

pub fn args_account_list() -> Vec<String> {
    owned(&["account", "list", "--format", "json"])
}

pub fn args_item_list(account: Option<&str>) -> Vec<String> {
    with_account(
        owned(&["item", "list", "--categories", "Login", "--format", "json"]),
        account,
    )
}

/// Username and password in one call. A one-time code cannot be combined with `--fields`, so it
/// has its own call ([`args_item_otp`]).
pub fn args_item_fields(item_id: &str, account: Option<&str>) -> Vec<String> {
    let mut args = owned(&["item", "get"]);
    args.push(item_id.into());
    args.extend(owned(&[
        "--fields",
        "label=username,label=password",
        "--reveal",
        "--format",
        "json",
    ]));
    with_account(args, account)
}

pub fn args_item_otp(item_id: &str, account: Option<&str>) -> Vec<String> {
    let mut args = owned(&["item", "get"]);
    args.push(item_id.into());
    args.push("--otp".into());
    with_account(args, account)
}

/// `(major, minor, patch)` from `op --version` output such as `2.30.0`.
pub fn parse_op_version(stdout: &str) -> Option<(u32, u32, u32)> {
    let text = stdout.trim().trim_start_matches('v');
    let mut parts = text
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty());
    let mut next = || parts.next()?.parse::<u32>().ok();
    Some((next()?, next().unwrap_or(0), next().unwrap_or(0)))
}

pub fn version_supported(version: (u32, u32, u32)) -> bool {
    version.0 == OP_MAJOR
}

/// A signed-in 1Password account as `op account list` reports it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Account {
    pub id: String,
    pub email: String,
    pub url: String,
}

#[derive(Deserialize)]
struct RawAccount {
    #[serde(default)]
    account_uuid: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    url: String,
}

/// Parse `op account list --format json`.
pub fn parse_accounts(json: &str) -> Result<Vec<Account>, CredentialError> {
    let raw: Vec<RawAccount> = serde_json::from_str(json).map_err(|_| CredentialError::Parse)?;
    Ok(raw
        .into_iter()
        .filter(|a| !a.account_uuid.is_empty())
        .map(|a| Account {
            id: a.account_uuid,
            email: a.email,
            url: a.url,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn login(id: &str, title: &str, urls: &[&str]) -> Login {
        Login {
            id: id.into(),
            title: title.into(),
            username: Some("alice@example.com".into()),
            urls: urls.iter().map(|u| (*u).into()).collect(),
        }
    }

    const LIST: &str = r#"[
      {"id":"a1","title":"Slack","version":3,"vault":{"id":"v1","name":"Personal"},"category":"LOGIN",
       "additional_information":"alice@example.com",
       "urls":[{"label":"website","primary":true,"href":"https://acme.slack.com/"}]},
      {"id":"b2","title":"No urls","category":"LOGIN"},
      {"id":"","title":"Broken"},
      {"id":"c3","title":"Extra fields are fine","unknown":{"x":1},"urls":[{"href":""},{"href":"example.com"}]}
    ]"#;

    #[test]
    fn parses_the_item_list_and_ignores_what_it_does_not_know() {
        let logins = parse_item_list(LIST).unwrap();
        assert_eq!(logins.len(), 3);
        assert_eq!(logins[0].username.as_deref(), Some("alice@example.com"));
        assert_eq!(logins[0].urls, ["https://acme.slack.com/"]);
        assert!(logins[1].urls.is_empty());
        assert_eq!(logins[2].urls, ["example.com"]);
        assert_eq!(parse_item_list("not json"), Err(CredentialError::Parse));
        assert_eq!(parse_item_list("[]").unwrap(), vec![]);
    }

    #[test]
    fn parses_one_or_two_fields_and_hides_secrets_in_debug() {
        let two = r#"[
          {"id":"username","type":"STRING","purpose":"USERNAME","label":"username","value":"alice"},
          {"id":"password","type":"CONCEALED","purpose":"PASSWORD","label":"password","value":"hunter2"}]"#;
        let creds = parse_fields(two).unwrap();
        assert_eq!(creds.username.as_deref().map(String::as_str), Some("alice"));
        assert_eq!(
            creds.password.as_deref().map(String::as_str),
            Some("hunter2")
        );
        let shown = format!("{creds:?}");
        assert!(
            !shown.contains("alice") && !shown.contains("hunter2"),
            "{shown}"
        );

        let one = r#"{"id":"password","label":"password","value":"only-pw"}"#;
        let creds = parse_fields(one).unwrap();
        assert!(creds.username.is_none());
        assert_eq!(
            creds.password.as_deref().map(String::as_str),
            Some("only-pw")
        );

        assert_eq!(
            parse_fields(r#"[{"label":"note","value":"x"}]"#).err(),
            Some(CredentialError::NoFields)
        );
        assert_eq!(
            parse_fields(r#"[{"label":"password","value":""}]"#).err(),
            Some(CredentialError::NoFields)
        );
        assert_eq!(parse_fields("nope").err(), Some(CredentialError::Parse));
        assert_eq!(parse_fields("42").err(), Some(CredentialError::Parse));
    }

    #[test]
    fn otp_must_look_like_a_code() {
        assert_eq!(
            parse_otp("123456\n").as_deref().map(String::as_str),
            Some("123456")
        );
        assert!(parse_otp("").is_none());
        assert!(parse_otp("12").is_none());
        assert!(parse_otp("[ERROR] 2024 something went wrong").is_none());
    }

    #[test]
    fn exact_host_beats_same_domain_and_unrelated_sites_never_match() {
        let logins = vec![
            login("dom", "Main", &["https://slack.com/"]),
            login("exact", "Acme", &["https://acme.slack.com/signin"]),
            login("other", "Other", &["https://slack.com.evil.example/"]),
            login("lookalike", "Lookalike", &["https://notslack.com/"]),
        ];
        let found = match_logins("https://acme.slack.com/ssb", &logins, &[]);
        let ids: Vec<&str> = found.iter().map(|m| m.login.id.as_str()).collect();
        assert_eq!(ids, ["exact", "dom"]);
        assert_eq!(found[0].kind, MatchKind::ExactHost);
        assert_eq!(found[1].kind, MatchKind::SameDomain);
    }

    #[test]
    fn public_suffixes_do_not_make_unrelated_sites_match() {
        let logins = vec![login("a", "A", &["https://alice.github.io/"])];
        // github.io is a public suffix: bob.github.io is a different site.
        assert!(match_logins("https://bob.github.io/", &logins, &[]).is_empty());
        let co_uk = vec![login("a", "A", &["https://shop.example.co.uk/"])];
        assert_eq!(
            match_logins("https://www.example.co.uk/", &co_uk, &[]).len(),
            1
        );
        assert!(match_logins("https://www.other.co.uk/", &co_uk, &[]).is_empty());
    }

    #[test]
    fn plain_http_pages_only_match_http_items_and_ip_hosts_match_exactly() {
        let logins = vec![
            login("https", "S", &["https://example.com/"]),
            login("http", "P", &["http://example.com/"]),
            login("ip", "Router", &["http://192.168.1.1/"]),
        ];
        let ids = |url: &str| -> Vec<String> {
            match_logins(url, &logins, &[])
                .iter()
                .map(|m| m.login.id.clone())
                .collect()
        };
        assert_eq!(ids("http://example.com/"), ["http"]);
        assert_eq!(ids("https://example.com/"), ["https", "http"]);
        assert_eq!(ids("http://192.168.1.1/login"), ["ip"]);
        assert!(ids("http://192.168.2.1/").is_empty());
        assert!(ids("file:///c:/x.html").is_empty());
        assert!(ids("not a url at all").is_empty());
    }

    #[test]
    fn recently_used_logins_come_first_within_a_kind() {
        let logins = vec![
            login("one", "One", &["https://example.com/"]),
            login("two", "Two", &["https://example.com/"]),
            login("three", "Three", &["https://example.com/"]),
        ];
        let ids = |recent: &[&str]| -> Vec<String> {
            let recent: Vec<String> = recent.iter().map(|s| (*s).into()).collect();
            match_logins("https://example.com/", &logins, &recent)
                .iter()
                .map(|m| m.login.id.clone())
                .collect()
        };
        assert_eq!(ids(&[]), ["one", "two", "three"]);
        assert_eq!(ids(&["three", "two"]), ["three", "two", "one"]);
    }

    #[test]
    fn origin_matches_what_location_origin_reports() {
        assert_eq!(
            origin_of("https://Acme.Slack.com:443/x?y").as_deref(),
            Some("https://acme.slack.com")
        );
        assert_eq!(
            origin_of("http://localhost:8080/").as_deref(),
            Some("http://localhost:8080")
        );
        assert_eq!(origin_of("javascript:alert(1)"), None);
    }

    #[test]
    fn host_of_lowercases_and_strips_the_trailing_dot() {
        assert_eq!(
            host_of("https://Acme.Slack.com./x").as_deref(),
            Some("acme.slack.com")
        );
        assert_eq!(host_of("javascript:alert(1)"), None);
    }

    #[test]
    fn failures_are_classified_without_keeping_the_text() {
        let cases = [
            (
                "[ERROR] 2024/01/01 \"x\" isn't an item in any vault",
                OpFailure::ItemNotFound,
            ),
            (
                "[ERROR] authorization prompt dismissed, please try again",
                OpFailure::LockedOrDenied,
            ),
            ("[ERROR] 1Password is locked", OpFailure::LockedOrDenied),
            (
                "[ERROR] couldn't connect to desktop app",
                OpFailure::IntegrationOff,
            ),
            (
                "[ERROR] no accounts configured for use with 1Password CLI",
                OpFailure::IntegrationOff,
            ),
            ("something odd", OpFailure::Other),
            ("", OpFailure::Other),
        ];
        for (stderr, want) in cases {
            assert_eq!(classify_failure(stderr), want, "{stderr}");
        }
        assert!(OpFailure::NotInstalled.advice().contains("winget"));
        assert!(
            OpFailure::IntegrationOff
                .advice()
                .contains("Integrate with 1Password CLI")
        );
    }

    #[test]
    fn the_fill_script_escapes_hostile_secrets() {
        let template = "(p) => { window.__got = p; }";
        let nasty = "a\"b\\c</script>'\n\u{2028}";
        let script = fill_script(
            template,
            &FillRequest {
                origin: "https://acme.slack.com",
                username: Some("alice"),
                password: Some(nasty),
                otp: None,
                submit: false,
            },
        );
        assert!(script.starts_with("((p) => { window.__got = p; })({"));
        assert!(script.ends_with("});"));
        // The payload is the only JSON object in the script and parses back to the same secret.
        let start = script.find("})({").unwrap() + 3;
        let json = &script[start..script.len() - 2];
        let back: Value = serde_json::from_str(json).unwrap();
        assert_eq!(back["password"], nasty);
        assert_eq!(back["origin"], "https://acme.slack.com");
        assert_eq!(back["otp"], Value::Null);
        assert_eq!(back["submit"], false);
        // No raw newline or quote can end the string literal early.
        assert!(!json.contains('\n'));
    }

    #[test]
    fn one_fill_per_cooldown_and_picks_expire() {
        let id = ServiceId::now_v7();
        let other = ServiceId::now_v7();
        let t0 = Instant::now();
        let mut gate = FillGate::default();
        assert!(gate.try_start(id, t0));
        assert!(!gate.try_start(id, t0 + Duration::from_secs(1)));
        assert!(
            gate.try_start(other, t0 + Duration::from_secs(1)),
            "per service"
        );
        assert!(gate.try_start(id, t0 + FILL_COOLDOWN));

        gate.remember(id, "item-1".into(), t0);
        assert_eq!(
            gate.recall(id, t0 + Duration::from_secs(119)),
            Some("item-1")
        );
        assert_eq!(gate.recall(id, t0 + REMEMBER_FOR), None);
        gate.forget(id);
        assert_eq!(gate.recall(id, t0), None);
    }

    #[test]
    fn metadata_is_cached_for_ten_minutes() {
        let t0 = Instant::now();
        let mut cache = MetadataCache::default();
        assert!(cache.get(t0).is_none());
        cache.store(vec![login("a", "A", &[])], t0);
        assert_eq!(
            cache.get(t0 + Duration::from_secs(599)).map(<[Login]>::len),
            Some(1)
        );
        assert!(cache.get(t0 + METADATA_TTL).is_none());
        cache.clear();
        assert!(cache.get(t0).is_none());
    }

    #[test]
    fn builds_the_op_command_lines() {
        assert_eq!(args_version(), ["--version"]);
        assert_eq!(
            args_item_list(Some("ACCT")),
            [
                "item",
                "list",
                "--categories",
                "Login",
                "--format",
                "json",
                "--account",
                "ACCT"
            ]
        );
        assert_eq!(
            args_item_list(None).last().map(String::as_str),
            Some("json")
        );
        assert_eq!(
            args_item_list(Some("")).len(),
            6,
            "an empty account adds nothing"
        );
        let fields = args_item_fields("abc123", Some("ACCT"));
        assert_eq!(&fields[..3], ["item", "get", "abc123"]);
        assert!(fields.contains(&"--reveal".to_string()));
        assert!(
            fields
                .windows(2)
                .any(|w| w == ["--fields", "label=username,label=password"])
        );
        assert!(
            !fields.contains(&"--otp".to_string()),
            "otp has its own call"
        );
        assert_eq!(
            args_item_otp("abc123", None),
            ["item", "get", "abc123", "--otp"]
        );
        // An item id is one argument: nothing in it can add flags.
        let sneaky = args_item_otp("x --reveal", None);
        assert_eq!(sneaky[2], "x --reveal");
        assert_eq!(sneaky.len(), 4);
    }

    #[test]
    fn only_a_local_absolute_op_exe_is_runnable() {
        for ok in [
            r"C:\Program Files\1Password CLI\op.exe",
            "d:/tools/OP.EXE",
            r" C:\x\op.exe ",
        ] {
            assert!(op_path_acceptable(ok), "{ok}");
        }
        for bad in [
            "",
            "op.exe",
            r"..\op.exe",
            r"\\server\share\op.exe",
            "//server/share/op.exe",
            r"C:\x\evil.exe",
            r"C:\x\op.exe.bat",
            r"C:\x\..\op.exe",
            "C:op.exe",
            r"C:\",
        ] {
            assert!(!op_path_acceptable(bad), "{bad}");
        }
    }

    #[test]
    fn reads_op_versions_and_requires_2x() {
        assert_eq!(
            parse_op_version(
                "2.30.0
"
            ),
            Some((2, 30, 0))
        );
        assert_eq!(parse_op_version("v2.4.1"), Some((2, 4, 1)));
        assert_eq!(parse_op_version("2.18"), Some((2, 18, 0)));
        assert_eq!(parse_op_version("garbage"), None);
        assert!(version_supported((2, 0, 0)));
        assert!(!version_supported((1, 12, 4)));
        assert!(!version_supported((3, 0, 0)));
    }

    #[test]
    fn parses_the_account_list() {
        let json = r#"[{"url":"my.1password.com","email":"a@b.c","user_uuid":"U","account_uuid":"ACCT1"},
                       {"url":"x","email":"no id"}]"#;
        let accounts = parse_accounts(json).unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].id, "ACCT1");
        assert_eq!(parse_accounts("[]").unwrap(), vec![]);
        assert_eq!(parse_accounts("nope"), Err(CredentialError::Parse));
    }
}
