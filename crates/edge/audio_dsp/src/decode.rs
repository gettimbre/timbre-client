//! Unified track decoder dispatching Ogg Opus to `opus-pure` and all other
//! supported formats to `symphonia`.

use symphonia::core::audio::Channels;
use timbre_client_kernel::Fallible;

use crate::decode_opus::OpusTrackDecoder;
use crate::decode_symphonia::SymphoniaTrackDecoder;
use crate::ogg_opus::is_ogg_opus;
use crate::source::AbortableSource;

/// Unified streaming audio decoder yielding interleaved `f32` PCM frames.
pub(crate) enum TrackDecoder {
    Opus(Box<OpusTrackDecoder>),
    Symphonia(SymphoniaTrackDecoder),
}

impl TrackDecoder {
    /// Sniff `source` and open either the `opus-pure` Ogg Opus decoder or Symphonia.
    pub(crate) fn open(
        mut source: AbortableSource,
        container_hint: Option<&str>,
    ) -> Fallible<Self> {
        if is_ogg_opus(&mut source)? {
            return Ok(Self::Opus(Box::new(OpusTrackDecoder::open(source)?)));
        }
        Ok(Self::Symphonia(SymphoniaTrackDecoder::open(
            source,
            container_hint,
        )?))
    }

    /// Source stream sample rate in Hz.
    pub(crate) const fn sample_rate(&self) -> u32 {
        match self {
            Self::Opus(_) => OpusTrackDecoder::sample_rate(),
            Self::Symphonia(dec) => dec.sample_rate(),
        }
    }

    /// Source stream channel count (`1..=8`).
    pub(crate) const fn channels(&self) -> u8 {
        match self {
            Self::Opus(dec) => dec.channels(),
            Self::Symphonia(dec) => dec.channels(),
        }
    }

    /// Explicit Symphonia channel speaker layout when available (`None` for SMPTE-ordered Opus).
    pub(crate) const fn channel_layout(&self) -> Option<&Channels> {
        match self {
            Self::Opus(_) => None,
            Self::Symphonia(dec) => Some(dec.channel_layout()),
        }
    }

    /// Known playable duration in source sample frames, when exposed by container headers.
    pub(crate) const fn total_samples(&self) -> Option<u64> {
        match self {
            Self::Opus(dec) => dec.total_samples(),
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
            Self::Symphonia(dec) => dec.seek_ms(target_ms),
        }
    }

    /// Decode the next interleaved `f32` PCM chunk into `out`.
    ///
    /// Returns `Ok(true)` when samples were written and `Ok(false)` at clean EOF.
    pub(crate) fn read_next_pcm(&mut self, out: &mut Vec<f32>) -> Fallible<bool> {
        match self {
            Self::Opus(dec) => dec.read_next_pcm(out),
            Self::Symphonia(dec) => dec.read_next_pcm(out),
        }
    }
}
