//! Symphonia container hint normalization, timestamp conversion, and seeking helpers.

use std::io::ErrorKind;

use symphonia::core::errors::{Error as SymError, SeekErrorKind};
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo};
use symphonia::core::units::{Duration as SymDuration, Time, TimeBase, Timestamp};
use timbre_client_kernel::{ClientFailure, Fallible};

use crate::decode_opus::ms_to_samples;
use crate::events::failures;
use crate::source::is_source_aborted;

const MAX_SEEK_DISCARD_SECS: u64 = 10;
const VORBIS_PREROLL_MS: u64 = 50;

pub(crate) struct SymphoniaSeekOutcome {
    pub(crate) actual_start_sample: u64,
    pub(crate) delay_remaining: u64,
    pub(crate) discard_remaining: u64,
    pub(crate) eof: bool,
}

pub(crate) fn map_sym_probe_err(err: SymError) -> Box<ClientFailure> {
    match err {
        SymError::IoError(io_err)
            if is_source_aborted(&io_err) || io_err.kind() == ErrorKind::Interrupted =>
        {
            failures::source_aborted()
        }
        SymError::IoError(io_err) => failures::source_io(io_err.to_string()),
        other => failures::unsupported(format!("unrecognized container: {other}")),
    }
}

pub(crate) fn normalize_container_hint(hint: &str) -> Option<&'static str> {
    match hint.to_ascii_lowercase().as_str() {
        "flac" => Some("flac"),
        "mp3" | "mpeg" => Some("mp3"),
        "wav" | "wave" | "riff" => Some("wav"),
        "aiff" | "aif" => Some("aiff"),
        "caf" => Some("caf"),
        "mp4" | "m4a" | "fmp4" | "isomp4" | "alac" => Some("m4a"),
        "ogg" | "oga" | "vorbis" => Some("ogg"),
        "mkv" | "mka" | "webm" => Some("mkv"),
        "aac" | "adts" | "aacp" => Some("aac"),
        _ => None,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "format seek needs track metadata and codec trimming flags"
)]
pub(crate) fn seek_symphonia_format(
    format: &mut dyn FormatReader,
    track_id: u32,
    sample_rate: u32,
    total_samples: Option<u64>,
    time_base: Option<TimeBase>,
    start_ts: Timestamp,
    decoder_trims_internally: bool,
    is_vorbis: bool,
    target_ms: u64,
) -> Fallible<SymphoniaSeekOutcome> {
    let target_sample = ms_to_samples(target_ms, sample_rate);
    if let Some(total) = total_samples
        && target_sample >= total
    {
        return Ok(SymphoniaSeekOutcome {
            actual_start_sample: total,
            delay_remaining: 0,
            discard_remaining: 0,
            eof: true,
        });
    }

    // Pre-roll Vorbis seeks slightly so the 0-frame post-reset MDCT priming
    // packet falls strictly before `target_sample`.
    let request_ms = if is_vorbis && target_ms > 0 {
        target_ms.saturating_sub(VORBIS_PREROLL_MS)
    } else {
        target_ms
    };
    let secs = i64::try_from(request_ms / 1_000)
        .map_err(|_| failures::seek_failed("seek offset exceeds Time seconds range"))?;
    let nanos = u32::try_from((request_ms % 1_000) * 1_000_000).unwrap_or(0);
    let seek_time =
        Time::try_new(secs, nanos).ok_or_else(|| failures::seek_failed("invalid seek time"))?;

    let accurate_req = SeekTo::Time {
        time: seek_time,
        track_id: Some(track_id),
    };
    let result = match format.seek(SeekMode::Accurate, accurate_req) {
        Err(SymError::Unsupported(_)) => {
            let coarse_req = SeekTo::Time {
                time: seek_time,
                track_id: Some(track_id),
            };
            format.seek(SeekMode::Coarse, coarse_req)
        }
        other => other,
    };

    match result {
        Ok(sought) => {
            let (landed, priming) = ts_to_samples_and_priming(
                sought.actual_ts,
                start_ts,
                time_base,
                sample_rate,
                decoder_trims_internally,
            );
            let max_discard = MAX_SEEK_DISCARD_SECS.saturating_mul(u64::from(sample_rate));
            let discard = target_sample.saturating_sub(landed).min(max_discard);
            Ok(SymphoniaSeekOutcome {
                actual_start_sample: landed.saturating_add(discard),
                delay_remaining: priming.min(max_discard),
                discard_remaining: discard,
                eof: false,
            })
        }
        Err(SymError::SeekError(SeekErrorKind::OutOfRange)) => Ok(SymphoniaSeekOutcome {
            actual_start_sample: total_samples.unwrap_or(target_sample),
            delay_remaining: 0,
            discard_remaining: 0,
            eof: true,
        }),
        Err(SymError::IoError(err))
            if is_source_aborted(&err) || err.kind() == ErrorKind::Interrupted =>
        {
            Err(failures::source_aborted())
        }
        Err(err) => Err(failures::seek_failed(format!(
            "symphonia seek failed: {err}"
        ))),
    }
}

