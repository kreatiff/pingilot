//! 1Password fill, the part with threads (M6-3). Everything that talks to `op` runs on a worker
//! thread; results come back to the UI thread through `run_on_main_thread`, where
//! `ServiceManager` re-checks the page and runs the script.
//!
//! The bar and picker get titles, usernames and a host. Secrets stay in `Zeroizing` values that
//! move from the worker thread to the UI thread and are dropped right after `ExecuteScript`.
//!
//! A fill goes either into the service's page (feedback in the sidebar strip and picker) or into
//! a sign-in popup window, which lives outside the sidebar: its feedback is the popup's title
//! bar ("Waiting for 1Password..."), a toast for errors and a native menu for the picker.

use std::time::Instant;

use pingilot_core::ServiceId;
use pingilot_core::credentials::{
    CredentialProvider as _, FillRequest, Login, OpFailure, fill_script,
};
use pingilot_core::notify::ToastSpec;
use tauri::{AppHandle, Emitter as _, Manager as _};

use super::with_manager;
use crate::bridge::FILL_JS;
use crate::onepassword::{OpCli, SystemRunner, discover_here};
use crate::services::manager::fill::{
    BarEvent, BarState, Candidate, FillContext, FillTarget, LoginForm,
};
use crate::state::AppState;

/// Show `state` where the fill is happening.
fn feedback(app: &AppHandle, id: ServiceId, target: FillTarget, state: BarState) {
    match target {
        FillTarget::Main => {
            let _ = app.emit(
                "onepassword-bar",
                BarEvent {
                    service_id: id,
                    state,
                },
            );
        }
        FillTarget::Popup => match state {
            BarState::Waiting => {
                with_manager(|m| m.set_popup_status(id, Some("Waiting for 1Password...")));
            }
            BarState::Error { message } => {
                with_manager(|m| m.set_popup_status(id, None));
                crate::notify::show_os_toast(
                    app,
                    u64::MAX,
                    &ToastSpec {
                        title: "1Password".into(),
                        body: message,
                        silent: true,
                        flash_taskbar: false,
                    },
                );
            }
            BarState::Pick { candidates, .. } => {
                with_manager(|m| m.set_popup_status(id, None));
                if let Err(err) = crate::service_menu::show_login_picker(app, id, &candidates) {
                    tracing::warn!(?err, "login picker menu failed");
                }
            }
            BarState::Hidden | BarState::Available { .. } => {
                with_manager(|m| m.set_popup_status(id, None));
            }
        },
    }
}

fn error(app: &AppHandle, id: ServiceId, target: FillTarget, message: &str) {
    feedback(
        app,
        id,
        target,
        BarState::Error {
            message: message.to_string(),
        },
    );
}

/// `login-detect.js` reported the state of the page's login form.
pub fn on_login_form(app: &AppHandle, id: ServiceId, password: bool, otp: bool) {
    let state = app.state::<AppState>();
    let bar = with_manager(|m| {
        m.note_login_form(&state, id, LoginForm { password, otp }, Instant::now())
    })
    .unwrap_or(BarState::Hidden);
    feedback(app, id, FillTarget::Main, bar);
}

/// The page navigated: hide the bar until its new page reports a form.
pub fn on_navigated(app: &AppHandle, id: ServiceId) {
    feedback(app, id, FillTarget::Main, BarState::Hidden);
}

pub fn dismiss(app: &AppHandle, id: ServiceId) {
    with_manager(|m| {
        m.clear_login_form(id);
    });
    feedback(app, id, FillTarget::Main, BarState::Hidden);
}

/// The user asked to fill the service's page (Ctrl+\ or the bar's Fill button).
pub fn request_fill(app: &AppHandle, id: ServiceId) {
    let state = app.state::<AppState>();
    match with_manager(|m| m.fill_context(&state, id)) {
        Some(Ok(ctx)) => begin(app, id, ctx),
        Some(Err(refusal)) => error(app, id, FillTarget::Main, refusal.message()),
        None => {}
    }
}

/// `Ctrl+\` inside one of the service's sign-in popups.
pub fn request_fill_popup(app: &AppHandle, id: ServiceId) {
    let state = app.state::<AppState>();
    match with_manager(|m| m.fill_context_popup(&state, id)) {
        Some(Ok(ctx)) => begin(app, id, ctx),
        Some(Err(refusal)) => error(app, id, FillTarget::Popup, refusal.message()),
        None => {}
    }
}

fn begin(app: &AppHandle, id: ServiceId, ctx: FillContext) {
    let cached = with_manager(|m| m.cached_logins(Instant::now())).flatten();
    if let Some(logins) = cached {
        return proceed(app, id, &ctx, &logins);
    }
    feedback(app, id, ctx.target, BarState::Waiting);
    let app = app.clone();
    std::thread::spawn(move || {
        let listed = provider(&ctx).and_then(|p| p.list_logins());
        let on_main = app.clone();
        let _ = app.run_on_main_thread(move || match listed {
            Ok(logins) => {
                with_manager(|m| m.store_logins(logins.clone(), Instant::now()));
                proceed(&on_main, id, &ctx, &logins);
            }
            Err(failure) => error(&on_main, id, ctx.target, failure.advice()),
        });
    });
}

