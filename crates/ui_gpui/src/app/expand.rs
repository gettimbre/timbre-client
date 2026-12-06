//! Full-bleed Expand stage (`F` / `Esc`) resting cleanly above the flush
//! `72px` bottom player bar, featuring `< Back` top bar, `320x320` focal
//! sleeve on left, and large synced lyrics or balanced Up Next panel.

use crate::app::TimbreApp;
use crate::app::cover_art::render_cover_box;
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::{format_audio_tag, join_meta_parts};
use crate::app::widgets::{format_tag_badge, secondary_icon_button};
use crate::app::window_chrome::render_frameless_topbar;
use crate::icons::Icon;
use crate::theme::ThemeTokens;
use crate::views::cached_fill;
use gpui::{AnyElement, AnyView, Context, FontWeight, div, hsla, prelude::*, px};
use timbre_client_kernel::{ThemeMode, Track};

impl TimbreApp {
    pub(crate) fn render_expand_overlay(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme_tokens(cx);
        let active_track = self.playback.active_track().cloned();
        let fallback = self.playback.is_fallback_active();
        let audio_tag = active_track
            .as_ref()
            .and_then(|t| format_audio_tag(t, fallback));
        let scrim = if self.state.theme == ThemeMode::Light {
            hsla(0.62, 0.22, 0.96, 0.44)
        } else {
            hsla(0.62, 0.24, 0.08, 0.28)
        };

        let top_left = div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                secondary_icon_button("expand-close", Icon::ChevronLeft, "Back", false, &tokens)
                    .h(px(32.0))
                    .px(px(12.0))
                    .rounded(px(8.0))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.state.expand_open = false;
                        this.focus.focus(window);
                        cx.notify();
                    })),
            )
            .when_some(audio_tag.clone(), |row, tag| {
                row.child(format_tag_badge(&tag, &tokens))
            })
            .into_any_element();

        let left_panel = self.render_expand_cover_panel(
            active_track.as_ref(),
            audio_tag.as_deref(),
            &tokens,
            cx,
        );
        let stage = if self.state.has_lyrics {
            div()
                .w_full()
                .max_w(px(1160.0))
                .h_full()
                .flex()
                .items_center()
                .gap(px(68.0))
                .child(left_panel)
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .min_w(px(0.0))
                        .child(AnyView::from(self.expand_lyrics.clone()).cached(cached_fill())),
                )
                .into_any_element()
        } else {
            self.render_expand_centered_stage(left_panel, &tokens)
        };

        div()
            .id("expand-overlay")
            .occlude()
            .size_full()
            .bg(scrim)
            .flex()
            .flex_col()
            .child(render_frameless_topbar(Some(top_left), &tokens))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .px(px(64.0))
                    .pb(px(28.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(stage),
            )
    }

    fn render_expand_centered_stage(
        &self,
        focal_card: AnyElement,
        tokens: &ThemeTokens,
    ) -> AnyElement {
        let next_hint = self.expand_next_up_label();
        div()
            .w(px(340.0))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(18.0))
            .child(focal_card)
            .child(
                div()
                    .w_full()
                    .pt(px(12.0))
                    .border_t_1()
                    .border_color(tokens.line)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .text_xs()
                    .text_color(tokens.ink_faint)
                    .child("No synced lyrics")
                    .when_some(next_hint, |row, title| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_right()
                                .child_ellipsis(format!("Up Next  \u{00b7}  {title}")),
                        )
                    }),
            )
            .into_any_element()
    }

    fn expand_next_up_label(&self) -> Option<String> {
        let visible = self.playback.queue().visible_tracks();
        let next_idx = self.playback.queue().current_index().map_or(0, |i| i + 1);
        let next_id = visible.get(next_idx)?;
        self.resolve_track_local(next_id).map(|t| t.title)
    }

    fn render_expand_cover_panel(
        &mut self,
        active_track: Option<&Track>,
        audio_tag: Option<&str>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.state.theme;
        let hero_img = active_track
            .and_then(|t| t.cover_art_id.clone())
            .and_then(|art_id| self.cover_image(Some(&art_id), true, cx));
        let album_id = active_track
            .map_or("none", |t| t.album_id.as_str())
            .to_owned();
        let album_title = active_track
            .map_or("Timbre", |t| t.album.as_str())
            .to_owned();
        let title = active_track.map_or_else(|| "Nothing playing".to_owned(), |t| t.title.clone());
        let subtitle = active_track.map_or_else(String::new, |t| {
            join_meta_parts(&[&t.display_artist, &t.album, audio_tag.unwrap_or_default()])
        });

        div()
            .w(px(340.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(16.0))
            .child(render_cover_box(
                hero_img,
                &album_id,
                &album_title,
                340.0,
                12.0,
                true,
                theme,
                tokens,
            ))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(4.0))
                    .child(
                        div()
                            .w_full()
                            .text_size(px(24.0))
                            .line_height(px(28.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(tokens.ink_primary)
                            .child_ellipsis(title),
                    )
                    .when(!subtitle.is_empty(), |col| {
                        col.child(
                            div()
                                .w_full()
                                .text_size(px(13.5))
                                .text_color(tokens.ink_secondary)
                                .child_ellipsis(subtitle),
                        )
                    }),
            )
            .into_any_element()
    }
}
