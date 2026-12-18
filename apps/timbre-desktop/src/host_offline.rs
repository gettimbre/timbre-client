//! Resumable atomic offline downloads, lyrics lookup, and singleflight artwork fetch.

use crate::events::failures;
use crate::host::{DesktopHost, now_ms};
use std::sync::Arc;
use timbre_client_kernel::{
    AlbumId, ArtId, ArtworkFetch, Backend, CacheStore, Fallible, LyricsTrack, StreamHead, Track,
    TrackId,
};
use timbre_edge_http::ArtKey;
use timbre_edge_palette::extract_smoked_palette;
use timbre_edge_storage::ArtCacheLookup;
use timbre_ui_gpui::host::ArtworkAsset;

const OFFLINE_DOWNLOAD_CHUNK_BYTES: u64 = 512 * 1024;

impl DesktopHost {
    pub(crate) fn track_lyrics_impl(&self, track_id: &TrackId) -> Fallible<Vec<LyricsTrack>> {
        let (server_id, backend_opt) = self.active_backend()?;
        if let Some(bundle) = self.storage.offline_bundle(&server_id, track_id)?
            && !bundle.lyrics.is_empty()
        {
            return Ok(bundle.lyrics);
        }
        if let Some(backend) = backend_opt {
            return backend.lyrics(track_id);
        }
        Ok(Vec::new())
    }

    pub(crate) fn lyrics_offset_ms_impl(&self, track_id: &TrackId) -> Fallible<i32> {
        let server_id = self.active_server_id()?;
        self.storage.lyrics_offset_ms(&server_id, track_id)
    }

    pub(crate) fn set_lyrics_offset_ms_impl(&self, track_id: &TrackId, offset_ms: i32) -> Fallible {
        let server_id = self.active_server_id()?;
        self.storage
            .set_lyrics_offset_ms(&server_id, track_id, offset_ms, now_ms())
    }

    pub(crate) fn download_track_offline_impl(&self, track: &Track) -> Fallible {
        if track.id.is_remote() {
            return Err(failures::offline_unsupported(
                "Remote provider tracks cannot be downloaded for offline playback.",
            ));
        }
        let (server_id, backend) = self.require_online_backend()?;
        let (total_size, etag) = match backend.stream_head(&track.id)? {
            StreamHead::Bytes {
                total_size, etag, ..
            } => (total_size, etag),
            StreamHead::Timed { .. } => {
                return Err(failures::offline_unsupported(
                    "Timed streams cannot be downloaded for offline playback.",
                ));
            }
        };
        let job_id = format!("dl-{}", track.id.as_str());
        let mut job = self.storage.start_or_resume_download(
            &server_id,
            &job_id,
            &track.id,
            Some(total_size),
            etag.as_deref(),
            track.validator.as_deref(),
            now_ms(),
        )?;

        let mut target_total = total_size;
        while job.bytes_done < target_total {
            let start = job.bytes_done;
            let end_inclusive = start
                .saturating_add(OFFLINE_DOWNLOAD_CHUNK_BYTES)
                .saturating_sub(1)
                .min(target_total.saturating_sub(1));
            let chunk =
                backend.stream_range(&track.id, start, end_inclusive, job.etag.as_deref())?;
            let write_offset = if chunk.content_range_start == 0 && start > 0 {
                0
            } else {
                chunk.content_range_start
            };
            if chunk.content_range_start == 0 && chunk.total_size > 0 {
                target_total = chunk.total_size;
            }
            job = self.storage.append_download_chunk(
                &server_id,
                &job.id,
                write_offset,
                &chunk.data,
                Some(target_total),
                chunk.etag.as_deref(),
                now_ms(),
            )?;
            if chunk.data.is_empty() {
                break;
            }
        }

        if let Some(art_id) = &track.cover_art_id {
            let _ = self.fetch_artwork_impl(art_id, 512);
        }
        let lyrics = backend.lyrics(&track.id).unwrap_or_default();
        let _ = self.storage.commit_download_bundle(
            &server_id,
            &job.id,
            track.cover_art_id.clone(),
            &lyrics,
            now_ms(),
        )?;
        Ok(())
    }

    pub(crate) fn download_album_offline_impl(&self, album_id: &AlbumId) -> Fallible<usize> {
        let detail = self.album_detail_impl(album_id)?;
        let mut count = 0usize;
        for track in &detail.tracks.items {
            self.download_track_offline_impl(track)?;
            count = count.saturating_add(1);
        }
        Ok(count)
    }

    pub(crate) fn fetch_artwork_impl(
        &self,
        art_id: &ArtId,
        size_px: u32,
    ) -> Fallible<Option<ArtworkAsset>> {
        let (server_id, backend_opt) = self.active_backend()?;
        let ts = now_ms();
        let cached = if backend_opt.is_none() {
            // In offline mode fall back to the largest cached size (e.g. downloaded 512px)
            // so thumbnails and mini-players still render downloaded album covers.
            self.storage
                .lookup_artwork_or_largest(&server_id, art_id, size_px, ts)?
        } else {
            self.storage
                .lookup_artwork(&server_id, art_id, size_px, ts)?
        };
        match cached {
            ArtCacheLookup::Hit { data, .. } => {
                let palette = extract_smoked_palette(&data);
                return Ok(Some(ArtworkAsset {
                    bytes: data,
                    palette,
                }));
            }
            ArtCacheLookup::NegativeNotFound => return Ok(None),
            ArtCacheLookup::Miss { .. } => {}
        }

        let Some(backend) = backend_opt else {
            return Ok(None);
        };
        let cached_etag = self.storage.artwork_etag(&server_id, art_id, size_px)?;
        let key = ArtKey {
            server: server_id.clone(),
            art_id: art_id.clone(),
            size_px,
        };
        let storage = Arc::clone(&self.storage);
        let backend_bg = Arc::clone(&backend);
        let art_bg = art_id.clone();
        let srv_bg = server_id.clone();

        let bytes_opt = self
            .art_limiter
            .fetch_blocking(backend.http(), key, move || {
                let fetch_ts = now_ms();
                match backend_bg.artwork(&art_bg, Some(size_px), cached_etag.as_deref()) {
                    Ok(ArtworkFetch::Bytes {
                        data,
                        content_type,
                        etag,
                        ..
                    }) => {
                        let _ = storage.put_artwork(
                            &srv_bg,
                            &art_bg,
                            size_px,
                            &data,
                            &content_type,
                            etag.as_deref(),
                            fetch_ts,
                        );
                        Ok(Some(data))
                    }
                    Ok(ArtworkFetch::NotModified) => {
                        let _ =
                            storage.refresh_artwork_timestamp(&srv_bg, &art_bg, size_px, fetch_ts);
                        storage.artwork_bytes(&srv_bg, &art_bg, size_px)
                    }
                    Err(err) if err.http_status == Some(404) => {
                        let _ = storage.record_artwork_http_error(
                            &srv_bg,
                            &art_bg,
                            size_px,
                            Some(404),
                            fetch_ts,
                        );
                        Ok(None)
                    }
                    Err(err) => Err(err),
                }
            })?;

        Ok(bytes_opt.map(|bytes| {
            let palette = extract_smoked_palette(&bytes);
            ArtworkAsset { bytes, palette }
        }))
    }
}
