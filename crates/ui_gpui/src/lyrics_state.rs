//! Persistent per-element animation state for `SpringLyricsElement`.

use crate::frame_clock::RepaintSlot;
use crate::lyrics_input::ManualScrollState;
use crate::lyrics_shape::ShapedLyricLine;
use std::sync::Arc;
use std::time::{Duration, Instant};
use timbre_client_core::{
    CascadeWave, LyricsEngine, LyricsMotionPreset, SmoothPlayhead, step_clarity,
};

/// Paint gap after which scroll springs, focus weights, clarity, and playhead
/// extrapolation snap straight to the live playback clock instead of crawling
/// from stale pre-pause state (for example after returning from another Wayland
/// workspace or after uncovering the drawer beneath Expand).
pub(crate) const PAINT_GAP_SNAP_THRESHOLD: Duration = Duration::from_millis(600);

/// Returns `true` on first paint or after a gap longer than [`PAINT_GAP_SNAP_THRESHOLD`].
pub(crate) fn should_snap_after_gap(last_frame: Option<Instant>, now: Instant) -> bool {
    last_frame.is_none_or(|prev| now.saturating_duration_since(prev) > PAINT_GAP_SNAP_THRESHOLD)
}

pub(crate) struct LyricsPaintState {
    pub(crate) track_id: Option<u64>,
    pub(crate) engine: Option<Arc<LyricsEngine>>,
    pub(crate) font_size_bits: u32,
    pub(crate) last_width: f32,
    pub(crate) last_offset_ms: i32,
    pub(crate) lines: Vec<ShapedLyricLine>,
    pub(crate) focus: Vec<f32>,
    pub(crate) wave: CascadeWave,
    pub(crate) clarity: f32,
    pub(crate) playhead: SmoothPlayhead,
    pub(crate) word_progress_buf: Vec<f32>,
    pub(crate) targets_buf: Vec<(u64, f32, f32)>,
    pub(crate) last_frame: Option<Instant>,
    pub(crate) manual: Arc<ManualScrollState>,
    pub(crate) repaint_slot: RepaintSlot,
    pub(crate) interlude_slot_h: f32,
    pub(crate) last_hovered: bool,
}

impl LyricsPaintState {
    pub(crate) fn empty() -> Self {
        Self {
            track_id: None,
            engine: None,
            font_size_bits: 0,
            last_width: 0.0,
            last_offset_ms: 0,
            lines: Vec::new(),
            focus: Vec::new(),
            wave: CascadeWave::new(),
            clarity: 0.0,
            playhead: SmoothPlayhead::default(),
            word_progress_buf: Vec::new(),
            targets_buf: Vec::new(),
            last_frame: None,
            manual: Arc::new(ManualScrollState::new()),
            repaint_slot: RepaintSlot::default(),
            interlude_slot_h: 36.0,
            last_hovered: false,
        }
    }

    /// Sample the smoothed playhead, resetting stale extrapolation after a long paint gap.
    pub(crate) fn sample_playhead(
        &mut self,
        raw_audible_ms: u64,
        generation_id: u64,
        playing: bool,
        duration_ms: u64,
        now: Instant,
    ) -> u64 {
        let gap_snap = should_snap_after_gap(self.last_frame, now);
        if gap_snap {
            self.playhead.reset();
        }
        let est_dt = if gap_snap {
            0.0
        } else {
            self.last_frame.map_or(0.0, |prev| {
                now.saturating_duration_since(prev).as_secs_f32()
            })
        };
        self.playhead
            .sample(raw_audible_ms, generation_id, playing, est_dt, duration_ms)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "advances cascade springs, focus crossfade, and hover/scroll clarity together"
    )]
    pub(crate) fn step_motion(
        &mut self,
        target_scroll: f32,
        visible_band: (usize, usize),
        line_height_px: f32,
        active_line: Option<usize>,
        clarity_reveal: bool,
        preset: LyricsMotionPreset,
        reduce_motion: bool,
        now: Instant,
    ) -> (f32, f32, bool) {
        let gap_snap = should_snap_after_gap(self.last_frame, now);
        let dt_secs = self.last_frame.map_or(0.0, |prev| {
            now.saturating_duration_since(prev).as_secs_f32()
        });
        let snap_anim = gap_snap || reduce_motion;
        let (scroll_y, wave_moving) = self.wave.step(
            self.lines.len(),
            target_scroll,
            visible_band.0,
            visible_band.1,
            line_height_px,
            preset,
            snap_anim,
            dt_secs,
        );
        let focus_moving = step_focus_levels(
            &mut self.focus,
            self.lines.len(),
            active_line,
            preset.focus_settle_rate(),
            dt_secs,
            snap_anim,
        );
        let (next_clarity, clarity_moving) =
            step_clarity(self.clarity, clarity_reveal, dt_secs, gap_snap);
        self.clarity = next_clarity;
        self.last_frame = Some(now);
        (
            scroll_y,
            dt_secs,
            wave_moving || focus_moving || clarity_moving,
        )
    }
}

/// Smoothly ease per-line optical weight focus toward `active_line`.
pub(crate) fn step_focus_levels(
    focus: &mut Vec<f32>,
    line_count: usize,
    active_line: Option<usize>,
    settle_rate: f32,
    dt_secs: f32,
    snap: bool,
) -> bool {
    if focus.len() != line_count || snap {
        focus.resize(line_count, 0.0);
        for (idx, slot) in focus.iter_mut().enumerate() {
            *slot = if active_line == Some(idx) { 1.0 } else { 0.0 };
        }
        return false;
    }
    let alpha = 1.0 - (-dt_secs.clamp(0.0, 0.05) * settle_rate.max(1.0)).exp();
    let mut moving = false;
    for (idx, slot) in focus.iter_mut().enumerate() {
        let target = if active_line == Some(idx) { 1.0 } else { 0.0 };
        let diff = target - *slot;
        if diff.abs() < 0.008 {
            *slot = target;
        } else {
            *slot += diff * alpha;
            moving = true;
        }
    }
    moving
}

/// Compute the visible `(start, end)` line index band for cascade stagger ordering.
pub(crate) fn visible_line_band(
    lines: &[ShapedLyricLine],
    scroll_y: f32,
    viewport_height: f32,
) -> (usize, usize) {
    let mut first: Option<usize> = None;
    let mut last = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        let top = line.top_y - scroll_y;
        let bottom = top + line.height_px;
        if bottom >= 0.0 && top <= viewport_height {
            if first.is_none() {
                first = Some(idx);
            }
            last = idx + 1;
        }
    }
    first.map_or((0, lines.len()), |lo| (lo, last))
}
