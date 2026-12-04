//! Virtualized `Albums` browser supporting `Split | Grid` toggle, sort selector
//! (`Name`, `Newest`, `Artist`, `Year`), fixed `332px` Split list, and row-based
//! `uniform_list` Grid scaling to 10,000+ albums.

use crate::app::TimbreApp;
use crate::app::state::{AlbumLayoutMode, grid_column_count, grid_row_count, grid_row_slice};
use crate::app::widgets::{render_cover_box, secondary_button, segment_button};
use crate::theme::{ThemeTokens, tokens_for};
use gpui::{
    AnyElement, Context, RenderImage, SharedString, Window, div, prelude::*, px, uniform_list,
};
use std::sync::Arc;
use timbre_client_kernel::{Album, AlbumSort};

const SORT_OPTIONS: [(AlbumSort, &str); 4] = [
    (AlbumSort::Name, "Name"),
    (AlbumSort::Newest, "Newest"),
    (AlbumSort::Artist, "Artist"),
    (AlbumSort::Year, "Year"),
];

impl TimbreApp {
    pub(crate) fn render_albums_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let layout = self.state.album_layout;
        let toolbar = self.render_albums_toolbar(tokens, cx);

        let content = if self.state.albums.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child("No albums in catalog yet"),
                )
                .into_any_element()
        } else {
            match layout {
                AlbumLayoutMode::Split => {
                    let list = self.render_album_split_list(cx);
                    let detail = self.render_album_detail_stage(cx);
                    div()
                        .flex_1()
                        .min_h(px(0.0))
                        .flex()
                        .child(list)
                        .child(div().flex_1().min_w(px(0.0)).h_full().child(detail))
                        .into_any_element()
                }
                AlbumLayoutMode::Grid if self.state.grid_showing_detail => {
                    self.render_album_detail_stage(cx)
                }
                AlbumLayoutMode::Grid => self.render_album_grid(window, cx).into_any_element(),
            }
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(div().flex_1().min_h(px(0.0)).w_full().flex().child(content))
    }

    fn render_albums_toolbar(&self, tokens: ThemeTokens, cx: &mut Context<Self>) -> AnyElement {
        let layout = self.state.album_layout;
        let sort = self.state.album_sort;

        let mut sort_bar = div().flex().items_center().gap(px(4.0));
        for (mode, label) in SORT_OPTIONS {
            sort_bar = sort_bar.child(
                secondary_button(
                    SharedString::from(format!("al-sort-{label}")),
                    label,
                    sort == mode,
                    tokens,
                )
                .h(px(26.0))
                .px(px(8.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_set_album_sort(mode, cx);
                })),
            );
        }

        div()
            .h(px(46.0))
            .px(px(16.0))
            .border_b_1()
            .border_color(tokens.line)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                segment_button(
                                    "al-layout-split",
                                    "Split",
                                    layout == AlbumLayoutMode::Split,
                                    tokens,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.state.album_layout = AlbumLayoutMode::Split;
                                        this.state.grid_showing_detail = false;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                segment_button(
                                    "al-layout-grid",
                                    "Grid",
                                    layout == AlbumLayoutMode::Grid,
                                    tokens,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.state.album_layout = AlbumLayoutMode::Grid;
                                        this.state.grid_showing_detail = false;
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .when(
                        layout == AlbumLayoutMode::Grid && self.state.grid_showing_detail,
                        |row| {
                            row.child(
                                secondary_button("al-grid-back", "Back to Grid", false, tokens)
                                    .h(px(26.0))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.grid_showing_detail = false;
                                        cx.notify();
                                    })),
                            )
                        },
                    ),
            )
            .child(sort_bar)
            .into_any_element()
    }

    fn render_album_split_list(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let tokens = tokens_for(self.state.theme);
        let albums: Vec<Album> = self.state.albums.clone();
        let selected_id = self.state.selected_album_id.clone();
        let total = albums.len();
        let scroll = self.album_list_scroll.clone();
        let view = cx.entity().downgrade();

        div()
            .w(px(332.0))
            .flex_shrink_0()
            .h_full()
            .border_r_1()
            .border_color(tokens.line)
            .bg(tokens.pane_card)
            .p(px(6.0))
            .child(
                uniform_list("albums-split-list", total, move |range, _window, cx| {
                    let mut out = Vec::with_capacity(range.len());
                    for idx in range {
                        let Some(album) = albums.get(idx) else {
                            continue;
                        };
                        let active = selected_id.as_ref() == Some(&album.id);
                        let art: Option<Arc<RenderImage>> = view
                            .update(cx, |app, cx| {
                                app.cover_image(album.cover_art_id.as_ref(), false, cx)
                            })
                            .ok()
                            .flatten();
                        let aid = album.id.clone();
                        let v_click = view.clone();
                        let sub = match album.year {
                            Some(y) => format!("{} - {y}", album.display_artist),
                            None => album.display_artist.clone(),
                        };

                        out.push(
                            div()
                                .id(SharedString::from(format!("al-row-{idx}")))
                                .h(px(54.0))
                                .px(px(8.0))
                                .rounded(px(2.0))
                                .border_l_2()
                                .border_color(if active {
                                    tokens.accent
                                } else {
                                    gpui::transparent_black()
                                })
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
                                .child(render_cover_box(
                                    art,
                                    album.id.as_str(),
                                    38.0,
                                    2.0,
                                    false,
                                    tokens,
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(tokens.ink_primary)
                                                .truncate()
                                                .child(album.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(tokens.ink_secondary)
                                                .truncate()
                                                .child(sub),
                                        ),
                                ),
                        );
                    }
                    out
                })
                .size_full()
                .track_scroll(scroll),
            )
            .into_any_element()
    }

    fn render_album_grid(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let vp_w = f32::from(window.viewport_size().width);
        let chrome_w = if self.state.sidebar_open { 210.0 } else { 0.0 }
            + if self.state.right_drawer_open {
                316.0
            } else {
                0.0
            }
            + 48.0;
        let cols = grid_column_count((vp_w - chrome_w).max(200.0));
        let albums: Vec<Album> = self.state.albums.clone();
        let row_count = grid_row_count(albums.len(), cols);
        let scroll = self.album_grid_scroll.clone();
        let view = cx.entity().downgrade();

        div().size_full().p(px(16.0)).child(
            uniform_list("albums-grid-rows", row_count, move |range, _window, cx| {
                let mut rows = Vec::with_capacity(range.len());
                for row_idx in range {
                    let (start, end) = grid_row_slice(row_idx, cols, albums.len());
                    let mut row_div = div()
                        .h(px(236.0))
                        .w_full()
                        .pb(px(14.0))
                        .flex()
                        .items_start()
                        .gap(px(16.0));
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
                        row_div = row_div.child(
                            div()
                                .id(SharedString::from(format!("al-card-{item_idx}")))
                                .w(px(168.0))
                                .p(px(6.0))
                                .rounded(px(4.0))
                                .hover(|s| s.bg(tokens.hover_fill))
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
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
                                    156.0,
                                    3.0,
                                    false,
                                    tokens,
                                ))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(tokens.ink_primary)
                                        .truncate()
                                        .child(album.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(tokens.ink_secondary)
                                        .truncate()
                                        .child(album.display_artist.clone()),
                                ),
                        );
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
