//! `ServiceManager` (M1): owns one `ServiceRuntime` per service, applies
//! `pingilot_core::lifecycle::transition` and performs the resulting effects
//! through a `WebviewHost` (real: `pingilot_win`, tests: `FakeHost`).
//!
//! Responsibilities (SPEC "Service lifecycle and isolation"):
//! - create service webviews in their named profile, inside the single shared environment;
//! - keep bounds right of the rail on resize, DPI change and rail width change;
//! - hidden webviews set `IsVisible = false` (required for `TrySuspend`);
//! - startup: last active service first, then notifications-on services every 500 ms
//!   (notification preloading is M2/M3, once badges exist; M1 only loads the one service).
//!
//! `ServiceManager<H>` itself is generic and holds no Tauri or COM state, so
//! it's unit-tested here with `pingilot_core::host::FakeHost`. The real
//! `pingilot_win::host::Host` isn't `Send` (it owns WebView2 COM objects),
//! so it can't live in Tauri's `.manage()` state; the Windows-only
//! `runtime` submodule below keeps the live `ServiceManager<Host>` in a
//! thread-local instead, matching SPEC "Threading rules" (every WebView2
//! call stays on the UI thread).

use std::time::{Instant, SystemTime};

use pingilot_core::ServiceId;
#[cfg(test)]
use pingilot_core::config::{Decision, NotificationPrefs, PermissionKind};
use pingilot_core::config::{ServiceConfig, Workspace};
use pingilot_core::host::{HostEvent, HostEventSink, Rect, WebviewHost, WebviewSpec};
use pingilot_core::inbox::NewEntry;
use pingilot_core::lifecycle::{self, Effect, Lifecycle};
use pingilot_core::navigation::ALLOWED_APP_SCHEMES;
use pingilot_core::notify::{SuppressReason, ToastSpec, display_text};

use crate::bridge::{BridgeEffect, BridgeTracker};
use crate::notify::{
    ClickAction, NotificationManager, NotificationSource, NotifyOutcome, local_minute_of_day,
};
use crate::state::{AppState, PendingPermissionPrompt};

pub mod edit;
pub mod fill;
pub mod resource;
pub mod shortcuts;

pub struct ServiceManager<H: WebviewHost> {
    host: H,
    active: Option<ServiceId>,
    bounds: Rect,
    modal_open: bool,
    window_focused: bool,
    bridge: BridgeTracker,
    notify: NotificationManager,
    pending_toasts: Vec<(u64, ServiceId, ToastSpec)>,
    pending_external_urls: Vec<String>,
    /// Links a rule sent to a service: (target, url). Drained by the runtime, which
    /// activates the target and loads the url there.
    pending_link_routes: Vec<(ServiceId, String)>,
    /// Url a not-yet-loaded service should start on instead of its own address (one use).
    start_url_override: std::cell::RefCell<std::collections::BTreeMap<ServiceId, String>>,
    pending_prompts: Vec<PendingPermissionPrompt>,
    pending_taskbar_flashes: u32,
    res: resource::ResourceState,
    fill: fill::FillState,
    /// Logical px reserved at the top of the service area for a UI banner.
    top_inset: f64,
    /// Whether the app is showing dark right now (resolved from the theme setting and Windows).
    dark_mode: bool,
}

impl<H: WebviewHost> ServiceManager<H> {
    pub fn new(host: H, bounds: Rect) -> Self {
        Self {
            host,
            active: None,
            bounds,
            modal_open: false,
            window_focused: true,
            bridge: BridgeTracker::default(),
            notify: NotificationManager::new(),
            pending_toasts: Vec::new(),
            pending_external_urls: Vec::new(),
            pending_link_routes: Vec::new(),
            start_url_override: Default::default(),
            dark_mode: false,
            pending_prompts: Vec::new(),
            pending_taskbar_flashes: 0,
            res: resource::ResourceState::default(),
            fill: fill::FillState::default(),
            top_inset: 0.0,
        }
    }

    pub fn set_window_focused(&mut self, focused: bool) {
        self.window_focused = focused;
    }

    /// The user can see this service right now.
    fn is_on_screen(&self, id: ServiceId) -> bool {
        self.window_focused && !self.modal_open && self.active == Some(id)
    }

    /// The window got focus or a Pingilot screen closed: what is now showing counts as read.
    pub fn mark_on_screen_read(&self, state: &AppState) {
        if let Some(id) = self.active.filter(|&id| self.is_on_screen(id)) {
            state.with_inbox(|inbox| inbox.mark_service_read(id));
        }
    }

    /// Replace the text of `id`'s inbox entries when its "show content" is off.
    pub fn scrub_inbox_if_hidden(&self, state: &AppState, id: ServiceId) {
        let hidden = {
            let config = state.read_config();
            config
                .services
                .iter()
                .find(|s| s.id == id && !s.notifications.show_content)
                .map(|s| display_text(&s.notifications, &s.name, "", ""))
        };
        if let Some((title, body)) = hidden {
            state.with_inbox(|inbox| inbox.scrub_service(id, &title, &body));
        }
    }

    /// Keep a notification the user may have missed (SPEC "Notification inbox").
    #[allow(clippy::too_many_arguments)]
    fn record_in_inbox(
        &self,
        state: &AppState,
        id: ServiceId,
        title: &str,
        body: &str,
        tag: Option<&str>,
        toast_id: Option<u64>,
        held_by_dnd: bool,
    ) {
        if self.is_on_screen(id) {
            return;
        }
        let text = {
            let config = state.read_config();
            config
                .services
                .iter()
                .find(|s| s.id == id)
                .map(|s| display_text(&s.notifications, &s.name, title, body))
        };
        let Some((title, body)) = text else { return };
        let received_at_ms = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        state.with_inbox(|inbox| {
            inbox.record(NewEntry {
                service_id: id,
                title,
                body,
                tag: tag.map(str::to_owned),
                received_at_ms,
                held_by_dnd,
                toast_id,
            });
        });
    }

    pub fn drain_toasts(&mut self) -> Vec<(u64, ServiceId, ToastSpec)> {
        std::mem::take(&mut self.pending_toasts)
    }

