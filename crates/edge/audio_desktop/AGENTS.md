# timbre-edge-audio-desktop

## Purpose

Tier-1 desktop audio output adapter wrapping `cpal` on a dedicated non-UI OS
thread. Enumerates desktop output devices, falls back to the OS default device
when a saved DAC is unavailable on startup, supports live click-free device
switching with sample-rate updates, handles `f32`/`i16`/`u16` sample formats
and mono/stereo/multi-channel outputs without heap allocations in the real-time
audio callback, and reports disconnect events so the app auto-pauses when
headphones or external DACs unplug.

## Dependencies

- `timbre-client-kernel`
- `timbre-edge-audio-dsp`
- External crate listed in `deps.allow`: `cpal`.

## Invariants

- All `cpal::Host`, `cpal::Device`, and `cpal::Stream` creation, playback
  control, and teardown happen exclusively on dedicated non-UI OS threads so
  Windows WASAPI COM initialization never collides with GPUI's STA UI thread.
- The `cpal` real-time data callback owns `AudioSink` directly by value with
  zero mutexes, zero heap allocations, and zero syscalls.
- Stream disconnect callbacks fire at most once per active stream generation
  so abrupt headphone unplugs trigger a single clean auto-pause transition.
- Every `FailureCode` and `LogEvent` constant carries the `audio_desktop.` prefix.

## Failures

- `audio_desktop.no_output_device`: No desktop audio output device is available on the host.
- `audio_desktop.enumerate_failed`: Host audio device enumeration failed.
- `audio_desktop.unsupported_format`: Output device exposes no supported `f32`/`i16`/`u16` configuration.
- `audio_desktop.stream_build_failed`: Building the OS audio output stream failed.
- `audio_desktop.stream_play_failed`: Starting playback on the OS audio output stream failed.
- `audio_desktop.driver_closed`: Dedicated audio control thread is no longer running.
