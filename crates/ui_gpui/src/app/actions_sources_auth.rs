//! Setup wizard sign-in engines driven by server `auth_hints`: OAuth loopback
//! capture, device-code auto polling, the browser-session window, and manual
//! paste. Every blocking wait runs on the background executor and stops when
//! the flow's cancel flag is set.

use crate::app::TimbreApp;
use crate::app::motion::SEARCH_BODY_OMEGA;
use crate::app::state::sources_setup::{AuthFlow, AuthFlowKind};
use crate::app::widgets_links::open_link;
use crate::host::AppHost;
use crate::log_events::SIGN_IN_FAILED;
use gpui::{ClipboardItem, Context, Window};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use timbre_client_core::auth_flows::{
    DevicePollEnd, configure_first, first_help_url, is_safe_link, redirect_plan, run_device_poll,
};
use timbre_client_kernel::{
    AuthHint, BrowserSessionHint, Level, LinkCompletion, LinkPoll, LinkStart, LogValue,
    ProviderStatus, Secret,
};
use timbre_edge_auth::{
    CallbackError, CaptureError, LoopbackListener, capture_session, find_browser,
};

const LOOPBACK_WAIT: Duration = Duration::from_secs(300);
const WINDOW_WAIT: Duration = Duration::from_secs(600);

const PASTE_FALLBACK: &str = "Paste the access token.";
const BAD_LINK: &str = "The source returned a sign-in link Timbre will not open.";

/// Raw socket and browser errors go to the log; the user sees the safe text.
fn log_sign_in_failure(host: &dyn AppHost, step: &str, detail: &str) {
    host.logger().emit(
        Level::Warn,
        SIGN_IN_FAILED,
        &[("step", step.log_value()), ("detail", detail.log_value())],
    );
}

impl TimbreApp {
    /// Start the sign-in method `hint_idx` (the preferred one when `None`).
    pub(crate) fn action_start_sign_in(
        &mut self,
        provider_id: String,
        hint_idx: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(provider) = self.state.sources.provider(&provider_id).cloned() else {
            return;
        };
        if configure_first(&provider) {
            if self.state.sources.setup.expanded.as_deref() != Some(&provider_id) {
                self.action_toggle_configure(provider_id.clone(), window, cx);
            }
            self.state.sources.setup.config_error =
                Some("Fill in the required settings first, then sign in.".to_owned());
            cx.notify();
            return;
        }
        let Some(hint) = provider
            .setup
            .auth_hints
            .get(hint_idx.unwrap_or(0))
            .cloned()
        else {
            self.action_begin_provider_link(provider_id, cx);
            return;
        };
        self.action_cancel_provider_link(cx);
        self.state.sources.setup.end_flow();
        self.state.sources.setup.card_error = None;
        match hint {
            AuthHint::OauthLoopback { .. } => self.start_loopback(&provider, &hint, cx),
            AuthHint::DeviceCode { poll_interval_secs } => {
                self.start_device(&provider, poll_interval_secs, cx);
            }
            AuthHint::BrowserSession(b) if b.allow_embedded_webview && find_browser().is_some() => {
                self.start_window(&provider, b, cx);
            }
            AuthHint::BrowserSession(b) => {
                let kind = AuthFlowKind::BrowserPaste {
                    login_url: b.login_url.clone(),
                    instructions: b.instructions,
                };
                self.begin_flow(&provider, kind, cx);
            }
            AuthHint::PasteSecret { instructions } => {
                let kind = AuthFlowKind::Paste {
                    instructions: instructions.unwrap_or_else(|| PASTE_FALLBACK.to_owned()),
                    help_url: first_help_url(&provider.setup.config_fields),
                    method: "paste_secret".to_owned(),
                };
                self.begin_flow(&provider, kind, cx);
            }
        }
    }

