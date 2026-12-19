//! Shared ephemeral remote item row (`pa~*` cover art, hover Play scrim,
//! active equalizer, DRM badge, linked artist and album credits, and
//! hover-revealed actions) used by remote Search and `Route::Sources`. Album
//! and artist items open their provider pages; tracks play.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::remote_row_parts::render_kind_tail;
use crate::app::state::format_duration_ms;
use crate::app::tooltip::TipExt;
use crate::app::widgets::{
    borderless_icon_button, favorite_icon_button, render_equalizer_bars_colored, render_meta_chip,
    with_tnum,
};
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, hsla, prelude::*};
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{
    ArtId, Delivery, EntityKind, PlaybackState, ProviderItem, ThemeMode, TrackId,
};

pub(crate) const REMOTE_ROW_GROUP: &str = "rem-row-grp";

impl TimbreApp {
    /// Render one remote track item row matching `tracks_row.rs` visual craft
    /// (56 px height, 40x40 cover with Play scrim / active equalizer, hover-revealed actions).
    pub(crate) fn render_remote_item_row(
        &self,
        id_prefix: &'static str,
        idx: usize,
        item: &ProviderItem,
        removable: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let art_id = item.art_id.as_deref().and_then(|raw| ArtId::new(raw).ok());
        let art = self.cover_image(art_id.as_ref(), ArtSize::Mini, cx);
        let album_str = item.album_name.as_deref().unwrap_or("");
        let sub = self.render_remote_subline(item, tokens, cx);
        let page = self.state.sources.item_page(item);
        let is_track = item.kind == EntityKind::Track;
        let is_drm = is_track && item.delivery == Delivery::ClientDrm;
        let is_active = self
            .playback
            .active_track()
            .is_some_and(|t| t.id.as_str() == item.id);
        let is_playing = self.state.playback.playback_state == PlaybackState::Playing;
        let is_fav =
            TrackId::new(&item.id).is_ok_and(|tid| self.state.catalog.is_track_favorite(&tid));
        let item_play = item.clone();
        let actions = if is_track {
            self.render_remote_item_actions(idx, item, is_fav, removable, tokens, cx)
        } else {
            let play_btn = (matches!(item.kind, EntityKind::Playlist | EntityKind::Album)
                && page.is_some())
            .then(|| {
                let play_item = item.clone();
                borderless_icon_button(("rem-col-play", idx), Icon::Play, 13.0, 28.0, false, tokens)
                    .tip("Play", theme)
                    .opacity(0.0)
                    .group_hover(REMOTE_ROW_GROUP, |s| s.opacity(1.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.action_play_provider_item(play_item.clone(), cx);
                    }))
                    .into_any_element()
            });
            render_kind_tail(item.kind, page.is_some(), play_btn, tokens)
        };
        let dur_ms = item.duration_ms.unwrap_or(0);
        let row_bg = if is_active {
            tokens.accent_soft_fill
        } else {
            gpui::transparent_black()
        };
        let cover = render_remote_cover(
            art, &item.id, album_str, is_active, is_playing, is_drm, theme, tokens,
        );
        let title_stack = render_remote_title_stack(
            &item.title,
            sub,
            is_active,
            is_drm,
            item.meta.is_preview(),
            tokens,
        );

        let mut row = div()
            .id((id_prefix, idx))
            .group(REMOTE_ROW_GROUP)
            .w_full()
            .h(px(56.0))
            .px(px(12.0))
            .rounded(px(8.0))
            .bg(row_bg)
            .flex()
            .items_center()
            .gap(px(12.0))
            .when(is_drm, |r| r.opacity(0.55).cursor_default())
            .when(!is_drm, |r| {
                r.cursor_pointer()
                    .hover(move |s| {
                        s.bg(if is_active {
                            tokens.accent_soft_fill
                        } else {
                            tokens.hover_fill
                        })
                    })
                    .active(|s| s.bg(tokens.active_fill))
            });
        row = row.on_click(cx.listener(move |this, _, window, cx| match &page {
            Some(target) => this.open_remote_page(target.clone(), Some(window), cx),
            None if item_play.kind == EntityKind::Track => {
                this.action_play_provider_item(item_play.clone(), cx);
            }
            None => {}
        }));

