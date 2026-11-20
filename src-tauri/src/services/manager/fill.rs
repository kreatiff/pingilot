//! 1Password fill, the UI-thread half (M6-3). A child of `manager` so it can reach the host and
//! the manager's private state. The worker threads that run `op` live in `runtime::fill_flow`;
//! they only ever hand results back to this side on the UI thread.
//!
//! Rules from the spec that this file enforces:
//! - the page address always comes from the browser (`current_url`), never from the page;
//! - the address is read again right before the script runs, and the fill is dropped if the
//!   origin changed since the user acted;
//! - at most one fill per service every 2 s;
//! - the picker and bar only get titles, usernames and a host, never secrets.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use pingilot_core::ServiceId;
use pingilot_core::credentials::{self, FillGate, Login, MetadataCache};
use pingilot_core::host::WebviewHost;
use serde::Serialize;

use super::ServiceManager;
use crate::state::AppState;

/// What `login-detect.js` last reported for a service's current page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoginForm {
    pub password: bool,
    pub otp: bool,
}

#[derive(Default)]
pub struct FillState {
    gate: FillGate,
    cache: MetadataCache,
    forms: HashMap<ServiceId, LoginForm>,
    /// What the picker offered: the origin it was matched for and the item ids, so only one of
    /// those can be chosen, and only while the page is still on that origin.
    picks: HashMap<ServiceId, (FillTarget, String, Vec<String>)>,
    /// Item ids the user filled with lately, most recent first.
    recent: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    pub id: String,
    pub title: String,
    pub username: Option<String>,
}

impl From<&Login> for Candidate {
    fn from(login: &Login) -> Self {
        Self {
            id: login.id.clone(),
            title: login.title.clone(),
            username: login.username.clone(),
        }
    }
}

/// What the sidebar shows for a service. No secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum BarState {
    Hidden,
    /// A login form is on the page. `count` is known once the login list has been fetched.
    Available {
        host: String,
        count: Option<usize>,
    },
    Waiting,
    Pick {
        host: String,
        candidates: Vec<Candidate>,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BarEvent {
    pub service_id: ServiceId,
    #[serde(flatten)]
    pub state: BarState,
}

/// Which window a fill goes into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillTarget {
    /// The service's own page.
    Main,
    /// A sign-in popup window the service opened (Google, Microsoft).
    Popup,
}

/// Everything a fill needs that is read on the UI thread.
#[derive(Debug, Clone)]
pub struct FillContext {
    pub target: FillTarget,
    pub url: String,
    pub origin: String,
    pub host: String,
    pub want_otp: bool,
    pub op_path: Option<PathBuf>,
    pub account: Option<String>,
    pub submit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillRefusal {
    /// 1Password is off in Settings, or off for this service.
    Off,
    /// The service is not the visible one, or has no page.
    NoPage,
    /// Not an http(s) page.
    Unsupported,
    /// The page moved to another origin between the click and the fill.
    PageChanged,
}

impl FillRefusal {
    pub fn message(self) -> &'static str {
        match self {
            Self::Off => "1Password is off. Turn it on in Settings > Passwords.",
            Self::NoPage => "There is no page to fill.",
            Self::Unsupported => "1Password only fills web pages.",
            Self::PageChanged => "The page changed, so nothing was filled. Try again.",
        }
    }
}

impl<H: WebviewHost> ServiceManager<H> {
    /// A login form appeared (or went away) on `id`'s page. Returns what the bar should show.
    pub fn note_login_form(
        &mut self,
        state: &AppState,
        id: ServiceId,
        form: LoginForm,
        now: Instant,
    ) -> BarState {
        if !fill_enabled(state, id) {
            return BarState::Hidden;
        }
        if form == LoginForm::default() {
            self.fill.forms.remove(&id);
            return BarState::Hidden;
        }
        self.fill.forms.insert(id, form);
        let Some(url) = self.host.current_url(id) else {
            return BarState::Hidden;
        };
        let Some(host) = credentials::host_of(&url) else {
            return BarState::Hidden;
        };
        let count = self
            .fill
            .cache
            .get(now)
            .map(|logins| credentials::match_logins(&url, logins, &self.fill.recent).len());
        if count == Some(0) {
            return BarState::Hidden;
        }
        BarState::Available { host, count }
    }

    /// The page navigated: whatever was known about its form no longer applies.
    pub fn clear_login_form(&mut self, id: ServiceId) {
        self.fill.forms.remove(&id);
        self.fill.picks.remove(&id);
    }

