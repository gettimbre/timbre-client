//! Tier-0 UI-agnostic client state machines and render math.
//!
//! `timbre-client-core` depends strictly on `timbre-client-kernel` and `std`.

pub mod ambient;
pub mod auth_flows;
pub mod lyrics;
mod lyrics_cascade;
mod lyrics_interlude;
pub mod lyrics_motion;
mod lyrics_offset;
pub mod outbox;
pub mod playback;
pub mod queue;
mod queue_types;
pub mod recovery;
pub mod report_gate;
pub mod search;
pub mod source_notes;
pub mod sphere;
pub mod sync;
pub mod ui_scale;
pub mod unified_search;

pub use ambient::{AMBIENT_BYTE_LEN, AMBIENT_HEIGHT, AMBIENT_WIDTH, AmbientField, target_palette};
pub use lyrics::{
    DEFAULT_SPRING_DAMPING, DEFAULT_SPRING_STIFFNESS, LYRICS_OFFSET_MAX_MS, LYRICS_OFFSET_MIN_MS,
    LYRICS_OFFSET_STEP_MS, LyricsEngine, SpringScroll, WordProgress, clamp_lyrics_offset_ms,
    effective_lyrics_position_ms, format_lyrics_offset, seek_position_for_lyric,
    step_lyrics_offset_ms, viewport_edge_alpha,
};
pub use lyrics_motion::{
    BACKGROUND_VOCAL_ALPHA, BACKGROUND_VOCAL_SCALE, CASCADE_MAX_RANK, CASCADE_STAGGER_SECS,
    CLARITY_REVEAL_SECS, CLARITY_SETTLE_SECS, CascadeWave, DelayedSpring, FLOW_SPRING_DAMPING,
    FLOW_SPRING_STIFFNESS, INTERLUDE_BREATH_HZ, INTERLUDE_EXIT_FADE_MS, INTERLUDE_MIN_GAP_MS,
    InterludeDot, InterludeGap, KINETIC_SPRING_DAMPING, KINETIC_SPRING_STIFFNESS,
    LyricsMotionPreset, MINIMAL_SPRING_DAMPING, MINIMAL_SPRING_STIFFNESS, SEEK_JUMP_LINE_FACTOR,
    SPOTLIGHT_SPRING_DAMPING, SPOTLIGHT_SPRING_STIFFNESS, SmoothPlayhead, detect_interludes,
    eased_sweep_progress, interlude_dot_states, is_background_vocal_line, is_instrumental_marker,
    step_clarity, word_lift_envelope, word_pop_envelope,
};
pub use outbox::{
    DeadLetterEntry, DeliveryOutcome, OutboxOp, OutboxOpKind, OutboxQueue, OutboxSnapshot,
    OutboxTargetKind, is_valid_op_id,
};
pub use playback::{
    FailureStage, PRELOAD_LOOKAHEAD_MS, PendingPreload, PlaybackResilience, PlaybackSession,
    ResilienceStep, RightTab, SCROBBLE_MAX_MS, SCROBBLE_MIN_MS, SCROBBLE_SHORT_PERCENT,
    ScrobbleTracker, SessionState, mid_track_scrobble_threshold_ms,
};
pub use queue::{PREVIOUS_RESTART_THRESHOLD_MS, QueueEngine, RepeatMode, StepPrevious};
pub use recovery::{
    BannerRecovery, FullPageRecovery, RecoveryAction, RecoveryContext, RecoveryRouter,
    RecoverySurface, TlsDialogRecovery, ToastRecovery,
};
pub use report_gate::{ReportGate, report_fingerprint};
pub use search::{SearchEntry, SearchHit, SearchIndex, fold_text, suggest_tracks};
pub use sphere::{SphereProjector, SphereQuad};
pub use sync::{
    DEFAULT_MAX_RESETS_PER_DOMAIN, DEFAULT_MAX_SYNC_PAGES, DEFAULT_SYNC_PAGE_LIMIT, SyncConfig,
    SyncCoordinator, SyncReport,
};
pub use ui_scale::UiScale;
pub use unified_search::{
    build_instant_local_hits, compact_source_indicator, merge_unified_results, short_source_name,
};
