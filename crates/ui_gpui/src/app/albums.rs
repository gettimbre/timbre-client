//! Virtualized `Albums` browser with independent `320px` Split column header
//! (`Albums`, sort cycle, `Split | Grid` icon switch), full-width `uniform_list`
//! rows, and transparent Detail stage.

use crate::app::TimbreApp;
use crate::app::albums_grid::render_grid_detail_bar;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{
    AlbumLayoutMode, album_sort_short_label, format_album_runtime, format_track_count,
    next_album_sort,
};
use crate::app::widgets::{active_row_tick, segment_icon_button};
use crate::icons::Icon;
use crate::theme::{ThemeTokens, tokens_for};
use gpui::{
    AnyElement, Context, FontWeight, RenderImage, SharedString, WeakEntity, Window, div,
    prelude::*, px, uniform_list,
};
use std::sync::Arc;
use timbre_client_kernel::{Album, AlbumId, ThemeMode};

impl TimbreApp {
    pub(crate) fn render_albums_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        if self.state.albums.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.render_albums_header(true, &tokens, cx))
                .child(
                    div().flex_1().flex().items_center().justify_center().child(
                        div()
                            .text_xs()
                            .text_color(tokens.ink_faint)
                            .child("No albums in catalog yet"),
                    ),
                )
                .into_any_element();
        }

        match self.state.album_layout {
            AlbumLayoutMode::Split => {
                let list_pane = self.render_album_split_pane(&tokens, cx);
                let detail = self.render_album_detail_stage(cx);
                div()
                    .size_full()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .flex()
                    .child(list_pane)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .overflow_hidden()
                            .child(detail),
                    )
                    .into_any_element()
            }
            AlbumLayoutMode::Grid if self.state.grid_showing_detail => {
                let detail = self.render_album_detail_stage(cx);
                div()
                    .size_full()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(render_grid_detail_bar(&tokens, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .child(detail),
                    )
                    .into_any_element()
            }
            AlbumLayoutMode::Grid => div()
                .size_full()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .overflow_hidden()
                .bg(tokens.pane_subtle)
                .flex()
                .flex_col()
                .child(self.render_albums_header(true, &tokens, cx))
                .child(
                    div()
                        .flex_1()
                        .min_h(px(0.0))
                        .w_full()
                        .overflow_hidden()
                        .child(self.render_album_grid(window, cx)),
                )
                .into_any_element(),
        }
    }

    fn render_albums_header(
        &self,
        wide_pad: bool,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layout = self.state.album_layout;
        let sort = self.state.album_sort;
        let next_sort = next_album_sort(sort);
        let pad_x = if wide_pad { 22.0 } else { 16.0 };

        div()
            .w_full()
            .px(px(pad_x))
            .pt(px(16.0))
            .pb(px(10.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens.ink_primary)
                            .child("Albums"),
                    )
                    .when(wide_pad, |row| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(tokens.ink_faint)
                                .child(format!("{}", self.state.albums.len())),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("al-sort-cycle")
                            .h(px(28.0))
                            .px(px(9.0))
                            .rounded(px(2.0))
                            .border_1()
                            .border_color(tokens.line)
                            .bg(tokens.pane_sidebar)
                            .hover(|s| s.bg(tokens.hover_fill).border_color(tokens.line_hi))
                            .flex()
                            .items_center()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.ink_secondary)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.action_set_album_sort(next_sort, cx);
                            }))
                            .child(album_sort_short_label(sort)),
                    )
                    .child(render_layout_switch(layout, tokens, cx)),
            )
            .into_any_element()
    }

    fn render_album_split_pane(&self, tokens: &ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let header = self.render_albums_header(false, tokens, cx);
        let albums: Vec<Album> = self.state.albums.clone();
        let selected_id = self.state.selected_album_id.clone();
        let theme = self.state.theme;
        let tok = *tokens;
        let total = albums.len();
        let scroll = self.album_list_scroll.clone();
        let view = cx.entity().downgrade();

        div()
            .w(px(320.0))
            .flex_shrink_0()
            .h_full()
            .border_r_1()
            .border_color(tokens.line)
            .bg(tokens.pane_subtle)
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .px(px(8.0))
                    .pb(px(8.0))
                    .overflow_hidden()
                    .child(
                        uniform_list("albums-split-list", total, move |range, _window, cx| {
                            let mut out = Vec::with_capacity(range.len());
                            for idx in range {
                                let Some(album) = albums.get(idx) else {
                                    continue;
                                };
                                let art: Option<Arc<RenderImage>> = view
                                    .update(cx, |app, cx| {
                                        app.cover_image(album.cover_art_id.as_ref(), false, cx)
                                    })
                                    .ok()
                                    .flatten();
                                out.push(render_split_album_row(
                                    idx,
                                    album,
                                    art,
                                    selected_id.as_ref(),
                                    theme,
                                    &tok,
                                    &view,
                                ));
                            }
                            out
                        })
                        .size_full()
                        .track_scroll(scroll),
                    ),
            )
            .into_any_element()
    }
}

pub(crate) fn render_layout_switch(
    layout: AlbumLayoutMode,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    div()
        .p(px(2.0))
        .rounded(px(2.0))
        .border_1()
        .border_color(tokens.line)
        .bg(tokens.pane_sidebar)
        .flex()
        .items_center()
        .gap(px(2.0))
        .child(
            segment_icon_button(
                "al-layout-split",
                Icon::Split,
                layout == AlbumLayoutMode::Split,
                tokens,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.album_layout = AlbumLayoutMode::Split;
                this.state.grid_showing_detail = false;
                cx.notify();
            })),
        )
        .child(
            segment_icon_button(
                "al-layout-grid",
                Icon::Grid,
                layout == AlbumLayoutMode::Grid,
                tokens,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.album_layout = AlbumLayoutMode::Grid;
                this.state.grid_showing_detail = false;
                cx.notify();
            })),
        )
        .into_any_element()
}

fn render_split_album_row(
    idx: usize,
    album: &Album,
    art: Option<Arc<RenderImage>>,
    selected_id: Option<&AlbumId>,
    theme: ThemeMode,
    tokens: &ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let active = selected_id == Some(&album.id);
    let aid = album.id.clone();
    let v_click = view.clone();
    let (sub, right_tag) = split_row_meta(album);

    div()
        .id(SharedString::from(format!("al-row-{idx}")))
        .relative()
        .w_full()
        .h(px(56.0))
        .px(px(10.0))
        .rounded(px(2.0))
        .bg(if active {
            tokens.active_fill
        } else {
            gpui::transparent_black()
        })
        .hover(|s| s.bg(tokens.hover_fill))
        .flex()
        .items_center()
        .gap(px(10.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = v_click.update(cx, |app, cx| {
                app.action_select_album(aid.clone(), cx);
            });
        })
        .child(active_row_tick(56.0, active, tokens))
        .child(render_cover_box(
            art,
            album.id.as_str(),
            &album.name,
            38.0,
            2.0,
            false,
            theme,
            tokens,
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
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(11.0))
                .text_color(tokens.ink_faint)
                .child(right_tag),
        )
        .into_any_element()
}

pub(crate) fn split_row_meta(album: &Album) -> (String, String) {
    let tracks_label = format_track_count(usize::try_from(album.song_count).unwrap_or(0));
    let sub = if album.display_artist.trim().is_empty() {
        tracks_label
    } else {
        album.display_artist.clone()
    };
    let right_tag = album.year.map_or_else(
        || format_album_runtime(album.duration_ms),
        |y| y.to_string(),
    );
    (sub, right_tag)
}
