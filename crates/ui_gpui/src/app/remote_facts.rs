//! Expand details for a playing remote track: real stream quality, preview
//! length against the full length, exact release date, label, key, tempo,
//! loudness, genres, and the related / wave / station feedback controls.

use crate::app::TimbreApp;
use crate::app::state::format_meta::{plays_preview, remote_track_detail_lines};
use crate::app::state::remote::{RemotePage, RemoteRef};
use crate::app::widgets::render_meta_chip;
use crate::icons::{Icon, icon};
use crate::scale::px;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, FontWeight, SharedString, div, prelude::*};
use timbre_client_kernel::model_federation::capability;
use timbre_client_kernel::{EntityKind, Track};

const MAX_GENRE_CHIPS: usize = 4;

fn text_action(
    id: &'static str,
    which: Icon,
    label: &'static str,
    zoom: f32,
    tokens: &ThemeTokens,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(28.0 * zoom))
        .px(px(10.0 * zoom))
        .rounded(px(14.0 * zoom))
        .bg(tokens.control_fill)
        .flex()
        .items_center()
        .gap(px(6.0))
        .cursor_pointer()
        .hover(|s| s.bg(tokens.hover_fill))
        .active(|s| s.bg(tokens.active_fill))
        .text_size(px(12.0 * zoom))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tokens.ink_secondary)
        .child(icon(which, 13.0 * zoom, tokens.ink_secondary))
        .child(label)
}

impl TimbreApp {
    /// Whether the playing audio is a truncated preview. The catalog flag belongs
    /// to the requested source, so it stops counting once another one plays.
    pub(crate) fn active_track_is_preview(&self, track: &Track) -> bool {
        let playable_ms = self.active_duration_ms().max(track.duration_ms);
        self.state
            .sources
            .entities_by_id
            .get(track.id.as_str())
            .is_some_and(|entity| {
                plays_preview(
                    &entity.meta,
                    playable_ms,
                    self.active_source_pill(track).is_some(),
                )
            })
    }

    /// Remote details block under the Expand title; `None` for local tracks.
    pub(crate) fn render_expand_remote_extras(
        &mut self,
        zoom: f32,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let track = self.playback.active_track()?;
        if !track.id.is_remote() {
            return None;
        }
        let (track_id, title, playable_ms) = (
            track.id.as_str().to_owned(),
            track.title.clone(),
            track.duration_ms,
        );
        let preview = self.active_track_is_preview(track);
        let feedback = self.render_station_feedback(1, tokens, cx);
        let sources = &self.state.sources;
        let meta = sources.entities_by_id.get(&track_id).map(|e| &e.meta);
        let lines = meta.map_or_else(Vec::new, |m| {
            let mut shown = m.clone();
            if !preview {
                shown.preview = None;
            }
            remote_track_detail_lines(&shown, playable_ms)
        });
        let genres: Vec<SharedString> = meta.map_or_else(Vec::new, |m| {
            m.genres
                .iter()
                .take(MAX_GENRE_CHIPS)
                .map(|g| g.clone().into())
                .collect()
        });
        let related = sources
            .provider_with(&track_id, capability::RELATED)
            .and_then(|_| RemoteRef::parse(&track_id))
            .map(|seed| {
                let page = RemotePage::Related {
                    seed,
                    title: title.clone(),
                };
                text_action("exp-related", Icon::Tracks, "More like this", zoom, tokens).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.open_remote_page(page.clone(), Some(window), cx);
                    }),
                )
            });
        let wave_running = sources
            .remote
            .station
            .as_ref()
            .is_some_and(|s| s.owns(&track_id));
        let wave = sources
            .provider_with(&track_id, capability::STATION)
            .filter(|_| !wave_running)
            .map(|provider| {
                let (tid, name) = (track_id.clone(), title.clone());
                text_action("exp-wave", Icon::Wave, "Start wave", zoom, tokens).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.action_start_station(
                            provider.clone(),
                            Some((tid.clone(), EntityKind::Track)),
                            format!("Wave from {name}"),
                            cx,
                        );
                    }),
                )
            });

        let mut col = div().flex().flex_col().items_center().gap(px(6.0));
        for line in lines {
            col = col.child(
                div()
                    .text_center()
                    .text_size(px(11.5 * zoom))
                    .text_color(tokens.ink_faint)
                    .child(line),
            );
        }
        if !genres.is_empty() {
            let mut chips = div().flex().flex_wrap().justify_center().gap(px(4.0));
            for g in genres {
                chips = chips.child(render_meta_chip(g, false, tokens));
            }
            col = col.child(chips);
        }
        let has_actions = related.is_some() || wave.is_some();
        col = col
            .when(has_actions, |c| {
                c.child(
                    div()
                        .pt(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when_some(related, gpui::ParentElement::child)
                        .when_some(wave, gpui::ParentElement::child),
                )
            })
            .when_some(feedback, gpui::ParentElement::child);
        Some(col.into_any_element())
    }
}