    /// Forget everything about a service (removed or disabled).
    pub fn forget_fill(&mut self, id: ServiceId) {
        self.clear_login_form(id);
        self.fill.gate.forget(id);
    }

    pub fn fill_context(
        &self,
        state: &AppState,
        id: ServiceId,
    ) -> Result<FillContext, FillRefusal> {
        if !fill_enabled(state, id) {
            return Err(FillRefusal::Off);
        }
        if self.active != Some(id) || !state.lifecycle(id).has_webview() {
            return Err(FillRefusal::NoPage);
        }
        let url = self.host.current_url(id).ok_or(FillRefusal::NoPage)?;
        let origin = credentials::origin_of(&url).ok_or(FillRefusal::Unsupported)?;
        let host = credentials::host_of(&url).ok_or(FillRefusal::Unsupported)?;
        let settings = state.read_config().settings.onepassword.clone();
        Ok(FillContext {
            target: FillTarget::Main,
            url,
            origin,
            host,
            want_otp: self.fill.forms.get(&id).is_some_and(|f| f.otp),
            op_path: settings.op_path,
            account: settings.account_id,
            submit: settings.submit_after_fill,
        })
    }

    /// Like [`Self::fill_context`] for the service's sign-in popup. A popup has no login-form
    /// detector, so a one-time code is always fetched too (in parallel, so it costs no extra wait).
    pub fn fill_context_popup(
        &self,
        state: &AppState,
        id: ServiceId,
    ) -> Result<FillContext, FillRefusal> {
        if !fill_enabled(state, id) {
            return Err(FillRefusal::Off);
        }
        let url = self.host.popup_url(id).ok_or(FillRefusal::NoPage)?;
        let origin = credentials::origin_of(&url).ok_or(FillRefusal::Unsupported)?;
        let host = credentials::host_of(&url).ok_or(FillRefusal::Unsupported)?;
        let settings = state.read_config().settings.onepassword.clone();
        Ok(FillContext {
            target: FillTarget::Popup,
            url,
            origin,
            host,
            want_otp: true,
            op_path: settings.op_path,
            account: settings.account_id,
            submit: settings.submit_after_fill,
        })
    }

    /// A status in the popup's title bar while `op` works (`None` clears it).
    pub fn set_popup_status(&mut self, id: ServiceId, status: Option<&str>) {
        self.host.set_popup_status(id, status);
    }

    pub fn cached_logins(&self, now: Instant) -> Option<Vec<Login>> {
        self.fill.cache.get(now).map(<[Login]>::to_vec)
    }

    pub fn store_logins(&mut self, logins: Vec<Login>, now: Instant) {
        self.fill.cache.store(logins, now);
    }

    pub fn matching_logins(&self, url: &str, logins: &[Login]) -> Vec<Login> {
        credentials::match_logins(url, logins, &self.fill.recent)
            .into_iter()
            .map(|m| m.login.clone())
            .collect()
    }

    /// True when a fill may start now (and records it): one per service every 2 s.
    pub fn begin_fill(&mut self, id: ServiceId, now: Instant) -> bool {
        self.fill.gate.try_start(id, now)
    }

    /// Remember the chosen login for the next step of a multi-step sign-in, and move it to the
    /// front of the recent list.
    pub fn remember_pick(&mut self, id: ServiceId, item_id: &str, now: Instant) {
        self.fill.gate.remember(id, item_id.to_string(), now);
        self.fill.recent.retain(|r| r != item_id);
        self.fill.recent.insert(0, item_id.to_string());
        self.fill.recent.truncate(20);
    }

    pub fn recall_pick(&self, id: ServiceId, now: Instant) -> Option<String> {
        self.fill.gate.recall(id, now).map(str::to_string)
    }

    pub fn offer_picks(
        &mut self,
        id: ServiceId,
        origin: &str,
        target: FillTarget,
        item_ids: Vec<String>,
    ) {
        self.fill
            .picks
            .insert(id, (target, origin.to_string(), item_ids));
    }

    /// Where the open picker's choice will go.
    pub fn pick_target(&self, id: ServiceId) -> Option<FillTarget> {
        self.fill.picks.get(&id).map(|(target, _, _)| *target)
    }

