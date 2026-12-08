//! Wire DTOs for catalog artists, albums, tracks, and detail responses.

use super::{PageWire, convert_page};
use crate::events::invalid_response;
use serde::Deserialize;
use timbre_client_kernel::{
    Album, AlbumDetail, AlbumId, ArtId, Artist, ArtistDetail, ArtistId, CompilationKind, Credit,
    DiscTitle, ExplicitStatus, Fallible, ItemDate, Movement, ReplayGain, Track, TrackId,
};

#[derive(Deserialize)]
pub(crate) struct CreditWire {
    pub(crate) artist_id: String,
    pub(crate) artist_name: String,
    pub(crate) role: String,
    pub(crate) sub_role: Option<String>,
    pub(crate) join_phrase: String,
}

#[derive(Clone, Copy, Deserialize)]
pub(crate) struct ItemDateWire {
    pub(crate) year: u32,
    pub(crate) month: Option<u8>,
    pub(crate) day: Option<u8>,
}

#[derive(Deserialize)]
pub(crate) struct DiscTitleWire {
    pub(crate) disc: u32,
    pub(crate) title: String,
    pub(crate) cover_art_id: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct MovementWire {
    pub(crate) name: Option<String>,
    pub(crate) number: Option<u32>,
    pub(crate) total: Option<u32>,
}

#[derive(Clone, Copy, Default, Deserialize)]
pub(crate) struct ReplayGainWire {
    pub(crate) track_gain: Option<f64>,
    pub(crate) track_peak: Option<f64>,
    pub(crate) album_gain: Option<f64>,
    pub(crate) album_peak: Option<f64>,
}

#[derive(Deserialize)]
pub(crate) struct ArtistWire {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) sort_name: Option<String>,
    pub(crate) order_name: String,
    pub(crate) musicbrainz_id: Option<String>,
    pub(crate) roles: Vec<String>,
    pub(crate) album_count: u64,
    pub(crate) cover_art_id: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct AlbumWire {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) sort_name: Option<String>,
    pub(crate) order_name: String,
    pub(crate) display_artist: String,
    pub(crate) credits: Vec<CreditWire>,
    pub(crate) musicbrainz_id: Option<String>,
    pub(crate) release_group_id: Option<String>,
    pub(crate) version: Option<String>,
    pub(crate) release_types: Vec<String>,
    pub(crate) compilation: Option<String>,
    pub(crate) year: Option<u32>,
    pub(crate) original_release_date: Option<ItemDateWire>,
    pub(crate) release_date: Option<ItemDateWire>,
    pub(crate) disc_titles: Vec<DiscTitleWire>,
    pub(crate) record_labels: Vec<String>,
    pub(crate) moods: Vec<String>,
    pub(crate) genres: Vec<String>,
    pub(crate) explicit_status: Option<String>,
    pub(crate) cover_art_id: Option<String>,
    pub(crate) song_count: u64,
    pub(crate) duration_ms: u64,
    pub(crate) created_at_ms: u64,
}

#[derive(Deserialize)]
pub(crate) struct TrackWire {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) sort_name: Option<String>,
    pub(crate) album_id: String,
    pub(crate) album: String,
    pub(crate) display_artist: String,
    pub(crate) display_album_artist: String,
    pub(crate) display_composer: String,
    pub(crate) credits: Vec<CreditWire>,
    pub(crate) track_number: Option<u32>,
    pub(crate) disc_number: Option<u32>,
    pub(crate) year: Option<u32>,
    pub(crate) genres: Vec<String>,
    pub(crate) musicbrainz_id: Option<String>,
    pub(crate) isrc: Vec<String>,
    pub(crate) moods: Vec<String>,
    pub(crate) bpm: Option<u32>,
    pub(crate) comment: Option<String>,
    pub(crate) media_type: Option<String>,
    pub(crate) explicit_status: Option<String>,
    pub(crate) movements: Vec<MovementWire>,
    pub(crate) groupings: Vec<String>,
    pub(crate) works: Vec<String>,
    pub(crate) show_movement: Option<bool>,
    #[serde(default)]
    pub(crate) replay_gain: ReplayGainWire,
    pub(crate) cover_art_id: Option<String>,
    pub(crate) duration_ms: u64,
    pub(crate) size: u64,
    pub(crate) bitrate_kbps: Option<u32>,
    pub(crate) sample_rate: Option<u32>,
    pub(crate) channels: Option<u8>,
    pub(crate) bit_depth: Option<u8>,
    pub(crate) suffix: String,
    pub(crate) container: Option<String>,
    pub(crate) codec: Option<String>,
    pub(crate) validator: Option<String>,
    pub(crate) created_at_ms: u64,
}

#[derive(Deserialize)]
pub(crate) struct ArtistDetailWire {
    pub(crate) artist: ArtistWire,
    pub(crate) albums: PageWire<AlbumWire>,
}

#[derive(Deserialize)]
pub(crate) struct AlbumDetailWire {
    pub(crate) album: AlbumWire,
    pub(crate) tracks: PageWire<TrackWire>,
}

pub(crate) fn convert_artist(wire: ArtistWire) -> Fallible<Artist> {
    Ok(Artist {
        id: ArtistId::new(wire.id).map_err(|_| invalid_response("invalid artist id"))?,
        name: wire.name,
        sort_name: wire.sort_name,
        order_name: wire.order_name,
        musicbrainz_id: wire.musicbrainz_id,
        roles: wire.roles,
        album_count: wire.album_count,
        cover_art_id: opt_art(wire.cover_art_id)?,
    })
}