/// Convert `actual_ts` into `(landed_playable_samples, priming_samples_to_trim)`.
///
/// Negative `start_ts` tracks (Ogg Vorbis, CAF priming) anchor playable sample `0`
/// at timestamp `0` rather than subtracting the negative `start_ts`.
pub(crate) fn ts_to_samples_and_priming(
    ts: Timestamp,
    start_ts: Timestamp,
    time_base: Option<TimeBase>,
    sample_rate: u32,
    decoder_trims_internally: bool,
) -> (u64, u64) {
    let origin = start_ts.get().max(0);
    let raw = ts.get();
    if raw < origin {
        let priming_ticks = origin.abs_diff(raw);
        let priming = if decoder_trims_internally {
            0
        } else {
            ticks_to_samples(priming_ticks, time_base, sample_rate)
        };
        (0, priming)
    } else {
        let delta = raw.abs_diff(origin);
        (ticks_to_samples(delta, time_base, sample_rate), 0)
    }
}

pub(crate) fn dur_to_samples(
    dur: SymDuration,
    time_base: Option<TimeBase>,
    sample_rate: u32,
) -> u64 {
    ticks_to_samples(dur.get(), time_base, sample_rate)
}

fn ticks_to_samples(ticks: u64, time_base: Option<TimeBase>, sample_rate: u32) -> u64 {
    if ticks == 0 {
        return 0;
    }
    let Some(tb) = time_base else {
        return ticks;
    };
    let numer = tb.numer.get();
    let denom = tb.denom.get();
    if numer == 1 && denom == sample_rate {
        return ticks;
    }
    let num = u128::from(ticks)
        .saturating_mul(u128::from(numer))
        .saturating_mul(u128::from(sample_rate));
    u64::try_from(num / u128::from(denom).max(1)).unwrap_or(u64::MAX)
}

#[expect(
    clippy::too_many_arguments,
    reason = "split-borrow helper avoids borrowing all of SymphoniaTrackDecoder while AudioBufferRef is live"
)]
pub(crate) fn compute_kept_window(
    decoded_frames: usize,
    pkt_trim_start: u64,
    pkt_trim_end: u64,
    delay_remaining: &mut u64,
    discard_remaining: &mut u64,
    cap_total_samples: Option<u64>,
    emitted_samples: u64,
    eof: &mut bool,
) -> (usize, usize) {
    let trim_start = usize::try_from(pkt_trim_start)
        .unwrap_or(decoded_frames)
        .min(decoded_frames);
    let trim_end = usize::try_from(pkt_trim_end)
        .unwrap_or(decoded_frames)
        .min(decoded_frames.saturating_sub(trim_start));
    let mut start_frame = trim_start;
    let mut end_frame = decoded_frames.saturating_sub(trim_end);

    if pkt_trim_start > 0 {
        *delay_remaining = delay_remaining.saturating_sub(pkt_trim_start);
    } else if *delay_remaining > 0 {
        let avail = u64::try_from(end_frame.saturating_sub(start_frame)).unwrap_or(0);
        let drop_n = (*delay_remaining).min(avail);
        *delay_remaining -= drop_n;
        start_frame = start_frame.saturating_add(usize::try_from(drop_n).unwrap_or(0));
    }

    if *discard_remaining > 0 {
        let avail = u64::try_from(end_frame.saturating_sub(start_frame)).unwrap_or(0);
        let drop_n = (*discard_remaining).min(avail);
        *discard_remaining -= drop_n;
        start_frame = start_frame.saturating_add(usize::try_from(drop_n).unwrap_or(0));
    }

    if let Some(cap) = cap_total_samples {
        let rem = cap.saturating_sub(emitted_samples);
        let avail = u64::try_from(end_frame.saturating_sub(start_frame)).unwrap_or(0);
        if avail > rem {
            end_frame = start_frame.saturating_add(usize::try_from(rem).unwrap_or(0));
            *eof = true;
        }
    }

    (start_frame, end_frame)
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use symphonia::core::units::{TimeBase, Timestamp};

    use super::ts_to_samples_and_priming;

    #[test]
    fn negative_start_ts_and_caf_priming_compute_exact_offsets() {
        let tb = Some(TimeBase::new(
            NonZeroU32::new(1).unwrap(),
            NonZeroU32::new(48_000).unwrap(),
        ));
        // CAF priming: actual_ts = -2112 on non-internally-trimming codec -> landed 0, priming 2112.
        let (landed, priming) = ts_to_samples_and_priming(
            Timestamp::new(-2_112),
            Timestamp::new(-2_112),
            tb,
            48_000,
            false,
        );
        assert_eq!((landed, priming), (0, 2_112));

        // Ogg Vorbis: negative start_ts (-512) with positive actual_ts (48_000) anchors at 0, not -512.
        let (landed, priming) = ts_to_samples_and_priming(
            Timestamp::new(48_000),
            Timestamp::new(-512),
            tb,
            48_000,
            true,
        );
        assert_eq!((landed, priming), (48_000, 0));

        // Standard positive start_ts container (e.g. start_ts = 1000, actual_ts = 49_000).
        let (landed, priming) = ts_to_samples_and_priming(
            Timestamp::new(49_000),
            Timestamp::new(1_000),
            tb,
            48_000,
            false,
        );
        assert_eq!((landed, priming), (48_000, 0));
    }
}
