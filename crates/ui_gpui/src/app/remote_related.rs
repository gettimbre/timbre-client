//! Related tracks page for one remote track: play-all and wave actions, a
//! numbered list that plays onward from the clicked row, and cursor paging.

use crate::app::TimbreApp;
use crate::app::remote_tracks::RemoteList;
use crate::app::sources_link::muted_hint;
use crate::app::state::remote::RemoteRef;
use crate::app::tooltip::TipExt;
use crate::app::widgets::{primary_icon_button, secondary_button, square_icon_button};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*};
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{EntityKind, ProviderItem};

impl TimbreApp {
    pub(crate) fn render_remote_related(
        &self,
        seed: &RemoteRef,
        title: &str,
        items: &[ProviderItem],
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let wave = self
            .state
            .sources
            .supports(&seed.provider, capability::STATION)
            .then(|| {
                let (provider, sid, name) =
                    (seed.provider.clone(), seed.id.clone(), title.to_owned());
                square_icon_button("rel-wave", Icon::Wave, false, tokens)
                    .tip("Start a wave from this track", theme)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_start_station(
                            provider.clone(),
                            Some((sid.clone(), EntityKind::Track)),
                            format!("Wave from {name}"),
                            cx,
                        );
                    }))
            });
        let header = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_secondary)
                    .child("More like this"),
            )
            .child(
                div()
                    .text_size(px(30.0))
                    .line_height(px(34.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_primary)
                    .child(title.to_owned()),
            )
            .child(
                div()
                    .pt(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when(!items.is_empty(), |row| {
                        row.child(
                            primary_icon_button("rel-play", Icon::Play, "Play all", tokens)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let items = this.remote_list_items(RemoteList::Related);
                                    this.action_play_remote_items(&items, 0, false, cx);
                                })),
                        )
                    })
                    .when_some(wave, gpui::ParentElement::child),
            );

        let mut list = div().w_full().flex().flex_col().gap(px(2.0));
        if items.is_empty() {
            list = list.child(muted_hint("No related tracks from this source.", tokens));
        }
        for (idx, item) in items.iter().enumerate() {
            let num = u32::try_from(idx + 1).unwrap_or(u32::MAX);
            list = list.child(self.render_remote_track_row(
                "rel-tr",
                idx,
                num,
                item,
                RemoteList::Related,
                true,
                tokens,
                cx,
            ));
        }
        let remote = &self.state.sources.remote;
        let more = remote.related_cursor.is_some().then(|| {
            let busy = remote.related_loading_more;
            secondary_button(
                "rel-more",
                if busy { "Loading..." } else { "Show more" },
                false,
                tokens,
            )
            .when(!busy, |b| {
                b.on_click(cx.listener(|this, _, _, cx| this.action_more_related(cx)))
            })
        });

        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(header)
            .child(list)
            .when_some(more, |c, b| c.child(div().flex().justify_center().child(b)))
            .into_any_element()
    }
}
