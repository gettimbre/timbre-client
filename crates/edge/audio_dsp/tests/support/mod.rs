//! Pure-Rust programmatic WAV, FLAC (RFC 9639), and Ogg Opus test fixture
//! generators plus headless `AudioSink` pull drivers.

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "integration test fixture builders and assertions"
)]

use std::f64::consts::TAU;
use std::thread;
use std::time::{Duration, Instant};

use opus_pure::{Application, MAX_PACKET_BYTES, OggOpusWriter, OpusEncoder, OpusHead};
use timbre_client_kernel::AudioDsp;
use timbre_edge_audio_dsp::{
    AudioEngine, AudioEvent, AudioSink, AudioSource, PCM_RING_SECONDS, StreamSource, StreamWriter,
};

/// Final byte of a track withheld by [`hold_tail`].
pub(crate) struct HeldTail {
    writer: StreamWriter,
    tail: Vec<u8>,
}

impl HeldTail {
    pub(crate) fn release(self) {
        self.writer.push_chunk(&self.tail);
        self.writer.finish();
    }
}

/// Serve `bytes` with the final byte withheld until [`HeldTail::release`], so a
/// short track cannot reach decoder EOF before a preload for it has been sent.
pub(crate) fn hold_tail(bytes: &[u8], hint: &str) -> (AudioSource, HeldTail) {
    let (writer, stream) = StreamSource::channel(Some(bytes.len() as u64), true);
    let split = bytes.len() - 1;
    writer.push_chunk(&bytes[..split]);
    let tail = bytes[split..].to_vec();
    (
        AudioSource::from_stream(stream, Some(hint.to_owned())),
        HeldTail { writer, tail },
    )
}

/// Track length at `rate` that outlasts the PCM ring by 2 s. A shorter track can
/// be decoded completely before the test's next command reaches the worker; a
/// longer one keeps the worker blocked on backpressure mid-track.
pub(crate) fn frames_outlasting_ring(rate: u32) -> usize {
    let rate = usize::try_from(rate).unwrap();
    rate.max(96_000) * PCM_RING_SECONDS + 2 * rate
}

/// Wait until the worker has written more than `frames` frames into the PCM ring,
/// counting what the sink already consumed.
pub(crate) fn wait_for_ring_frames(sink: &AudioSink, frames: u64, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while sink.consumed_ring_frames() + sink.buffered_frames() as u64 <= frames {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {frames} ring frames"
        );
        thread::sleep(Duration::from_millis(1));
    }
}

/// Render small callbacks into `events` until one matches `done`. End markers
/// trail the last frame of a track, so the event can lag the final pull.
pub(crate) fn render_until_event(
    engine: &mut AudioEngine,
    sink: &mut AudioSink,
    events: &mut Vec<AudioEvent>,
    timeout: Duration,
    done: impl Fn(&AudioEvent) -> bool,
) {
    let deadline = Instant::now() + timeout;
    let mut block = [0.0f32; 64];
    while Instant::now() < deadline && !events.iter().any(&done) {
        let _ = sink.render_pcm(&mut block);
        events.extend(engine.drain_events());
        thread::sleep(Duration::from_millis(2));
    }
}

pub(crate) fn frames_to_ms(frames: usize, rate: u32) -> u64 {
    u64::try_from(frames * 1_000 / usize::try_from(rate).unwrap()).unwrap()
}

/// Generate interleaved PCM sine wave frames starting at exact sample index `start_frame`.
pub(crate) fn sine_wave(
    sample_rate: u32,
    channels: usize,
    freq_hz: f64,
    amplitude: f32,
    start_frame: u64,
    num_frames: usize,
) -> Vec<f32> {
    let mut out = Vec::with_capacity(num_frames * channels);
    let rate = f64::from(sample_rate);
    let amp = f64::from(amplitude);
    for i in 0..num_frames {
        let n = start_frame + u64::try_from(i).unwrap();
        let val = (amp * (TAU * freq_hz * (n as f64) / rate).sin()) as f32;
        for _ in 0..channels {
            out.push(val);
        }
    }
    out
}

/// Convert `f32` in `[-1.0, 1.0]` to signed 16-bit PCM sample.
fn f32_to_pcm16(sample: f32) -> i16 {
    let clamped = sample.clamp(-1.0, 1.0);
    if clamped <= -1.0 {
        i16::MIN
    } else {
        (f64::from(clamped) * 32_767.0).round() as i16
    }
}

