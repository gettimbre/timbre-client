//! Remote catalog card and row renderers shared by unified library screens.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::source_chips::render_source_badge;
use crate::app::state::format_duration_ms;
use crate::app::state::remote::{RemotePage, RemoteRef};
use crate::app::tooltip::TipExt;
use crate::app::widgets::{borderless_icon_button, flex_grow_weight, with_tnum};
use crate::icons::Icon;
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, FontWeight, RenderImage, WeakEntity, div, hsla, prelude::*};
use std::sync::Arc;
use timbre_client_kernel::{ArtId, EntityKind, ProviderItem, ThemeMode};

const CARD_GROUP: &str = "uni-card-grp";
const ROW_GROUP: &str = "uni-trk-grp";

pub(crate) fn remote_art_id(item: &ProviderItem) -> Option<ArtId> {
    item.art_id.as_deref().and_then(|raw| ArtId::new(raw).ok())
}

pub(crate) fn remote_badge_for(app: &TimbreApp, item: &ProviderItem) -> String {
    let pid = item.id.split_once('~').map_or("", |(p, _)| p);
    app.provider_display_label(pid)
}

#[expect(
    clippy::too_many_arguments,
    reason = "card takes list index, item, cached art, layout size, badge, theme, tokens, and app handle"
)]
pub(crate) fn render_remote_album_card(
    idx: usize,
    item: &ProviderItem,
    art: Option<Arc<RenderImage>>,
    cover_side: f32,
    badge: &str,
    theme: ThemeMode,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let subtitle = item
        .artists
        .first()
        .map_or_else(|| badge.to_owned(), |a| a.name.clone());
    let parsed = RemoteRef::parse(&item.id);
    let v_click = view.clone();
    let cover = render_cover_box(
        art,
        item.id.as_str(),
        &item.title,
        cover_side,
        8.0,
        false,
        theme,
        tokens,
    )
    .child(
        div()
            .absolute()
            .inset_0()
            .rounded(px(8.0))
            .bg(hsla(0.0, 0.0, 0.0, 0.16))
            .opacity(0.0)
            .group_hover(CARD_GROUP, |s| s.opacity(1.0)),
    );

    div()
        .id(("uni-al-card", idx))
        .group(CARD_GROUP)
        .w(px(cover_side))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            if let Some(r) = parsed.clone() {
                let _ = v_click.update(cx, |app, cx| {
                    app.open_remote_page(RemotePage::Album(r), Some(window), cx);
                });
            }
        })
        .child(cover)
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .w_full()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.ink_primary)
                        .child_ellipsis(item.title.clone()),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_size(px(12.0))
                                .text_color(tokens.ink_secondary)
                                .child_ellipsis(subtitle),
                        )
                        .child(render_source_badge(badge, tokens)),
                ),
        )
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "row takes list index, item, art, layout flags, badge, theme, tokens, and app handle"
)]
pub(crate) fn render_remote_track_catalog_row(
    idx: usize,
    item: &ProviderItem,
    art: Option<Arc<RenderImage>>,
    show_album: bool,
    is_active: bool,
    badge: &str,
    can_station: bool,
    theme: ThemeMode,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let artist = item
        .artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let album_name = item.album_name.clone().unwrap_or_default();
    let dur = item
        .duration_ms
        .map_or_else(String::new, format_duration_ms);
    let v_play = view.clone();
    let (row_bg, title_color) = if is_active {
        (tokens.accent_soft_fill, tokens.accent)
    } else {
        (gpui::transparent_black(), tokens.ink_primary)
    };
    let hover_bg = tokens.hover_fill;
    let station_ref = RemoteRef::parse(&item.id);
    let station_label = item.title.clone();
    let v_station = view.clone();

    let cover = render_cover_box(
        art,
        item.id.as_str(),
        &item.title,
        40.0,
        6.0,
        false,
        theme,
        tokens,
    );

    let title_stack = flex_grow_weight(div().min_w(px(0.0)), 1.6)
        .flex()
        .flex_col()
        .gap(px(1.0))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex_shrink_1()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(title_color)
                        .child_ellipsis(item.title.clone()),
                )
                .child(render_source_badge(badge, tokens)),
        )
        .child(
            div()
                .w_full()
                .text_size(px(12.0))
                .text_color(tokens.ink_secondary)
                .child_ellipsis(artist),
        );

    let station_btn = can_station.then(|| {
        borderless_icon_button(("uni-trk-st", idx), Icon::Wave, 14.0, 28.0, false, tokens)
            .opacity(0.0)
            .group_hover(ROW_GROUP, |s| s.opacity(1.0))
            .tip("Start station", theme)
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                if let Some(r) = station_ref.clone() {
                    let _ = v_station.update(cx, |app, cx| {
                        app.action_start_station(
                            r.provider,
                            Some((r.id, EntityKind::Track)),
                            station_label.clone(),
                            cx,
                        );
                    });
                }
            })
    });

    div()
        .id(("uni-trk-row", idx))
        .group(ROW_GROUP)
        .w_full()
        .h(px(56.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .bg(row_bg)
        .hover(move |s| s.bg(if is_active { row_bg } else { hover_bg }))
        .flex()
        .items_center()
        .gap(px(12.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = v_play.update(cx, |app, cx| app.play_tracks_window(idx, cx));
        })
        .child(cover)
        .child(title_stack)
        .when(show_album, |row| {
            row.child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(12.5))
                    .text_color(tokens.ink_secondary)
                    .child_ellipsis(album_name),
            )
        })
        .child(
            div()
                .w(px(64.0))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_end()
                .children(station_btn),
        )
        .child(
            with_tnum(
                div()
                    .w(px(52.0))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_faint),
            )
            .child(dur),
        )
        .into_any_element()
}

