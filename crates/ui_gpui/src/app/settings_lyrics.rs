//! Settings section for choosing a [`LyricsMotionPreset`] with a live
//! real-time animated mini-lyrics preview right inside the popover.

use crate::app::TimbreApp;
use crate::app::settings_parts::{section_label, segment_item, segmented_track};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, AnyView, Context, div, prelude::*};
use timbre_client_core::LyricsMotionPreset;

impl TimbreApp {
    pub(crate) fn action_set_lyrics_motion(
        &mut self,
        preset: LyricsMotionPreset,
        cx: &mut Context<Self>,
    ) {
        self.state.preview_lyrics_motion = None;
        if self.state.lyrics_motion == preset {
            self.sync_leaf_views(cx);
            cx.notify();
            return;
        }
        self.state.lyrics_motion = preset;
        self.sync_leaf_views(cx);
        self.persist_ui_prefs();
        cx.notify();
    }

    pub(crate) fn action_preview_lyrics_motion(
        &mut self,
        preset: Option<LyricsMotionPreset>,
        cx: &mut Context<Self>,
    ) {
        if self.state.preview_lyrics_motion == preset {
            return;
        }
        self.state.preview_lyrics_motion = preset;
        let shown = preset.unwrap_or(self.state.lyrics_motion);
        self.lyrics_preview
            .update(cx, |v, cx| v.set_preset(shown, cx));
        cx.notify();
    }

    pub(super) fn render_lyrics_motion_section(
        &self,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown = self
            .state
            .preview_lyrics_motion
            .unwrap_or(self.state.lyrics_motion);
        let mut track = segmented_track(tokens);
        for (idx, preset) in LyricsMotionPreset::ALL.into_iter().enumerate() {
            let selected = self.state.lyrics_motion == preset;
            track = track.child(
                segment_item(
                    ("set-lyrics-motion", idx),
                    preset.label(),
                    selected,
                    self.state.theme,
                    tokens,
                )
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered {
                        this.action_preview_lyrics_motion(Some(preset), cx);
                    } else if this.state.preview_lyrics_motion == Some(preset) {
                        this.action_preview_lyrics_motion(None, cx);
                    }
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.action_set_lyrics_motion(preset, cx);
                })),
            );
        }
        let caption = if self.state.reduce_motion {
            "Reduced motion snaps transitions and pauses preview wave"
        } else {
            shown.description()
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(section_label("Lyrics motion", tokens))
            .child(track)
            .child(AnyView::from(self.lyrics_preview.clone()))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(tokens.ink_faint)
                    .child(caption),
            )
            .into_any_element()
    }
}
