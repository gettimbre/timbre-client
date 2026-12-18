//! Sort orders of the merged Tracks list.

use crate::app::state::unified::CatalogRow;
use std::sync::Arc;
use timbre_client_kernel::{Track, catalog_sort_key};

/// Album, disc and track number, so an artist's tracks stay in album order.
fn album_place(row: &CatalogRow<Track>) -> ((u8, String), u32, u32) {
    let (album, disc, number) = match row {
        CatalogRow::Local(t) => (t.album.as_str(), t.disc_number, t.track_number),
        CatalogRow::Remote(i) => (
            i.album_name.as_deref().unwrap_or_default(),
            i.disc_number,
            i.track_number,
        ),
    };
    (
        catalog_sort_key(album),
        disc.unwrap_or(1),
        number.unwrap_or(0),
    )
}

/// Local rows come first in `rows`, so `local_recent` applies to them as is;
/// provider rows follow in upstream order.
fn recent_order(rows: &[CatalogRow<Track>], local_recent: &[u32], base: &[u32]) -> Vec<u32> {
    let local = rows
        .iter()
        .take_while(|r| matches!(r, CatalogRow::Local(_)))
        .count();
    if local_recent.len() != local {
        return base.to_vec();
    }
    local_recent
        .iter()
        .chain(base.iter().skip(local))
        .copied()
        .collect()
}

pub(crate) fn build_unified_track_orders(
    rows: &[CatalogRow<Track>],
    local_recent: &[u32],
) -> [Arc<[u32]>; 3] {
    let base: Vec<u32> = (0..rows.len())
        .filter_map(|i| u32::try_from(i).ok())
        .collect();
    let mut by_title = base.clone();
    by_title.sort_by_cached_key(|&idx| {
        usize::try_from(idx)
            .ok()
            .and_then(|i| rows.get(i))
            .map(|r| {
                (
                    catalog_sort_key(r.title()),
                    catalog_sort_key(r.artist_name()),
                )
            })
    });
    let recent = recent_order(rows, local_recent, &base);
    let mut by_artist = base;
    by_artist.sort_by_cached_key(|&idx| {
        usize::try_from(idx)
            .ok()
            .and_then(|i| rows.get(i))
            .map(|r| {
                let artist = r.artist_name();
                (
                    artist.trim().is_empty(),
                    catalog_sort_key(artist),
                    album_place(r),
                    catalog_sort_key(r.title()),
                )
            })
    });
    [Arc::from(recent), Arc::from(by_title), Arc::from(by_artist)]
}
