//! Recovery surfaces: full-page (`ServerUnreachable`, `AuthRevoked`,
//! `NothingHere`), non-blocking `StreamFallbackToast`, and inline
//! `LibraryPermissionBanner`. The TLS TOFU modal lives in `recovery_tls.rs`.

use crate::app::TimbreApp;
use crate::app::widgets::{
    borderless_icon_button, popover_shadow, primary_button, primary_icon_button, secondary_button,
    secondary_icon_button,
};
use crate::brand_mark::brand_mark;
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use crate::views::cached_fixed;
use gpui::{AnyView, Context, ElementId, FontWeight, canvas, div, prelude::*};
use std::time::Instant;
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
        RecoveryAction::OpenSources => "Open Sources".to_owned(),
        RecoveryAction::CopyLog => "Copy log".to_owned(),
        RecoveryAction::SendReport => "Report".to_owned(),
        RecoveryAction::SendCrashReport => "Send report".to_owned(),
        RecoveryAction::EnableAutoReport => "Always send".to_owned(),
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
        RecoveryAction::OpenSources => Some(Icon::Sources),
        RecoveryAction::SwitchServer
        | RecoveryAction::SwitchAccount
        | RecoveryAction::BackToAlbums
        | RecoveryAction::ClearSearch
        | RecoveryAction::Dismiss
        | RecoveryAction::CopyLog
        | RecoveryAction::SendReport
        | RecoveryAction::SendCrashReport
        | RecoveryAction::EnableAutoReport
        | RecoveryAction::Cancel => None,
    }
}

fn recovery_action_button(
    id: impl Into<ElementId>,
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
        full: &FullPageRecovery,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(8.0));
        for (idx, action) in full.actions.iter().enumerate() {
            let act = action.clone();
            let btn = recovery_action_button(("rec-full", idx), action, idx == 0, tokens);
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
                    .rounded(px(12.0))
                    .bg(tokens.control_fill)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(14.0))
                    .child(brand_mark(64.0, tokens))
                    .child(
                        div()
                            .text_size(px(19.0))
                            .font_weight(FontWeight::SEMIBOLD)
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
        &mut self,
        toast: &ToastRecovery,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let sample = self.state.recovery.toast_motion.sample(Instant::now());
        let (dy, veil_alpha) = sample.unwrap_or((0.0, 0.0));
        let mut actions = div().flex_shrink_0().flex().items_center().gap(px(6.0));
        for (idx, action) in toast.actions.iter().enumerate() {
            let act = action.clone();
            if *action == RecoveryAction::Dismiss {
                actions = actions.child(
                    borderless_icon_button(
                        ("rec-toast", idx),
                        Icon::Close,
                        13.0,
                        28.0,
                        false,
                        tokens,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action_handle_recovery(&act, window, cx);
                    })),
                );
            } else {
                let primary = idx == 0 && *action != RecoveryAction::CopyLog;
                let btn = recovery_action_button(("rec-toast", idx), action, primary, tokens)
                    .h(px(30.0))
                    .px(px(12.0));
                actions = actions.child(btn.on_click(cx.listener(move |this, _, window, cx| {
                    this.action_handle_recovery(&act, window, cx);
                })));
            }
        }

        let mut card = div()
            .id("recovery-toast")
            .occlude()
            .absolute()
            .bottom(px(84.0 - dy))
            .right(px(20.0))
            .max_w(px(520.0))
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(12.0))
            .overflow_hidden()
            .border_1()
            .border_color(tokens.surface_line)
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
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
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
            .child(actions);

        if veil_alpha > 0.005 {
            card = card.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(12.0))
                    .bg(tokens.pane_popover.opacity(veil_alpha)),
            );
        }
        if sample.is_some() {
            card = card.child(
                canvas(
                    |_, _, _| {},
                    |_, (), window, _| {
                        window.request_animation_frame();
                    },
                )
                .absolute()
                .size_0(),
            );
        }
        card
    }

    pub(crate) fn render_banner_recovery(
        banner: &BannerRecovery,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut actions = div().flex().items_center().gap(px(6.0));
        for (idx, action) in banner.actions.iter().enumerate() {
            let act = action.clone();
            let label = action_label(action);
            actions = actions.child(
                secondary_button(("rec-banner", idx), label, false, tokens)
                    .h(px(30.0))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action_handle_recovery(&act, window, cx);
                    })),
            );
        }

        div()
            .w_full()
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(10.0))
            .bg(tokens.control_fill)
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(brand_mark(22.0, tokens))
            .child(
                div()
                    .flex_1()
                    .text_xs()
                    .text_color(tokens.ink_primary)
                    .child(banner.message.clone()),
            )
            .child(actions)
    }
}
