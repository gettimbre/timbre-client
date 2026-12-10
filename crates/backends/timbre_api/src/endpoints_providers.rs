//! `/api/v1/providers` and `/api/v1/entities` endpoint helpers for [`TimbreApiBackend`].

use crate::client::{TimbreApiBackend, encode_json_body, push_page_query};
use crate::wire::federation::{
    BeginLinkRequestWire, CompleteLinkRequestWire, EntitiesBatchWire, LinkStartWire,
    ProviderItemWire, ProviderSearchWire, ProviderStatusWire, ProvidersListWire, convert_entity,
    convert_link_start, convert_provider_item, convert_provider_search, convert_provider_status,
};
use crate::wire::{PageWire, convert_page};
use http::Method;
use timbre_client_kernel::{
    EntityKind, Fallible, FederatedEntity, LinkCompletion, LinkStart, Page, PageQuery,
    ProviderItem, ProviderSearchPage, ProviderStatus,
};

impl TimbreApiBackend {
    pub(crate) fn list_providers(&self) -> Fallible<Vec<ProviderStatus>> {
        let url = self.url(&["providers"])?;
        let wire: ProvidersListWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        let mut out = Vec::with_capacity(wire.providers.len());
        for p in wire.providers {
            out.push(convert_provider_status(p)?);
        }
        Ok(out)
    }

    pub(crate) fn post_begin_provider_link(
        &self,
        provider: &str,
        method: Option<&str>,
    ) -> Fallible<LinkStart> {
        let url = self.url(&["providers", provider, "link"])?;
        let body = encode_json_body(&BeginLinkRequestWire { method })?;
        let wire: LinkStartWire = self.send_json(Method::POST, url, body, true)?;
        Ok(convert_link_start(wire))
    }

    pub(crate) fn post_complete_provider_link(
        &self,
        provider: &str,
        completion: &LinkCompletion,
    ) -> Fallible<ProviderStatus> {
        let url = self.url(&["providers", provider, "link", "complete"])?;
        let body = encode_json_body(&CompleteLinkRequestWire {
            method: &completion.method,
            secret: completion.secret.expose(),
            state: completion.state.as_deref(),
        })?;
        let wire: ProviderStatusWire = self.send_json(Method::POST, url, body, true)?;
        convert_provider_status(wire)
    }

    pub(crate) fn delete_provider_link(&self, provider: &str) -> Fallible {
        let url = self.url(&["providers", provider])?;
        self.send_empty(Method::DELETE, url, Vec::new(), true)
    }

    pub(crate) fn fetch_provider_search(
        &self,
        provider: &str,
        query: &str,
        limit: usize,
        offset: usize,
    ) -> Fallible<ProviderSearchPage> {
        let mut url = self.url(&["providers", provider, "search"])?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("q", query);
            if limit > 0 {
                pairs.append_pair("limit", &limit.to_string());
            }
            if offset > 0 {
                pairs.append_pair("offset", &offset.to_string());
            }
        }
        let wire: ProviderSearchWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_provider_search(wire)
    }

    pub(crate) fn fetch_provider_collections(
        &self,
        provider: &str,
        page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        let mut url = self.url(&["providers", provider, "collections"])?;
        push_page_query(&mut url, page);
        let wire: PageWire<ProviderItemWire> =
            self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_page(wire, convert_provider_item)
    }

    pub(crate) fn fetch_provider_collection_items(
        &self,
        provider: &str,
        collection_id: &str,
        page: &PageQuery,
    ) -> Fallible<Page<ProviderItem>> {
        let mut url = self.url(&["providers", provider, "collections", collection_id, "items"])?;
        push_page_query(&mut url, page);
        let wire: PageWire<ProviderItemWire> =
            self.send_json(Method::GET, url, Vec::new(), true)?;
        convert_page(wire, convert_provider_item)
    }

    pub(crate) fn fetch_entities_batch(
        &self,
        kind: EntityKind,
        ids: &[String],
    ) -> Fallible<Vec<FederatedEntity>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut url = self.url(&["entities"])?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("ids", &ids.join(","));
            pairs.append_pair("kind", kind.as_str());
        }
        let wire: EntitiesBatchWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        let mut out = Vec::with_capacity(wire.entities.len());
        for ent in wire.entities {
            out.push(convert_entity(ent)?);
        }
        Ok(out)
    }
}
