# timbre-edge-audio-dsp

## Purpose

Tier-1 platform-agnostic, mobile-ready real-time audio decoding and DSP engine.
Decodes FLAC, ALAC, WAV/AIFF PCM, MP3, AAC, Ogg Vorbis (via `symphonia` with
`opt-simd`), and Ogg Opus (via `opus-pure`), trims encoder delay and padding,
maps channels to stereo, resamples continuously across same-rate gapless track
boundaries with `rubato`, applies ReplayGain with peak clamping and safety
soft-clipping, and streams interleaved stereo `f32` frames and exact timeline
markers over lock-free `rtrb` SPSC rings into `AudioSink` (`impl AudioDsp`).

## Dependencies

- `timbre-client-kernel`
- External crates listed in `deps.allow`: `opus-pure`, `rtrb`, `rubato`,
  `symphonia`.
- Contains zero OS audio device dependencies (`cpal` is forbidden here so
  future mobile FFI shells can pull directly from `AudioSink::render_pcm`).

## Invariants

- `AudioSink::render_pcm` executes with zero heap allocations, zero mutex or
  rwlock operations, zero syscalls/I/O, and zero panics.
- Decoder threads always publish `TimelineMarker` entries before publishing the
  corresponding PCM frames so lock-free generation drains never drop frames
  belonging to the active generation.
- `PlaybackClock` advances strictly from consumed timeline markers and rendered
  samples leaving the sink, not from decode-ahead positions.
- Every `FailureCode` and `LogEvent` constant carries the `audio_dsp.` prefix.

## Failures

- `audio_dsp.decode_failed`: Audio container or codec packet could not be decoded.
- `audio_dsp.unsupported_format`: Container, codec, channel layout, or sample rate is unsupported.
- `audio_dsp.seek_failed`: Seeking within the active audio source failed or is unsupported.
- `audio_dsp.source_io`: Reading or seeking the underlying audio byte source failed.
- `audio_dsp.source_aborted`: Blocked audio source read was interrupted by a generation change.
- `audio_dsp.resample_failed`: Sample-rate converter initialization or processing failed.
- `audio_dsp.engine_closed`: Decoder worker thread is no longer running.