    /// Switch the running flow (or start one) to manual paste.
    pub(crate) fn action_paste_manually(&mut self, provider_id: &str, cx: &mut Context<Self>) {
        let Some(provider) = self.state.sources.provider(provider_id).cloned() else {
            return;
        };
        let hints = &provider.setup.auth_hints;
        let browser = hints.iter().find_map(|h| match h {
            AuthHint::BrowserSession(b) => Some(b),
            _ => None,
        });
        let paste = hints.iter().find_map(|h| match h {
            AuthHint::PasteSecret { instructions } => Some(instructions),
            _ => None,
        });
        // Leaving the login window means the session lives in the user's own
        // browser now, so its cookie paste wins over a token paste.
        let from_window = self.state.sources.setup.flow.as_ref().is_some_and(|f| {
            f.provider_id == provider_id && matches!(f.kind, AuthFlowKind::Window { .. })
        });
        let browser_paste = |b: &BrowserSessionHint| AuthFlowKind::BrowserPaste {
            login_url: b.login_url.clone(),
            instructions: b.instructions.clone(),
        };
        let kind = match (browser, paste) {
            (Some(b), _) if from_window => browser_paste(b),
            (_, Some(instructions)) => AuthFlowKind::Paste {
                instructions: instructions
                    .clone()
                    .unwrap_or_else(|| PASTE_FALLBACK.to_owned()),
                help_url: first_help_url(&provider.setup.config_fields),
                method: "paste_secret".to_owned(),
            },
            (Some(b), None) => browser_paste(b),
            (None, None) => AuthFlowKind::Paste {
                instructions: PASTE_FALLBACK.to_owned(),
                help_url: first_help_url(&provider.setup.config_fields),
                method: "paste_secret".to_owned(),
            },
        };
        self.action_cancel_provider_link(cx);
        self.state.sources.setup.end_flow();
        self.begin_flow(&provider, kind, cx);
    }

    fn begin_flow(
        &mut self,
        provider: &ProviderStatus,
        kind: AuthFlowKind,
        cx: &mut Context<Self>,
    ) -> Arc<AtomicBool> {
        let needs_input = kind.needs_input();
        let flow = AuthFlow::new(provider.id.clone(), provider.display_name.clone(), kind);
        let cancel = Arc::clone(&flow.cancel);
        let setup = &mut self.state.sources.setup;
        setup.flow = Some(flow);
        let reduce = self.state.reduce_motion;
        setup
            .flow_motion
            .trigger(8.0, 0.28, SEARCH_BODY_OMEGA, reduce);
        if needs_input {
            self.provider_link_input.update(cx, |input, cx| {
                input.set_value("", cx);
                input.configure("Paste here", true, cx);
            });
            self.state.needs_root_focus = false;
            self.state.sources.needs_link_focus = true;
        }
        self.schedule_flow_tick(&provider.id, &cancel, cx);
        cx.notify();
        cancel
    }

    fn start_loopback(
        &mut self,
        provider: &ProviderStatus,
        hint: &AuthHint,
        cx: &mut Context<Self>,
    ) {
        let plan = redirect_plan(&provider.setup.config_fields, hint);
        let kind = AuthFlowKind::Starting;
        let cancel = self.begin_flow(provider, kind, cx);
        let pid = provider.id.clone();
        let wait_cancel = Arc::clone(&cancel);
        self.spawn_scoped(
            move |host| {
                let listener = LoopbackListener::bind(plan.port, &plan.path, plan.allow_fallback)
                    .map_err(|e| {
                    log_sign_in_failure(host.as_ref(), "loopback_bind", &e.to_string());
                    format!(
                        "Port {} is busy, so sign-in cannot listen for the browser.",
                        plan.port
                    )
                })?;
                let start = host
                    .start_provider_auth(&pid, Some("oauth_pkce"), Some(&listener.redirect_uri()))
                    .map_err(|e| e.public_message.clone())?;
                match start {
                    LinkStart::OAuthUrl { url, state } => Ok((listener, url, state)),
                    _ => Err("The source answered with a different sign-in method.".to_owned()),
                }
            },
            move |app, res: Result<_, String>, cx| {
                let pid = match app.state.sources.setup.flow.as_ref() {
                    Some(f) if Arc::ptr_eq(&f.cancel, &wait_cancel) => f.provider_id.clone(),
                    _ => return,
                };
                let (listener, url, state) = match res {
                    Ok(v) => v,
                    Err(msg) => return app.fail_flow(&wait_cancel, msg, cx),
                };
                if !is_safe_link(&url) {
                    return app.fail_flow(&wait_cancel, BAD_LINK.to_owned(), cx);
                }
                if let Some(flow) = app.state.sources.setup.flow.as_mut() {
                    flow.kind = AuthFlowKind::Loopback { url: url.clone() };
                }
                cx.open_url(&url);
                cx.notify();
                let cancel = Arc::clone(&wait_cancel);
                app.spawn_scoped(
                    move |host| {
                        let code = listener
                            .wait_for_code(&state, &cancel, Instant::now() + LOOPBACK_WAIT)
                            .map_err(|e| {
                                if let CallbackError::Io(detail) = &e {
                                    log_sign_in_failure(host.as_ref(), "loopback_wait", detail);
                                }
                                e.to_string()
                            })?;
                        let completion = LinkCompletion {
                            method: "oauth_pkce".to_owned(),
                            secret: code,
                            state: Some(state),
                        };
                        host.poll_provider_auth(&pid, &completion)
                            .map_err(|e| e.public_message.clone())
                    },
                    move |app, res, cx| app.settle_flow(&wait_cancel, res, cx),
                    cx,
                );
            },
            cx,
        );
    }

