//! `Route::Remote` stage: one scroll surface for provider album, artist, and
//! related pages with the shared 400 ms quiet loading hint.

use crate::app::TimbreApp;
use crate::app::layout::content_card_width;
use crate::app::state::LoadPhase;
use crate::app::state::remote::RemotePage;
use crate::app::widgets::empty_stage;
use crate::scale::px;
use crate::smooth_scroll::smooth_scroll_div;
use crate::theme::ThemeTokens;
use gpui::{AnyElement, Context, Window, div, prelude::*};
use std::time::Instant;

impl TimbreApp {
    pub(crate) fn render_remote_stage(
        &mut self,
        page: &RemotePage,
        window: &Window,
        tokens: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = Instant::now();
        let card_w = content_card_width(
            window,
            self.state.sidebar_open,
            self.state.right_drawer_open,
            self.measured_stage_width_px.get(),
        );
        let discography = self.state.sources.remote.discography_motion.sample(now);
        let remote = &self.state.sources.remote;
        let (phase, body) = match page {
            RemotePage::Album(r) => {
                match remote.album.value().filter(|_| remote.album.is_current(r)) {
                    Some(album) => (
                        LoadPhase::Ready,
                        Some(self.render_remote_album(album, card_w, tokens, cx)),
                    ),
                    None => (remote.album.phase(now), None),
                }
            }
            RemotePage::Artist(r) => {
                match remote
                    .artist
                    .value()
                    .filter(|_| remote.artist.is_current(r))
                {
                    Some(artist) => (
                        LoadPhase::Ready,
                        Some(self.render_remote_artist(artist, discography, tokens, cx)),
                    ),
                    None => (remote.artist.phase(now), None),
                }
            }
            RemotePage::Related { seed, title } => {
                match remote
                    .related
                    .value()
                    .filter(|_| remote.related.is_current(seed))
                {
                    Some(items) => (
                        LoadPhase::Ready,
                        Some(self.render_remote_related(seed, title, items, tokens, cx)),
                    ),
                    None => (remote.related.phase(now), None),
                }
            }
            RemotePage::Collection {
                reference,
                title,
                art_id,
            } => {
                match remote
                    .collection
                    .value()
                    .filter(|_| remote.collection.is_current(reference))
                {
                    Some(items) => (
                        LoadPhase::Ready,
                        Some(self.render_remote_collection(
                            reference,
                            title,
                            art_id.as_deref(),
                            items,
                            tokens,
                            cx,
                        )),
                    ),
                    None => (remote.collection.phase(now), None),
                }
            }
        };
        let Some(body) = body else {
            return match phase {
                LoadPhase::Slow => empty_stage("Loading...", tokens),
                LoadPhase::Grace | LoadPhase::Ready => div().size_full().into_any_element(),
                LoadPhase::Empty => empty_stage("This page could not be loaded", tokens),
            };
        };
        self.wrap_remote_body(page, body)
    }

    fn wrap_remote_body(&self, page: &RemotePage, body: AnyElement) -> AnyElement {
        if self.is_self_scrolling_collection(page) {
            return div()
                .size_full()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .px(px(24.0))
                .pt(px(20.0))
                .child(body)
                .into_any_element();
        }
        smooth_scroll_div(
            &self.remote_scroll,
            &self.smooth_scrolls.remote,
            self.state.reduce_motion,
            div()
                .id("remote-page-scroll")
                .track_scroll(&self.remote_scroll)
                .size_full()
                .min_w(px(0.0))
                .overflow_y_scroll()
                .px(px(24.0))
                .pt(px(20.0))
                .pb(px(28.0))
                .child(body),
        )
    }

    fn is_self_scrolling_collection(&self, page: &RemotePage) -> bool {
        matches!(page, RemotePage::Collection { .. })
            && self
                .state
                .sources
                .remote
                .collection
                .value()
                .is_some_and(|items| !items.is_empty())
    }
}
