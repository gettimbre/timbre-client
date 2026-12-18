//! Full-viewport Expand stage resting above the transport bar with forced
//! Aura ambient saturation when cover art exists, borderless chevron-down close,
//! `min(46vh, 520)` focal cover (`r=14`), and word-synced lyrics with a
//! paint-time glyph intro.

use crate::app::TimbreApp;
use crate::app::art_cache::ArtSize;
use crate::app::cover_art::{CoverShadow, render_cover_box_with_shadow};
use crate::app::ellipsis::EllipsisExt;
use crate::app::state::format_album_footer_audio;
use crate::app::tooltip::TipExt;
use crate::app::window_chrome::render_frameless_topbar_with_controls;
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::{ThemeTokens, palette_wash_top};
use crate::views::cached_fill;
use gpui::{
    AnyElement, AnyView, Background, Context, FontWeight, Hsla, Rgba, Window, div,
    linear_color_stop, linear_gradient, prelude::*,
};
use timbre_client_kernel::{SmokedPalette, ThemeMode, Track};

/// Full-viewport Expand Aura gradient shared across the overlay and transport
/// bar so no horizontal seam appears above the bottom transport.
pub(crate) fn expand_backdrop(theme: ThemeMode, pal: Option<SmokedPalette>) -> Background {
    let base_end: Hsla = if theme == ThemeMode::Light && pal.is_none() {
        Rgba {
            r: 245.0 / 255.0,
            g: 246.0 / 255.0,
            b: 250.0 / 255.0,
            a: 0.48,
        }
        .into()
    } else {
        Rgba {
            r: 10.0 / 255.0,
            g: 10.0 / 255.0,
            b: 10.0 / 255.0,
            a: 0.30,
        }
        .into()
    };
    match pal {
        Some(p) => linear_gradient(
            160.0,
            linear_color_stop(palette_wash_top(p.velvet(), false, 0.30), 0.0),
            linear_color_stop(base_end, 1.0),
        ),
        None => base_end.into(),
    }
}

impl TimbreApp {
    pub(crate) fn render_expand_overlay(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (expand_theme, _) = self.expand_theme_and_palette(cx);
        let tokens = self.expand_tokens(cx);
        let vp = window.viewport_size();
        let vp_w = crate::scale::design(vp.width);
        let vp_h = crate::scale::design(vp.height);
        let pad_x = if vp_w < 860.0 { 28.0 } else { 56.0 };
        let max_by_w = if self.state.playback.has_lyrics {
            ((vp_w - pad_x * 2.0 - 48.0) * 0.5).max(180.0)
        } else {
            (vp_w - pad_x * 2.0).max(200.0)
        };
        let cover_side = (vp_h * 0.46).min(max_by_w).clamp(180.0, 520.0);

        let top_left = render_expand_close_btn(expand_theme, &tokens, cx);
        let extras = self.render_expand_remote_extras(&tokens, cx);
        let stage =
            self.render_expand_stage(cover_side, vp_w < 860.0, expand_theme, extras, &tokens, cx);

        div()
            .id("expand-overlay")
            .occlude()
            .size_full()
            .flex()
            .flex_col()
            .child(render_frameless_topbar_with_controls(
                Some(top_left),
                false,
                &tokens,
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .px(px(pad_x))
                    .pb(px(28.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(stage),
            )
    }

    fn render_expand_stage(
        &self,
        cover_side: f32,
        compact: bool,
        expand_theme: ThemeMode,
        extras: Option<AnyElement>,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_track = self.playback.active_track();
        let fallback = self.playback.is_fallback_active();
        let audio_tag = active_track
            .filter(|t| !t.id.is_remote())
            .and_then(|t| format_album_footer_audio(t, fallback));
        let focal_cover =
            self.render_expand_cover_box(active_track, cover_side, expand_theme, tokens, cx);
        let title = active_track.map_or_else(|| "Nothing playing".to_owned(), |t| t.title.clone());
        let artist = active_track.map_or_default(|t| t.display_artist.clone());
        let (artist_id, album_id) =
            active_track.map_or((None, None), |t| self.state.sources.track_links(t));
        let album_link = active_track
            .filter(|t| !t.album.trim().is_empty())
            .and_then(|t| Some((album_id?, t.album.clone())));

        if !self.state.playback.has_lyrics {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(22.0))
                .child(focal_cover)
                .child(render_centered_meta(
                    &title,
                    &artist,
                    artist_id,
                    album_link,
                    audio_tag.as_deref(),
                    cover_side.max(360.0),
                    tokens,
                    cx,
                ))
                .when_some(extras, gpui::ParentElement::child)
                .into_any_element();
        }

        let left_col = div()
            .flex_1()
            .h_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(18.0))
            .child(focal_cover)
            .child(render_centered_meta(
                &title, &artist, artist_id, album_link, None, cover_side, tokens, cx,
            ))
            .when_some(extras, gpui::ParentElement::child);

        div()
            .w_full()
            .max_w(px(1360.0))
            .h_full()
            .flex()
            .items_center()
            .gap(px(if compact { 28.0 } else { 56.0 }))
            .child(left_col)
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w(px(0.0))
                    .child(AnyView::from(self.expand_lyrics.clone()).cached(cached_fill())),
            )
            .into_any_element()
    }

