//! Recovery surfaces: full-page (`ServerUnreachable`, `AuthRevoked`,
//! `NothingHere`), non-blocking `StreamFallbackToast`, and inline
//! `LibraryPermissionBanner`. The TLS TOFU modal lives in `recovery_tls.rs`.

use crate::app::TimbreApp;
use crate::app::motion::EnterFrame;
use crate::app::motion_layer::cached_unless;
use crate::app::widgets::{
    borderless_icon_button, popover_shadow, primary_button, primary_icon_button, secondary_button,
    secondary_icon_button,
};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use crate::views::cached_fixed;
use gpui::{AnyView, Context, ElementId, FontWeight, div, prelude::*, px};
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
        &self,
        full: &FullPageRecovery,
        fading: bool,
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
                    .child(cached_unless(
                        AnyView::from(self.recovery_full_sphere.clone()),
                        cached_fixed(64.0, 64.0),
                        fading,
                    ))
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
        frame: Option<EnterFrame>,
        fading: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let bottom_px = 84.0 - frame.map_or(0.0, |f| f.dy);
        let opacity = frame.map_or(1.0, |f| f.opacity);
        let mut actions = div().flex().items_center().gap(px(6.0));
        for (idx, action) in toast.actions.iter().enumerate() {
            let act = action.clone();
            if *action == RecoveryAction::Dismiss {
                actions = actions.child(
                    borderless_icon_button(
                        ("rec-toast", idx),
                        Icon::Close,
                        13.0,
                        26.0,
                        false,
                        tokens,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action_handle_recovery(&act, window, cx);
                    })),
                );
            } else {
                let btn = recovery_action_button(("rec-toast", idx), action, idx == 0, tokens)
                    .h(px(30.0));
                actions = actions.child(btn.on_click(cx.listener(move |this, _, window, cx| {
                    this.action_handle_recovery(&act, window, cx);
                })));
            }
        }

        div()
            .id("recovery-toast")
            .occlude()
            .absolute()
            .bottom(px(bottom_px))
            .right(px(20.0))
            .opacity(opacity)
            .max_w(px(520.0))
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(tokens.surface_line)
            .bg(tokens.pane_popover)
            .shadow(popover_shadow(self.state.theme))
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(cached_unless(
                AnyView::from(self.recovery_toast_sphere.clone()),
                cached_fixed(24.0, 24.0),
                fading,
            ))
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
        fading: bool,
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
            .child(cached_unless(
                AnyView::from(self.recovery_banner_sphere.clone()),
                cached_fixed(22.0, 22.0),
                fading,
            ))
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