    fn start_device(&mut self, provider: &ProviderStatus, interval: u64, cx: &mut Context<Self>) {
        let kind = AuthFlowKind::Starting;
        let cancel = self.begin_flow(provider, kind, cx);
        let pid = provider.id.clone();
        self.spawn_scoped(
            move |host| host.start_provider_auth(&pid, Some("device_code"), None),
            move |app, res, cx| {
                let Some(pid) = app.current_flow_provider(&cancel) else {
                    return;
                };
                let (verification_url, user_code, expires_in_secs, poll_token) = match res {
                    Ok(LinkStart::DeviceCode {
                        verification_url,
                        user_code,
                        expires_in_secs,
                        poll_token,
                    }) => (verification_url, user_code, expires_in_secs, poll_token),
                    Ok(_) => {
                        let msg = "The source answered with a different sign-in method.";
                        return app.fail_flow(&cancel, msg.to_owned(), cx);
                    }
                    Err(err) => return app.fail_flow(&cancel, err.public_message.clone(), cx),
                };
                let expires_at = Instant::now() + Duration::from_secs(expires_in_secs.max(30));
                if let Some(flow) = app.state.sources.setup.flow.as_mut() {
                    flow.kind = AuthFlowKind::Device {
                        verification_url: verification_url.clone(),
                        user_code: user_code.clone(),
                        expires_at,
                    };
                    flow.copied_until = Some(Instant::now() + Duration::from_millis(1_500));
                }
                cx.write_to_clipboard(ClipboardItem::new_string(user_code));
                open_link(&verification_url, cx);
                cx.notify();
                let poll_cancel = Arc::clone(&cancel);
                app.spawn_scoped(
                    move |host| {
                        let completion = LinkCompletion {
                            method: "device_code".to_owned(),
                            secret: Secret::new(poll_token),
                            state: None,
                        };
                        let first = Duration::from_secs(interval.clamp(1, 60));
                        run_device_poll(
                            || host.poll_provider_auth(&pid, &completion),
                            std::thread::sleep,
                            &poll_cancel,
                            first,
                            expires_at,
                        )
                        .map(|status| LinkPoll::Linked(Box::new(status)))
                        .map_err(|end| match end {
                            DevicePollEnd::Cancelled => String::new(),
                            DevicePollEnd::Expired => {
                                "The code expired. Start sign-in again.".to_owned()
                            }
                            DevicePollEnd::Failed(err) => err.public_message.clone(),
                        })
                    },
                    move |app, res, cx| app.settle_flow(&cancel, res, cx),
                    cx,
                );
            },
            cx,
        );
    }

    fn start_window(
        &mut self,
        provider: &ProviderStatus,
        hint: BrowserSessionHint,
        cx: &mut Context<Self>,
    ) {
        let kind = AuthFlowKind::Window {
            login_url: hint.login_url.clone(),
            instructions: hint.instructions.clone(),
        };
        let cancel = self.begin_flow(provider, kind, cx);
        let worker_cancel = Arc::clone(&cancel);
        let pid = provider.id.clone();
        self.spawn_scoped(
            move |host| {
                let secret = capture_session(&hint, &worker_cancel, Instant::now() + WINDOW_WAIT)
                    .map_err(|e| {
                    if let CaptureError::Protocol(detail) = &e {
                        log_sign_in_failure(host.as_ref(), "browser_window", detail);
                    }
                    (e == CaptureError::Cancelled, e.to_string(), Box::new(hint))
                })?;
                let completion = LinkCompletion {
                    method: "browser_session".to_owned(),
                    secret,
                    state: None,
                };
                Ok(host.poll_provider_auth(&pid, &completion))
            },
            move |app, res, cx| match res {
                Ok(polled) => {
                    let res = polled.map_err(|e| e.public_message.clone());
                    app.settle_flow(&cancel, res, cx);
                }
                Err((true, _, _)) => {}
                Err((false, msg, hint)) => {
                    if app.current_flow_provider(&cancel).is_none() {
                        return;
                    }
                    if let Some(flow) = app.state.sources.setup.flow.as_mut() {
                        flow.kind = AuthFlowKind::BrowserPaste {
                            login_url: hint.login_url,
                            instructions: hint.instructions,
                        };
                        flow.error = Some(format!("{msg} You can paste the value instead."));
                    }
                    app.provider_link_input.update(cx, |input, cx| {
                        input.set_value("", cx);
                        input.configure("Paste here", true, cx);
                    });
                    app.state.needs_root_focus = false;
                    app.state.sources.needs_link_focus = true;
                    cx.notify();
                }
            },
            cx,
        );
    }
}