/// Encode interleaved `f32` PCM as a standard RIFF WAVE 16-bit little-endian file.
pub(crate) fn encode_wav_pcm16(sample_rate: u32, channels: u16, interleaved: &[f32]) -> Vec<u8> {
    let ch = usize::from(channels);
    let frames = interleaved.len() / ch;
    let data_bytes = frames * ch * 2;
    let riff_size = u32::try_from(36 + data_bytes).unwrap();
    let byte_rate = sample_rate * u32::from(channels) * 2;
    let block_align = channels * 2;

    let mut out = Vec::with_capacity(44 + data_bytes);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&u32::try_from(data_bytes).unwrap().to_le_bytes());
    for &s in &interleaved[..frames * ch] {
        out.extend_from_slice(&f32_to_pcm16(s).to_le_bytes());
    }
    out
}

/// Encode interleaved `f32` PCM as a spec-compliant RFC 9639 16-bit FLAC file
/// using VERBATIM subframes with exact CRC-8 frame headers and CRC-16 frame footers.
pub(crate) fn encode_flac_pcm16(sample_rate: u32, channels: u8, interleaved: &[f32]) -> Vec<u8> {
    assert!(channels == 1 || channels == 2);
    let ch = usize::from(channels);
    let total_frames = interleaved.len() / ch;
    let block_size: usize = 1024;
    let min_block = u16::try_from(block_size.min(total_frames).max(16)).unwrap();
    let max_block = u16::try_from(block_size).unwrap();

    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC");
    // Last metadata block (0x80) | STREAMINFO (0), length = 34 (0x000022).
    out.extend_from_slice(&[0x80, 0x00, 0x00, 0x22]);
    out.extend_from_slice(&min_block.to_be_bytes());
    out.extend_from_slice(&max_block.to_be_bytes());
    out.extend_from_slice(&[0u8; 6]); // min/max frame size unknown

    let sr_bits = u64::from(sample_rate) & 0xF_FFFF;
    let ch_bits = u64::from(channels - 1) & 0x7;
    let bps_bits = 15u64; // 16 - 1
    let total_bits = (total_frames as u64) & 0xF_FFFF_FFFF;
    let packed = (sr_bits << 44) | (ch_bits << 41) | (bps_bits << 36) | total_bits;
    out.extend_from_slice(&packed.to_be_bytes());
    out.extend_from_slice(&[0u8; 16]); // unset MD5 signature

    let mut frame_index = 0u64;
    let mut offset_frames = 0usize;
    while offset_frames < total_frames {
        let this_block = (total_frames - offset_frames).min(block_size);
        let frame_start = out.len();

        // Sync code 0xFFF8 (fixed-blocksize strategy = 0).
        out.extend_from_slice(&[0xFF, 0xF8]);
        let sr_code: u8 = match sample_rate {
            44_100 => 0x09,
            48_000 => 0x0A,
            96_000 => 0x0B,
            _ => 0x00, // get from STREAMINFO
        };
        // blocksize_code = 0b0111 (16-bit blocksize - 1 at end of header).
        out.push((0x07 << 4) | sr_code);
        // channel_assignment = channels - 1 (independent), sample_size = 0b100 (16-bit).
        out.push(((channels - 1) << 4) | (0x04 << 1));
        push_flac_utf8(&mut out, frame_index);
        let bs_minus_1 = u16::try_from(this_block - 1).unwrap();
        out.extend_from_slice(&bs_minus_1.to_be_bytes());
        let hdr_crc = flac_crc8(&out[frame_start..]);
        out.push(hdr_crc);

        // VERBATIM subframe per channel: byte-aligned 0x02 header + big-endian i16 samples.
        for c in 0..ch {
            out.push(0x02);
            for f in 0..this_block {
                let sample = interleaved[(offset_frames + f) * ch + c];
                out.extend_from_slice(&f32_to_pcm16(sample).to_be_bytes());
            }
        }

        let frame_crc = flac_crc16(&out[frame_start..]);
        out.extend_from_slice(&frame_crc.to_be_bytes());

        offset_frames += this_block;
        frame_index += 1;
    }
    out
}

fn push_flac_utf8(out: &mut Vec<u8>, value: u64) {
    if value < 0x80 {
        out.push(value as u8);
    } else if value < 0x800 {
        out.push(0xC0 | ((value >> 6) as u8));
        out.push(0x80 | ((value & 0x3F) as u8));
    } else if value < 0x1_0000 {
        out.push(0xE0 | ((value >> 12) as u8));
        out.push(0x80 | (((value >> 6) & 0x3F) as u8));
        out.push(0x80 | ((value & 0x3F) as u8));
    } else {
        out.push(0xF0 | ((value >> 18) as u8));
        out.push(0x80 | (((value >> 12) & 0x3F) as u8));
        out.push(0x80 | (((value >> 6) & 0x3F) as u8));
        out.push(0x80 | ((value & 0x3F) as u8));
    }
}

