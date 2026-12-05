//! Crafted Round 5 custom recovery surfaces:
//! full-page (`ServerUnreachable`, `AuthRevoked`, `NothingHere`),
//! focused TLS TOFU trust dialog, non-blocking `StreamFallbackToast`, and inline
//! `LibraryPermissionBanner`.

use crate::app::TimbreApp;
use crate::app::state::{PendingTlsPrompt, format_fingerprint_hex};
use crate::app::widgets::{
    borderless_icon_button, popover_shadow, primary_button, primary_icon_button, secondary_button,
    secondary_icon_button,
};
use crate::icons::Icon;
use crate::theme::{ThemeTokens, tokens_for};
use crate::views::cached_fixed;
use gpui::{AnyView, Context, FontWeight, SharedString, div, prelude::*, px};
use timbre_client_core::{BannerRecovery, FullPageRecovery, RecoveryAction, ToastRecovery};

fn action_label(action: &RecoveryAction) -> String {
    match action {
        RecoveryAction::RetryConnection => "Retry connection".to_owned(),
        RecoveryAction::PlayOffline { downloaded_tracks } => {
            format!("Play offline ({downloaded_tracks} songs)")
        }
        RecoveryAction::SwitchServer => "Switch server".to_owned(),
        RecoveryAction::ReconnectDevice => "Reconnect device".to_owned(),
        RecoveryAction::SwitchAccount => "Use another account".to_owned(),
        RecoveryAction::ScanLibrary => "Scan library".to_owned(),
        RecoveryAction::BackToAlbums => "Back to Albums".to_owned(),
        RecoveryAction::ClearSearch => "Clear search".to_owned(),
        RecoveryAction::RetryLossless => "Try FLAC".to_owned(),
        RecoveryAction::Dismiss => "Dismiss".to_owned(),
        RecoveryAction::InspectSkipped => "Inspect skipped".to_owned(),
        RecoveryAction::RetryScan => "Retry scan".to_owned(),
        RecoveryAction::TrustServer => "Trust this server".to_owned(),
        RecoveryAction::Cancel => "Cancel".to_owned(),
    }
}

fn action_icon(action: &RecoveryAction) -> Option<Icon> {
    match action {
        RecoveryAction::RetryConnection
        | RecoveryAction::ScanLibrary
        | RecoveryAction::RetryScan
        | RecoveryAction::RetryLossless => Some(Icon::Refresh),
        RecoveryAction::PlayOffline { .. } => Some(Icon::Download),
        RecoveryAction::ReconnectDevice | RecoveryAction::TrustServer => Some(Icon::Shield),
        RecoveryAction::InspectSkipped => Some(Icon::Folders),
        RecoveryAction::SwitchServer
        | RecoveryAction::SwitchAccount
        | RecoveryAction::BackToAlbums
        | RecoveryAction::ClearSearch
        | RecoveryAction::Dismiss
        | RecoveryAction::Cancel => None,
    }
}

fn recovery_action_button(
    id: SharedString,
    action: &RecoveryAction,
    primary: bool,
    tokens: &ThemeTokens,
) -> gpui::Stateful<gpui::Div> {
    let label = action_label(action);
    match (primary, action_icon(action)) {
        (true, Some(ic)) => primary_icon_button(id, ic, label, tokens),
        (true, None) => primary_button(id, label, tokens),
        (false, Some(ic)) => secondary_icon_button(id, ic, label, false, tokens),
        (false, None) => secondary_button(id, label, false, tokens),
    }
}

