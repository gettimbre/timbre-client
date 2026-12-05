//! Responsive multi-column Cover Grid for the `Albums` browser filling full
//! center width with balanced spacer cells on partial final rows.

use crate::app::TimbreApp;
use crate::app::albums::{render_layout_switch, split_row_meta};
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{AlbumLayoutMode, grid_column_count, grid_row_count, grid_row_slice};
use crate::app::widgets::secondary_icon_button;
use crate::icons::Icon;
use crate::theme::{ThemeTokens, tokens_for};
use gpui::{
    AnyElement, Context, FontWeight, RenderImage, SharedString, Window, div, prelude::*, px,
    uniform_list,
};
use std::sync::Arc;
use timbre_client_kernel::Album;

impl TimbreApp {
    pub(crate) fn render_album_grid(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let theme = self.state.theme;
        let vp_w = f32::from(window.viewport_size().width);
        let sidebar_w = if self.state.sidebar_open { 210.0 } else { 0.0 };
        let drawer_w = if self.state.right_drawer_open {
            316.0
        } else {
            0.0
        };
        let avail_w = (vp_w - sidebar_w - drawer_w - 32.0).max(200.0);
        let cols = grid_column_count(avail_w);
        let cols_f = f32::from(u16::try_from(cols).unwrap_or(1)).max(1.0);
        let card_w = (avail_w - 14.0 * (cols_f - 1.0)) / cols_f;
        let cover_side = (card_w - 12.0).floor().clamp(112.0, 240.0);
        let row_h = (cover_side + 72.0).ceil();

        let albums: Vec<Album> = self.state.albums.clone();
        let row_count = grid_row_count(albums.len(), cols);
        let scroll = self.album_grid_scroll.clone();
        let view = cx.entity().downgrade();

        div().size_full().px(px(16.0)).pb(px(16.0)).child(
            uniform_list("albums-grid-rows", row_count, move |range, _window, cx| {
                let mut rows = Vec::with_capacity(range.len());
                for row_idx in range {
                    let (start, end) = grid_row_slice(row_idx, cols, albums.len());
                    let filled = end.saturating_sub(start);
                    let mut row_div = div()
                        .h(px(row_h))
                        .w_full()
                        .pb(px(14.0))
                        .flex()
                        .items_start()
                        .gap(px(14.0));
                    for item_idx in start..end {
                        let Some(album) = albums.get(item_idx) else {
                            continue;
                        };
                        let art: Option<Arc<RenderImage>> = view
                            .update(cx, |app, cx| {
                                app.cover_image(album.cover_art_id.as_ref(), false, cx)
                            })
                            .ok()
                            .flatten();
                        let aid = album.id.clone();
                        let v_click = view.clone();
                        let (sub, _) = split_row_meta(album);
                        row_div = row_div.child(
                            div()
                                .id(SharedString::from(format!("al-card-{item_idx}")))
                                .flex_1()
                                .min_w(px(0.0))
                                .p(px(6.0))
                                .rounded(px(4.0))
                                .hover(|s| s.bg(tokens.hover_fill))
                                .flex()
                                .flex_col()
                                .gap(px(7.0))
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    let _ = v_click.update(cx, |app, cx| {
                                        app.state.grid_showing_detail = true;
                                        app.action_select_album(aid.clone(), cx);
                                    });
                                })
                                .child(render_cover_box(
                                    art,
                                    album.id.as_str(),
                                    &album.name,
                                    cover_side,
                                    3.0,
                                    false,
                                    theme,
                                    &tokens,
                                ))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(tokens.ink_primary)
                                        .child_ellipsis(album.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(tokens.ink_secondary)
                                        .child_ellipsis(sub),
                                ),
                        );
                    }
                    for _ in filled..cols {
                        row_div = row_div.child(div().flex_1().min_w(px(0.0)));
                    }
                    rows.push(row_div);
                }
                rows
            })
            .size_full()
            .track_scroll(scroll),
        )
    }
}

pub(crate) fn render_grid_detail_bar(
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    div()
        .w_full()
        .px(px(24.0))
        .pt(px(14.0))
        .pb(px(6.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .child(
            secondary_icon_button("al-grid-back", Icon::ChevronLeft, "Albums", false, tokens)
                .h(px(28.0))
                .px(px(10.0))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.grid_showing_detail = false;
                    cx.notify();
                })),
        )
        .child(render_layout_switch(AlbumLayoutMode::Grid, tokens, cx))
        .into_any_element()
}