        row.child(cover)
            .child(title_stack)
            .child(actions)
            .when(dur_ms > 0, |r| {
                r.child(
                    with_tnum(
                        div()
                            .w(px(52.0))
                            .flex_shrink_0()
                            .text_right()
                            .text_size(px(12.5))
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
        removable: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let can_pick = !self.state.catalog.playlists.is_empty()
            || self
                .state
                .sources
                .provider_with(&item.id, capability::LIBRARY_WRITE)
                .is_some();
        let remove_id = item.id.clone();
        let item_queue = item.clone();
        let item_fav = item.clone();
        let item_pl = item.clone();
        let fav_btn = favorite_icon_button(("rem-fav", idx), is_fav, 14.0, 28.0, tokens).tip(
            if is_fav {
                "Remove from favorites"
            } else {
                "Like"
            },
            theme,
        );
        let fav_el = if is_fav {
            fav_btn
        } else {
            fav_btn
                .opacity(0.0)
                .group_hover(REMOTE_ROW_GROUP, |s| s.opacity(1.0))
        };

        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                borderless_icon_button(("rem-q", idx), Icon::Plus, 14.0, 28.0, false, tokens)
                    .tip("Add to queue", theme)
                    .opacity(0.0)
                    .group_hover(REMOTE_ROW_GROUP, |s| s.opacity(1.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.action_queue_provider_item(item_queue.clone(), cx);
                    })),
            )
            .when(can_pick, |row| {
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
                    .opacity(0.0)
                    .group_hover(REMOTE_ROW_GROUP, |s| s.opacity(1.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.action_open_remote_playlist_picker(item_pl.clone(), cx);
                    })),
                )
            })
            .child(fav_el.on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.action_toggle_provider_item_favorite(item_fav.clone(), cx);
            })))
            .when(removable, |row| {
                row.child(
                    borderless_icon_button(
                        ("rem-del", idx),
                        Icon::Close,
                        12.0,
                        28.0,
                        false,
                        tokens,
                    )
                    .tip("Remove from this playlist", theme)
                    .opacity(0.0)
                    .group_hover(REMOTE_ROW_GROUP, |s| s.opacity(1.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.action_remove_from_provider_playlist(remove_id.clone(), cx);
                    })),
                )
            })
            .into_any_element()
    }
}

fn render_remote_title_stack(
    title: &str,
    sub: Option<AnyElement>,
    is_active: bool,
    is_drm: bool,
    is_preview: bool,
    tokens: &ThemeTokens,
) -> AnyElement {
    let title_color = if is_active {
        tokens.accent
    } else {
        tokens.ink_primary
    };
    div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(1.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex_shrink_1()
                        .text_size(px(13.5))
                        .font_weight(if is_active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(title_color)
                        .child_ellipsis(title.to_owned()),
                )
                .when(is_preview, |r| {
                    r.child(render_meta_chip("Preview", false, tokens))
                })
                .when(is_drm, |r| r.child(render_meta_chip("DRM", true, tokens))),
        )
        .when_some(sub, gpui::ParentElement::child)
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "renders cover art with active equalizer or hover Play scrim from row flags"
)]
fn render_remote_cover(
    art: Option<std::sync::Arc<gpui::RenderImage>>,
    item_id: &str,
    album: &str,
    is_active: bool,
    is_playing: bool,
    is_drm: bool,
    theme: ThemeMode,
    tokens: &ThemeTokens,
) -> AnyElement {
    let base = render_cover_box(art, item_id, album, 40.0, 5.0, false, theme, tokens);
    let scrim_fg = if theme == ThemeMode::Light {
        gpui::white()
    } else {
        tokens.accent
    };
    let overlay = if is_active {
        Some(
            div()
                .absolute()
                .inset_0()
                .rounded(px(5.0))
                .bg(hsla(0.0, 0.0, 0.0, 0.52))
                .flex()
                .items_center()
                .justify_center()
                .child(render_equalizer_bars_colored(is_playing, scrim_fg)),
        )
    } else if !is_drm {
        Some(
            div()
                .absolute()
                .inset_0()
                .rounded(px(5.0))
                .bg(hsla(0.0, 0.0, 0.0, 0.45))
                .opacity(0.0)
                .group_hover(REMOTE_ROW_GROUP, |s| s.opacity(1.0))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(Icon::Play, 14.0, gpui::white())),
        )
    } else {
        None
    };
    div()
        .w(px(40.0))
        .h(px(40.0))
        .flex_shrink_0()
        .relative()
        .child(base)
        .when_some(overlay, gpui::ParentElement::child)
        .into_any_element()
}
