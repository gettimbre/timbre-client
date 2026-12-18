//! Artwork, playback decision, direct byte-range stream, and transcode endpoints.

use crate::client::{
    MAX_MEDIA_TRANSFER_BYTES, MEDIA_TRANSFER_TIMEOUT, PLAYBACK_SOURCE, RANGE_CHUNK_TIMEOUT,
    STREAM_DURATION, TimbreApiBackend, TransferOpts, encode_json_body, non_empty_header,
    stream_duration_ms,
};
use crate::events::invalid_response;
use crate::wire::{StreamDecisionRequestWire, StreamDecisionWire};
use http::Method;
use std::sync::Arc;
use timbre_client_kernel::{
    ArtId, ArtworkFetch, ClientMediaCaps, Fallible, StreamDecision, StreamHead, StreamRangeChunk,
    TimedStreamChunk, TrackId, TranscodeRequest, TranscodeStreamChunk,
};
use timbre_edge_http::{
    DEFAULT_STREAM_IDLE_TIMEOUT, StreamConsumer, StreamResponse, parse_content_range,
};

/// Header metadata returned immediately when an incremental `Timed` stream opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedTimedStream {
    /// Actual start timestamp reported by the server (`X-Timbre-Start-Ms`).
    pub actual_start_ms: u64,
    /// Length of the whole track reported by `X-Timbre-Duration-Ms`.
    pub duration_ms: Option<u64>,
    /// Media MIME type reported by `Content-Type`.
    pub content_type: String,
    /// Optional explicit container hint reported by `X-Timbre-Container`.
    pub container: Option<String>,
    /// Fallback source reported by `X-Timbre-Playback-Source`.
    pub playback_source: Option<String>,
}

impl TimbreApiBackend {
    pub(crate) fn fetch_artwork(
        &self,
        art_id: &ArtId,
        size_px: Option<u32>,
        if_none_match: Option<&str>,
    ) -> Fallible<ArtworkFetch> {
        let mut url = self.url(&["artwork", art_id.as_str()])?;
        if let Some(size) = size_px {
            url.query_pairs_mut().append_pair("size", &size.to_string());
        }
        let mut extra = Vec::new();
        if let Some(etag) = if_none_match {
            extra.push(("If-None-Match".to_owned(), etag.to_owned()));
        }
        let path = url.path().to_owned();
        let resp = self.send_raw(
            Method::GET,
            url,
            extra,
            Vec::new(),
            true,
            TransferOpts::default(),
        )?;
        if resp.status == 304 {
            return Ok(ArtworkFetch::NotModified);
        }
        if !(200..300).contains(&resp.status) {
            return Err(self.log_and_classify(&path, resp.status, &resp.body));
        }
        let content_type = resp
            .header("content-type")
            .unwrap_or("application/octet-stream")
            .to_owned();
        let etag = resp.header("etag").map(str::to_owned);
        let immutable = resp
            .header("cache-control")
            .is_some_and(|cc| cc.to_ascii_lowercase().contains("immutable"));
        Ok(ArtworkFetch::Bytes {
            data: resp.body.to_vec(),
            content_type,
            etag,
            immutable,
        })
    }

    pub(crate) fn fetch_stream_decision(
        &self,
        track_id: &TrackId,
        caps: &ClientMediaCaps,
    ) -> Fallible<StreamDecision> {
        let url = self.url(&["stream", track_id.as_str(), "decision"])?;
        let body = encode_json_body(&StreamDecisionRequestWire::from_caps(caps))?;
        let wire: StreamDecisionWire = self.send_json(Method::POST, url, body, true)?;
        wire.into_domain()
    }