pub(crate) fn render_remote_artist_list_row(
    idx: usize,
    item: &ProviderItem,
    badge: &str,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let parsed = RemoteRef::parse(&item.id);
    let v_click = view.clone();
    div()
        .id(("uni-ar-row", idx))
        .w_full()
        .h(px(36.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .hover(|s| s.bg(tokens.hover_fill))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            if let Some(r) = parsed.clone() {
                let _ = v_click.update(cx, |app, cx| {
                    app.open_remote_page(RemotePage::Artist(r), Some(window), cx);
                });
            }
        })
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(13.5))
                .text_color(tokens.ink_primary)
                .child_ellipsis(item.title.clone()),
        )
        .child(render_source_badge(badge, tokens))
        .into_any_element()
}

pub(crate) fn render_remote_playlist_list_row(
    idx: usize,
    item: &ProviderItem,
    badge: &str,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let parsed = RemoteRef::parse(&item.id);
    let parsed_play = parsed.clone();
    let title = item.title.clone();
    let art_id = item.art_id.clone();
    let v_click = view.clone();
    let v_play = view.clone();
    div()
        .id(("uni-pl-row", idx))
        .group(ROW_GROUP)
        .w_full()
        .h(px(38.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .hover(|s| s.bg(tokens.hover_fill))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .cursor_pointer()
        .on_click(move |_, window, cx| {
            if let Some(reference) = parsed.clone() {
                let page = RemotePage::Collection {
                    reference,
                    title: title.clone(),
                    art_id: art_id.clone(),
                };
                let _ = v_click.update(cx, |app, cx| {
                    app.open_remote_page(page, Some(window), cx);
                });
            }
        })
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(13.5))
                .text_color(tokens.ink_primary)
                .child_ellipsis(item.title.clone()),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    borderless_icon_button(
                        ("uni-pl-play", idx),
                        Icon::Play,
                        12.0,
                        24.0,
                        false,
                        tokens,
                    )
                    .opacity(0.0)
                    .group_hover(ROW_GROUP, |s| s.opacity(1.0))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        if let Some(reference) = parsed_play.clone() {
                            let _ = v_play.update(cx, |app, cx| {
                                app.action_play_remote_collection(reference, cx);
                            });
                        }
                    }),
                )
                .child(render_source_badge(badge, tokens)),
        )
        .into_any_element()
}
