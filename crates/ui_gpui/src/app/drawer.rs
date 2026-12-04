//! Fixed `316px` right translucent drawer hosting segmented `Queue | Lyrics`
//! switcher with contextual header control (`Clear` ONLY on Queue, `Expand`
//! ONLY on Lyrics -- zero dead controls).

use crate::app::TimbreApp;
use crate::app::state::format_duration_ms;
use crate::app::widgets::{render_equalizer_bars, secondary_button, segment_button};
use crate::theme::{ThemeTokens, tokens_for};
use crate::views::cached_fill;
use gpui::{
    AnyElement, AnyView, Context, SharedString, WeakEntity, div, prelude::*, px, uniform_list,
};
use std::collections::HashMap;
use timbre_client_core::RightTab;
use timbre_client_kernel::{PlaybackState, TrackId};

impl TimbreApp {
    pub(crate) fn render_right_drawer(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let active_tab = self.state.right_tab;
        let has_queue = !self.playback.queue().is_empty();

        let header_action = match active_tab {
            RightTab::Queue if has_queue => Some(
                secondary_button("drawer-clear-queue", "Clear", false, tokens)
                    .h(px(26.0))
                    .px(px(8.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.action_clear_queue(cx);
                    })),
            ),
            RightTab::Lyrics => Some(
                secondary_button("drawer-expand-lyrics", "Expand", false, tokens)
                    .h(px(26.0))
                    .px(px(8.0))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.state.expand_open = true;
                        this.focus.focus(window);
                        cx.notify();
                    })),
            ),
            RightTab::Queue => None,
        };

        let body = match active_tab {
            RightTab::Queue => self.render_queue_panel(cx).into_any_element(),
            RightTab::Lyrics => self.render_lyrics_panel().into_any_element(),
        };

        div()
            .w(px(316.0))
            .flex_shrink_0()
            .h_full()
            .bg(tokens.pane_sidebar)
            .border_l_1()
            .border_color(tokens.line)
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(46.0))
                    .px(px(12.0))
                    .border_b_1()
                    .border_color(tokens.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                segment_button(
                                    "drawer-tab-queue",
                                    "Queue",
                                    active_tab == RightTab::Queue,
                                    tokens,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.state.right_tab = RightTab::Queue;
                                        this.persist_ui_prefs();
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                segment_button(
                                    "drawer-tab-lyrics",
                                    "Lyrics",
                                    active_tab == RightTab::Lyrics,
                                    tokens,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.state.right_tab = RightTab::Lyrics;
                                        this.persist_ui_prefs();
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .when_some(header_action, gpui::ParentElement::child),
            )
            .child(div().flex_1().min_h(px(0.0)).w_full().child(body))
    }

    fn render_queue_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        let visible_ids = self.playback.queue().visible_tracks();
        let current_idx = self.playback.queue().current_index();
        let playing = self.state.playback_state == PlaybackState::Playing;

        if visible_ids.is_empty() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(20.0))
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child("Queue is empty"),
                )
                .into_any_element();
        }

        let lookup: HashMap<TrackId, (String, String, u64)> = self
            .state
            .queue_tracks
            .iter()
            .chain(self.state.tracks.iter())
            .map(|t| {
                (
                    t.id.clone(),
                    (t.title.clone(), t.display_artist.clone(), t.duration_ms),
                )
            })
            .collect();
        let rows: Vec<(usize, String, String, u64)> = visible_ids
            .iter()
            .enumerate()
            .map(|(idx, id)| {
                let (title, artist, dur) = lookup
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| (id.as_str().to_owned(), String::new(), 0));
                (idx, title, artist, dur)
            })
            .collect();
        let total = rows.len();
        let scroll = self.queue_scroll.clone();
        let view = cx.entity().downgrade();

        div()
            .size_full()
            .p(px(8.0))
            .child(
                uniform_list("queue-uniform-list", total, move |range, _window, _cx| {
                    let mut items = Vec::with_capacity(range.len());
                    for idx in range {
                        let Some(&(q_idx, ref title, ref artist, dur)) = rows.get(idx) else {
                            continue;
                        };
                        items.push(render_queue_row(
                            q_idx,
                            total,
                            title,
                            artist,
                            dur,
                            current_idx == Some(q_idx),
                            playing,
                            tokens,
                            &view,
                        ));
                    }
                    items
                })
                .size_full()
                .track_scroll(scroll),
            )
            .into_any_element()
    }

    fn render_lyrics_panel(&self) -> impl IntoElement {
        let tokens = tokens_for(self.state.theme);
        if !self.state.has_lyrics {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(20.0))
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .child("No lyrics available for this track"),
                )
                .into_any_element();
        }
        div()
            .size_full()
            .px(px(14.0))
            .py(px(12.0))
            .child(AnyView::from(self.drawer_lyrics.clone()).cached(cached_fill()))
            .into_any_element()
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "renders one queue item row with jump, reorder up/down, and remove actions"
)]
fn render_queue_row(
    q_idx: usize,
    total: usize,
    title: &str,
    artist: &str,
    dur: u64,
    is_current: bool,
    playing: bool,
    tokens: ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let v_jump = view.clone();
    let controls = render_queue_row_controls(q_idx, total, tokens, view);

    div()
        .id(SharedString::from(format!("q-row-{q_idx}")))
        .h(px(46.0))
        .px(px(8.0))
        .rounded(px(2.0))
        .border_l_2()
        .border_color(if is_current {
            tokens.accent
        } else {
            gpui::transparent_black()
        })
        .bg(if is_current {
            tokens.active_fill
        } else {
            gpui::transparent_black()
        })
        .hover(|s| s.bg(tokens.hover_fill))
        .flex()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            let _ = v_jump.update(cx, |app, cx| app.action_jump_queue(q_idx, cx));
        })
        .when(is_current, |row| {
            row.child(render_equalizer_bars(playing, tokens))
        })
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_xs()
                        .text_color(if is_current {
                            tokens.ink_primary
                        } else {
                            tokens.ink_secondary
                        })
                        .truncate()
                        .child(title.to_owned()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(tokens.ink_faint)
                        .truncate()
                        .child(artist.to_owned()),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(tokens.ink_faint)
                .child(format_duration_ms(dur)),
        )
        .child(controls)
        .into_any_element()
}

