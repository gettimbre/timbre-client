//! JSON codecs for hydrated `Artist` and `Album` records plus shared metadata helpers.

use super::{from_json, to_json};
use crate::events::corrupt_err;
use serde::{Deserialize, Serialize};
use timbre_client_kernel::{
    Album, AlbumId, ArtId, Artist, ArtistId, CompilationKind, Credit, DiscTitle, ExplicitStatus,
    Fallible, ItemDate,
};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct CreditDoc {
    artist_id: String,
    artist_name: String,
    role: String,
    sub_role: Option<String>,
    join_phrase: String,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
struct ItemDateDoc {
    year: u32,
    month: Option<u8>,
    day: Option<u8>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct DiscTitleDoc {
    disc: u32,
    title: String,
    cover_art_id: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct ArtistDoc {
    id: String,
    name: String,
    sort_name: Option<String>,
    order_name: String,
    musicbrainz_id: Option<String>,
    roles: Vec<String>,
    album_count: u64,
    cover_art_id: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct AlbumDoc {
    id: String,
    name: String,
    sort_name: Option<String>,
    order_name: String,
    display_artist: String,
    credits: Vec<CreditDoc>,
    musicbrainz_id: Option<String>,
    release_group_id: Option<String>,
    version: Option<String>,
    release_types: Vec<String>,
    compilation: Option<String>,
    year: Option<u32>,
    original_release_date: Option<ItemDateDoc>,
    release_date: Option<ItemDateDoc>,
    disc_titles: Vec<DiscTitleDoc>,
    record_labels: Vec<String>,
    moods: Vec<String>,
    genres: Vec<String>,
    explicit_status: Option<String>,
    cover_art_id: Option<String>,
    song_count: u64,
    duration_ms: u64,
    created_at_ms: u64,
}

pub(crate) fn encode_artist(artist: &Artist) -> Fallible<String> {
    to_json(&ArtistDoc {
        id: artist.id.as_str().to_owned(),
        name: artist.name.clone(),
        sort_name: artist.sort_name.clone(),
        order_name: artist.order_name.clone(),
        musicbrainz_id: artist.musicbrainz_id.clone(),
        roles: artist.roles.clone(),
        album_count: artist.album_count,
        cover_art_id: artist.cover_art_id.as_ref().map(|a| a.as_str().to_owned()),
    })
}

pub(crate) fn decode_artist(raw: &str) -> Fallible<Artist> {
    let doc: ArtistDoc = from_json(raw)?;
    Ok(Artist {
        id: ArtistId::new(doc.id).map_err(|_| corrupt_err("invalid artist id"))?,
        name: doc.name,
        sort_name: doc.sort_name,
        order_name: doc.order_name,
        musicbrainz_id: doc.musicbrainz_id,
        roles: doc.roles,
        album_count: doc.album_count,
        cover_art_id: parse_opt_art(doc.cover_art_id)?,
    })
}

pub(crate) fn encode_album(album: &Album) -> Fallible<String> {
    to_json(&AlbumDoc {
        id: album.id.as_str().to_owned(),
        name: album.name.clone(),
        sort_name: album.sort_name.clone(),
        order_name: album.order_name.clone(),
        display_artist: album.display_artist.clone(),
        credits: encode_credits(&album.credits),
        musicbrainz_id: album.musicbrainz_id.clone(),
        release_group_id: album.release_group_id.clone(),
        version: album.version.clone(),
        release_types: album.release_types.clone(),
        compilation: album.compilation.map(encode_compilation),
        year: album.year,
        original_release_date: album.original_release_date.map(encode_date),
        release_date: album.release_date.map(encode_date),
        disc_titles: album
            .disc_titles
            .iter()
            .map(|d| DiscTitleDoc {
                disc: d.disc,
                title: d.title.clone(),
                cover_art_id: d.cover_art_id.as_ref().map(|a| a.as_str().to_owned()),
            })
            .collect(),
        record_labels: album.record_labels.clone(),
        moods: album.moods.clone(),
        genres: album.genres.clone(),
        explicit_status: album.explicit_status.map(encode_explicit),
        cover_art_id: album.cover_art_id.as_ref().map(|a| a.as_str().to_owned()),
        song_count: album.song_count,
        duration_ms: album.duration_ms,
        created_at_ms: album.created_at_ms,
    })
}

pub(crate) fn decode_album(raw: &str) -> Fallible<Album> {
    let doc: AlbumDoc = from_json(raw)?;
    let mut disc_titles = Vec::with_capacity(doc.disc_titles.len());
    for d in doc.disc_titles {
        disc_titles.push(DiscTitle {
            disc: d.disc,
            title: d.title,
            cover_art_id: parse_opt_art(d.cover_art_id)?,
        });
    }
    Ok(Album {
        id: AlbumId::new(doc.id).map_err(|_| corrupt_err("invalid album id"))?,
        name: doc.name,
        sort_name: doc.sort_name,
        order_name: doc.order_name,
        display_artist: doc.display_artist,
        credits: decode_credits(doc.credits)?,
        musicbrainz_id: doc.musicbrainz_id,
        release_group_id: doc.release_group_id,
        version: doc.version,
        release_types: doc.release_types,
        compilation: doc.compilation.as_deref().and_then(decode_compilation),
        year: doc.year,
        original_release_date: doc.original_release_date.map(decode_date),
        release_date: doc.release_date.map(decode_date),
        disc_titles,
        record_labels: doc.record_labels,
        moods: doc.moods,
        genres: doc.genres,
        explicit_status: doc.explicit_status.as_deref().and_then(decode_explicit),
        cover_art_id: parse_opt_art(doc.cover_art_id)?,
        song_count: doc.song_count,
        duration_ms: doc.duration_ms,
        created_at_ms: doc.created_at_ms,
    })
}

pub(super) fn encode_credits(credits: &[Credit]) -> Vec<CreditDoc> {
    credits
        .iter()
        .map(|c| CreditDoc {
            artist_id: c.artist_id.as_str().to_owned(),
            artist_name: c.artist_name.clone(),
            role: c.role.clone(),
            sub_role: c.sub_role.clone(),
            join_phrase: c.join_phrase.clone(),
        })
        .collect()
}

pub(super) fn decode_credits(docs: Vec<CreditDoc>) -> Fallible<Vec<Credit>> {
    let mut out = Vec::with_capacity(docs.len());
    for c in docs {
        out.push(Credit {
            artist_id: ArtistId::new(c.artist_id)
                .map_err(|_| corrupt_err("invalid credit artist id"))?,
            artist_name: c.artist_name,
            role: c.role,
            sub_role: c.sub_role,
            join_phrase: c.join_phrase,
        });
    }
    Ok(out)
}

pub(super) fn parse_opt_art(raw: Option<String>) -> Fallible<Option<ArtId>> {
    match raw {
        Some(id) => ArtId::new(id)
            .map(Some)
            .map_err(|_| corrupt_err("invalid art id")),
        None => Ok(None),
    }
}

fn encode_date(date: ItemDate) -> ItemDateDoc {
    ItemDateDoc {
        year: date.year,
        month: date.month,
        day: date.day,
    }
}

fn decode_date(doc: ItemDateDoc) -> ItemDate {
    ItemDate {
        year: doc.year,
        month: doc.month,
        day: doc.day,
    }
}

fn encode_compilation(kind: CompilationKind) -> String {
    match kind {
        CompilationKind::Tag => "tag".to_owned(),
        CompilationKind::Derived => "derived".to_owned(),
    }
}

fn decode_compilation(raw: &str) -> Option<CompilationKind> {
    match raw {
        "tag" => Some(CompilationKind::Tag),
        "derived" => Some(CompilationKind::Derived),
        _ => None,
    }
}

pub(super) fn encode_explicit(status: ExplicitStatus) -> String {
    match status {
        ExplicitStatus::None => "none".to_owned(),
        ExplicitStatus::Explicit => "explicit".to_owned(),
        ExplicitStatus::Clean => "clean".to_owned(),
    }
}

pub(super) fn decode_explicit(raw: &str) -> Option<ExplicitStatus> {
    match raw {
        "none" => Some(ExplicitStatus::None),
        "explicit" => Some(ExplicitStatus::Explicit),
        "clean" => Some(ExplicitStatus::Clean),
        _ => None,
    }
}