    pub fn drain_external_urls(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_external_urls)
    }

    pub fn drain_link_routes(&mut self) -> Vec<(ServiceId, String)> {
        std::mem::take(&mut self.pending_link_routes)
    }

    /// The service a link rule sends `url` to: the first matching rule whose service
    /// still exists and is enabled. Only web links are routed.
    fn link_rule_target(&self, state: &AppState, url: &str) -> Option<ServiceId> {
        if !url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https")) {
            return None;
        }
        let config = state.read_config();
        config
            .settings
            .link_rules
            .iter()
            .filter(|rule| pingilot_core::navigation::link_rule_matches(&rule.pattern, url))
            .map(|rule| rule.service_id)
            .find(|target| config.services.iter().any(|s| s.id == *target && s.enabled))
    }

    /// Show `target` and load `url` in it: navigate when it already has a webview,
    /// otherwise make the new webview start on `url`.
    pub fn open_link_in_service(
        &mut self,
        state: &AppState,
        target: ServiceId,
        url: &str,
        on_event: HostEventSink,
    ) {
        let has_webview = state.lifecycle(target).has_webview();
        if !has_webview {
            self.start_url_override
                .borrow_mut()
                .insert(target, url.to_string());
        }
        self.activate(state, target, on_event);
        if has_webview && let Err(err) = self.host.navigate(target, url) {
            tracing::warn!(?err, "ServiceManager: could not load a routed link");
        }
    }

    pub fn drain_prompts(&mut self) -> Vec<PendingPermissionPrompt> {
        std::mem::take(&mut self.pending_prompts)
    }

    pub fn take_taskbar_flash(&mut self) -> bool {
        let count = self.pending_taskbar_flashes;
        self.pending_taskbar_flashes = 0;
        count > 0
    }

    /// SPEC "Startup": show the workspace's last active service (falling
    /// back to the first enabled one in sidebar order); everything else
    /// stays `Unloaded` until the user opens it.
    pub fn startup(&mut self, state: &AppState, on_event: HostEventSink) {
        let target = {
            let config = state.read_config();
            config
                .workspaces
                .first()
                .and_then(|workspace| resolve_startup_target(workspace, &config.services))
        };
        if let Some(id) = target {
            self.activate(state, id, on_event);
        }
    }

    /// Deactivate whatever was active, activate `id`, and remember it as
    /// this workspace's last active service.
    pub fn activate(&mut self, state: &AppState, id: ServiceId, on_event: HostEventSink) {
        if let Some(previous) = self.active.filter(|&previous| previous != id) {
            self.drive(state, previous, lifecycle::Event::Deactivate, no_sink());
        }
        let switch_start = std::time::Instant::now();
        let from = state.lifecycle(id);
        let already_had_webview = from.has_webview();
        let was_modal_open = self.modal_open;
        self.modal_open = false;
        self.drive(state, id, lifecycle::Event::Activate, on_event);
        if already_had_webview {
            if let Err(err) = self.host.set_bounds(id, self.service_bounds()) {
                tracing::warn!(?err, "ServiceManager: set_bounds failed on activate");
            }
            if was_modal_open
                && self.active == Some(id)
                && let Err(err) = self.host.set_visible(id, true)
            {
                tracing::warn!(?err, "ServiceManager: set_visible failed on activate");
            }
        }
        self.active = Some(id);
        state.set_active(Some(id));
        state.with_inbox(|inbox| inbox.mark_service_read(id));
        state.write_config(|config| {
            if let Some(workspace) = config
                .workspaces
                .iter_mut()
                .find(|w| w.service_ids.contains(&id))
            {
                workspace.touch_active(id);
            }
        });
        match from {
            Lifecycle::Background => crate::perf::report(
                "switch_background_to_active",
                switch_start.elapsed(),
                crate::perf::BACKGROUND_SWITCH_BUDGET,
            ),
            Lifecycle::Suspended => crate::perf::report(
                "switch_suspended_to_active",
                switch_start.elapsed(),
                crate::perf::SUSPENDED_SWITCH_BUDGET,
            ),
            _ => {}
        }
    }

    /// Apply a colour scheme change to every live service.
    pub fn apply_theme(
        &mut self,
        state: &AppState,
        theme: pingilot_core::config::Theme,
        dark: bool,
    ) {
        self.dark_mode = dark;
        for id in state.loaded_service_ids() {
            if let Err(err) = self.host.set_color_scheme(id, theme) {
                tracing::warn!(?err, "ServiceManager: set_color_scheme failed");
            }
            self.send_dark_mode(id);
        }
    }

    /// Tell a service's recipe whether to be dark (`handleDarkMode`, SPEC "Bridge").
    fn send_dark_mode(&mut self, id: ServiceId) {
        let payload = serde_json::json!({ "type": "darkMode", "enabled": self.dark_mode });
        let script = format!("window.__pingilot && window.__pingilot._receive({payload});");
        if let Err(err) = self.host.execute_script(id, &script) {
            tracing::warn!(?err, "ServiceManager: darkMode message failed");
        }
    }

    /// Hide or show the active service webview so full-window UI modals can
    /// render over the service area (SPEC "UI shell").
    pub fn set_modal_open(&mut self, open: bool) {
        self.modal_open = open;
        if let Some(id) = self.active
            && let Err(err) = self.host.set_visible(id, !open)
        {
            tracing::warn!(?err, "ServiceManager: set_visible failed for modal");
        }
    }

    /// SPEC "Startup": return remaining enabled services with notifications
    /// turned on so `runtime::startup` can preload them staggered every 500 ms.
    /// Scans all workspaces so services outside the first workspace still receive
    /// notifications at startup.
    pub fn preload_targets(&self, state: &AppState) -> Vec<ServiceId> {
        let cfg = state.read_config();
        cfg.workspaces
            .iter()
            .flat_map(|ws| ws.service_ids.iter().copied())
            .filter(|id| {
                self.active != Some(*id)
                    && state.lifecycle(*id) == Lifecycle::Unloaded
                    && cfg
                        .services
                        .iter()
                        .any(|s| s.id == *id && s.enabled && s.notifications.enabled)
            })
            .collect()
    }

    /// Preload a background notifications-on service (`Unloaded` -> `Loading` -> `Background`).
    pub fn preload(&mut self, state: &AppState, id: ServiceId, on_event: HostEventSink) {
        if state.lifecycle(id) == Lifecycle::Unloaded {
            self.drive(state, id, lifecycle::Event::Preload, on_event);
        }
    }

    pub fn flush_pending_badge(&mut self, state: &AppState, id: ServiceId) -> bool {
        let now_ms = self.bridge.now_ms();
        self.bridge.flush_pending(state, id, now_ms)
    }

    /// A real `WebviewHost` pushed this back.
    pub fn handle_host_event(
        &mut self,
        state: &AppState,
        id: ServiceId,
        event: HostEvent,
    ) -> Vec<BridgeEffect> {
        match event {
            HostEvent::NavigationCompleted => {
                let now = Instant::now();
                state.mark_navigated(id, now);
                self.clear_login_form(id);
                self.schedule_post_nav_probe(id, now);
                let ev = lifecycle::Event::NavigationCompleted {
                    selected: self.active == Some(id),
                };
                self.drive(state, id, ev, no_sink());
                Vec::new()
            }
            HostEvent::PopupFillRequested => vec![BridgeEffect::PopupFillRequested],
            HostEvent::ProcessFailed { kind } => {
                self.on_process_failed(state, id, kind, Instant::now());
                Vec::new()
            }
            HostEvent::SuspendCompleted { succeeded } => {
                self.on_suspend_completed(state, id, succeeded, Instant::now());
                Vec::new()
            }
            HostEvent::FullScreenChanged { fullscreen } => {
                state.update_runtime(id, |rt| rt.fullscreen = fullscreen);
                Vec::new()
            }
            HostEvent::ScriptResult { token, result } => {
                self.on_script_result(state, token, &result);
                Vec::new()
            }
            HostEvent::WebMessageReceived { message } => {
                let effects = self.bridge.handle_raw(state, id, &message);
                for fx in &effects {
                    match fx {
                        BridgeEffect::ExecuteScript(code) => {
                            if let Err(err) = self.host.execute_script(id, code) {
                                tracing::warn!(?err, "ServiceManager: execute_script failed");
                            }
                        }
                        BridgeEffect::RecipeReady => self.send_dark_mode(id),
                        BridgeEffect::MediaChanged(capturing) => {
                            state.set_capturing_media(id, *capturing);
                        }
                        BridgeEffect::Notification {
                            title,
                            body,
                            tag,
                            silent,
                        } => {
                            self.evaluate_notification(
                                state,
                                id,
                                NotificationSource::JsFallback { tag: tag.clone() },
                                title,
                                body,
                                tag.as_deref(),
                                *silent,
                            );
                        }
                        BridgeEffect::BadgesChanged
                        | BridgeEffect::TitleChanged
                        | BridgeEffect::LoginForm { .. }
                        | BridgeEffect::PopupFillRequested
                        | BridgeEffect::ScheduleBadgeFlush { .. } => {}
                    }
                }
                effects
            }
            HostEvent::DocumentTitleChanged { title } => {
                if state.on_title_changed(id, title, Instant::now()) {
                    vec![BridgeEffect::BadgesChanged]
                } else {
                    Vec::new()
                }
            }
            HostEvent::NotificationReceived {
                notification_id,
                title,
                body,
                tag,
                silent,
            } => {
                self.evaluate_notification(
                    state,
                    id,
                    NotificationSource::Native { notification_id },
                    &title,
                    &body,
                    tag.as_deref(),
                    silent,
                );
                Vec::new()
            }
            HostEvent::NotificationCloseRequested { notification_id } => {
                self.notify.close_native(id, notification_id);
                Vec::new()
            }
            HostEvent::PermissionRequested {
                request_id,
                kind,
                origin,
            } => {
                let service_name = state
                    .read_config()
                    .services
                    .iter()
                    .find(|s| s.id == id)
                    .map_or_else(|| "Service".to_string(), |s| s.name.clone());
                let prompt = PendingPermissionPrompt {
                    request_id,
                    service_id: id,
                    service_name,
                    kind,
                    origin,
                };
                state.push_permission_prompt(prompt.clone());
                self.pending_prompts.push(prompt);
                tracing::debug!(?id, request_id, ?kind, "permission: requested");
                Vec::new()
            }
            HostEvent::NewWindowRequested { .. } => {
                tracing::debug!(?id, "ServiceManager: popup window opened");
                Vec::new()
            }
            HostEvent::AuthPopupLanded { url } => {
                // The sign-in popup finished on the service's own host. Web URLs only.
                if url::Url::parse(&url).is_ok_and(|u| matches!(u.scheme(), "http" | "https")) {
                    tracing::debug!(
                        ?id,
                        "ServiceManager: sign-in popup landed, loading in service"
                    );
                    if let Err(err) = self.host.navigate(id, &url) {
                        tracing::warn!(?err, "ServiceManager: navigate after sign-in failed");
                    }
                }
                Vec::new()
            }
            HostEvent::ExternalNavigationRequested { uri } => {
                if let Some(target) = self.link_rule_target(state, &uri) {
                    // Never log the link itself (it can carry a query string).
                    tracing::debug!(?id, ?target, "nav: link routed by a rule");
                    self.pending_link_routes.push((target, uri));
                } else if let Some(scheme) = allowed_external_scheme(&uri) {
                    tracing::debug!(?id, scheme = %scheme, "nav: external open queued");
                    self.pending_external_urls.push(uri);
                } else {
                    tracing::debug!(?id, "ServiceManager: blocked external navigation scheme");
                }
                Vec::new()
            }
            HostEvent::AudibleChanged { audible } => {
                state.set_audible(id, audible);
                Vec::new()
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn evaluate_notification(
        &mut self,
        state: &AppState,
        id: ServiceId,
        source: NotificationSource,
        title: &str,
        body: &str,
        tag: Option<&str>,
        page_silent: bool,
    ) {
        let outcome = self.notify.handle_incoming(
            state,
            id,
            source,
            title,
            body,
            tag,
            page_silent,
            self.window_focused,
            local_minute_of_day(),
            Instant::now(),
        );
        match outcome {
            NotifyOutcome::Shown {
                toast_id,
                spec,
                report_shown,
            } => {
                tracing::debug!(?id, toast_id, silent = spec.silent, "notify: toast queued");
                if let Some(nid) = report_shown {
                    let _ = self.host.report_notification_shown(id, nid);
                }
                if spec.flash_taskbar {
                    self.pending_taskbar_flashes = self.pending_taskbar_flashes.saturating_add(1);
                }
                self.pending_toasts.push((toast_id, id, spec));
                self.record_in_inbox(state, id, title, body, tag, Some(toast_id), false);
            }
            NotifyOutcome::Suppressed {
                reason,
                flash_taskbar,
                report_closed,
            } => {
                tracing::debug!(?id, ?reason, flash_taskbar, "notify: suppressed");
                if flash_taskbar {
                    self.pending_taskbar_flashes = self.pending_taskbar_flashes.saturating_add(1);
                }
                if let Some(nid) = report_closed {
                    let _ = self.host.report_notification_closed(id, nid);
                }
                if reason == SuppressReason::Dnd {
                    self.record_in_inbox(state, id, title, body, tag, None, true);
                }
            }
            NotifyOutcome::Deduplicated { report_closed } => {
                tracing::debug!(?id, "notify: deduplicated");
                // The toast rule ignores the text, so this can still be a different message.
                self.record_in_inbox(state, id, title, body, tag, None, false);
                if let Some(nid) = report_closed {
                    let _ = self.host.report_notification_closed(id, nid);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn resolve_permission(
        &mut self,
        state: &AppState,
        request_id: u64,
        allow: bool,
        remember: bool,
    ) -> Option<PendingPermissionPrompt> {
        let prompt = state.take_permission_prompt(request_id)?;
        if remember {
            let decision = if allow {
                Decision::Allow
            } else {
                Decision::Deny
            };
            state.set_permission_decision(prompt.service_id, prompt.kind, decision);
            if state.lifecycle(prompt.service_id).has_webview() {
                let _ = self.host.set_permission_decision(
                    prompt.service_id,
                    prompt.kind,
                    Some(decision),
                );
            }
        }
        if state.lifecycle(prompt.service_id).has_webview()
            && let Err(err) = self
                .host
                .resolve_permission(prompt.service_id, request_id, allow)
        {
            tracing::warn!(?err, "ServiceManager: resolve_permission failed");
        }
        Some(prompt)
    }

    #[cfg(test)]
    pub fn set_notifications_enabled(
        &mut self,
        state: &AppState,
        id: ServiceId,
        prefs: NotificationPrefs,
    ) -> bool {
        if !state.set_service_notifications(id, prefs) {
            return false;
        }
        if state.lifecycle(id).has_webview()
            && let Err(err) = self.host.set_notifications_enabled(id, prefs.enabled)
        {
            tracing::warn!(?err, "ServiceManager: set_notifications_enabled failed");
        }
        true
    }

    #[cfg(test)]
    pub fn reset_permissions(&mut self, state: &AppState, id: ServiceId) -> bool {
        let stored_keys: Vec<PermissionKind> = {
            let cfg = state.read_config();
            let Some(svc) = cfg.services.iter().find(|s| s.id == id) else {
                return false;
            };
            svc.permissions.keys().copied().collect()
        };
        state.reset_service_permissions(id);
        let removed_prompts = state.remove_prompts_for_service(id);
        if state.lifecycle(id).has_webview() {
            for kind in stored_keys {
                let _ = self.host.set_permission_decision(id, kind, None);
            }
            for prompt in removed_prompts {
                let _ = self.host.resolve_permission(id, prompt.request_id, false);
            }
        }
        true
    }

    pub fn click_toast(
        &mut self,
        state: &AppState,
        toast_id: u64,
        on_event: HostEventSink,
    ) -> Option<ServiceId> {
        let (service_id, action) = self.notify.activate_toast(toast_id)?;
        self.activate(state, service_id, on_event);
        match action {
            ClickAction::Native(nid) => {
                if let Err(err) = self.host.report_notification_clicked(service_id, nid) {
                    tracing::warn!(?err, "ServiceManager: report_notification_clicked failed");
                }
            }
            ClickAction::JsFallback { tag } => {
                self.send_notification_click(service_id, tag.as_deref(), false);
            }
        }
        Some(service_id)
    }

    /// Run the page's own click handler for a notification the JS shim caught. `strict` only
    /// fires for that exact tag; otherwise the shim falls back to the latest notification.
    fn send_notification_click(&mut self, id: ServiceId, tag: Option<&str>, strict: bool) {
        let payload = serde_json::json!({
            "ch": "pingilot",
            "v": 1,
            "type": "notificationClick",
            "tag": tag,
            "strict": strict,
        });
        let script = format!("window.__pingilot && window.__pingilot._receive({payload});");
        if let Err(err) = self.host.execute_script(id, &script) {
            tracing::warn!(
                ?err,
                "ServiceManager: execute_script failed on notification click"
            );
        }
    }

    /// Open the service an inbox entry came from, and the exact notification when the page
    /// still has it. Returns `None` when the entry is gone.
    pub fn open_inbox_entry(
        &mut self,
        state: &AppState,
        entry_id: u64,
        on_event: HostEventSink,
    ) -> Option<ServiceId> {
        let (service_id, tag, toast_id) = state.with_inbox(|inbox| {
            inbox
                .get(entry_id)
                .map(|e| (e.service_id, e.tag.clone(), e.toast_id))
        })?;
        let page_was_loaded = state.lifecycle(service_id).has_webview();
        let action = toast_id
            .and_then(|toast_id| self.notify.activate_toast(toast_id))
            .map(|(_, action)| action);
        // Also marks the service's entries read.
        self.activate(state, service_id, on_event);
        // A page that starts now knows nothing about the old notification.
        if page_was_loaded {
            if let Some(ClickAction::Native(nid)) = action {
                if let Err(err) = self.host.report_notification_clicked(service_id, nid) {
                    tracing::warn!(?err, "ServiceManager: report_notification_clicked failed");
                }
            } else if tag.is_some() {
                self.send_notification_click(service_id, tag.as_deref(), true);
            }
        }
        Some(service_id)
    }

    /// Resize, DPI change, or rail width change: recompute the active
    /// service's bounds. Backgrounded services get fresh bounds lazily,
    /// the next time they're activated.
    pub fn relayout(&mut self, bounds: Rect) {
        self.bounds = bounds;
        if let Some(id) = self.active
            && let Err(err) = self.host.set_bounds(id, self.service_bounds())
        {
            tracing::warn!(?err, "ServiceManager: set_bounds failed during relayout");
        }
    }

    /// The service area minus any banner inset.
    fn service_bounds(&self) -> Rect {
        let inset = self.top_inset.clamp(0.0, self.bounds.height);
        Rect {
            y: self.bounds.y + inset,
            height: self.bounds.height - inset,
            ..self.bounds
        }
    }

    /// Reserve `inset` logical px at the top of the service area (banners
    /// drawn by the sidebar would otherwise sit under the service `HWND`).
    pub fn set_top_inset(&mut self, inset: f64) {
        self.top_inset = inset.max(0.0);
        if let Some(id) = self.active
            && let Err(err) = self.host.set_bounds(id, self.service_bounds())
        {
            tracing::warn!(?err, "ServiceManager: set_bounds failed for top inset");
        }
    }

    fn drive(
        &mut self,
        state: &AppState,
        id: ServiceId,
        event: lifecycle::Event,
        on_event: HostEventSink,
    ) {
        let current = state.lifecycle(id);
        let (next, effects) = match lifecycle::transition(current, event) {
            Ok(outcome) => outcome,
            Err(err) => {
                tracing::warn!(
                    ?err,
                    "ServiceManager: invalid lifecycle transition, ignoring"
                );
                return;
            }
        };
        tracing::debug!(?id, ?current, ?next, "ServiceManager: lifecycle transition");
        for effect in effects {
            self.perform(state, id, effect, on_event.clone());
        }
        state.set_lifecycle(id, next);
    }

    fn perform(
        &mut self,
        state: &AppState,
        id: ServiceId,
        effect: Effect,
        on_event: HostEventSink,
    ) {
        let result = match effect {
            Effect::CreateWebview { visible } => {
                match self.spec_for(state, id, visible && !self.modal_open) {
                    Some(spec) => self.host.create(id, &spec, on_event),
                    None => return,
                }
            }
            Effect::SetVisible(visible) => self.host.set_visible(id, visible && !self.modal_open),
            Effect::SetMemoryLow(low) => self.host.set_memory_low(id, low),
            Effect::TrySuspend => self.host.try_suspend(id).map(|_| ()),
            Effect::Resume => self.host.resume(id),
            Effect::Close => {
                state.remove_prompts_for_service(id);
                self.host.close(id)
            }
            Effect::Reload => self.host.reload(id),
            // M4: scheduler owns the actual timers; nothing to do here yet.
            Effect::StartIdleTimers => Ok(()),
        };
        if let Err(err) = result {
            tracing::warn!(?err, ?effect, "ServiceManager: host call failed");
        }
    }

    fn spec_for(&self, state: &AppState, id: ServiceId, visible: bool) -> Option<WebviewSpec> {
        let config = state.read_config();
        let service = config.services.iter().find(|s| s.id == id)?;
        let recipe = state.recipes().get(&service.recipe_id);
        let start_url = self.start_url_override.borrow_mut().remove(&id);
        Some(WebviewSpec {
            url: start_url.unwrap_or_else(|| service.url.clone()),
            profile_name: service.profile_name(),
            user_agent: crate::recipes::effective_user_agent(recipe, service),
            init_scripts: crate::recipes::assemble_init_scripts(
                recipe,
                service,
                config.settings.onepassword.enabled && service.autofill,
            ),
            zoom: service.zoom,
            visible,
            bounds: self.service_bounds(),
            notifications_enabled: service.notifications.enabled,
            permissions: service.permissions.clone(),
            links: pingilot_core::navigation::effective_links(
                service.links,
                config.settings.default_links,
            ),
            internal_hosts: recipe
                .and_then(|r| r.manifest.pingilot.as_ref())
                .map(|p| p.internal_hosts.clone())
                .unwrap_or_default(),
            auth_popup_hosts: recipe
                .and_then(|r| r.manifest.pingilot.as_ref())
                .map(|p| p.auth_popup_hosts.clone())
                .unwrap_or_default(),
            auth_popup_returns_to_service: recipe
                .and_then(|r| r.manifest.pingilot.as_ref())
                .is_some_and(|p| p.auth_popup_returns_to_service),
            theme: config.settings.theme,
        })
    }
}

fn allowed_external_scheme(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw).ok()?;
    let scheme = parsed.scheme();
    (scheme == "http" || scheme == "https" || ALLOWED_APP_SCHEMES.contains(&scheme))
        .then(|| scheme.to_string())
}

fn resolve_startup_target(workspace: &Workspace, services: &[ServiceConfig]) -> Option<ServiceId> {
    let is_enabled = |id: ServiceId| services.iter().any(|s| s.id == id && s.enabled);
    workspace
        .last_active_service_id
        .filter(|&id| is_enabled(id))
        .or_else(|| {
            workspace
                .service_ids
                .iter()
                .copied()
                .find(|&id| is_enabled(id))
        })
}

fn no_sink() -> HostEventSink {
    std::rc::Rc::new(|_id, _event| {})
}

/// Wires `ServiceManager<pingilot_win::host::Host>` to Tauri. The manager
/// lives in a thread-local, not `.manage()`, because `Host` owns WebView2
/// COM objects and isn't `Send`; every function here must only ever run on
/// the UI thread (from `app.setup()`, a window event, or
/// `AppHandle::run_on_main_thread`).
#[cfg(windows)]
pub mod runtime {
    use std::cell::RefCell;
    use std::rc::Rc;

    use pingilot_core::ServiceId;
    use pingilot_core::config::{Decision, PermissionKind};
    use pingilot_core::host::{GlobalHostEvent, HostEvent, HostEventSink, Rect, WebviewHost as _};
    use pingilot_core::shortcuts::Shortcut;
    use pingilot_win::host::Host;
    use serde::Serialize;
    use tauri::{AppHandle, Emitter as _, Manager as _};
    use tauri_plugin_opener::OpenerExt as _;

    use super::ServiceManager;
    use crate::state::{AppState, PendingPermissionPrompt};

    pub mod fill_flow;

    #[derive(Clone, Serialize)]
    #[serde(rename_all = "camelCase")]
    struct ToastShownEvent {
        toast_id: u64,
        service_id: ServiceId,
        silent: bool,
    }

    thread_local! {
        static MANAGER: RefCell<Option<ServiceManager<Host>>> = const { RefCell::new(None) };
    }

    /// Call once, from inside the sidebar's `with_webview` closure (the
    /// only place a `Host` can be built — see `app.rs`).
    pub fn init(host: Host, bounds: Rect) {
        MANAGER.with(|cell| *cell.borrow_mut() = Some(ServiceManager::new(host, bounds)));
    }

    fn with_manager<R>(f: impl FnOnce(&mut ServiceManager<Host>) -> R) -> Option<R> {
        MANAGER.with(|cell| {
            cell.borrow_mut()
                .as_mut()
                .map(|m| crate::perf::ui_task(|| f(m)))
        })
    }

    fn flush_side_effects(app_handle: &AppHandle) {
        let (toasts, external_urls, prompts, flash) = with_manager(|m| {
            (
                m.drain_toasts(),
                m.drain_external_urls(),
                m.drain_prompts(),
                m.take_taskbar_flash(),
            )
        })
        .unwrap_or_default();

        for (toast_id, service_id, spec) in toasts {
            let _ = app_handle.emit(
                "toast-shown",
                ToastShownEvent {
                    toast_id,
                    service_id,
                    silent: spec.silent,
                },
            );
            crate::notify::show_os_toast(app_handle, toast_id, &spec);
        }
        if flash && let Some(window) = app_handle.get_webview_window(crate::app::MAIN_WINDOW) {
            let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
        }
        for prompt in prompts {
            let _ = app_handle.emit("permission-requested", &prompt);
        }
        let notices = with_manager(|m| m.drain_notices()).unwrap_or_default();
        for notice in notices {
            match notice {
                super::resource::UiNotice::StateChanged(id) => {
                    let _ = app_handle.emit("service-state-changed", id);
                }
                super::resource::UiNotice::Unresponsive(id) => {
                    let _ = app_handle.emit("service-unresponsive", id);
                    let _ = app_handle.emit("service-state-changed", id);
                }
                super::resource::UiNotice::BrowserExited => {
                    let _ = app_handle.emit("browser-process-exited", ());
                }
            }
        }
        for uri in external_urls {
            if let Err(err) = app_handle.opener().open_url(&uri, None::<&str>) {
                tracing::warn!(?err, "runtime: failed to open external url");
            }
        }
        let routes = with_manager(|m| m.drain_link_routes()).unwrap_or_default();
        if !routes.is_empty() {
            let state = app_handle.state::<AppState>();
            for (target, url) in routes {
                let sink = event_sink(app_handle.clone());
                with_manager(|m| m.open_link_in_service(&state, target, &url, sink));
                // The rail follows the active service on this event.
                let _ = app_handle.emit("service-activated", target);
            }
            crate::badges::sync_shell_badges(app_handle);
        }
        emit_inbox_change(app_handle);
    }

    fn emit_inbox_change(app_handle: &AppHandle) {
        crate::ui_api::emit_inbox_change(app_handle, &app_handle.state::<AppState>());
    }

    /// Re-read whether the window is focused; if it is, the service on screen counts as read.
    pub fn refresh_focus(app_handle: &AppHandle) {
        let state = app_handle.state::<AppState>();
        with_manager(|m| {
            m.set_window_focused(m.host.is_window_foreground());
            m.mark_on_screen_read(&state);
        });
        emit_inbox_change(app_handle);
    }

    pub fn scrub_inbox_if_hidden(app_handle: &AppHandle, id: ServiceId) {
        let state = app_handle.state::<AppState>();
        with_manager(|m| m.scrub_inbox_if_hidden(&state, id));
        emit_inbox_change(app_handle);
    }

    fn event_sink(app_handle: AppHandle) -> HostEventSink {
        Rc::new(move |id: ServiceId, event: HostEvent| {
            let is_state_event = matches!(
                event,
                HostEvent::NavigationCompleted
                    | HostEvent::ProcessFailed { .. }
                    | HostEvent::AudibleChanged { .. }
            );
            let navigated = matches!(event, HostEvent::NavigationCompleted);
            let state = app_handle.state::<AppState>();
            let effects = with_manager(|manager| {
                manager.set_window_focused(manager.host.is_window_foreground());
                manager.handle_host_event(&state, id, event)
            })
            .unwrap_or_default();
            let has_media_change = effects
                .iter()
                .any(|fx| matches!(fx, crate::bridge::BridgeEffect::MediaChanged(_)));
            if is_state_event || has_media_change {
                let _ = app_handle.emit("service-state-changed", id);
            }
            if navigated {
                fill_flow::on_navigated(&app_handle, id);
            }
            let mut sync_badges = false;
            for fx in effects {
                match fx {
                    crate::bridge::BridgeEffect::LoginForm { password, otp } => {
                        fill_flow::on_login_form(&app_handle, id, password, otp);
                    }
                    crate::bridge::BridgeEffect::PopupFillRequested => {
                        fill_flow::request_fill_popup(&app_handle, id);
                    }
                    crate::bridge::BridgeEffect::RecipeReady => {}
                    crate::bridge::BridgeEffect::BadgesChanged
                    | crate::bridge::BridgeEffect::TitleChanged => {
                        sync_badges = true;
                    }
                    crate::bridge::BridgeEffect::ScheduleBadgeFlush { delay } => {
                        let app_for_flush = app_handle.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(delay);
                            let app_on_ui = app_for_flush.clone();
                            let _ = app_for_flush.run_on_main_thread(move || {
                                let state = app_on_ui.state::<AppState>();
                                let flushed = with_manager(|m| m.flush_pending_badge(&state, id))
                                    .unwrap_or(false);
                                if flushed {
                                    crate::badges::sync_shell_badges(&app_on_ui);
                                }
                            });
                        });
                    }
                    crate::bridge::BridgeEffect::ExecuteScript(_)
                    | crate::bridge::BridgeEffect::MediaChanged(_)
                    | crate::bridge::BridgeEffect::Notification { .. } => {}
                }
            }
            flush_side_effects(&app_handle);
            if sync_badges {
                crate::badges::sync_shell_badges(&app_handle);
            }
        })
    }

    /// `--debug-timers` or `PINGILOT_DEBUG_TIMERS=1` selects the shortened
    /// scheduler timers (SPEC M4).
    fn scheduler_config() -> pingilot_core::scheduler::SchedulerConfig {
        let flag = std::env::args().any(|a| a == "--debug-timers")
            || std::env::var("PINGILOT_DEBUG_TIMERS").is_ok_and(|v| v == "1");
        if flag {
            tracing::info!("scheduler: debug timers enabled");
            pingilot_core::scheduler::SchedulerConfig::debug_timers()
        } else {
            pingilot_core::scheduler::SchedulerConfig::normal()
        }
    }

    /// Registers host-wide events and starts the scheduler tick thread. The
    /// thread only sleeps and posts to the UI thread; all work happens there.
    fn start_scheduler(app_handle: &AppHandle) {
        let cfg = scheduler_config();
        let interval = cfg.tick_interval;
        let global_app = app_handle.clone();
        with_manager(|manager| {
            manager.set_scheduler_config(cfg);
            manager.host.set_global_event_sink(Rc::new(move |event| {
                if let GlobalHostEvent::Shortcut(shortcut) = event {
                    handle_shortcut(&global_app, shortcut);
                    return;
                }
                let state = global_app.state::<AppState>();
                with_manager(|m| m.on_global_event(&state, event, std::time::Instant::now()));
                flush_side_effects(&global_app);
            }));
        });
        let app = app_handle.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(interval);
                let app_ui = app.clone();
                if app
                    .run_on_main_thread(move || {
                        let state = app_ui.state::<AppState>();
                        let sink = event_sink(app_ui.clone());
                        with_manager(|m| m.tick(&state, std::time::Instant::now(), &sink));
                        // Windows does not always send a focus event, so check here too.
                        refresh_focus(&app_ui);
                        flush_side_effects(&app_ui);
                        crate::badges::sync_shell_badges(&app_ui);
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
    }

    /// Runs a keyboard shortcut and tells the UI what it needs to know. The key
    /// was already hidden from the page by `pingilot-win`.
    fn handle_shortcut(app_handle: &AppHandle, shortcut: Shortcut) {
        use super::shortcuts::UiShortcut;

        let state = app_handle.state::<AppState>();
        let sink = event_sink(app_handle.clone());
        let outcome = with_manager(|m| m.run_shortcut(&state, shortcut, sink)).flatten();
        flush_side_effects(app_handle);
        match outcome {
            Some(UiShortcut::QuickSwitcher) => {
                // The key came from a service page, so the sidebar needs focus for its search box.
                if let Some(sidebar) = app_handle.get_webview(crate::app::SIDEBAR_WEBVIEW) {
                    let _ = sidebar.set_focus();
                }
                let _ = app_handle.emit("shortcut", "quick-switcher");
            }
            Some(UiShortcut::OpenSettings) => {
                let _ = app_handle.emit("shortcut", "settings");
            }
            Some(UiShortcut::Activated(id)) => {
                crate::badges::sync_shell_badges(app_handle);
                let _ = app_handle.emit("shortcut", "activated");
                let _ = app_handle.emit("service-state-changed", id);
            }
            Some(UiShortcut::WorkspaceChanged) => {
                crate::badges::sync_shell_badges(app_handle);
                let _ = app_handle.emit("shortcut", "activated");
            }
            Some(UiShortcut::DndToggled) => {
                let dnd: crate::ui_api::DndDto = state.read_config().settings.dnd.into();
                let _ = app_handle.emit("dnd-changed", dnd);
            }
            Some(UiShortcut::FillLogin(id)) => fill_flow::request_fill(app_handle, id),
            Some(UiShortcut::Quit) => crate::app::request_quit(app_handle),
            None => {}
        }
    }

    /// 1Password: the bar's Fill button.
    pub fn onepassword_fill(app_handle: &AppHandle, id: ServiceId) {
        fill_flow::request_fill(app_handle, id);
    }

    /// 1Password: a login chosen in the picker.
    pub fn onepassword_pick(app_handle: &AppHandle, id: ServiceId, item_id: String) {
        fill_flow::pick(app_handle, id, item_id);
    }

    /// 1Password: the bar's close button.
    pub fn onepassword_dismiss(app_handle: &AppHandle, id: ServiceId) {
        fill_flow::dismiss(app_handle, id);
    }

    /// Enable or disable a service from the UI.
    pub fn set_service_enabled(app_handle: &AppHandle, id: ServiceId, enabled: bool) {
        let state = app_handle.state::<AppState>();
        let sink = event_sink(app_handle.clone());
        let result = with_manager(|m| m.set_service_enabled(&state, id, enabled, sink));
        if let Some(Err(err)) = result {
            tracing::warn!(%err, "set_service_enabled failed");
        }
        flush_side_effects(app_handle);
        crate::badges::sync_shell_badges(app_handle);
        let _ = app_handle.emit("service-state-changed", id);
    }

    /// An import changed these services' config: restart the ones that were open and fix the
    /// state of the others. `was_loaded` lists the ids that had a webview before the import.
    pub fn reconcile_imported(app_handle: &AppHandle, ids: &[(ServiceId, bool)]) {
        let state = app_handle.state::<AppState>();
        for (id, was_loaded) in ids {
            let sink = event_sink(app_handle.clone());
            with_manager(|m| m.reconcile_imported(&state, *id, *was_loaded, sink));
        }
        flush_side_effects(app_handle);
        crate::badges::sync_shell_badges(app_handle);
    }

    /// Remove a service from the UI (after the user confirmed).
    pub fn remove_service(app_handle: &AppHandle, id: ServiceId) {
        let state = app_handle.state::<AppState>();
        let sink = event_sink(app_handle.clone());
        let result = with_manager(|m| m.remove_service(&state, id, sink));
        if let Some(Err(err)) = result {
            tracing::warn!(%err, "remove_service failed");
        }
        flush_side_effects(app_handle);
        crate::badges::sync_shell_badges(app_handle);
        let _ = app_handle.emit("service-state-changed", id);
    }

    /// Close every service webview before the update installer runs (see
    /// `ServiceManager::unload_for_update`). Must run on the UI thread.
    pub fn unload_for_update(app_handle: &AppHandle) -> usize {
        let state = app_handle.state::<AppState>();
        let count =
            with_manager(|m| m.unload_for_update(&state, std::time::Instant::now())).unwrap_or(0);
        flush_side_effects(app_handle);
        count
    }

    /// The installer did not start: reopen the services closed by `unload_for_update`.
    pub fn restore_after_failed_update() {
        with_manager(|m| m.restore_now(std::time::Instant::now()));
    }

    /// Tell every live service the new preferred colour scheme.
    pub fn apply_theme(app_handle: &AppHandle, dark: bool) {
        let state = app_handle.state::<AppState>();
        let theme = state.read_config().settings.theme;
        with_manager(|m| m.apply_theme(&state, theme, dark));
    }

    pub fn reload_service(app_handle: &AppHandle, id: ServiceId) {
        let state = app_handle.state::<AppState>();
        with_manager(|m| m.reload_service(&state, id));
        flush_side_effects(app_handle);
    }

    pub fn wait_unresponsive(app_handle: &AppHandle, id: ServiceId) {
        let state = app_handle.state::<AppState>();
        with_manager(|m| m.wait_unresponsive(&state, id));
        let _ = app_handle.emit("service-state-changed", id);
    }

    pub fn set_top_inset(inset: f64) {
        with_manager(|manager| manager.set_top_inset(inset));
    }

    pub fn startup(app_handle: &AppHandle) {
        start_scheduler(app_handle);
        let state = app_handle.state::<AppState>();
        let sink = event_sink(app_handle.clone());
        with_manager(|manager| manager.startup(&state, sink));
        let targets = with_manager(|manager| manager.preload_targets(&state)).unwrap_or_default();
        crate::badges::sync_shell_badges(app_handle);
        if !targets.is_empty() {
            let app_bg = app_handle.clone();
            std::thread::spawn(move || {
                for target_id in targets {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    let app_ui = app_bg.clone();
                    if app_bg
                        .run_on_main_thread(move || {
                            let state = app_ui.state::<AppState>();
                            let sink = event_sink(app_ui.clone());
                            with_manager(|manager| manager.preload(&state, target_id, sink));
                            let _ = app_ui.emit("service-state-changed", target_id);
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
    }

    pub fn activate(app_handle: &AppHandle, id: ServiceId) {
        let state = app_handle.state::<AppState>();
        let sink = event_sink(app_handle.clone());
        with_manager(|manager| manager.activate(&state, id, sink));
        emit_inbox_change(app_handle);
        crate::badges::sync_shell_badges(app_handle);
    }

    pub fn switch_workspace(
        app_handle: &AppHandle,
        ws: pingilot_core::WorkspaceId,
    ) -> Result<Option<ServiceId>, String> {
        let state = app_handle.state::<AppState>();
        let sink = event_sink(app_handle.clone());
        let result = with_manager(|manager| manager.switch_workspace(&state, ws, sink))
            .unwrap_or_else(|| Err("not ready".into()));
        emit_inbox_change(app_handle);
        crate::badges::sync_shell_badges(app_handle);
        result
    }

    pub fn relayout(bounds: Rect) {
        with_manager(|manager| manager.relayout(bounds));
    }

    pub fn set_modal_open(app_handle: &AppHandle, open: bool) {
        with_manager(|manager| manager.set_modal_open(open));
        refresh_focus(app_handle);
    }

    /// `manager.host` is a private field of the parent module's
    /// `ServiceManager`, reachable here because `runtime` is declared
    /// inside that same module.
    pub fn set_scale_factor(factor: f64) {
        with_manager(|manager| manager.host.set_scale_factor(factor));
    }

    pub fn scale_factor() -> Option<f64> {
        with_manager(|manager| manager.host.scale_factor())
    }

    pub fn finish_permission_request(
        app_handle: &AppHandle,
        prompt: PendingPermissionPrompt,
        allow: bool,
        remember: bool,
    ) {
        let state = app_handle.state::<AppState>();
        if !state.lifecycle(prompt.service_id).has_webview() {
            return;
        }
        with_manager(|manager| {
            if remember {
                let decision = if allow {
                    Decision::Allow
                } else {
                    Decision::Deny
                };
                let _ = manager.host.set_permission_decision(
                    prompt.service_id,
                    prompt.kind,
                    Some(decision),
                );
            }
            if let Err(err) =
                manager
                    .host
                    .resolve_permission(prompt.service_id, prompt.request_id, allow)
            {
                tracing::warn!(?err, "runtime: resolve_permission failed");
            }
        });
    }

    pub fn sync_notifications_enabled(app_handle: &AppHandle, id: ServiceId, enabled: bool) {
        let state = app_handle.state::<AppState>();
        if !state.lifecycle(id).has_webview() {
            return;
        }
        with_manager(|manager| {
            if let Err(err) = manager.host.set_notifications_enabled(id, enabled) {
                tracing::warn!(?err, "runtime: set_notifications_enabled failed");
            }
        });
    }

    pub fn sync_permissions_reset(
        app_handle: &AppHandle,
        id: ServiceId,
        keys: Vec<PermissionKind>,
        removed_prompts: Vec<PendingPermissionPrompt>,
    ) {
        let state = app_handle.state::<AppState>();
        if !state.lifecycle(id).has_webview() {
            return;
        }
        with_manager(|manager| {
            for kind in keys {
                let _ = manager.host.set_permission_decision(id, kind, None);
            }
            for prompt in removed_prompts {
                let _ = manager
                    .host
                    .resolve_permission(id, prompt.request_id, false);
            }
        });
    }

    pub fn click_toast(app_handle: &AppHandle, toast_id: u64) -> Result<(), &'static str> {
        let state = app_handle.state::<AppState>();
        let sink = event_sink(app_handle.clone());
        let service_id = with_manager(|manager| manager.click_toast(&state, toast_id, sink))
            .flatten()
            .ok_or("toast not found or already activated")?;
        emit_inbox_change(app_handle);
        crate::badges::sync_shell_badges(app_handle);
        let _ = app_handle.emit("service-activated", service_id);
        Ok(())
    }

    pub fn open_inbox_entry(app_handle: &AppHandle, entry_id: u64) -> Result<(), &'static str> {
        let state = app_handle.state::<AppState>();
        let sink = event_sink(app_handle.clone());
        let service_id = with_manager(|manager| manager.open_inbox_entry(&state, entry_id, sink))
            .flatten()
            .ok_or("that notification is no longer in the inbox")?;
        emit_inbox_change(app_handle);
        crate::badges::sync_shell_badges(app_handle);
        let _ = app_handle.emit("service-activated", service_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pingilot_core::host::{FakeHost, HostCall};
    use pingilot_core::lifecycle::Lifecycle;

    use super::*;

    fn service(enabled: bool) -> ServiceConfig {
        let mut svc = ServiceConfig::new("custom", "Test", "https://example.com");
        svc.enabled = enabled;
        svc
    }

    fn fake_manager() -> ServiceManager<FakeHost> {
        ServiceManager::new(
            FakeHost::default(),
            Rect {
                x: 64.0,
                y: 0.0,
                width: 1136.0,
                height: 800.0,
            },
        )
    }

    #[test]
    fn startup_activates_last_active_service() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        let b = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id, b.id];
            ws.last_active_service_id = Some(b.id);
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            cfg.services.push(b.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.startup(&state, no_sink());
        assert_eq!(state.lifecycle(b.id), Lifecycle::Loading);

        manager.handle_host_event(&state, b.id, HostEvent::NavigationCompleted);

        assert_eq!(manager.active, Some(b.id));
        assert_eq!(state.lifecycle(b.id), Lifecycle::Active);
        assert_eq!(state.lifecycle(a.id), Lifecycle::Unloaded);
    }

    #[test]
    fn startup_falls_back_to_first_enabled_when_last_active_is_gone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(false);
        let b = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id, b.id];
            ws.last_active_service_id = Some(a.id); // disabled now
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            cfg.services.push(b.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.startup(&state, no_sink());

        assert_eq!(manager.active, Some(b.id));
    }

    #[test]
    fn sign_in_popup_landing_navigates_the_service_webview() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();
        manager.activate(&state, a.id, no_sink());

        manager.handle_host_event(
            &state,
            a.id,
            HostEvent::AuthPopupLanded {
                url: "https://mail.google.com/mail/u/0/".into(),
            },
        );
        manager.handle_host_event(
            &state,
            a.id,
            HostEvent::AuthPopupLanded {
                url: "javascript:alert(1)".into(),
            },
        );
        let navs: Vec<_> = manager
            .host
            .calls
            .iter()
            .filter(|c| matches!(c, HostCall::Navigate(..)))
            .collect();
        assert_eq!(
            navs,
            vec![&HostCall::Navigate(
                a.id,
                "https://mail.google.com/mail/u/0/".into()
            )]
        );
    }

    #[test]
    fn activate_deactivates_the_previous_service_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        let b = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id, b.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            cfg.services.push(b.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.activate(&state, a.id, no_sink());
        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);
        manager.activate(&state, b.id, no_sink());
        manager.handle_host_event(&state, b.id, HostEvent::NavigationCompleted);

        assert_eq!(manager.active, Some(b.id));
        assert_eq!(state.lifecycle(a.id), Lifecycle::Background);
        assert_eq!(state.lifecycle(b.id), Lifecycle::Active);
        assert_eq!(
            state.read_config().workspaces[0].last_active_service_id,
            Some(b.id)
        );
    }

    #[test]
    fn navigation_completed_flips_loading_to_active_for_the_selected_service() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.activate(&state, a.id, no_sink());
        assert_eq!(state.lifecycle(a.id), Lifecycle::Loading);

        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);
        assert_eq!(state.lifecycle(a.id), Lifecycle::Active);
    }

    #[test]
    fn dark_mode_goes_to_loaded_services_and_to_recipes_that_become_ready() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();
        manager.activate(&state, a.id, no_sink());

        manager.apply_theme(&state, pingilot_core::config::Theme::Dark, true);
        let sent = |m: &ServiceManager<FakeHost>, enabled: bool| {
            m.host.calls.iter().any(|c| {
                matches!(c, HostCall::ExecuteScript(id, js)
                    if *id == a.id
                        && js.contains("\"type\":\"darkMode\"")
                        && js.contains(&format!("\"enabled\":{enabled}")))
            })
        };
        assert!(sent(&manager, true));

        // A page that reloads announces itself with `ready`; it is told again.
        manager.host.calls.clear();
        let ready = r#"{"ch":"pingilot","v":1,"type":"ready","recipe":"x","recipeVersion":"1"}"#;
        manager.handle_host_event(
            &state,
            a.id,
            HostEvent::WebMessageReceived {
                message: ready.into(),
            },
        );
        assert!(sent(&manager, true));
    }

    #[test]
    fn process_failed_crashes_from_any_loaded_state() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.activate(&state, a.id, no_sink());
        manager.handle_host_event(
            &state,
            a.id,
            HostEvent::ProcessFailed {
                kind: pingilot_core::host::ProcessFailedKind::RenderProcessExited,
            },
        );

        assert_eq!(state.lifecycle(a.id), Lifecycle::Crashed);
    }

    #[test]
    fn create_webview_spec_matches_service_config() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.activate(&state, a.id, no_sink());

        let calls = &manager.host.calls;
        assert_eq!(calls.len(), 1);
        match &calls[0] {
            HostCall::Create(id, spec) => {
                assert_eq!(*id, a.id);
                assert_eq!(spec.url, a.url);
                assert_eq!(spec.profile_name, a.profile_name());
                assert!(spec.visible);
                assert!(!spec.init_scripts.is_empty());
            }
            other => panic!("expected Create, got {other:?}"),
        }
    }

    #[test]
    fn reactivating_background_service_after_relayout_updates_its_bounds() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        let b = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id, b.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            cfg.services.push(b.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.activate(&state, a.id, no_sink());
        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);
        manager.activate(&state, b.id, no_sink());
        manager.handle_host_event(&state, b.id, HostEvent::NavigationCompleted);

        let new_bounds = Rect {
            x: 64.0,
            y: 0.0,
            width: 900.0,
            height: 700.0,
        };
        manager.relayout(new_bounds);
        manager.host.calls.clear();

        manager.activate(&state, a.id, no_sink());
        assert!(
            manager
                .host
                .calls
                .contains(&HostCall::SetBounds(a.id, new_bounds)),
            "expected SetBounds for reactivated background service, got {:?}",
            manager.host.calls
        );
    }

    #[test]
    fn set_modal_open_hides_and_restores_active_webview() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();

        manager.activate(&state, a.id, no_sink());
        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);
        manager.host.calls.clear();

        manager.set_modal_open(true);
        manager.set_modal_open(false);

        assert_eq!(
            manager.host.calls,
            vec![
                HostCall::SetVisible(a.id, false),
                HostCall::SetVisible(a.id, true),
            ]
        );
    }

    #[test]
    fn ten_services_survive_restart_in_order_and_last_active_loads_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let services: Vec<ServiceConfig> = (1..=10)
            .map(|i| {
                ServiceConfig::new(
                    "custom",
                    format!("Svc {i}"),
                    format!("https://s{i}.example"),
                )
            })
            .collect();
        let expected_ids: Vec<ServiceId> = services.iter().map(|s| s.id).collect();
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = expected_ids.clone();
            cfg.workspaces.push(ws);
            cfg.services = services;
            pingilot_core::config::save(&path, &cfg).expect("save");
        }

        {
            let state = AppState::load(path.clone());
            let mut manager = fake_manager();
            manager.activate(&state, expected_ids[6], no_sink());
        }

        let reloaded = AppState::load(path);
        let mut manager = fake_manager();
        manager.startup(&reloaded, no_sink());

        assert_eq!(
            reloaded.read_config().workspaces[0].service_ids,
            expected_ids
        );
        assert_eq!(manager.active, Some(expected_ids[6]));
        assert_eq!(reloaded.lifecycle(expected_ids[6]), Lifecycle::Loading);
        for (idx, id) in expected_ids.iter().enumerate() {
            if idx != 6 {
                assert_eq!(reloaded.lifecycle(*id), Lifecycle::Unloaded);
            }
        }
    }

    #[test]
    fn document_title_and_web_message_update_badges() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();
        manager.activate(&state, a.id, no_sink());
        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);

        let fx = manager.handle_host_event(
            &state,
            a.id,
            HostEvent::DocumentTitleChanged {
                title: "(3) Inbox".into(),
            },
        );
        assert_eq!(fx, vec![BridgeEffect::BadgesChanged]);
        assert_eq!(state.runtime(a.id).unread.direct, 3);

        let fx = manager.handle_host_event(
            &state,
            a.id,
            HostEvent::WebMessageReceived {
                message: r#"{"ch":"pingilot","v":1,"type":"badge","direct":7,"indirect":1}"#.into(),
            },
        );
        assert_eq!(fx, vec![BridgeEffect::BadgesChanged]);
        assert_eq!(
            state.runtime(a.id).unread,
            pingilot_core::badges::Unread {
                direct: 7,
                indirect: 1
            }
        );
    }

    #[test]
    fn preload_notifications_on_services_lands_in_background() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        let mut b = service(true);
        b.notifications.enabled = true;
        let mut c = service(true);
        c.notifications.enabled = false;
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id, b.id, c.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            cfg.services.push(b.clone());
            cfg.services.push(c.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();
        manager.startup(&state, no_sink());
        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);

        let targets = manager.preload_targets(&state);
        assert_eq!(targets, vec![b.id]);

        manager.preload(&state, b.id, no_sink());
        assert_eq!(state.lifecycle(b.id), Lifecycle::Loading);
        manager.handle_host_event(&state, b.id, HostEvent::NavigationCompleted);
        assert_eq!(state.lifecycle(b.id), Lifecycle::Background);
    }

    #[test]
    fn preload_targets_spans_all_workspaces() {
        // Regression test: preload_targets previously only looked at workspaces.first(),
        // so notification services in workspace 2+ were never preloaded at startup.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true); // ws1, notifications ON
        let mut b = service(true); // ws2, notifications ON
        b.notifications.enabled = true;
        let mut c = service(true); // ws2, notifications OFF
        c.notifications.enabled = false;
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws1 = Workspace::new("Work");
            ws1.service_ids = vec![a.id];
            let mut ws2 = Workspace::new("Personal");
            ws2.service_ids = vec![b.id, c.id];
            cfg.workspaces.push(ws1);
            cfg.workspaces.push(ws2);
            cfg.services.push(a.clone());
            cfg.services.push(b.clone());
            cfg.services.push(c.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();
        // startup activates the first enabled service in ws1 (a).
        manager.startup(&state, no_sink());
        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);

        let targets = manager.preload_targets(&state);
        // b is in ws2 but has notifications ON — it must appear.
        // c is in ws2 with notifications OFF — must be absent.
        assert!(
            targets.contains(&b.id),
            "ws2 notification service must be preloaded"
        );
        assert!(
            !targets.contains(&c.id),
            "notifications-off service must be excluded"
        );
        assert!(
            !targets.contains(&a.id),
            "already-active service must be excluded"
        );
    }

    #[test]
    fn permission_request_resolves_and_remembers() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();
        manager.activate(&state, a.id, no_sink());
        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);
        manager.host.calls.clear();

        manager.handle_host_event(
            &state,
            a.id,
            HostEvent::PermissionRequested {
                request_id: 99,
                kind: PermissionKind::Microphone,
                origin: "https://example.com".into(),
            },
        );
        assert_eq!(manager.drain_prompts().len(), 1);
        assert_eq!(state.list_permission_prompts().len(), 1);

        let resolved = manager.resolve_permission(&state, 99, true, true);
        assert!(resolved.is_some());
        assert_eq!(
            state.read_config().services[0]
                .permissions
                .get(&PermissionKind::Microphone),
            Some(&Decision::Allow)
        );
        assert!(
            manager
                .host
                .calls
                .contains(&HostCall::SetPermissionDecision(
                    a.id,
                    PermissionKind::Microphone,
                    Some(Decision::Allow),
                ))
        );
        assert!(
            manager
                .host
                .calls
                .contains(&HostCall::ResolvePermission(a.id, 99, true))
        );

        assert!(manager.reset_permissions(&state, a.id));
        assert!(state.read_config().services[0].permissions.is_empty());
        assert!(
            manager
                .host
                .calls
                .contains(&HostCall::SetPermissionDecision(
                    a.id,
                    PermissionKind::Microphone,
                    None,
                ))
        );
    }

    #[test]
    fn notifications_mute_dnd_and_click_routing_work() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        let b = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id, b.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            cfg.services.push(b.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();
        manager.activate(&state, a.id, no_sink());
        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);
        manager.preload(&state, b.id, no_sink());
        manager.handle_host_event(&state, b.id, HostEvent::NavigationCompleted);
        manager.host.calls.clear();

        // Background service sends native notification -> shown & click activates b.
        manager.handle_host_event(
            &state,
            b.id,
            HostEvent::NotificationReceived {
                notification_id: 42,
                title: "Msg".into(),
                body: "Hello".into(),
                tag: Some("n42".into()),
                silent: false,
            },
        );
        let toasts = manager.drain_toasts();
        assert_eq!(toasts.len(), 1);
        let toast_id = toasts[0].0;
        assert!(
            manager
                .host
                .calls
                .contains(&HostCall::ReportNotificationShown(b.id, 42))
        );

        let activated = manager.click_toast(&state, toast_id, no_sink());
        assert_eq!(activated, Some(b.id));
        assert_eq!(manager.active, Some(b.id));
        assert!(
            manager
                .host
                .calls
                .contains(&HostCall::ReportNotificationClicked(b.id, 42))
        );

        // Muted service suppresses and closes native notification.
        assert!(manager.set_notifications_enabled(
            &state,
            a.id,
            NotificationPrefs {
                enabled: false,
                sound: true,
                show_content: true,
            },
        ));
        manager.handle_host_event(
            &state,
            a.id,
            HostEvent::NotificationReceived {
                notification_id: 43,
                title: "Muted".into(),
                body: "Ignored".into(),
                tag: None,
                silent: false,
            },
        );
        assert!(manager.drain_toasts().is_empty());
        assert!(
            manager
                .host
                .calls
                .contains(&HostCall::ReportNotificationClosed(a.id, 43))
        );

        // JS fallback notification + click dispatches notificationClick via execute_script.
        manager.handle_host_event(
            &state,
            b.id,
            HostEvent::WebMessageReceived {
                message: r#"{"ch":"pingilot","v":1,"type":"notification","title":"JS","body":"From shim","tag":"js1","silent":false}"#.into(),
            },
        );
        let js_toasts = manager.drain_toasts();
        assert_eq!(js_toasts.len(), 1);
        manager.click_toast(&state, js_toasts[0].0, no_sink());
        assert!(manager.host.calls.iter().any(|c| match c {
            HostCall::ExecuteScript(sid, code) => {
                *sid == b.id && code.contains("notificationClick") && code.contains("js1")
            }
            _ => false,
        }));
    }

    /// Two loaded services with the first one showing.
    fn inbox_fixture() -> (
        tempfile::TempDir,
        AppState,
        ServiceManager<FakeHost>,
        ServiceId,
        ServiceId,
    ) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let (a, b) = (service(true), service(true));
        let mut cfg = pingilot_core::config::Config::default();
        let mut ws = Workspace::new("Home");
        ws.service_ids = vec![a.id, b.id];
        cfg.workspaces.push(ws);
        cfg.services = vec![a.clone(), b.clone()];
        pingilot_core::config::save(&path, &cfg).expect("save");
        let state = AppState::load(path);
        let mut manager = fake_manager();
        manager.activate(&state, a.id, no_sink());
        manager.handle_host_event(&state, a.id, HostEvent::NavigationCompleted);
        manager.preload(&state, b.id, no_sink());
        manager.handle_host_event(&state, b.id, HostEvent::NavigationCompleted);
        (dir, state, manager, a.id, b.id)
    }

    fn notify_from(
        manager: &mut ServiceManager<FakeHost>,
        state: &AppState,
        id: ServiceId,
        body: &str,
        tag: Option<&str>,
    ) {
        let message = serde_json::json!({
            "ch": "pingilot", "v": 1, "type": "notification",
            "title": "Alice", "body": body, "tag": tag, "silent": false,
        })
        .to_string();
        manager.handle_host_event(state, id, HostEvent::WebMessageReceived { message });
    }

    /// (body, read, held by do not disturb), newest first.
    fn inbox_rows(state: &AppState) -> Vec<(String, bool, bool)> {
        state.with_inbox(|inbox| {
            inbox
                .list()
                .map(|e| (e.body.clone(), e.read, e.held_by_dnd))
                .collect()
        })
    }

    #[test]
    fn inbox_records_what_was_missed() {
        let (_dir, state, mut manager, a, b) = inbox_fixture();

        // On screen: not missed. Another service: missed.
        notify_from(&mut manager, &state, a, "seen", None);
        assert!(inbox_rows(&state).is_empty());
        notify_from(&mut manager, &state, b, "one", None);
        assert_eq!(state.take_inbox_change(), Some(1));

        // The toast rule drops a second untagged one within 2 s, the inbox keeps it.
        notify_from(&mut manager, &state, b, "two", None);
        assert_eq!(manager.drain_toasts().len(), 2, "a's toast and b's first");

        // Do not disturb shows nothing but keeps the text.
        state.set_dnd_enabled(true);
        notify_from(&mut manager, &state, b, "quiet", Some("q"));
        assert!(manager.drain_toasts().is_empty());
        state.set_dnd_enabled(false);

        // Muted services are left out.
        let muted = NotificationPrefs {
            enabled: false,
            sound: true,
            show_content: true,
        };
        assert!(manager.set_notifications_enabled(&state, b, muted));
        notify_from(&mut manager, &state, b, "muted", Some("m"));

        assert_eq!(
            inbox_rows(&state),
            [
                ("quiet".to_string(), false, true),
                ("two".to_string(), false, false),
                ("one".to_string(), false, false),
            ]
        );
    }

    #[test]
    fn inbox_counts_the_active_service_as_missed_when_covered_or_unfocused() {
        let (_dir, state, mut manager, a, _b) = inbox_fixture();
        manager.set_window_focused(false);
        notify_from(&mut manager, &state, a, "away", Some("1"));
        manager.set_window_focused(true);
        manager.set_modal_open(true);
        notify_from(&mut manager, &state, a, "covered", Some("2"));

        manager.mark_on_screen_read(&state);
        assert_eq!(state.with_inbox(|i| i.unread_count()), 2, "still covered");
        manager.set_modal_open(false);
        manager.mark_on_screen_read(&state);
        assert_eq!(state.with_inbox(|i| i.unread_count()), 0);
        assert_eq!(inbox_rows(&state).len(), 2, "read entries stay");
    }

    #[test]
    fn opening_a_service_marks_only_its_entries_read() {
        let (_dir, state, mut manager, a, b) = inbox_fixture();
        manager.set_window_focused(false);
        notify_from(&mut manager, &state, a, "from a", None);
        notify_from(&mut manager, &state, b, "from b", None);
        manager.activate(&state, b, no_sink());
        assert_eq!(
            inbox_rows(&state),
            [
                ("from b".to_string(), true, false),
                ("from a".to_string(), false, false),
            ]
        );
    }

    #[test]
    fn opening_an_entry_goes_to_the_exact_notification_or_only_the_service() {
        let (_dir, state, mut manager, a, b) = inbox_fixture();
        let clicks = |manager: &ServiceManager<FakeHost>| -> Vec<String> {
            manager
                .host
                .calls
                .iter()
                .filter_map(|c| match c {
                    HostCall::ExecuteScript(_, code) if code.contains("notificationClick") => {
                        Some(code.clone())
                    }
                    _ => None,
                })
                .collect()
        };
        let newest = |state: &AppState| state.with_inbox(|i| i.list().next().map(|e| e.id));

        // Tagged: the click is passed on, strictly.
        notify_from(&mut manager, &state, b, "one", Some("chat-1"));
        let id = newest(&state).expect("entry");
        assert_eq!(
            manager.open_inbox_entry(&state, id, no_sink()),
            Some(b),
            "opens the service"
        );
        assert_eq!(manager.active, Some(b));
        assert_eq!(state.with_inbox(|i| i.unread_count()), 0);
        let sent = clicks(&manager);
        assert_eq!(sent.len(), 1);
        assert!(sent[0].contains("chat-1") && sent[0].contains(r#""strict":true"#));

        // Untagged: which notification it was is unknown, so only the service opens.
        manager.activate(&state, a, no_sink());
        notify_from(&mut manager, &state, b, "two", None);
        let id = newest(&state).expect("entry");
        assert_eq!(manager.open_inbox_entry(&state, id, no_sink()), Some(b));
        assert_eq!(clicks(&manager).len(), 1);

        // A native notification that is still alive is clicked through WebView2.
        manager.activate(&state, a, no_sink());
        manager.handle_host_event(
            &state,
            b,
            HostEvent::NotificationReceived {
                notification_id: 42,
                title: "Alice".into(),
                body: "native".into(),
                tag: Some("n".into()),
                silent: false,
            },
        );
        let id = newest(&state).expect("entry");
        manager.open_inbox_entry(&state, id, no_sink());
        assert!(
            manager
                .host
                .calls
                .contains(&HostCall::ReportNotificationClicked(b, 42))
        );

        // The page was unloaded since: nothing to pass on.
        manager.activate(&state, a, no_sink());
        notify_from(&mut manager, &state, b, "three", Some("chat-3"));
        state.set_lifecycle(b, Lifecycle::Unloaded);
        let id = newest(&state).expect("entry");
        assert_eq!(manager.open_inbox_entry(&state, id, no_sink()), Some(b));
        assert_eq!(clicks(&manager).len(), 1);

        assert_eq!(manager.open_inbox_entry(&state, 999, no_sink()), None);
    }

    #[test]
    fn hiding_content_keeps_real_text_out_of_the_inbox() {
        let (_dir, state, mut manager, _a, b) = inbox_fixture();
        notify_from(&mut manager, &state, b, "secret", Some("1"));
        let hidden = NotificationPrefs {
            show_content: false,
            ..NotificationPrefs::default()
        };
        assert!(state.set_service_notifications(b, hidden));
        manager.scrub_inbox_if_hidden(&state, b);
        state.set_dnd_enabled(true);
        notify_from(&mut manager, &state, b, "also secret", Some("2"));
        assert_eq!(
            inbox_rows(&state),
            [
                ("New message".to_string(), false, true),
                ("New message".to_string(), false, false),
            ]
        );
        state.with_inbox(|i| assert!(i.list().all(|e| e.title != "Alice")));
    }

    #[test]
    fn disabling_or_removing_a_service_drops_its_entries() {
        let (_dir, state, mut manager, a, b) = inbox_fixture();
        manager.set_window_focused(false);
        notify_from(&mut manager, &state, a, "from a", None);
        notify_from(&mut manager, &state, b, "from b", None);
        manager
            .set_service_enabled(&state, b, false, no_sink())
            .expect("disable");
        assert_eq!(inbox_rows(&state).len(), 1);
        manager
            .remove_service(&state, a, no_sink())
            .expect("remove");
        assert!(inbox_rows(&state).is_empty());
    }

    #[test]
    fn audible_media_and_external_links_update_runtime_and_queue() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).expect("save");
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();
        manager.activate(&state, a.id, no_sink());

        manager.handle_host_event(&state, a.id, HostEvent::AudibleChanged { audible: true });
        manager.handle_host_event(
            &state,
            a.id,
            HostEvent::WebMessageReceived {
                message: r#"{"ch":"pingilot","v":1,"type":"media","capturing":true}"#.into(),
            },
        );
        let rt = state.runtime(a.id);
        assert!(rt.audible);
        assert!(rt.capturing_media);

        manager.handle_host_event(
            &state,
            a.id,
            HostEvent::ExternalNavigationRequested {
                uri: "https://external.example/docs".into(),
            },
        );
        manager.handle_host_event(
            &state,
            a.id,
            HostEvent::ExternalNavigationRequested {
                uri: "javascript:alert(1)".into(),
            },
        );
        assert_eq!(
            manager.drain_external_urls(),
            vec!["https://external.example/docs".to_string()]
        );
    }

    use pingilot_core::config::LinkRule;

    #[test]
    fn a_matching_rule_routes_the_link_to_its_service_instead_of_the_browser() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let (a, b) = (service(true), service(true));
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id, b.id];
            cfg.workspaces.push(ws);
            cfg.services.extend([a.clone(), b.clone()]);
            cfg.settings.link_rules = vec![LinkRule {
                pattern: "https://*.slack.com".into(),
                service_id: b.id,
            }];
            pingilot_core::config::save(&path, &cfg).unwrap();
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();
        manager.activate(&state, a.id, no_sink());

        let link = |uri: &str| HostEvent::ExternalNavigationRequested { uri: uri.into() };
        manager.handle_host_event(&state, a.id, link("https://acme.slack.com/archives/C1"));
        manager.handle_host_event(&state, a.id, link("https://other.example/page"));
        manager.handle_host_event(&state, a.id, link("mailto:a@slack.com"));

        assert_eq!(
            manager.drain_link_routes(),
            vec![(b.id, "https://acme.slack.com/archives/C1".to_string())]
        );
        assert_eq!(
            manager.drain_external_urls(),
            vec![
                "https://other.example/page".to_string(),
                "mailto:a@slack.com".to_string()
            ]
        );
    }

    #[test]
    fn rules_for_removed_or_disabled_services_fall_back_to_the_browser() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let (a, mut b) = (service(true), service(true));
        b.enabled = false;
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id, b.id];
            cfg.workspaces.push(ws);
            cfg.services.extend([a.clone(), b.clone()]);
            cfg.settings.link_rules = vec![
                LinkRule {
                    pattern: "https://*.example.com".into(),
                    service_id: b.id,
                },
                LinkRule {
                    pattern: "https://*.example.com".into(),
                    service_id: uuid::Uuid::from_u128(99),
                },
            ];
            pingilot_core::config::save(&path, &cfg).unwrap();
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();
        manager.handle_host_event(
            &state,
            a.id,
            HostEvent::ExternalNavigationRequested {
                uri: "https://x.example.com/".into(),
            },
        );
        assert!(manager.drain_link_routes().is_empty());
        assert_eq!(manager.drain_external_urls().len(), 1);
    }

    #[test]
    fn a_routed_link_starts_an_unloaded_service_on_that_url_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let a = service(true);
        {
            let mut cfg = pingilot_core::config::Config::default();
            let mut ws = Workspace::new("Home");
            ws.service_ids = vec![a.id];
            cfg.workspaces.push(ws);
            cfg.services.push(a.clone());
            pingilot_core::config::save(&path, &cfg).unwrap();
        }
        let state = AppState::load(path);
        let mut manager = fake_manager();
        manager.open_link_in_service(&state, a.id, "https://x.example.com/deep", no_sink());
        let created: Vec<_> = manager
            .host
            .calls
            .iter()
            .filter_map(|c| match c {
                HostCall::Create(_, spec) => Some(spec.url.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(created, vec!["https://x.example.com/deep".to_string()]);
        assert_eq!(
            manager.spec_for(&state, a.id, true).unwrap().url,
            a.url,
            "the override is used once"
        );
    }
}
