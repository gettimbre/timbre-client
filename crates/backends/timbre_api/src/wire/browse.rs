//! Wire DTOs for lyrics, genres, search, and folder-tree endpoints.

use super::catalog::{
    AlbumWire, ArtistWire, TrackWire, convert_album, convert_artist, convert_track,
};
use super::{PageWire, convert_page};
use crate::events::invalid_response;
use serde::Deserialize;
use timbre_client_kernel::{
    Fallible, Folder, FolderEntry, FolderId, Genre, LibraryRoot, LyricsLine, LyricsTrack,
    SearchResults, TrackId, WordCue,
};

#[derive(Deserialize)]
pub(crate) struct WordCueWire {
    pub(crate) start_ms: u64,
    pub(crate) text: String,
}

#[derive(Deserialize)]
pub(crate) struct LyricLineWire {
    pub(crate) start_ms: Option<u64>,
    pub(crate) text: String,
    #[serde(default)]
    pub(crate) words: Vec<WordCueWire>,
}

#[derive(Deserialize)]
pub(crate) struct LyricsWire {
    pub(crate) language: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) synced: bool,
    pub(crate) lines: Vec<LyricLineWire>,
}

#[derive(Deserialize)]
pub(crate) struct LyricsListWire {
    pub(crate) lyrics: Vec<LyricsWire>,
}

#[derive(Deserialize)]
pub(crate) struct GenreWire {
    pub(crate) name: String,
    pub(crate) album_count: u64,
    pub(crate) track_count: u64,
}

#[derive(Deserialize)]
pub(crate) struct SearchWire {
    pub(crate) artists: PageWire<ArtistWire>,
    pub(crate) albums: PageWire<AlbumWire>,
    pub(crate) tracks: PageWire<TrackWire>,
}

#[derive(Deserialize)]
pub(crate) struct LibraryRootWire {
    pub(crate) id: String,
    pub(crate) folder_id: String,
    pub(crate) name: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum FolderEntryWire {
    Folder {
        id: String,
        name: String,
    },
    Audio {
        name: String,
        track_id: String,
    },
    Image {
        name: String,
    },
    Lyrics {
        name: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize)]
pub(crate) struct FolderWire {
    pub(crate) id: String,
    pub(crate) root_id: String,
    pub(crate) parent_id: Option<String>,
    pub(crate) name: String,
    pub(crate) relative_path: String,
    pub(crate) version: u64,
    pub(crate) children: PageWire<FolderEntryWire>,
}

pub(crate) fn convert_lyrics(wire: LyricsListWire) -> Vec<LyricsTrack> {
    wire.lyrics
        .into_iter()
        .map(|track| LyricsTrack {
            language: track.language,
            description: track.description,
            synced: track.synced,
            lines: track
                .lines
                .into_iter()
                .map(|line| LyricsLine {
                    start_ms: line.start_ms,
                    text: line.text,
                    words: line
                        .words
                        .into_iter()
                        .map(|word| WordCue {
                            start_ms: word.start_ms,
                            text: word.text,
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect()
}

pub(crate) fn convert_genre(wire: GenreWire) -> Genre {
    Genre {
        name: wire.name,
        album_count: wire.album_count,
        track_count: wire.track_count,
    }
}

pub(crate) fn convert_search(wire: SearchWire) -> Fallible<SearchResults> {
    Ok(SearchResults {
        artists: convert_page(wire.artists, convert_artist)?,
        albums: convert_page(wire.albums, convert_album)?,
        tracks: convert_page(wire.tracks, convert_track)?,
    })
}

pub(crate) fn convert_root(wire: LibraryRootWire) -> Fallible<LibraryRoot> {
    Ok(LibraryRoot {
        id: wire.id,
        folder_id: FolderId::new(wire.folder_id)
            .map_err(|_| invalid_response("invalid root folder_id"))?,
        name: wire.name,
    })
}

pub(crate) fn convert_folder(wire: FolderWire) -> Fallible<Folder> {
    let parent_id = wire
        .parent_id
        .map(|id| FolderId::new(id).map_err(|_| invalid_response("invalid parent folder_id")))
        .transpose()?;
    let mut items = Vec::with_capacity(wire.children.items.len());
    for entry in wire.children.items {
        if let Some(converted) = convert_folder_entry(entry)? {
            items.push(converted);
        }
    }
    Ok(Folder {
        id: FolderId::new(wire.id).map_err(|_| invalid_response("invalid folder id"))?,
        root_id: wire.root_id,
        parent_id,
        name: wire.name,
        relative_path: wire.relative_path,
        version: wire.version,
        children: timbre_client_kernel::Page {
            items,
            offset: wire.children.offset,
            limit: wire.children.limit,
            has_more: wire.children.has_more,
            next_cursor: wire.children.next_cursor,
        },
    })
}

fn convert_folder_entry(wire: FolderEntryWire) -> Fallible<Option<FolderEntry>> {
    match wire {
        FolderEntryWire::Folder { id, name } => Ok(Some(FolderEntry::Folder {
            id: FolderId::new(id).map_err(|_| invalid_response("invalid child folder id"))?,
            name,
        })),
        FolderEntryWire::Audio { name, track_id } => Ok(Some(FolderEntry::Audio {
            name,
            track_id: TrackId::new(track_id)
                .map_err(|_| invalid_response("invalid folder audio track_id"))?,
        })),
        FolderEntryWire::Image { name } => Ok(Some(FolderEntry::Image { name })),
        FolderEntryWire::Lyrics { name } => Ok(Some(FolderEntry::Lyrics { name })),
        FolderEntryWire::Unknown => Ok(None),
    }
}
