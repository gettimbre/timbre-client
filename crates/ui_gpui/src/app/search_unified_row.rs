//! Minimalist monochrome track row for unified deduplicated search:
//! cover art with Play scrim / active equalizer, title & subtitle, crisp
//! best-quality badge (`FLAC`, `320k`, `OPUS`), compact clickable source pill
//! (`Yandex +2`), hover actions, and tabular duration.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{format_duration_ms, join_meta_parts};
use crate::app::tooltip::TipExt;
use crate::app::widgets::{
    borderless_icon_button, favorite_icon_button, render_equalizer_bars_colored, render_meta_chip,
    with_tnum,
};
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, div, hsla, prelude::*};
use timbre_client_core::compact_source_indicator;
use timbre_client_kernel::{
    ArtId, PlaybackState, QualityTier, ThemeMode, TrackId, UnifiedSearchItem,
};

const UNIFIED_ROW_GROUP: &str = "uni-row-grp";

impl TimbreApp {
    pub(crate) fn render_unified_track_row(
        &self,
        id_prefix: &'static str,
        idx: usize,
        item: &UnifiedSearchItem,
        expanded: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let art_id = item.art_id.as_deref().and_then(|raw| ArtId::new(raw).ok());
        let art = self.cover_image(art_id.as_ref(), ArtSize::Mini, cx);
        let album_str = item.album_name.as_deref().unwrap_or("");
        let is_active = self.is_unified_item_active(item);
        let is_playing = self.state.playback.playback_state == PlaybackState::Playing;
        let is_fav = self.is_unified_item_favorite(item);
        let playable = item.playable || item.sources.iter().any(|s| s.playable);
        let dur_ms = item.duration_ms.unwrap_or(0);

        let cover = render_unified_cover(
            art,
            &item.id,
            album_str,
            (is_active, is_playing, playable),
            theme,
            tokens,
        );
        let title_stack = render_unified_title_stack(item, is_active, tokens);
        let badges = self.render_unified_badges(id_prefix, idx, item, expanded, tokens, cx);
        let actions = self.render_unified_actions(id_prefix, idx, item, is_fav, tokens, cx);

        let row_bg = if is_active {
            tokens.accent_soft_fill
        } else {
            gpui::transparent_black()
        };
        let item_play = item.clone();

        let mut row = div()
            .id((id_prefix, idx))
            .group(UNIFIED_ROW_GROUP)
            .w_full()
            .h(px(56.0))
            .px(px(12.0))
            .rounded(px(8.0))
            .bg(row_bg)
            .flex()
            .items_center()
            .gap(px(12.0))
            .when(!playable, |r| r.opacity(0.55).cursor_default())
            .when(playable, |r| {
                r.cursor_pointer()
                    .hover(move |s| {
                        s.bg(if is_active {
                            tokens.accent_soft_fill
                        } else {
                            tokens.hover_fill
                        })
                    })
                    .active(|s| s.bg(tokens.active_fill))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.action_play_unified_item(&item_play, None, cx);
                    }))
            });

        row = row
            .child(cover)
            .child(title_stack)
            .child(badges)
            .child(actions)
            .when(dur_ms > 0, |r| {
                r.child(
                    with_tnum(
                        div()
                            .w(px(48.0))
                            .flex_shrink_0()
                            .text_right()
                            .text_size(px(12.5))
                            .text_color(tokens.ink_faint),
                    )
                    .child(format_duration_ms(dur_ms)),
                )
            });

        row.into_any_element()
    }

    fn is_unified_item_active(&self, item: &UnifiedSearchItem) -> bool {
        let Some(active) = self.playback.active_track() else {
            return false;
        };
        let active_str = active.id.as_str();
        active_str == item.id || item.sources.iter().any(|s| s.id == active_str)
    }

    fn is_unified_item_favorite(&self, item: &UnifiedSearchItem) -> bool {
        let is_fav = |raw: &str| {
            TrackId::new(raw).is_ok_and(|tid| self.state.catalog.is_track_favorite(&tid))
        };
        item.is_favorite
            || is_fav(&item.id)
            || item.library_track_id.as_deref().is_some_and(is_fav)
            || item.sources.iter().any(|s| is_fav(&s.id))
    }

    fn render_unified_badges(
        &self,
        id_prefix: &'static str,
        idx: usize,
        item: &UnifiedSearchItem,
        expanded: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let has_multi = item.sources.len() > 1;
        let source_text = compact_source_indicator(item);
        let quality_el = (!item.quality.label.is_empty())
            .then(|| render_quality_badge(&item.quality.label, item.quality.tier, tokens));

        let mut source_chip = div()
            .id((id_prefix, idx.saturating_add(10_000)))
            .flex_shrink_0()
            .px(px(6.0))
            .py(px(1.5))
            .rounded(px(5.0))
            .bg(if expanded {
                tokens.active_fill
            } else {
                tokens.control_fill
            })
            .border_1()
            .border_color(if expanded {
                tokens.ink_secondary
            } else {
                tokens.surface_line
            })
            .text_size(px(10.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if expanded {
                tokens.ink_primary
            } else {
                tokens.ink_secondary
            })
            .child(source_text);

        if has_multi {
            let toggle_id = item.id.clone();
            source_chip = source_chip
                .cursor_pointer()
                .tip("Switch source", theme)
                .hover(|s| s.bg(tokens.hover_fill).text_color(tokens.ink_primary))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.state.sources.unified.toggle_source_picker(&toggle_id);
                    cx.notify();
                }));
        }

        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(5.0))
            .when_some(quality_el, gpui::ParentElement::child)
            .child(source_chip)
            .into_any_element()
    }

    fn render_unified_actions(
        &self,
        id_prefix: &'static str,
        idx: usize,
        item: &UnifiedSearchItem,
        is_fav: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let item_q = item.clone();
        let item_fav = item.clone();
        let fav_btn = favorite_icon_button(
            (id_prefix, idx.saturating_add(30_000)),
            is_fav,
            14.0,
            26.0,
            tokens,
        )
        .tip(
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
                .group_hover(UNIFIED_ROW_GROUP, |s| s.opacity(1.0))
        };

        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                borderless_icon_button(
                    (id_prefix, idx.saturating_add(20_000)),
                    Icon::Plus,
                    14.0,
                    26.0,
                    false,
                    tokens,
                )
                .tip("Add to queue", theme)
                .opacity(0.0)
                .group_hover(UNIFIED_ROW_GROUP, |s| s.opacity(1.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.action_queue_unified_item(&item_q, cx);
                })),
            )
            .child(fav_el.on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.action_toggle_unified_favorite(&item_fav, cx);
            })))
            .into_any_element()
    }
}

