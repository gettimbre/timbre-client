//! [`ProviderCatalog`] routes: typed search and collections, album, artist,
//! related, station, and provider library writes.

use crate::client::{TimbreApiBackend, TransferOpts, encode_json_body, push_page_query};
use crate::wire::federation::{
    ProviderItemWire, ProviderSearchWire, convert_provider_item, convert_provider_search,
};
use crate::wire::federation_meta::{
    AutoRadioBatchWire, AutoRadioRequestWire, ProviderAlbumWire, ProviderArtistPageWire,
    StationBatchWire, StationRequestWire, TrackIdsWire, convert_auto_radio, convert_provider_album,
    convert_provider_artist, convert_station,
};
use crate::wire::mixes::{MixFeedWire, convert_mix_feed};
use crate::wire::unified_search::{UnifiedSearchWire, convert_unified_search};
use crate::wire::{PageWire, convert_page};
use http::Method;
use timbre_client_kernel::{
    AutoRadioBatch, AutoRadioRequest, EntityKind, Fallible, MixSection, Page, PageQuery,
    ProviderAlbumPage, ProviderArtistPage, ProviderCatalog, ProviderCollectionKind, ProviderItem,
    ProviderSearchPage, StationBatch, StationRequest, UnifiedSearchResponse,
};

fn push_window(url: &mut url::Url, limit: usize, offset: usize) {
    let mut pairs = url.query_pairs_mut();
    if limit > 0 {
        pairs.append_pair("limit", &limit.to_string());
    }
    if offset > 0 {
        pairs.append_pair("offset", &offset.to_string());
    }
}

impl ProviderCatalog for TimbreApiBackend {
    fn unified_search(
        &self,
        query: &str,
        source: Option<&str>,
        limit: usize,
    ) -> Fallible<UnifiedSearchResponse> {
        let mut url = self.url(&["search", "unified"])?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("q", query);
            if let Some(src) = source.filter(|s| !s.trim().is_empty()) {
                pairs.append_pair("source", src);
            }
            if limit > 0 {
                pairs.append_pair("limit", &limit.to_string());
            }
        }
        let wire: UnifiedSearchWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_unified_search(wire)
    }

    fn provider_search_kinds(
        &self,
        provider: &str,
        query: &str,
        kinds: &[EntityKind],
        limit: usize,
        offset: usize,
    ) -> Fallible<ProviderSearchPage> {
        let mut url = self.url(&["providers", provider, "search"])?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("q", query);
            if !kinds.is_empty() {
                let joined = kinds
                    .iter()
                    .map(|k| k.as_str())
                    .collect::<Vec<_>>()
                    .join(",");
                pairs.append_pair("kind", &joined);
            }
        }
        push_window(&mut url, limit, offset);
        let wire: ProviderSearchWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_provider_search(wire)
    }

    fn provider_collections_of(
        &self,
        provider: &str,
        kind: ProviderCollectionKind,
        page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        let mut url = self.url(&["providers", provider, "collections"])?;
        url.query_pairs_mut().append_pair("kind", kind.as_str());
        push_page_query(&mut url, page);
        let wire: PageWire<ProviderItemWire> =
            self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_page(wire, convert_provider_item)
    }

    fn provider_collection_items_of(
        &self,
        provider: &str,
        collection_id: &str,
        kind: EntityKind,
        page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        let mut url = self.url(&["providers", provider, "collections", collection_id, "items"])?;
        url.query_pairs_mut().append_pair("kind", kind.as_str());
        push_page_query(&mut url, page);
        let wire: PageWire<ProviderItemWire> =
            self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_page(wire, convert_provider_item)
    }

    fn provider_album(&self, provider: &str, album_id: &str) -> Fallible<ProviderAlbumPage> {
        let url = self.url(&["providers", provider, "albums", album_id])?;
        let wire: ProviderAlbumWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_provider_album(wire)
    }

    fn provider_artist(&self, provider: &str, artist_id: &str) -> Fallible<ProviderArtistPage> {
        let url = self.url(&["providers", provider, "artists", artist_id])?;
        let wire: ProviderArtistPageWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_provider_artist(wire)
    }

    fn provider_related(
        &self,
        provider: &str,
        item_id: &str,
        page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        let mut url = self.url(&["providers", provider, "related", item_id])?;
        push_page_query(&mut url, page);
        let wire: PageWire<ProviderItemWire> =
            self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_page(wire, convert_provider_item)
    }

    fn provider_station(&self, provider: &str, request: &StationRequest) -> Fallible<StationBatch> {
        let url = self.url(&["providers", provider, "station"])?;
        let body = encode_json_body(&StationRequestWire::new(request))?;
        let wire: StationBatchWire = self.send_json(Method::POST, url, body, true)?;
        convert_station(wire)
    }

    fn mix_feed(&self) -> Fallible<Vec<MixSection>> {
        let url = self.url(&["mixes"])?;
        let wire: MixFeedWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_mix_feed(wire)
    }

    fn auto_radio(&self, request: &AutoRadioRequest) -> Fallible<AutoRadioBatch> {
        let url = self.url(&["radio", "auto"])?;
        let body = encode_json_body(&AutoRadioRequestWire::new(request))?;
        let wire: AutoRadioBatchWire = self.send_json(Method::POST, url, body, true)?;
        Ok(convert_auto_radio(wire))
    }

    fn provider_set_like(
        &self,
        provider: &str,
        item_id: &str,
        kind: EntityKind,
        liked: bool,
    ) -> Fallible {
        let mut url = self.url(&["providers", provider, "likes", item_id])?;
        url.query_pairs_mut().append_pair("kind", kind.as_str());
        let method = if liked { Method::PUT } else { Method::DELETE };
        self.send_empty(method, url, Vec::new(), true)
    }

    fn provider_playlist_tracks(
        &self,
        provider: &str,
        playlist_id: &str,
        track_ids: &[String],
        add: bool,
    ) -> Fallible {
        let url = self.url(&["providers", provider, "playlists", playlist_id, "tracks"])?;
        let body = encode_json_body(&TrackIdsWire { track_ids })?;
        if add {
            return self.send_empty(Method::POST, url, body, true);
        }
        // DELETE is not a mutation for the automatic Content-Type, but this one carries a body.
        let path = url.path().to_owned();
        let resp = self.send_raw(
            Method::DELETE,
            url,
            vec![("Content-Type".to_owned(), "application/json".to_owned())],
            body,
            true,
            TransferOpts::default(),
        )?;
        if (200..300).contains(&resp.status) {
            Ok(())
        } else {
            Err(self.log_and_classify(&path, resp.status, &resp.body))
        }
    }
}