fn flac_crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in data {
        crc ^= byte;
        for _ in 0..8 {
            crc = if (crc & 0x80) != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn flac_crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if (crc & 0x8000) != 0 {
                (crc << 1) ^ 0x8005
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Encode 48 kHz interleaved `f32` PCM as a gapless RFC 7845 Ogg Opus stream
/// using `opus-pure`, carrying exact `pre_skip` and EOS granule end-trim.
///
/// Optional `lead_in` / `lookahead_tail` samples preserve continuous MDCT context
/// across split album track boundaries when provided.
pub(crate) fn encode_ogg_opus(
    channels: usize,
    bitrate_bps: i32,
    interleaved_48k: &[f32],
    lookahead_tail: Option<&[f32]>,
) -> Vec<u8> {
    let frame_samples = 960usize; // 20 ms at 48 kHz
    let audio_frames = interleaved_48k.len() / channels;
    let mut encoder = OpusEncoder::new(48_000, channels, Application::Audio).unwrap();
    encoder.bitrate_bps = bitrate_bps;
    encoder.use_dtx = false;

    let head = OpusHead::for_encoder(&encoder, 48_000);
    let pre_skip = usize::from(head.pre_skip);
    let final_granule = u64::from(head.pre_skip) + (audio_frames as u64);

    let mut writer = OggOpusWriter::new(Vec::new(), head).unwrap();
    let mut padded = Vec::with_capacity((audio_frames + pre_skip + frame_samples) * channels);
    padded.extend_from_slice(&interleaved_48k[..audio_frames * channels]);

    // Flush encoder lookahead using continuation audio when supplied, or zeros.
    let flush_frames = pre_skip;
    if let Some(tail) = lookahead_tail {
        let take = (flush_frames * channels).min(tail.len());
        padded.extend_from_slice(&tail[..take]);
        if take < flush_frames * channels {
            padded.resize(padded.len() + (flush_frames * channels - take), 0.0);
        }
    } else {
        padded.resize(padded.len() + flush_frames * channels, 0.0);
    }

    let rem = (padded.len() / channels) % frame_samples;
    if rem != 0 {
        padded.resize(padded.len() + (frame_samples - rem) * channels, 0.0);
    }

    let block_samples = frame_samples * channels;
    let total_packets = padded.len() / block_samples;
    let mut packet = vec![0u8; MAX_PACKET_BYTES];

    for idx in 0..total_packets {
        let block = &padded[idx * block_samples..(idx + 1) * block_samples];
        let n = encoder.encode(block, frame_samples, &mut packet).unwrap();
        let is_last = idx + 1 == total_packets;
        if is_last {
            let cur_g = writer.granule() as u64;
            let trimmed_dur = final_granule.saturating_sub(cur_g) as u32;
            writer
                .write_packet_with_duration(&packet[..n], trimmed_dur)
                .unwrap();
        } else {
            writer.write_packet(&packet[..n]).unwrap();
        }
    }

    writer.finish().unwrap()
}

/// Wait until the decoder thread has buffered at least `min_frames` in the ring.
pub(crate) fn wait_buffered(sink: &AudioSink, min_frames: usize, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while sink.buffered_frames() < min_frames {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {min_frames} buffered frames (got {})",
            sink.buffered_frames()
        );
        thread::sleep(Duration::from_millis(2));
    }
}

/// Pull stereo frames from `sink` in fixed callback blocks, waiting when the
/// decoder thread needs time to decode/resample so debug builds never suffer
/// artificial harness underruns.
pub(crate) fn pull_audio_frames(
    sink: &mut AudioSink,
    target_frames: usize,
    callback_frames: usize,
    timeout: Duration,
) -> Vec<f32> {
    let mut collected = Vec::with_capacity(target_frames * 2);
    let mut block = vec![0.0f32; callback_frames * 2];
    let deadline = Instant::now() + timeout;

    while collected.len() / 2 < target_frames {
        assert!(
            Instant::now() < deadline,
            "timed out pulling {target_frames} frames (got {})",
            collected.len() / 2
        );
        let remaining_frames = target_frames - collected.len() / 2;
        let ask = remaining_frames.min(callback_frames);
        if sink.buffered_frames() < ask {
            thread::sleep(Duration::from_millis(2));
            continue;
        }
        let slice = &mut block[..ask * 2];
        let before = sink.consumed_ring_frames();
        let _ = sink.render_pcm(slice);
        let after = sink.consumed_ring_frames();
        if after > before {
            let produced = usize::try_from(after - before).unwrap().min(ask);
            collected.extend_from_slice(&slice[..produced * 2]);
        } else {
            thread::sleep(Duration::from_millis(2));
        }
    }
    collected
}
