//! Unified track decoder dispatching Ogg Opus and Matroska/WebM Opus to
//! `opus-pure` and all other supported formats to `symphonia`.

use symphonia::core::audio::Channels;
use symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::well_known::FORMAT_ID_ISOMP4;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use timbre_client_kernel::Fallible;

use crate::decode_mkv_opus::MkvOpusTrackDecoder;
use crate::decode_opus::OpusTrackDecoder;
use crate::decode_symphonia::SymphoniaTrackDecoder;
use crate::events::failures;
use crate::ogg_opus::is_ogg_opus;
use crate::source::AbortableSource;
use crate::symphonia_seek::{map_sym_probe_err, normalize_container_hint};

/// Unified streaming audio decoder yielding interleaved `f32` PCM frames.
pub(crate) enum TrackDecoder {
    Opus(Box<OpusTrackDecoder>),
    MkvOpus(Box<MkvOpusTrackDecoder>),
    Symphonia(SymphoniaTrackDecoder),
}

impl TrackDecoder {
    /// Sniff `source` and open Ogg Opus, Matroska/WebM Opus, or Symphonia.
    pub(crate) fn open(
        mut source: AbortableSource,
        container_hint: Option<&str>,
    ) -> Fallible<Self> {
        if is_ogg_opus(&mut source)? {
            return Ok(Self::Opus(Box::new(OpusTrackDecoder::open(source)?)));
        }
        let seekable = source.is_seekable();
        let mss = MediaSourceStream::new(Box::new(source), MediaSourceStreamOptions::default());
        let mut hint = Hint::new();
        if let Some(ext) = container_hint.and_then(normalize_container_hint) {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(map_sym_probe_err)?;
        let mut track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| failures::unsupported("container has no audio track"))?
            .clone();
        // A concatenated HLS stream has a `sidx` per segment, and without
        // seeking only the first is read: its length is not the track's.
        if !seekable && format.format_info().format == FORMAT_ID_ISOMP4 {
            track.num_frames = None;
        }
        let params = track
            .codec_params
            .as_ref()
            .and_then(|cp| cp.audio())
            .ok_or_else(|| failures::unsupported("default track is not audio"))?
            .clone();

        if params.codec == CODEC_ID_OPUS {
            return Ok(Self::MkvOpus(Box::new(MkvOpusTrackDecoder::from_probed(
                format, &track, &params, seekable,
            )?)));
        }
        Ok(Self::Symphonia(SymphoniaTrackDecoder::from_probed(
            format, &track, &params, seekable,
        )?))
    }

    /// Source stream sample rate in Hz.
    pub(crate) const fn sample_rate(&self) -> u32 {
        match self {
            Self::Opus(_) => OpusTrackDecoder::sample_rate(),
            Self::MkvOpus(_) => MkvOpusTrackDecoder::sample_rate(),
            Self::Symphonia(dec) => dec.sample_rate(),
        }
    }

    /// Source stream channel count (`1..=8`).
    pub(crate) const fn channels(&self) -> u8 {
        match self {
            Self::Opus(dec) => dec.channels(),
            Self::MkvOpus(dec) => dec.channels(),
            Self::Symphonia(dec) => dec.channels(),
        }
    }

    /// Explicit Symphonia channel speaker layout when available (`None` for SMPTE-ordered Opus).
    pub(crate) const fn channel_layout(&self) -> Option<&Channels> {
        match self {
            Self::Opus(_) | Self::MkvOpus(_) => None,
            Self::Symphonia(dec) => Some(dec.channel_layout()),
        }
    }

    /// Whether the underlying container source supports in-place byte seeks.
    pub(crate) fn is_seekable(&self) -> bool {
        match self {
            Self::Opus(dec) => dec.is_seekable(),
            Self::MkvOpus(dec) => dec.is_seekable(),
            Self::Symphonia(dec) => dec.is_seekable(),
        }
    }

    /// Known playable duration in source sample frames, when exposed by container headers.
    pub(crate) const fn total_samples(&self) -> Option<u64> {
        match self {
            Self::Opus(dec) => dec.total_samples(),
            Self::MkvOpus(dec) => dec.total_samples(),
            Self::Symphonia(dec) => dec.total_samples(),
        }
    }

    /// Known playable duration in milliseconds, derived from `total_samples` and `sample_rate`.
    ///
    /// Rounds up to the next millisecond so non-integer-ms tracks never have their
    /// final sub-millisecond samples clamped by [`timbre_client_kernel::PlaybackClock`].
    pub(crate) fn duration_ms(&self) -> Option<u64> {
        let total = self.total_samples()?;
        let rate = u128::from(self.sample_rate().max(1));
        let ms = (u128::from(total) * 1_000).div_ceil(rate);
        u64::try_from(ms).ok()
    }

    /// Seek to `target_ms`, returning the landed `actual_start_sample` in source-rate frames.
    pub(crate) fn seek_ms(&mut self, target_ms: u64) -> Fallible<u64> {
        match self {
            Self::Opus(dec) => dec.seek_ms(target_ms),
            Self::MkvOpus(dec) => dec.seek_ms(target_ms),
            Self::Symphonia(dec) => dec.seek_ms(target_ms),
        }
    }

    /// Decode the next interleaved `f32` PCM chunk into `out`.
    ///
    /// Returns `Ok(true)` when samples were written and `Ok(false)` at clean EOF.
    pub(crate) fn read_next_pcm(&mut self, out: &mut Vec<f32>) -> Fallible<bool> {
        match self {
            Self::Opus(dec) => dec.read_next_pcm(out),
            Self::MkvOpus(dec) => dec.read_next_pcm(out),
            Self::Symphonia(dec) => dec.read_next_pcm(out),
        }
    }
}
