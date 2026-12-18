//! Spring-revealed inline playlist picker for a remote track: Timbre playlists
//! first, then the provider account's own playlists when it accepts writes.

use crate::app::TimbreApp;
use crate::app::motion::motion_wrap_flow;
use crate::app::widgets::{borderless_icon_button, popover_shadow, secondary_button};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Background, Context, Div, FontWeight, div, prelude::*};
use std::time::Instant;
use timbre_client_kernel::ProviderItem;

fn picker_label(text: String, tokens: &ThemeTokens) -> Div {
    div()
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.ink_secondary)
        .child(text)
}

impl TimbreApp {
    /// Render an inline playlist selector strip when the user clicks "Add to
    /// playlist" on a remote track item.
    pub(crate) fn render_remote_playlist_picker(
        &mut self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let item = self.state.sources.playlist_picker_item.as_ref()?.clone();
        let sample = self.state.sources.picker_motion.sample(Instant::now());
        let veil_bg: Background = sample.map_or_else(
            || gpui::transparent_black().into(),
            |(_, alpha)| tokens.veil.opacity(alpha).into(),
        );
        let provider_targets = self
            .state
            .sources
            .remote
            .playlist_targets
            .as_ref()
            .filter(|(p, _)| item.id.starts_with(&format!("{p}~")))
            .map(|(p, lists)| {
                let name = self
                    .state
                    .sources
                    .provider(p)
                    .map_or_else(|| p.clone(), |s| s.display_name.clone());
                (name, lists.clone())
            });

        let mut bar = div()
            .w_full()
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(10.0))
            .bg(tokens.pane_popover)
            .border_1()
            .border_color(tokens.surface_line)
            .shadow(popover_shadow(self.state.theme))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(picker_label(
                format!("Add \"{}\" to playlist:", item.title),
                tokens,
            ));

        if self.state.catalog.playlists.is_empty() && provider_targets.is_none() {
            bar = bar.child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_faint)
                    .child("Create a playlist first."),
            );
        }
        for (idx, pl) in self.state.catalog.playlists.iter().enumerate() {
            let pid = pl.id.clone();
            let pname = pl.name.clone();
            let target_item = item.clone();
            bar = bar.child(
                secondary_button(("rem-pl-pick", idx), pl.name.clone(), false, tokens)
                    .h(px(30.0))
                    .px(px(11.0))
                    .rounded(px(6.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_add_provider_item_to_playlist(
                            pid.clone(),
                            pname.clone(),
                            target_item.clone(),
                            cx,
                        );
                    })),
            );
        }
        if let Some((name, lists)) = provider_targets
            && !lists.is_empty()
        {
            bar = bar.child(picker_label(format!("On {name}:"), tokens));
            for (idx, pl) in lists.into_iter().enumerate() {
                bar = bar.child(provider_playlist_choice(idx, pl, &item, tokens, cx));
            }
        }
        bar = bar.child(
            borderless_icon_button("rem-pl-close", Icon::Close, 13.0, 26.0, false, tokens)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.sources.playlist_picker_item = None;
                    this.state.sources.picker_motion.clear();
                    cx.notify();
                })),
        );
        Some(motion_wrap_flow(
            bar.into_any_element(),
            sample,
            veil_bg,
            10.0,
        ))
    }
}

fn provider_playlist_choice(
    idx: usize,
    playlist: ProviderItem,
    item: &ProviderItem,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let target_item = item.clone();
    secondary_button(("rem-ppl-pick", idx), playlist.title.clone(), false, tokens)
        .h(px(30.0))
        .px(px(11.0))
        .rounded(px(6.0))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.action_add_to_provider_playlist(playlist.clone(), target_item.clone(), cx);
        }))
        .into_any_element()
}
