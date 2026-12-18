//! Per-track synced lyrics timing offset constants, arithmetic, and display formatting.

/// Step increment for user lyrics sync calibration (`0.25s`).
pub const LYRICS_OFFSET_STEP_MS: i32 = 250;
/// Minimum allowed user lyrics sync offset (`-15.0s`).
pub const LYRICS_OFFSET_MIN_MS: i32 = -15_000;
/// Maximum allowed user lyrics sync offset (`+15.0s`).
pub const LYRICS_OFFSET_MAX_MS: i32 = 15_000;

/// Clamp `offset_ms` into `[LYRICS_OFFSET_MIN_MS, LYRICS_OFFSET_MAX_MS]`.
pub const fn clamp_lyrics_offset_ms(offset_ms: i32) -> i32 {
    if offset_ms < LYRICS_OFFSET_MIN_MS {
        LYRICS_OFFSET_MIN_MS
    } else if offset_ms > LYRICS_OFFSET_MAX_MS {
        LYRICS_OFFSET_MAX_MS
    } else {
        offset_ms
    }
}

/// Advance `current_ms` by `steps * LYRICS_OFFSET_STEP_MS`, clamped to the valid range.
pub const fn step_lyrics_offset_ms(current_ms: i32, steps: i32) -> i32 {
    let delta = steps.saturating_mul(LYRICS_OFFSET_STEP_MS);
    clamp_lyrics_offset_ms(current_ms.saturating_add(delta))
}

/// Shift playback `position_ms` by `offset_ms` to obtain effective lyric timeline
/// position in milliseconds.
///
/// Positive `offset_ms` advances lyrics earlier relative to audio (for late LRC files);
/// negative `offset_ms` delays lyrics later relative to audio (for early LRC files).
/// Returns `None` when the shifted position precedes `0ms` so a line stamped at `0ms`
/// does not highlight prematurely.
pub fn effective_lyrics_position_ms(position_ms: u64, offset_ms: i32) -> Option<u64> {
    let clamped = clamp_lyrics_offset_ms(offset_ms);
    let shifted = i128::from(position_ms) + i128::from(clamped);
    if shifted < 0 {
        return None;
    }
    Some(u64::try_from(shifted).unwrap_or(u64::MAX))
}

/// Convert a lyric line timestamp `line_start_ms` into the audio seek position
/// corresponding to `offset_ms` (inverse of [`effective_lyrics_position_ms`]).
pub fn seek_position_for_lyric(line_start_ms: u64, offset_ms: i32) -> u64 {
    let clamped = clamp_lyrics_offset_ms(offset_ms);
    let seek = i128::from(line_start_ms) - i128::from(clamped);
    if seek <= 0 {
        0
    } else {
        u64::try_from(seek).unwrap_or(u64::MAX)
    }
}

/// Format a lyrics timing offset for compact UI display (e.g. `0.0s`, `+0.25s`, `-0.5s`).
pub fn format_lyrics_offset(offset_ms: i32) -> String {
    let ms = clamp_lyrics_offset_ms(offset_ms);
    if ms == 0 {
        return "0.0s".to_owned();
    }
    let sign = if ms < 0 { "-" } else { "+" };
    let abs = ms.unsigned_abs();
    let secs = abs / 1_000;
    let rem = abs % 1_000;
    if rem.is_multiple_of(100) {
        format!("{sign}{secs}.{}s", rem / 100)
    } else if rem.is_multiple_of(10) {
        format!("{sign}{secs}.{:02}s", rem / 10)
    } else {
        format!("{sign}{secs}.{rem:03}s")
    }
}