fn render_quality_badge(label: &str, tier: QualityTier, tokens: &ThemeTokens) -> AnyElement {
    if tier == QualityTier::CatalogOnly {
        return render_meta_chip(label.to_owned(), true, tokens);
    }
    let is_lossless = tier.is_lossless();
    let (bg, fg, weight) = if is_lossless {
        (tokens.active_fill, tokens.ink_primary, FontWeight::SEMIBOLD)
    } else {
        (
            tokens.control_fill,
            tokens.ink_secondary,
            FontWeight::MEDIUM,
        )
    };
    div()
        .flex_shrink_0()
        .px(px(6.0))
        .py(px(1.5))
        .rounded(px(5.0))
        .bg(bg)
        .border_1()
        .border_color(tokens.surface_line)
        .text_size(px(10.0))
        .font_weight(weight)
        .text_color(fg)
        .child(label.to_owned())
        .into_any_element()
}

fn render_unified_title_stack(
    item: &UnifiedSearchItem,
    is_active: bool,
    tokens: &ThemeTokens,
) -> AnyElement {
    let artist = item
        .artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let album = item.album_name.as_deref().unwrap_or("");
    let subtitle = join_meta_parts(&[&artist, album]);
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
                .min_w(px(0.0))
                .text_size(px(13.5))
                .font_weight(if is_active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(title_color)
                .child_ellipsis(item.title.clone()),
        )
        .when(!subtitle.is_empty(), |col| {
            col.child(
                div()
                    .min_w(px(0.0))
                    .text_size(px(12.0))
                    .text_color(tokens.ink_secondary)
                    .child_ellipsis(subtitle),
            )
        })
        .into_any_element()
}

fn render_unified_cover(
    art: Option<std::sync::Arc<gpui::RenderImage>>,
    item_id: &str,
    album: &str,
    flags: (bool, bool, bool),
    theme: ThemeMode,
    tokens: &ThemeTokens,
) -> AnyElement {
    let (is_active, is_playing, playable) = flags;
    let base = render_cover_box(art, item_id, album, 40.0, 5.0, false, theme, tokens);
    let scrim_fg = if theme == ThemeMode::Light {
        gpui::white()
    } else {
        tokens.accent
    };
    let scrim = |alpha: f32| {
        div()
            .absolute()
            .inset_0()
            .rounded(px(5.0))
            .bg(hsla(0.0, 0.0, 0.0, alpha))
            .flex()
            .items_center()
            .justify_center()
    };
    let overlay = if is_active {
        Some(scrim(0.52).child(render_equalizer_bars_colored(is_playing, scrim_fg)))
    } else if playable {
        Some(
            scrim(0.45)
                .opacity(0.0)
                .group_hover(UNIFIED_ROW_GROUP, |s| s.opacity(1.0))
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