impl TimbreApp {
    pub(crate) fn render_full_page_recovery(
        &self,
        full: &FullPageRecovery,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(8.0));
        for (idx, action) in full.actions.iter().enumerate() {
            let act = action.clone();
            let id = SharedString::from(format!("rec-full-{idx}"));
            let btn = recovery_action_button(id, action, idx == 0, &tokens);
            actions = actions.child(btn.on_click(cx.listener(move |this, _, window, cx| {
                this.action_handle_recovery(&act, window, cx);
            })));
        }

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(32.0))
            .child(
                div()
                    .w(px(440.0))
                    .p(px(28.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(tokens.line)
                    .bg(tokens.pane_card)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(14.0))
                    .child(
                        AnyView::from(self.recovery_full_sphere.clone())
                            .cached(cached_fixed(64.0, 64.0)),
                    )
                    .child(
                        div()
                            .text_size(px(19.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens.ink_primary)
                            .child(full.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_secondary)
                            .text_center()
                            .child(full.message.clone()),
                    )
                    .child(div().pt(px(6.0)).child(actions)),
            )
    }

    pub(crate) fn render_toast_recovery(
        &self,
        toast: &ToastRecovery,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let mut actions = div().flex().items_center().gap(px(6.0));
        for (idx, action) in toast.actions.iter().enumerate() {
            let act = action.clone();
            let id = SharedString::from(format!("rec-toast-{idx}"));
            if *action == RecoveryAction::Dismiss {
                actions = actions.child(
                    borderless_icon_button(id, Icon::Close, 13.0, 26.0, false, &tokens).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.action_handle_recovery(&act, window, cx);
                        }),
                    ),
                );
            } else {
                let btn = recovery_action_button(id, action, idx == 0, &tokens).h(px(28.0));
                actions = actions.child(btn.on_click(cx.listener(move |this, _, window, cx| {
                    this.action_handle_recovery(&act, window, cx);
                })));
            }
        }

        div()
            .id("recovery-toast")
            .occlude()
            .absolute()
            .bottom(px(86.0))
            .right(px(20.0))
            .max_w(px(520.0))
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(tokens.line_hi)
            .bg(tokens.pane_popover)
            .shadow(popover_shadow(self.state.theme))
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(
                AnyView::from(self.recovery_toast_sphere.clone()).cached(cached_fixed(24.0, 24.0)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_primary)
                            .child(toast.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_secondary)
                            .child(toast.detail.clone()),
                    ),
            )
            .child(actions)
    }

    pub(crate) fn render_banner_recovery(
        &self,
        banner: &BannerRecovery,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let mut actions = div().flex().items_center().gap(px(6.0));
        for (idx, action) in banner.actions.iter().enumerate() {
            let act = action.clone();
            let label = action_label(action);
            let id = SharedString::from(format!("rec-banner-{idx}"));
            actions = actions.child(
                secondary_button(id, label, false, &tokens)
                    .h(px(28.0))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action_handle_recovery(&act, window, cx);
                    })),
            );
        }

        div()
            .w_full()
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(tokens.line_hi)
            .bg(tokens.pane_card)
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                AnyView::from(self.recovery_banner_sphere.clone()).cached(cached_fixed(22.0, 22.0)),
            )
            .child(
                div()
                    .flex_1()
                    .text_xs()
                    .text_color(tokens.ink_primary)
                    .child(banner.message.clone()),
            )
            .child(actions)
    }

    pub(crate) fn render_tls_dialog(
        &self,
        prompt: &PendingTlsPrompt,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let fp = format_fingerprint_hex(&prompt.mismatch.observed_sha256);
        let prev_fp = prompt
            .mismatch
            .previous_sha256
            .as_deref()
            .map(format_fingerprint_hex);

        div()
            .id("tls-dialog-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(gpui::hsla(0.0, 0.0, 0.0, 0.62))
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .child(
                div()
                    .w(px(500.0))
                    .p(px(24.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(tokens.line_hi)
                    .bg(tokens.pane_popover)
                    .shadow(popover_shadow(self.state.theme))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                AnyView::from(self.recovery_tls_sphere.clone())
                                    .cached(cached_fixed(36.0, 36.0)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(tokens.ink_primary)
                                            .child(prompt.dialog.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(tokens.ink_secondary)
                                            .child(prompt.mismatch.host_port.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_secondary)
                            .child(if prompt.dialog.is_rotation {
                                "This server presented a different TLS certificate than the one previously trusted. Verify this fingerprint before trusting."
                            } else {
                                "This local server uses a self-signed certificate. Pin its SHA-256 fingerprint to trust future connections."
                            }),
                    )
                    .child(fingerprint_box("SHA-256 fingerprint", fp, true, &tokens))
                    .when_some(prev_fp, |col, old| {
                        col.child(fingerprint_box(
                            "Previously trusted fingerprint",
                            old,
                            false,
                            &tokens,
                        ))
                    })
                    .child(Self::render_tls_dialog_actions(&tokens, cx)),
            )
    }

    fn render_tls_dialog_actions(tokens: &ThemeTokens, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                secondary_button("tls-cancel", "Cancel", false, tokens).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.action_handle_recovery(&RecoveryAction::Cancel, window, cx);
                    },
                )),
            )
            .child(
                primary_icon_button("tls-trust", Icon::Shield, "Trust this server", tokens)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action_handle_recovery(&RecoveryAction::TrustServer, window, cx);
                    })),
            )
    }
}

fn fingerprint_box(
    label: &'static str,
    value: String,
    primary: bool,
    tokens: &ThemeTokens,
) -> impl IntoElement {
    div()
        .p(px(10.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(tokens.line)
        .bg(tokens.pane_card)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_xs().text_color(tokens.ink_faint).child(label))
        .child(
            div()
                .text_xs()
                .text_color(if primary {
                    tokens.ink_primary
                } else {
                    tokens.ink_secondary
                })
                .child(value),
        )
}