    fn render_expand_cover_box(
        &self,
        active_track: Option<&Track>,
        cover_side: f32,
        theme: ThemeMode,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hero_img = active_track
            .and_then(|t| t.cover_art_id.as_ref())
            .and_then(|art_id| self.focal_cover_image(Some(art_id), ArtSize::Hero, cx));
        let album_id = active_track.map_or("none", Track::art_seed);
        let album_title = active_track.map_or("Timbre", |t| t.album.as_str());

        render_cover_box_with_shadow(
            hero_img,
            album_id,
            album_title,
            cover_side,
            14.0,
            CoverShadow::Expand,
            theme,
            tokens,
        )
        .into_any_element()
    }
}

fn render_expand_close_btn(
    theme: ThemeMode,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    div()
        .id("expand-close")
        .w(px(32.0))
        .h(px(32.0))
        .rounded(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(tokens.control_fill))
        .tip("Close (Esc)", theme)
        .on_click(cx.listener(|this, _, window, cx| {
            this.toggle_expand(Some(false), window, cx);
        }))
        .child(icon(Icon::ChevronDown, 16.0, tokens.ink_primary))
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "centered Expand meta renders clickable artist and album links plus optional audio format tag"
)]
fn render_centered_meta(
    title: &str,
    artist: &str,
    artist_id: Option<timbre_client_kernel::ArtistId>,
    album_link: Option<(timbre_client_kernel::AlbumId, String)>,
    audio_tag: Option<&str>,
    max_width: f32,
    tokens: &ThemeTokens,
    cx: &mut Context<TimbreApp>,
) -> AnyElement {
    let mut artist_el = div()
        .id("expand-artist-link")
        .max_w_full()
        .text_center()
        .text_size(px(15.0))
        .text_color(tokens.ink_secondary);
    if let Some(ar_id) = artist_id {
        artist_el = artist_el
            .cursor_pointer()
            .hover(gpui::Styled::underline)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_artist_link(&ar_id, Some(window), cx);
            }));
    }

    div()
        .w_full()
        .max_w(px(max_width))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.0))
        .child(
            div()
                .w_full()
                .text_center()
                .text_size(px(24.0))
                .line_height(px(28.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.ink_primary)
                .child_ellipsis(title.to_owned()),
        )
        .when(!artist.trim().is_empty(), |col| {
            col.child(artist_el.child_ellipsis(artist.to_owned()))
        })
        .when_some(album_link, |col, (aid, album_name)| {
            col.child(
                div()
                    .id("expand-album-link")
                    .max_w_full()
                    .text_center()
                    .text_size(px(13.0))
                    .text_color(tokens.ink_faint)
                    .cursor_pointer()
                    .hover(|s| s.text_color(tokens.ink_secondary).underline())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_album_link(&aid, Some(window), cx);
                    }))
                    .child_ellipsis(album_name),
            )
        })
        .when_some(audio_tag, |col, tag| {
            col.child(
                div()
                    .pt(px(2.0))
                    .text_center()
                    .text_size(px(11.0))
                    .text_color(tokens.ink_faint)
                    .child(tag.to_owned()),
            )
        })
        .into_any_element()
}
