//! Shared steps of the setup wizard sign-in flows: paste submit, cancel,
//! copy, settling a worker result, and the once-a-second waiting tick.

use crate::app::TimbreApp;
use crate::app::state::sources_setup::AuthFlowKind;
use gpui::{ClipboardItem, Context};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};
use timbre_client_core::auth_flows::clean_pasted_secret;
use timbre_client_kernel::{LinkCompletion, LinkPoll, Secret};

impl TimbreApp {
    /// Enter in the shared paste input: the wizard flow when one waits for a
    /// paste, the legacy link card otherwise.
    pub(crate) fn action_submit_link_input(&mut self, cx: &mut Context<Self>) {
        if self.state.sources.setup.needs_input() {
            self.action_submit_pasted_secret(cx);
        } else {
            self.action_complete_provider_link(cx);
        }
    }

    /// Submit the pasted token or cookie of the running flow.
    pub(crate) fn action_submit_pasted_secret(&mut self, cx: &mut Context<Self>) {
        let raw = self.provider_link_input.read(cx).value().to_owned();
        let Some(flow) = self.state.sources.setup.flow.as_mut() else {
            return;
        };
        if flow.submitting {
            return;
        }
        let method = match &flow.kind {
            AuthFlowKind::Paste { method, .. } => method.clone(),
            AuthFlowKind::BrowserPaste { .. } => "browser_session".to_owned(),
            _ => return,
        };
        let secret = clean_pasted_secret(&raw);
        if secret.is_empty() {
            flow.error = Some("Paste a value first.".to_owned());
            cx.notify();
            return;
        }
        flow.submitting = true;
        flow.error = None;
        let cancel = Arc::clone(&flow.cancel);
        let pid = flow.provider_id.clone();
        cx.notify();
        let completion = LinkCompletion {
            method,
            secret: Secret::new(secret),
            state: None,
        };
        self.spawn_scoped(
            move |host| {
                host.poll_provider_auth(&pid, &completion)
                    .map_err(|e| e.public_message.clone())
            },
            move |app, res, cx| app.settle_flow(&cancel, res, cx),
            cx,
        );
    }

    /// Cancel the running sign-in flow.
    pub(crate) fn action_cancel_sign_in(&mut self, cx: &mut Context<Self>) {
        self.state.sources.setup.end_flow();
        self.provider_link_input
            .update(cx, |input, cx| input.set_value("", cx));
        cx.notify();
    }

    /// Copy a device code with a short "Copied" cue.
    pub(crate) fn action_copy_setup_value(&mut self, value: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(value));
        if let Some(flow) = self.state.sources.setup.flow.as_mut() {
            flow.copied_until = Some(Instant::now() + Duration::from_millis(1_500));
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1_550))
                .await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    pub(crate) fn current_flow_provider(&self, cancel: &Arc<AtomicBool>) -> Option<String> {
        self.state
            .sources
            .setup
            .flow
            .as_ref()
            .filter(|f| Arc::ptr_eq(&f.cancel, cancel))
            .map(|f| f.provider_id.clone())
    }

    pub(crate) fn fail_flow(
        &mut self,
        cancel: &Arc<AtomicBool>,
        msg: String,
        cx: &mut Context<Self>,
    ) {
        if self.current_flow_provider(cancel).is_none() || msg.is_empty() {
            return;
        }
        if let Some(flow) = self.state.sources.setup.flow.as_mut() {
            flow.submitting = false;
            flow.error = Some(msg);
        }
        cx.notify();
    }

    pub(crate) fn settle_flow(
        &mut self,
        cancel: &Arc<AtomicBool>,
        res: Result<LinkPoll, String>,
        cx: &mut Context<Self>,
    ) {
        if self.current_flow_provider(cancel).is_none() {
            return;
        }
        match res {
            Ok(LinkPoll::Linked(status)) => {
                self.state.sources.setup.end_flow();
                self.clear_relink_toast();
                self.provider_link_input
                    .update(cx, |input, cx| input.set_value("", cx));
                self.state.home.account_changed(&status.id);
                self.state.sources.apply_linked_status(*status);
                self.action_refresh_providers(cx);
                self.action_sync_after_provider_change(cx);
                cx.notify();
            }
            Ok(LinkPoll::Pending { .. }) => {
                let msg = "The source is still waiting for confirmation. Try again.".to_owned();
                self.fail_flow(cancel, msg, cx);
            }
            Err(msg) => self.fail_flow(cancel, msg, cx),
        }
    }

    pub(crate) fn schedule_flow_tick(
        &self,
        provider_id: &str,
        cancel: &Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) {
        let epoch = self.state.session_epoch;
        let pid = provider_id.to_owned();
        let cancel = Arc::clone(cancel);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this
                    .update(cx, |app, cx| {
                        let alive = app.state.session_epoch == epoch
                            && app.state.sources.setup.flow_is(&pid, &cancel);
                        if alive {
                            cx.notify();
                        }
                        alive
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }
}