/// The user chose a login in the picker (the sidebar's, or the popup's native menu).
pub fn pick(app: &AppHandle, id: ServiceId, item_id: String) {
    let state = app.state::<AppState>();
    let Some(target) = with_manager(|m| m.pick_target(id)).flatten() else {
        return;
    };
    let context = match target {
        FillTarget::Main => with_manager(|m| m.fill_context(&state, id)),
        FillTarget::Popup => with_manager(|m| m.fill_context_popup(&state, id)),
    };
    let ctx = match context {
        Some(Ok(ctx)) => ctx,
        Some(Err(refusal)) => return error(app, id, target, refusal.message()),
        None => return,
    };
    // The picker offered this item for the origin it was opened on, and it must still match the
    // address the page is on now.
    let still_matches = with_manager(|m| {
        m.pick_was_offered(id, &ctx.origin, &item_id)
            && m.cached_logins(Instant::now()).is_some_and(|logins| {
                m.matching_logins(&ctx.url, &logins)
                    .iter()
                    .any(|login| login.id == item_id)
            })
    })
    .unwrap_or(false);
    with_manager(|m| m.finish_pick(id));
    if !still_matches {
        return error(
            app,
            id,
            target,
            "The page changed, so nothing was filled. Try again.",
        );
    }
    start_fill(app, id, ctx, item_id);
}

fn provider(ctx: &FillContext) -> Result<OpCli<SystemRunner>, OpFailure> {
    let program = discover_here(ctx.op_path.as_deref()).ok_or(OpFailure::NotInstalled)?;
    Ok(OpCli::new(SystemRunner, program, ctx.account.clone()))
}

fn proceed(app: &AppHandle, id: ServiceId, ctx: &FillContext, logins: &[Login]) {
    let matches = with_manager(|m| m.matching_logins(&ctx.url, logins)).unwrap_or_default();
    match matches.as_slice() {
        [] => error(
            app,
            id,
            ctx.target,
            &format!("No saved login for {} in 1Password.", ctx.host),
        ),
        [only] => start_fill(app, id, ctx.clone(), only.id.clone()),
        several => {
            // The second step of a sign-in reuses the login picked a moment ago.
            let remembered = with_manager(|m| m.recall_pick(id, Instant::now()))
                .flatten()
                .filter(|item| several.iter().any(|l| l.id == *item));
            if let Some(item) = remembered {
                return start_fill(app, id, ctx.clone(), item);
            }
            with_manager(|m| {
                m.offer_picks(
                    id,
                    &ctx.origin,
                    ctx.target,
                    several.iter().map(|l| l.id.clone()).collect(),
                );
            });
            feedback(
                app,
                id,
                ctx.target,
                BarState::Pick {
                    host: ctx.host.clone(),
                    candidates: several.iter().map(Candidate::from).collect(),
                },
            );
        }
    }
}

fn start_fill(app: &AppHandle, id: ServiceId, ctx: FillContext, item_id: String) {
    let now = Instant::now();
    if !with_manager(|m| m.begin_fill(id, now)).unwrap_or(false) {
        return; // a second press within 2 s
    }
    with_manager(|m| m.remember_pick(id, &item_id, now));
    feedback(app, id, ctx.target, BarState::Waiting);

    let app = app.clone();
    std::thread::spawn(move || {
        let result = fetch(&ctx, &item_id);
        let on_main = app.clone();
        let _ = app.run_on_main_thread(move || match result {
            Ok(script) => {
                let outcome =
                    with_manager(|m| m.deliver_fill(id, &ctx.origin, &script, ctx.target));
                drop(script); // wiped here
                match outcome {
                    Some(Ok(())) | None => feedback(&on_main, id, ctx.target, BarState::Hidden),
                    Some(Err(refusal)) => error(&on_main, id, ctx.target, refusal.message()),
                }
            }
            Err(failure) => error(&on_main, id, ctx.target, failure.advice()),
        });
    });
}

/// Fetch the password and, when the page has a code field, the one-time code, in parallel (each
/// `op` call takes about 4 s), and build the fill script. Runs on a worker thread.
fn fetch(ctx: &FillContext, item_id: &str) -> Result<zeroize::Zeroizing<String>, OpFailure> {
    let provider = provider(ctx)?;
    let (login, otp) = std::thread::scope(|scope| {
        let login = scope.spawn(|| provider.get_login(item_id));
        let otp = ctx
            .want_otp
            .then(|| scope.spawn(|| provider.get_otp(item_id)));
        (login.join(), otp.map(|handle| handle.join()))
    });
    let creds = login.map_err(|_| OpFailure::Other)??;
    // An item without a one-time code is fine: fill what there is.
    let otp = otp.and_then(Result::ok).and_then(Result::ok);
    Ok(fill_script(
        FILL_JS,
        &FillRequest {
            origin: &ctx.origin,
            username: creds.username.as_ref().map(|s| s.as_str()),
            password: creds.password.as_ref().map(|s| s.as_str()),
            otp: otp.as_ref().map(|s| s.as_str()),
            submit: ctx.submit,
        },
    ))
}