fn render_queue_row_controls(
    q_idx: usize,
    total: usize,
    tokens: ThemeTokens,
    view: &WeakEntity<TimbreApp>,
) -> AnyElement {
    let v_up = view.clone();
    let v_down = view.clone();
    let v_rm = view.clone();

    div()
        .flex()
        .items_center()
        .gap(px(2.0))
        .when(q_idx > 0, |row| {
            row.child(
                div()
                    .id(SharedString::from(format!("q-up-{q_idx}")))
                    .px(px(3.0))
                    .text_xs()
                    .text_color(tokens.ink_faint)
                    .hover(|s| s.text_color(tokens.ink_primary))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let _ = v_up.update(cx, |app, cx| {
                            app.action_move_queue(q_idx, q_idx - 1, cx);
                        });
                    })
                    .child("^"),
            )
        })
        .when(q_idx + 1 < total, |row| {
            row.child(
                div()
                    .id(SharedString::from(format!("q-dn-{q_idx}")))
                    .px(px(3.0))
                    .text_xs()
                    .text_color(tokens.ink_faint)
                    .hover(|s| s.text_color(tokens.ink_primary))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let _ = v_down.update(cx, |app, cx| {
                            app.action_move_queue(q_idx, q_idx + 1, cx);
                        });
                    })
                    .child("v"),
            )
        })
        .child(
            div()
                .id(SharedString::from(format!("q-rm-{q_idx}")))
                .px(px(4.0))
                .text_xs()
                .text_color(tokens.ink_faint)
                .hover(|s| s.text_color(tokens.ink_primary))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let _ = v_rm.update(cx, |app, cx| app.action_remove_queue_at(q_idx, cx));
                })
                .child("x"),
        )
        .into_any_element()
}