    /// The picker offered this item for `origin`. Anything else the UI sends, or a pick made after
    /// the page moved to another origin, is refused.
    pub fn pick_was_offered(&self, id: ServiceId, origin: &str, item_id: &str) -> bool {
        self.fill
            .picks
            .get(&id)
            .is_some_and(|(_, offered_origin, items)| {
                offered_origin == origin && items.iter().any(|o| o == item_id)
            })
    }

    pub fn finish_pick(&mut self, id: ServiceId) {
        self.fill.picks.remove(&id);
    }

    /// Run the fill script, but only if the page is still on the origin the user acted on.
    pub fn deliver_fill(
        &mut self,
        id: ServiceId,
        expected_origin: &str,
        script: &str,
        target: FillTarget,
    ) -> Result<(), FillRefusal> {
        let url = match target {
            FillTarget::Main => self.host.current_url(id),
            FillTarget::Popup => self.host.popup_url(id),
        };
        let now = url.and_then(|url| credentials::origin_of(&url));
        if now.as_deref() != Some(expected_origin) {
            return Err(FillRefusal::PageChanged);
        }
        match target {
            FillTarget::Main => self.host.execute_script(id, script),
            FillTarget::Popup => self.host.execute_popup_script(id, script),
        }
        .map_err(|_| FillRefusal::NoPage)
    }
}

