//! Optional provider metadata carried by remote items and mirrored entities.

/// Loudness analysis reported by a provider.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Loudness {
    /// ReplayGain track gain in decibels.
    pub replay_gain_db: Option<f64>,
    /// Track peak amplitude ratio.
    pub peak: Option<f64>,
    /// Integrated loudness in LUFS.
    pub lufs: Option<f64>,
}

/// Preview restriction for the active provider account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewInfo {
    /// Only a truncated preview is streamable; `duration_ms` is then the preview length.
    pub is_preview: bool,
    /// Real track length when the playable audio is a preview.
    pub full_duration_ms: Option<u64>,
}

/// One audio format a provider can serve for an item.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioFormat {
    /// Codec identifier (`"flac"`, `"aac"`, `"opus"`, `"mp3"`, ...).
    pub codec: String,
    /// Bitrate in kbps when known.
    pub bitrate_kbps: Option<u32>,
    /// Sample rate in Hz when known.
    pub sample_rate_hz: Option<u32>,
    /// Bits per sample when known.
    pub bit_depth: Option<u8>,
    /// Lossless flag when known.
    pub lossless: Option<bool>,
}

impl AudioFormat {
    fn quality_key(&self) -> (bool, u8, u32, u32) {
        (
            self.lossless.unwrap_or(false),
            self.bit_depth.unwrap_or(0),
            self.sample_rate_hz.unwrap_or(0),
            self.bitrate_kbps.unwrap_or(0),
        )
    }
}

/// Optional descriptive metadata shared by [`super::ProviderItem`] and
/// [`super::FederatedEntity`]; every field is absent on older servers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EntityMetadata {
    /// Release date as `YYYY`, `YYYY-MM`, or `YYYY-MM-DD`.
    pub release_date: Option<String>,
    /// Genre names.
    pub genres: Vec<String>,
    /// Free-form provider tags.
    pub tags: Vec<String>,
    /// Tempo in BPM.
    pub bpm: Option<u32>,
    /// Musical key (`"C#m"`, `"F major"`).
    pub musical_key: Option<String>,
    /// `MusicBrainz` id.
    pub mbid: Option<String>,
    /// Record label.
    pub label: Option<String>,
    /// Release UPC.
    pub upc: Option<String>,
    /// Release type (`"album"`, `"single"`, `"ep"`, `"compilation"`, ...).
    pub album_type: Option<String>,
    /// Track count of an album or playlist.
    pub track_count: Option<u32>,
    /// Public provider page URL.
    pub permalink_url: Option<String>,
    /// Description or artist biography.
    pub description: Option<String>,
    /// Provider play count.
    pub play_count: Option<u64>,
    /// Provider like count.
    pub like_count: Option<u64>,
    /// Loudness analysis.
    pub loudness: Option<Loudness>,
    /// Preview restriction for the active account.
    pub preview: Option<PreviewInfo>,
    /// Formats the provider can serve.
    pub formats: Vec<AudioFormat>,
    /// Whether the provider has lyrics for this track.
    pub has_lyrics: Option<bool>,
    /// Whether the provider has time-synced lyrics for this track.
    pub has_synced_lyrics: Option<bool>,
    /// Opaque provider-specific JSON object, kept verbatim.
    pub ext_json: Option<String>,
}

impl EntityMetadata {
    /// Highest quality format: lossless first, then bit depth, sample rate, bitrate.
    pub fn best_format(&self) -> Option<&AudioFormat> {
        self.formats.iter().max_by_key(|f| f.quality_key())
    }

    /// Whether only a truncated preview is playable for the active account.
    pub fn is_preview(&self) -> bool {
        self.preview.is_some_and(|p| p.is_preview)
    }

    /// Year prefix of [`Self::release_date`].
    pub fn release_year(&self) -> Option<u32> {
        self.release_date
            .as_deref()
            .and_then(|d| d.get(..4))
            .and_then(|y| y.parse().ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(codec: &str, kbps: u32, lossless: Option<bool>) -> AudioFormat {
        AudioFormat {
            codec: codec.to_owned(),
            bitrate_kbps: Some(kbps),
            lossless,
            ..AudioFormat::default()
        }
    }

    #[test]
    fn best_format_prefers_lossless_over_higher_lossy_bitrate() {
        let meta = EntityMetadata {
            formats: vec![
                format("mp3", 320, Some(false)),
                format("flac", 0, Some(true)),
                format("aac", 256, None),
            ],
            ..EntityMetadata::default()
        };
        assert_eq!(meta.best_format().map(|f| f.codec.as_str()), Some("flac"));
    }
}
