//! Opus packet decoder for mono, stereo, and multistream heads, with the
//! output gain of the header applied.

use opus_pure::{MAX_PACKET_SAMPLES, OpusDecoder, OpusMSDecoder};
use timbre_client_kernel::Fallible;

use crate::events::failures;
use crate::ogg_opus::{ParsedOpusHead, opus_output_gain_linear};

const OPUS_RATE_I32: i32 = 48_000;

pub(crate) enum CoreDecoder {
    Standard { dec: Box<OpusDecoder>, gain: f32 },
    Multistream { dec: OpusMSDecoder, gain: f32 },
}

impl CoreDecoder {
    pub(crate) fn from_head(head: ParsedOpusHead) -> Fallible<Self> {
        let gain = opus_output_gain_linear(head.output_gain_q8);
        if head.mapping_family == 0 {
            let dec = OpusDecoder::new(OPUS_RATE_I32, usize::from(head.channels))
                .map_err(|e| failures::decode_failed(format!("opus decoder init: {e}")))?;
            Ok(Self::Standard {
                dec: Box::new(dec),
                gain,
            })
        } else {
            let dec = OpusMSDecoder::new(
                OPUS_RATE_I32,
                usize::from(head.channels),
                head.mapping_family,
            )
            .map_err(|e| failures::decode_failed(format!("opus ms decoder init: {e}")))?;
            Ok(Self::Multistream { dec, gain })
        }
    }

    pub(crate) fn decode(
        &mut self,
        packet: &[u8],
        channels: usize,
        out: &mut [f32],
    ) -> Result<usize, opus_pure::Error> {
        let (n, gain) = match self {
            Self::Standard { dec, gain } => (dec.decode(packet, MAX_PACKET_SAMPLES, out)?, *gain),
            Self::Multistream { dec, gain } => {
                (dec.decode(packet, MAX_PACKET_SAMPLES, out)?, *gain)
            }
        };
        if (gain - 1.0).abs() > f32::EPSILON
            && let Some(slice) = out.get_mut(..n * channels)
        {
            for sample in slice {
                *sample *= gain;
            }
        }
        Ok(n)
    }
}