    pub(crate) fn fetch_stream_head(&self, track_id: &TrackId) -> Fallible<StreamHead> {
        let url = self.url(&["stream", track_id.as_str()])?;
        let path = url.path().to_owned();
        let resp = self.send_raw(
            Method::HEAD,
            url.clone(),
            Vec::new(),
            Vec::new(),
            true,
            TransferOpts::default(),
        )?;
        if !(200..300).contains(&resp.status) {
            return Err(self.classify_stream_head_error(track_id, url, &path, &resp));
        }
        let content_type = resp
            .header("content-type")
            .unwrap_or("application/octet-stream")
            .to_owned();
        let playback_source = non_empty_header(resp.header(PLAYBACK_SOURCE));
        if resp
            .header("accept-ranges")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("none"))
        {
            return Ok(StreamHead::Timed {
                content_type,
                playback_source,
            });
        }
        let total_size = resp
            .header("content-length")
            .ok_or_else(|| invalid_response("HEAD /stream missing Content-Length"))?
            .parse::<u64>()
            .map_err(|_| invalid_response("HEAD /stream has invalid Content-Length"))?;
        let etag = resp.header("etag").map(str::to_owned);
        Ok(StreamHead::Bytes {
            total_size,
            etag,
            content_type,
            playback_source,
        })
    }

    pub(crate) fn fetch_stream_timed(
        &self,
        track_id: &TrackId,
        offset_ms: u64,
    ) -> Fallible<TimedStreamChunk> {
        let mut url = self.url(&["stream", track_id.as_str()])?;
        if offset_ms > 0 {
            url.query_pairs_mut()
                .append_pair("offset_ms", &offset_ms.to_string());
        }
        let path = url.path().to_owned();
        let resp = self.send_raw(
            Method::GET,
            url,
            Vec::new(),
            Vec::new(),
            true,
            TransferOpts {
                timeout: Some(MEDIA_TRANSFER_TIMEOUT),
                max_body_bytes: Some(MAX_MEDIA_TRANSFER_BYTES),
                cancel: None,
            },
        )?;
        if !(200..300).contains(&resp.status) {
            return Err(self.log_and_classify(&path, resp.status, &resp.body));
        }
        let actual_start_ms = resp
            .header("x-timbre-start-ms")
            .ok_or_else(|| invalid_response("timed stream response missing X-Timbre-Start-Ms"))?
            .parse::<u64>()
            .map_err(|_| invalid_response("timed stream response has invalid X-Timbre-Start-Ms"))?;
        let content_type = resp
            .header("content-type")
            .unwrap_or("application/octet-stream")
            .to_owned();
        Ok(TimedStreamChunk {
            data: resp.body.to_vec(),
            actual_start_ms,
            content_type,
        })
    }

    /// Open a streaming `GET /api/v1/stream/{track_id}?offset_ms=...` transfer,
    /// waiting only for response headers and pumping body chunks incrementally
    /// into `consumer` with per-chunk idle timeout and prompt cancellation.
    ///
    /// # Errors
    /// Returns a classified failure on network/timeout/cancel errors, `409 stream.client_drm`,
    /// a provider relink code, or missing/invalid `X-Timbre-Start-Ms`.
    pub fn open_stream_timed(
        &self,
        track_id: &TrackId,
        offset_ms: u64,
        is_cancelled: Arc<dyn Fn() -> bool + Send + Sync>,
        consumer: Box<dyn StreamConsumer>,
    ) -> Fallible<OpenedTimedStream> {
        let mut url = self.url(&["stream", track_id.as_str()])?;
        if offset_ms > 0 {
            url.query_pairs_mut()
                .append_pair("offset_ms", &offset_ms.to_string());
        }
        let path = url.path().to_owned();
        let req = self.build_request(
            Method::GET,
            url,
            Vec::new(),
            Vec::new(),
            true,
            &TransferOpts {
                timeout: Some(RANGE_CHUNK_TIMEOUT),
                max_body_bytes: None,
                cancel: None,
            },
        );
        match self.http().open_stream_blocking(
            req,
            DEFAULT_STREAM_IDLE_TIMEOUT,
            is_cancelled,
            consumer,
        )? {
            StreamResponse::Error(resp) => {
                Err(self.log_and_classify(&path, resp.status, &resp.body))
            }
            resp @ StreamResponse::Opened { .. } => {
                let actual_start_ms = resp
                    .header("x-timbre-start-ms")
                    .map(|raw| {
                        raw.parse::<u64>().map_err(|_| {
                            invalid_response("timed stream response has invalid X-Timbre-Start-Ms")
                        })
                    })
                    .transpose()?
                    .unwrap_or(0);
                let content_type = resp
                    .header("content-type")
                    .unwrap_or("application/octet-stream")
                    .to_owned();
                let container = non_empty_header(resp.header("x-timbre-container"));
                Ok(OpenedTimedStream {
                    actual_start_ms,
                    duration_ms: stream_duration_ms(resp.header(STREAM_DURATION)),
                    content_type,
                    container,
                    playback_source: non_empty_header(resp.header(PLAYBACK_SOURCE)),
                })
            }
        }
    }

    /// Fetch one byte range from `/api/v1/stream/{track_id}` with a bounded
    /// per-chunk timeout and cooperative cancellation check.
    ///
    /// # Errors
    /// Returns `http.cancelled` if `is_cancelled` fires, or a classified backend/network error.
    pub fn stream_range_cancelable(
        &self,
        track_id: &TrackId,
        start: u64,
        end_inclusive: u64,
        if_range: Option<&str>,
        is_cancelled: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Fallible<StreamRangeChunk> {
        self.fetch_stream_range_inner(track_id, start, end_inclusive, if_range, Some(is_cancelled))
    }

    pub(crate) fn fetch_stream_range(
        &self,
        track_id: &TrackId,
        start: u64,
        end_inclusive: u64,
        if_range: Option<&str>,
    ) -> Fallible<StreamRangeChunk> {
        self.fetch_stream_range_inner(track_id, start, end_inclusive, if_range, None)
    }

    fn fetch_stream_range_inner(
        &self,
        track_id: &TrackId,
        start: u64,
        end_inclusive: u64,
        if_range: Option<&str>,
        cancel: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    ) -> Fallible<StreamRangeChunk> {
        let url = self.url(&["stream", track_id.as_str()])?;
        let path = url.path().to_owned();
        let mut extra = vec![("Range".to_owned(), format!("bytes={start}-{end_inclusive}"))];
        if let Some(tag) = if_range {
            extra.push(("If-Range".to_owned(), tag.to_owned()));
        }
        let resp = self.send_raw(
            Method::GET,
            url,
            extra,
            Vec::new(),
            true,
            TransferOpts {
                timeout: Some(RANGE_CHUNK_TIMEOUT),
                max_body_bytes: Some(MAX_MEDIA_TRANSFER_BYTES),
                cancel,
            },
        )?;

        let etag = resp.header("etag").map(str::to_owned);
        let content_type = resp
            .header("content-type")
            .unwrap_or("application/octet-stream")
            .to_owned();
        match resp.status {
            206 => {
                let cr = resp
                    .header("content-range")
                    .ok_or_else(|| invalid_response("206 /stream missing Content-Range"))?;
                let (range_start, range_end, total_size) = parse_content_range(cr)?;
                let expected_len = range_end
                    .checked_sub(range_start)
                    .and_then(|d| d.checked_add(1));
                if expected_len != u64::try_from(resp.body.len()).ok() {
                    return Err(invalid_response(
                        "206 /stream body length did not match Content-Range",
                    ));
                }
                Ok(StreamRangeChunk {
                    data: resp.body.to_vec(),
                    content_range_start: range_start,
                    content_range_end: range_end,
                    total_size,
                    etag,
                    content_type,
                })
            }
            200 => {
                let total_size = u64::try_from(resp.body.len()).unwrap_or(u64::MAX);
                Ok(StreamRangeChunk {
                    data: resp.body.to_vec(),
                    content_range_start: 0,
                    content_range_end: total_size.saturating_sub(1),
                    total_size,
                    etag,
                    content_type,
                })
            }
            status => Err(self.log_and_classify(&path, status, &resp.body)),
        }
    }

    pub(crate) fn fetch_stream_transcode(
        &self,
        track_id: &TrackId,
        req: &TranscodeRequest,
    ) -> Fallible<TranscodeStreamChunk> {
        let mut url = self.url(&["stream", track_id.as_str(), "transcode"])?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("codec", req.codec.as_str());
            if let Some(br) = req.bitrate_kbps {
                pairs.append_pair("bitrate", &br.to_string());
            }
            if let Some(ch) = req.max_channels {
                pairs.append_pair("max_channels", &ch.to_string());
            }
            if let Some(sr) = req.max_sample_rate {
                pairs.append_pair("max_sample_rate", &sr.to_string());
            }
            if req.offset_ms > 0 {
                pairs.append_pair("offset_ms", &req.offset_ms.to_string());
            }
            if req.estimate_length {
                pairs.append_pair("estimate_length", "true");
            }
        }
        let path = url.path().to_owned();
        let resp = self.send_raw(
            Method::GET,
            url,
            Vec::new(),
            Vec::new(),
            true,
            TransferOpts {
                timeout: Some(MEDIA_TRANSFER_TIMEOUT),
                max_body_bytes: Some(MAX_MEDIA_TRANSFER_BYTES),
                cancel: None,
            },
        )?;
        if !(200..300).contains(&resp.status) {
            return Err(self.log_and_classify(&path, resp.status, &resp.body));
        }
        let actual_start_ms = resp
            .header("x-timbre-start-ms")
            .ok_or_else(|| invalid_response("transcode response missing X-Timbre-Start-Ms"))?
            .parse::<u64>()
            .map_err(|_| invalid_response("transcode response has invalid X-Timbre-Start-Ms"))?;
        let content_type = resp
            .header("content-type")
            .unwrap_or("application/octet-stream")
            .to_owned();
        let content_length = resp
            .header("content-length")
            .and_then(|v| v.parse::<u64>().ok());
        Ok(TranscodeStreamChunk {
            data: resp.body.to_vec(),
            actual_start_ms,
            content_type,
            content_length,
        })
    }
}
