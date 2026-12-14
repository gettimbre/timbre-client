//! Lyrics and track fixtures shared by the lyrics container tests.

use timbre_client_kernel::{AlbumId, LyricsLine, LyricsTrack, ReplayGain, Track, TrackId};

pub(crate) const LINES: u64 = 60;
pub(crate) const LINE_MS: u64 = 3_000;

pub(crate) fn lyrics(synced: bool) -> LyricsTrack {
    LyricsTrack {
        language: None,
        description: None,
        synced,
        lines: (0..LINES)
            .map(|n| LyricsLine {
                start_ms: synced.then_some(n * LINE_MS),
                text: format!("Lyric line number {n}"),
                words: Vec::new(),
            })
            .collect(),
    }
}

pub(crate) fn track() -> Option<Track> {
    Some(Track {
        id: TrackId::new("trk-lyrics").ok()?,
        title: "Track".to_owned(),
        sort_name: None,
        album_id: AlbumId::new("alb-1").ok()?,
        album: "Album".to_owned(),
        display_artist: "Artist".to_owned(),
        display_album_artist: "Artist".to_owned(),
        display_composer: String::new(),
        credits: Vec::new(),
        track_number: Some(1),
        disc_number: Some(1),
        year: Some(2024),
        genres: Vec::new(),
        musicbrainz_id: None,
        isrc: Vec::new(),
        moods: Vec::new(),
        bpm: None,
        comment: None,
        media_type: None,
        explicit_status: None,
        movements: Vec::new(),
        groupings: Vec::new(),
        works: Vec::new(),
        show_movement: None,
        replay_gain: ReplayGain::default(),
        cover_art_id: None,
        duration_ms: LINES * LINE_MS,
        size: 1,
        bitrate_kbps: None,
        sample_rate: Some(48_000),
        channels: Some(2),
        bit_depth: None,
        suffix: "flac".to_owned(),
        container: None,
        codec: None,
        validator: None,
        created_at_ms: 0,
    })
}

/// Plain lyrics the way a provider shelf delivers them: one body, stanzas of
/// four lines separated by blank lines, split by the server with `str::lines`.
pub(crate) fn shelf_lyrics() -> LyricsTrack {
    let body = (0..14)
        .map(|stanza| {
            (0..4)
                .map(|n| format!("Stanza {stanza} line {n} sung a little longer"))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    LyricsTrack {
        language: None,
        description: Some("Source: Example".to_owned()),
        synced: false,
        lines: body
            .lines()
            .map(|text| LyricsLine {
                start_ms: None,
                text: text.to_owned(),
                words: Vec::new(),
            })
            .collect(),
    }
}