/// 1Password is on in Settings and this service has fill switched on.
fn fill_enabled(state: &AppState, id: ServiceId) -> bool {
    let config = state.read_config();
    config.settings.onepassword.enabled
        && config
            .services
            .iter()
            .any(|s| s.id == id && s.enabled && s.autofill)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use pingilot_core::config::{Config, ServiceConfig, Workspace};
    use pingilot_core::host::{FakeHost, HostCall, Rect};

    use super::super::no_sink;
    use super::*;

    struct Fixture {
        state: AppState,
        manager: ServiceManager<FakeHost>,
        id: ServiceId,
        _dir: tempfile::TempDir,
    }

    fn fixture(enabled: bool) -> Fixture {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let mut config = Config::default();
        config.settings.onepassword.enabled = enabled;
        let svc = ServiceConfig::new("custom", "Acme", "https://acme.slack.com/");
        let id = svc.id;
        let mut ws = Workspace::new("Home");
        ws.service_ids.push(id);
        config.services.push(svc);
        config.workspaces.push(ws);
        pingilot_core::config::save(&path, &config).expect("save");
        let state = AppState::load(path);
        let mut manager = ServiceManager::new(
            FakeHost::default(),
            Rect {
                x: 64.0,
                y: 0.0,
                width: 1000.0,
                height: 700.0,
            },
        );
        manager.activate(&state, id, no_sink());
        manager
            .host
            .urls
            .insert(id, "https://acme.slack.com/signin".into());
        Fixture {
            state,
            manager,
            id,
            _dir: dir,
        }
    }

    fn login(id: &str, url: &str) -> Login {
        Login {
            id: id.into(),
            title: format!("Login {id}"),
            username: Some("alice".into()),
            urls: vec![url.into()],
        }
    }

    const FORM: LoginForm = LoginForm {
        password: true,
        otp: false,
    };

    #[test]
    fn nothing_happens_while_1password_is_off() {
        let mut f = fixture(false);
        assert_eq!(
            f.manager.fill_context(&f.state, f.id).err(),
            Some(FillRefusal::Off)
        );
        let bar = f
            .manager
            .note_login_form(&f.state, f.id, FORM, Instant::now());
        assert_eq!(bar, BarState::Hidden);
    }

    #[test]
    fn the_bar_appears_for_a_form_and_counts_matches_once_the_list_is_known() {
        let mut f = fixture(true);
        let now = Instant::now();
        let bar = f.manager.note_login_form(&f.state, f.id, FORM, now);
        assert_eq!(
            bar,
            BarState::Available {
                host: "acme.slack.com".into(),
                count: None
            }
        );
        f.manager.store_logins(
            vec![
                login("a", "https://acme.slack.com/"),
                login("b", "https://slack.com/"),
                login("c", "https://other.example/"),
            ],
            now,
        );
        assert_eq!(
            f.manager.note_login_form(&f.state, f.id, FORM, now),
            BarState::Available {
                host: "acme.slack.com".into(),
                count: Some(2)
            }
        );
        f.manager
            .store_logins(vec![login("c", "https://other.example/")], now);
        assert_eq!(
            f.manager.note_login_form(&f.state, f.id, FORM, now),
            BarState::Hidden
        );
        // The form went away.
        assert_eq!(
            f.manager
                .note_login_form(&f.state, f.id, LoginForm::default(), now),
            BarState::Hidden
        );
    }

    #[test]
    fn the_context_comes_from_the_browsers_address_and_only_for_the_visible_service() {
        let mut f = fixture(true);
        f.manager.note_login_form(
            &f.state,
            f.id,
            LoginForm {
                password: true,
                otp: true,
            },
            Instant::now(),
        );
        let ctx = f.manager.fill_context(&f.state, f.id).expect("context");
        assert_eq!(ctx.origin, "https://acme.slack.com");
        assert_eq!(ctx.host, "acme.slack.com");
        assert!(ctx.want_otp);

        f.manager.host.urls.insert(f.id, "chrome://settings".into());
        assert_eq!(
            f.manager.fill_context(&f.state, f.id).err(),
            Some(FillRefusal::Unsupported)
        );
        f.manager.host.urls.remove(&f.id);
        assert_eq!(
            f.manager.fill_context(&f.state, f.id).err(),
            Some(FillRefusal::NoPage)
        );

        f.manager.active = None;
        assert_eq!(
            f.manager.fill_context(&f.state, f.id).err(),
            Some(FillRefusal::NoPage)
        );
    }

    #[test]
    fn a_fill_is_dropped_when_the_origin_changed_since_the_click() {
        let mut f = fixture(true);
        let ctx = f.manager.fill_context(&f.state, f.id).expect("context");

        // Same origin, different path: fine.
        f.manager
            .host
            .urls
            .insert(f.id, "https://acme.slack.com/other".into());
        assert_eq!(
            f.manager
                .deliver_fill(f.id, &ctx.origin, "fill()", FillTarget::Main),
            Ok(())
        );
        assert!(
            f.manager
                .host
                .calls
                .contains(&HostCall::ExecuteScript(f.id, "fill()".into()))
        );

        // Redirected to another host, another scheme, another port: refused, nothing runs.
        for moved in [
            "https://evil.example/",
            "http://acme.slack.com/",
            "https://acme.slack.com:8443/",
        ] {
            f.manager.host.calls.clear();
            f.manager.host.urls.insert(f.id, moved.into());
            assert_eq!(
                f.manager
                    .deliver_fill(f.id, &ctx.origin, "fill()", FillTarget::Main),
                Err(FillRefusal::PageChanged),
                "{moved}"
            );
            assert!(f.manager.host.calls.is_empty(), "{moved}");
        }
    }

    #[test]
    fn picks_are_limited_to_what_was_offered_and_rate_limited() {
        let mut f = fixture(true);
        let now = Instant::now();
        let origin = "https://acme.slack.com";
        f.manager
            .offer_picks(f.id, origin, FillTarget::Main, vec!["a".into(), "b".into()]);
        assert!(f.manager.pick_was_offered(f.id, origin, "a"));
        assert!(!f.manager.pick_was_offered(f.id, origin, "zzz"));
        assert!(
            !f.manager
                .pick_was_offered(f.id, "https://evil.example", "a"),
            "the page moved to another origin since the picker opened"
        );
        f.manager.finish_pick(f.id);
        assert!(!f.manager.pick_was_offered(f.id, origin, "a"));

        assert!(f.manager.begin_fill(f.id, now));
        assert!(!f.manager.begin_fill(f.id, now + Duration::from_secs(1)));
        assert!(f.manager.begin_fill(f.id, now + Duration::from_secs(2)));

        f.manager.remember_pick(f.id, "b", now);
        assert_eq!(
            f.manager
                .recall_pick(f.id, now + Duration::from_secs(60))
                .as_deref(),
            Some("b")
        );
        assert_eq!(
            f.manager.recall_pick(f.id, now + Duration::from_secs(121)),
            None
        );
    }

    #[test]
    fn navigating_forgets_the_form_but_keeps_the_rate_limit() {
        let mut f = fixture(true);
        let now = Instant::now();
        f.manager.note_login_form(
            &f.state,
            f.id,
            LoginForm {
                password: true,
                otp: true,
            },
            now,
        );
        f.manager.offer_picks(
            f.id,
            "https://acme.slack.com",
            FillTarget::Main,
            vec!["a".into()],
        );
        assert!(f.manager.begin_fill(f.id, now));
        f.manager.clear_login_form(f.id);
        assert!(
            !f.manager
                .fill_context(&f.state, f.id)
                .expect("context")
                .want_otp
        );
        assert!(
            !f.manager
                .pick_was_offered(f.id, "https://acme.slack.com", "a")
        );
        assert!(!f.manager.begin_fill(f.id, now));
    }

    #[test]
    fn the_manager_side_of_a_fill_logs_no_secrets_titles_or_addresses_paths() {
        const SECRET_SCRIPT: &str = "fill('p@ss-W0rd-77')";
        let mut f = fixture(true);
        let now = Instant::now();
        let (_, logs) = crate::test_support::capture_logs(|| {
            f.manager.note_login_form(
                &f.state,
                f.id,
                LoginForm {
                    password: true,
                    otp: true,
                },
                now,
            );
            f.manager.store_logins(
                vec![login("secret-item-id", "https://acme.slack.com/")],
                now,
            );
            let ctx = f.manager.fill_context(&f.state, f.id);
            let _ = f.manager.matching_logins(
                "https://acme.slack.com/signin?token=SEKRIT",
                &f.manager.cached_logins(now).unwrap_or_default(),
            );
            let origin = ctx.map(|c| c.origin).unwrap_or_default();
            let _ = f
                .manager
                .deliver_fill(f.id, &origin, SECRET_SCRIPT, FillTarget::Main);
            f.manager
                .host
                .urls
                .insert(f.id, "https://evil.example/path?token=SEKRIT".into());
            let _ = f
                .manager
                .deliver_fill(f.id, &origin, SECRET_SCRIPT, FillTarget::Main);
        });
        for secret in [
            "p@ss-W0rd-77",
            "SEKRIT",
            "secret-item-id",
            "Login secret-item-id",
            "alice",
        ] {
            assert!(
                !logs.contains(secret),
                "the log leaks {secret:?}:
{logs}"
            );
        }
    }

    #[test]
    fn a_popup_fill_uses_the_popups_address_and_window_only() {
        let mut f = fixture(true);
        // No popup open: nothing to fill, even though the service page is.
        assert_eq!(
            f.manager.fill_context_popup(&f.state, f.id).err(),
            Some(FillRefusal::NoPage)
        );

        f.manager
            .host
            .popup_urls
            .insert(f.id, "https://accounts.google.com/signin/v2".into());
        let ctx = f
            .manager
            .fill_context_popup(&f.state, f.id)
            .expect("popup context");
        assert_eq!(ctx.target, FillTarget::Popup);
        assert_eq!(ctx.origin, "https://accounts.google.com");
        assert!(
            ctx.want_otp,
            "a popup has no detector, so the code is always fetched"
        );

        // The script goes to the popup, not to the service page.
        assert_eq!(
            f.manager
                .deliver_fill(f.id, &ctx.origin, "fill()", FillTarget::Popup),
            Ok(())
        );
        assert!(
            f.manager
                .host
                .calls
                .contains(&HostCall::ExecutePopupScript(f.id, "fill()".into()))
        );
        assert!(
            !f.manager
                .host
                .calls
                .contains(&HostCall::ExecuteScript(f.id, "fill()".into()))
        );

        // The popup moved to another origin: dropped.
        f.manager.host.calls.clear();
        f.manager
            .host
            .popup_urls
            .insert(f.id, "https://evil.example/".into());
        assert_eq!(
            f.manager
                .deliver_fill(f.id, &ctx.origin, "fill()", FillTarget::Popup),
            Err(FillRefusal::PageChanged)
        );
        // The popup closed: dropped too.
        f.manager.host.popup_urls.remove(&f.id);
        assert_eq!(
            f.manager
                .deliver_fill(f.id, &ctx.origin, "fill()", FillTarget::Popup),
            Err(FillRefusal::PageChanged)
        );
        assert!(f.manager.host.calls.is_empty());

        // 1Password off: refused for popups as well.
        let off = fixture(false);
        assert_eq!(
            off.manager.fill_context_popup(&off.state, off.id).err(),
            Some(FillRefusal::Off)
        );
    }

    #[test]
    fn a_picker_remembers_where_its_choice_goes() {
        let mut f = fixture(true);
        f.manager.offer_picks(
            f.id,
            "https://accounts.google.com",
            FillTarget::Popup,
            vec!["a".into()],
        );
        assert_eq!(f.manager.pick_target(f.id), Some(FillTarget::Popup));
        f.manager.finish_pick(f.id);
        assert_eq!(f.manager.pick_target(f.id), None);
    }
}