pub(crate) fn convert_album(wire: AlbumWire) -> Fallible<Album> {
    let mut disc_titles = Vec::with_capacity(wire.disc_titles.len());
    for d in wire.disc_titles {
        disc_titles.push(DiscTitle {
            disc: d.disc,
            title: d.title,
            cover_art_id: opt_art(d.cover_art_id)?,
        });
    }
    Ok(Album {
        id: AlbumId::new(wire.id).map_err(|_| invalid_response("invalid album id"))?,
        name: wire.name,
        sort_name: wire.sort_name,
        order_name: wire.order_name,
        display_artist: wire.display_artist,
        credits: convert_credits(wire.credits)?,
        musicbrainz_id: wire.musicbrainz_id,
        release_group_id: wire.release_group_id,
        version: wire.version,
        release_types: wire.release_types,
        compilation: wire.compilation.as_deref().and_then(parse_compilation),
        year: wire.year,
        original_release_date: wire.original_release_date.map(convert_date),
        release_date: wire.release_date.map(convert_date),
        disc_titles,
        record_labels: wire.record_labels,
        moods: wire.moods,
        genres: wire.genres,
        explicit_status: wire.explicit_status.as_deref().and_then(parse_explicit),
        cover_art_id: opt_art(wire.cover_art_id)?,
        song_count: wire.song_count,
        duration_ms: wire.duration_ms,
        created_at_ms: wire.created_at_ms,
    })
}

pub(crate) fn convert_track(wire: TrackWire) -> Fallible<Track> {
    Ok(Track {
        id: TrackId::new(wire.id).map_err(|_| invalid_response("invalid track id"))?,
        title: wire.title,
        sort_name: wire.sort_name,
        album_id: AlbumId::new(wire.album_id)
            .map_err(|_| invalid_response("invalid track album_id"))?,
        album: wire.album,
        display_artist: wire.display_artist,
        display_album_artist: wire.display_album_artist,
        display_composer: wire.display_composer,
        credits: convert_credits(wire.credits)?,
        track_number: wire.track_number,
        disc_number: wire.disc_number,
        year: wire.year,
        genres: wire.genres,
        musicbrainz_id: wire.musicbrainz_id,
        isrc: wire.isrc,
        moods: wire.moods,
        bpm: wire.bpm,
        comment: wire.comment,
        media_type: wire.media_type,
        explicit_status: wire.explicit_status.as_deref().and_then(parse_explicit),
        movements: wire
            .movements
            .into_iter()
            .map(|m| Movement {
                name: m.name,
                number: m.number,
                total: m.total,
            })
            .collect(),
        groupings: wire.groupings,
        works: wire.works,
        show_movement: wire.show_movement,
        replay_gain: ReplayGain {
            track_gain: wire.replay_gain.track_gain,
            track_peak: wire.replay_gain.track_peak,
            album_gain: wire.replay_gain.album_gain,
            album_peak: wire.replay_gain.album_peak,
        },
        cover_art_id: opt_art(wire.cover_art_id)?,
        duration_ms: wire.duration_ms,
        size: wire.size,
        bitrate_kbps: wire.bitrate_kbps,
        sample_rate: wire.sample_rate,
        channels: wire.channels,
        bit_depth: wire.bit_depth,
        suffix: wire.suffix,
        container: wire.container,
        codec: wire.codec,
        validator: wire.validator,
        created_at_ms: wire.created_at_ms,
    })
}

pub(crate) fn convert_album_detail(wire: AlbumDetailWire) -> Fallible<AlbumDetail> {
    Ok(AlbumDetail {
        album: convert_album(wire.album)?,
        tracks: convert_page(wire.tracks, convert_track)?,
    })
}

pub(crate) fn convert_artist_detail(wire: ArtistDetailWire) -> Fallible<ArtistDetail> {
    Ok(ArtistDetail {
        artist: convert_artist(wire.artist)?,
        albums: convert_page(wire.albums, convert_album)?,
    })
}

fn convert_credits(credits: Vec<CreditWire>) -> Fallible<Vec<Credit>> {
    let mut out = Vec::with_capacity(credits.len());
    for c in credits {
        out.push(Credit {
            artist_id: ArtistId::new(c.artist_id)
                .map_err(|_| invalid_response("invalid credit artist_id"))?,
            artist_name: c.artist_name,
            role: c.role,
            sub_role: c.sub_role,
            join_phrase: c.join_phrase,
        });
    }
    Ok(out)
}

fn opt_art(raw: Option<String>) -> Fallible<Option<ArtId>> {
    raw.map(|id| ArtId::new(id).map_err(|_| invalid_response("invalid cover_art_id")))
        .transpose()
}

const fn convert_date(wire: ItemDateWire) -> ItemDate {
    ItemDate {
        year: wire.year,
        month: wire.month,
        day: wire.day,
    }
}

fn parse_compilation(raw: &str) -> Option<CompilationKind> {
    match raw {
        "tag" => Some(CompilationKind::Tag),
        "derived" => Some(CompilationKind::Derived),
        _ => None,
    }
}

fn parse_explicit(raw: &str) -> Option<ExplicitStatus> {
    match raw {
        "none" => Some(ExplicitStatus::None),
        "explicit" => Some(ExplicitStatus::Explicit),
        "clean" => Some(ExplicitStatus::Clean),
        _ => None,
    }
}
