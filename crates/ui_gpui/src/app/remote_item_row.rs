//! Shared ephemeral remote track row (`pa~*` cover art, DRM badge, play,
//! queue, favorite, and inline playlist picker) used by remote Search and
//! `Route::Sources` collection browsing.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{format_duration_ms, join_meta_parts};
use crate::app::tooltip::TipExt;
use crate::app::widgets::{
    borderless_icon_button, favorite_icon_button, render_meta_chip, secondary_button, with_tnum,
};
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};
use timbre_client_kernel::{ArtId, Delivery, ProviderItem, TrackId};

impl TimbreApp {
    /// Render an inline playlist selector strip when the user clicks "Add to
    /// playlist" on a remote track item.
    pub(crate) fn render_remote_playlist_picker(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let item = self.state.sources.playlist_picker_item.as_ref()?.clone();
        let mut bar = div()
            .w_full()
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(8.0))
            .bg(tokens.pane_popover)
            .border_1()
            .border_color(tokens.surface_line)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink_secondary)
                    .child(format!("Add \"{}\" to playlist:", item.title)),
            );

        if self.state.catalog.playlists.is_empty() {
            bar = bar.child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_faint)
                    .child("Create a playlist first."),
            );
        } else {
            for (idx, pl) in self.state.catalog.playlists.iter().enumerate() {
                let pid = pl.id.clone();
                let pname = pl.name.clone();
                let target_item = item.clone();
                bar = bar.child(
                    secondary_button(("rem-pl-pick", idx), pl.name.clone(), false, tokens)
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
        }
        bar = bar.child(
            borderless_icon_button("rem-pl-close", Icon::Close, 13.0, 26.0, false, tokens)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.sources.playlist_picker_item = None;
                    cx.notify();
                })),
        );
        Some(bar.into_any_element())
    }

    /// Render one remote track item row shared between remote Search and
    /// Sources collection browsing.
    pub(crate) fn render_remote_item_row(
        &self,
        id_prefix: &'static str,
        idx: usize,
        item: &ProviderItem,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let art_id = item.art_id.as_deref().and_then(|raw| ArtId::new(raw).ok());
        let art = self.cover_image(art_id.as_ref(), ArtSize::Mini, cx);
        let artist_str = item
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let album_str = item.album_name.as_deref().unwrap_or("");
        let sub = join_meta_parts(&[&artist_str, album_str]);
        let is_drm = item.delivery == Delivery::ClientDrm;
        let is_fav =
            TrackId::new(&item.id).is_ok_and(|tid| self.state.catalog.is_track_favorite(&tid));
        let item_play = item.clone();
        let actions = self.render_remote_item_actions(idx, item, is_fav, tokens, cx);
        let dur_ms = item.duration_ms.unwrap_or(0);
        let row_opacity = if is_drm { 0.60 } else { 1.0 };

        div()
            .id((id_prefix, idx))
            .w_full()
            .h(px(50.0))
            .px(px(10.0))
            .rounded(px(8.0))
            .hover(|s| s.bg(tokens.hover_fill))
            .flex()
            .items_center()
            .gap(px(12.0))
            .opacity(row_opacity)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.action_play_provider_item(item_play.clone(), cx);
            }))
            .child(render_cover_box(
                art, &item.id, album_str, 38.0, 5.0, false, theme, tokens,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .min_w(px(0.0))
                                    .flex_shrink()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens.ink_primary)
                                    .child_ellipsis(item.title.clone()),
                            )
                            .when(is_drm, |row| {
                                row.child(render_meta_chip("DRM", true, tokens))
                            }),
                    )
                    .when(!sub.is_empty(), |col| {
                        col.child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.ink_secondary)
                                .child_ellipsis(sub),
                        )
                    }),
            )
            .child(actions)
            .when(dur_ms > 0, |row| {
                row.child(
                    with_tnum(
                        div()
                            .w(px(44.0))
                            .flex_shrink_0()
                            .text_right()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_faint),
                    )
                    .child(format_duration_ms(dur_ms)),
                )
            })
            .into_any_element()
    }

    fn render_remote_item_actions(
        &self,
        idx: usize,
        item: &ProviderItem,
        is_fav: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let item_queue = item.clone();
        let item_fav = item.clone();
        let item_pl = item.clone();
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                borderless_icon_button(("rem-q", idx), Icon::Plus, 14.0, 28.0, false, tokens)
                    .tip("Add to queue", theme)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.action_queue_provider_item(item_queue.clone(), cx);
                    })),
            )
            .when(!self.state.catalog.playlists.is_empty(), |row| {
                row.child(
                    borderless_icon_button(
                        ("rem-pl", idx),
                        Icon::Playlists,
                        14.0,
                        28.0,
                        false,
                        tokens,
                    )
                    .tip("Add to playlist", theme)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.state.sources.playlist_picker_item = Some(item_pl.clone());
                        cx.notify();
                    })),
                )
            })
            .child(
                favorite_icon_button(("rem-fav", idx), is_fav, 14.0, 28.0, tokens)
                    .tip(
                        if is_fav {
                            "Remove from favorites"
                        } else {
                            "Like"
                        },
                        theme,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.action_toggle_provider_item_favorite(item_fav.clone(), cx);
                    })),
            )
            .into_any_element()
    }
}
