//! Artwork lookups in the GPU cache and the bounded background fetches
//! behind them.

use crate::app::TimbreApp;
use crate::app::art_cache::{
    ArtFetchOutcome, ArtSize, HERO_ART_SIZE_PX, MINI_ART_SIZE_PX, THUMB_ART_SIZE_PX,
    decode_square_cover_image,
};
use gpui::{Context, RenderImage};
use std::sync::Arc;
use std::time::Duration;
use timbre_client_kernel::ArtId;

const RETRY_SLACK: Duration = Duration::from_millis(250);

impl TimbreApp {
    /// Look up cover art in the tri-pool GPU cache using `&self`, spawning a
    /// bounded epoch-guarded fetch whenever the exact requested tier misses.
    pub(crate) fn cover_image(
        &self,
        art_id: Option<&ArtId>,
        size: ArtSize,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        self.cover_image_in(art_id, size, false, cx)
    }

    /// [`Self::cover_image`] for the now-playing cover, fetched ahead of bulk
    /// list thumbnails.
    pub(crate) fn focal_cover_image(
        &self,
        art_id: Option<&ArtId>,
        size: ArtSize,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        self.cover_image_in(art_id, size, true, cx)
    }

    fn cover_image_in(
        &self,
        art_id: Option<&ArtId>,
        size: ArtSize,
        focal: bool,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let art_id = art_id?;
        let (existing, exact_hit) = self
            .art_cache
            .update(cx, |cache, _| cache.get_or_fallback(art_id, size));
        if exact_hit {
            return existing;
        }
        let fetch_epoch = self
            .art_cache
            .update(cx, |cache, _| cache.begin_fetch(art_id, size, focal));
        if let Some(epoch) = fetch_epoch {
            self.spawn_art_fetch(epoch, art_id.clone(), size, cx);
        }
        existing
    }

    fn spawn_art_fetch(&self, epoch: u64, art_owned: ArtId, size: ArtSize, cx: &mut Context<Self>) {
        let host = Arc::clone(&self.host);
        let offline = self.state.connection.offline_mode;
        let size_px = match size {
            ArtSize::Mini => MINI_ART_SIZE_PX,
            ArtSize::Thumb => THUMB_ART_SIZE_PX,
            ArtSize::Hero => HERO_ART_SIZE_PX,
        };
        let cache_entity = self.art_cache.clone();
        cx.spawn(async move |this, cx| {
            let (id, outcome) = cx
                .background_executor()
                .spawn(async move {
                    let outcome = match host.fetch_artwork(&art_owned, size_px) {
                        Ok(Some(asset)) => ArtFetchOutcome::Loaded {
                            image: decode_square_cover_image(&asset.bytes, size_px),
                            palette: asset.palette,
                        },
                        // Offline misses must never poison the negative cache once back online.
                        Ok(None) if offline => ArtFetchOutcome::TransientError,
                        Ok(None) => ArtFetchOutcome::NotFound,
                        Err(_) => ArtFetchOutcome::TransientError,
                    };
                    (art_owned, outcome)
                })
                .await;
            let transient = matches!(outcome, ArtFetchOutcome::TransientError);
            let retry_id = id.clone();
            let next = cache_entity.update(cx, |cache, cx| {
                cache.finish_fetch(epoch, id, size, outcome, cx)
            });
            let still_online = !offline
                && this
                    .read_with(cx, |app, _| !app.state.connection.offline_mode)
                    .unwrap_or(false);
            if transient
                && still_online
                && let Some(wait) =
                    cache_entity.read_with(cx, |cache, _| cache.retry_in(&retry_id, size))
            {
                // Coalesce pending transient retries onto one timer so dozens
                // of broken covers do not spawn separate full-window repaints.
                let delay = wait + RETRY_SLACK;
                let deadline = std::time::Instant::now() + delay;
                let should_spawn = this
                    .update(cx, |app, _| {
                        if app.art_retry_deadline.is_some_and(|d| d <= deadline) {
                            return false;
                        }
                        app.art_retry_deadline = Some(deadline);
                        true
                    })
                    .unwrap_or(false);
                if should_spawn {
                    let timer = cx.background_executor().timer(delay);
                    let weak = this.clone();
                    cx.spawn(async move |cx| {
                        timer.await;
                        let _ = weak.update(cx, |app, cx| {
                            app.art_retry_deadline = None;
                            if !app.state.connection.offline_mode {
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
            }
            if let Some((next_epoch, next_id, next_size)) = next {
                let _ = this.update(cx, |app, cx| {
                    app.spawn_art_fetch(next_epoch, next_id, next_size, cx);
                });
            }
        })
        .detach();
    }
}
