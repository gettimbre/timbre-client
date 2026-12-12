//! Wire DTOs and domain conversions for `/api/v1/providers`, `/api/v1/entities`,
//! and the `entities` delta sync domain.

use crate::events::invalid_response;
use crate::wire::federation_meta::EntityMetaWire;
use serde::{Deserialize, Serialize};
use timbre_client_kernel::{
    Delivery, EntityAlias, EntityKind, EntitySourceLink, EntitySyncPage, EntityTombstone, Fallible,
    FederatedEntity, LinkStart, ProviderArtist, ProviderAuthKind, ProviderHealth, ProviderItem,
    ProviderSearchPage, ProviderStatus, SyncCursor, Unavailability,
};

#[derive(Deserialize)]
pub(crate) struct ProvidersListWire {
    pub(crate) providers: Vec<ProviderStatusWire>,
}

#[derive(Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the independent boolean fields of the provider status JSON"
)]
pub(crate) struct ProviderStatusWire {
    pub(crate) id: String,
    pub(crate) display_name: String,
    pub(crate) version: String,
    pub(crate) auth_kind: String,
    #[serde(default)]
    pub(crate) deliveries: Vec<String>,
    #[serde(default)]
    pub(crate) supports_search: bool,
    #[serde(default)]
    pub(crate) supports_collections: bool,
    pub(crate) health: String,
    #[serde(default)]
    pub(crate) account_linked: bool,
    #[serde(default)]
    pub(crate) account_display: Option<String>,
    #[serde(default)]
    pub(crate) capabilities: Vec<String>,
    #[serde(default)]
    pub(crate) account_optional: bool,
    #[serde(flatten)]
    pub(crate) setup: super::provider_setup::ProviderSetupWire,
}

#[derive(Serialize)]
pub(crate) struct BeginLinkRequestWire<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) method: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum LinkStartWire {
    OauthUrl {
        url: String,
        state: String,
    },
    DeviceCode {
        verification_url: String,
        user_code: String,
        expires_in_secs: u64,
        poll_token: String,
    },
    TokenPrompt {
        instructions: String,
    },
}

#[derive(Serialize)]
pub(crate) struct CompleteLinkRequestWire<'a> {
    pub(crate) method: &'a str,
    pub(crate) secret: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) state: Option<&'a str>,
}

#[derive(Deserialize)]
pub(crate) struct ProviderArtistWire {
    pub(crate) id: String,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) role: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ProviderItemWire {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) artists: Vec<ProviderArtistWire>,
    #[serde(default)]
    pub(crate) album_ref: Option<String>,
    #[serde(default)]
    pub(crate) album_name: Option<String>,
    #[serde(default)]
    pub(crate) duration_ms: Option<u64>,
    #[serde(default)]
    pub(crate) isrc: Option<String>,
    #[serde(default)]
    pub(crate) art_id: Option<String>,
    #[serde(default)]
    pub(crate) explicit: Option<bool>,
    #[serde(default)]
    pub(crate) track_number: Option<u32>,
    #[serde(default)]
    pub(crate) disc_number: Option<u32>,
    #[serde(default)]
    pub(crate) year: Option<u32>,
    pub(crate) delivery: String,
    #[serde(default)]
    pub(crate) playable_formats: Vec<String>,
    #[serde(default)]
    pub(crate) provider_liked: Option<bool>,
    #[serde(default)]
    pub(crate) region: Option<String>,
    #[serde(flatten)]
    pub(crate) meta: EntityMetaWire,
}

#[derive(Deserialize)]
pub(crate) struct ProviderSearchWire {
    pub(crate) items: Vec<ProviderItemWire>,
    pub(crate) offset: usize,
    pub(crate) limit: usize,
    pub(crate) has_more: bool,
    #[serde(default)]
    pub(crate) next_cursor: Option<String>,
    #[serde(default)]
    pub(crate) degraded: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct EntitySourceLinkWire {
    pub(crate) source: String,
    pub(crate) native: String,
    pub(crate) delivery: String,
    pub(crate) origin: String,
    pub(crate) confidence: u8,
    #[serde(default)]
    pub(crate) quality_hint: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct EntityWire {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) artists: Vec<ProviderArtistWire>,
    #[serde(default)]
    pub(crate) album_ref: Option<String>,
    #[serde(default)]
    pub(crate) album_name: Option<String>,
    #[serde(default)]
    pub(crate) duration_ms: Option<u64>,
    #[serde(default)]
    pub(crate) isrc: Option<String>,
    #[serde(default)]
    pub(crate) art_id: Option<String>,
    #[serde(default)]
    pub(crate) explicit: Option<bool>,
    #[serde(default)]
    pub(crate) track_number: Option<u32>,
    #[serde(default)]
    pub(crate) disc_number: Option<u32>,
    #[serde(default)]
    pub(crate) year: Option<u32>,
    #[serde(default)]
    pub(crate) region: Option<String>,
    #[serde(default)]
    pub(crate) playable_formats: Vec<String>,
    #[serde(default)]
    pub(crate) provider_liked: Option<bool>,
    #[serde(default)]
    pub(crate) rev: u64,
    #[serde(default)]
    pub(crate) seq: u64,
    #[serde(default)]
    pub(crate) sources: Vec<EntitySourceLinkWire>,
    #[serde(default)]
    pub(crate) unavailable: Option<String>,
    #[serde(flatten)]
    pub(crate) meta: EntityMetaWire,
}

#[derive(Deserialize)]
pub(crate) struct EntitiesBatchWire {
    #[serde(default)]
    pub(crate) entities: Vec<EntityWire>,
}

#[derive(Deserialize)]
pub(crate) struct EntityTombstoneWire {
    pub(crate) seq: u64,
    pub(crate) id: String,
}

#[derive(Deserialize)]
pub(crate) struct EntityAliasWire {
    pub(crate) seq: u64,
    pub(crate) from_id: String,
    pub(crate) to_id: String,
}

#[derive(Deserialize)]
pub(crate) struct EntitySyncWire {
    pub(crate) latest_seq: u64,
    pub(crate) next_cursor: String,
    pub(crate) has_more: bool,
    pub(crate) reset_required: bool,
    #[serde(default)]
    pub(crate) upserts: Vec<EntityWire>,
    #[serde(default)]
    pub(crate) tombstones: Vec<EntityTombstoneWire>,
    #[serde(default)]
    pub(crate) aliases: Vec<EntityAliasWire>,
}

pub(crate) fn convert_provider_status(wire: ProviderStatusWire) -> Fallible<ProviderStatus> {
    let auth_kind = ProviderAuthKind::parse(&wire.auth_kind).ok_or_else(|| {
        invalid_response(format!("unknown provider auth_kind {}", wire.auth_kind))
    })?;
    let health = ProviderHealth::parse(&wire.health)
        .ok_or_else(|| invalid_response(format!("unknown provider health {}", wire.health)))?;
    let deliveries = wire
        .deliveries
        .iter()
        .filter_map(|raw| Delivery::parse(raw))
        .collect();
    Ok(ProviderStatus {
        id: wire.id,
        display_name: wire.display_name,
        version: wire.version,
        auth_kind,
        deliveries,
        supports_search: wire.supports_search,
        supports_collections: wire.supports_collections,
        health,
        account_linked: wire.account_linked,
        account_display: wire.account_display,
        capabilities: wire.capabilities,
        account_optional: wire.account_optional,
        setup: super::provider_setup::convert_setup(wire.setup),
    })
}

pub(crate) fn convert_link_start(wire: LinkStartWire) -> LinkStart {
    match wire {
        LinkStartWire::OauthUrl { url, state } => LinkStart::OAuthUrl { url, state },
        LinkStartWire::DeviceCode {
            verification_url,
            user_code,
            expires_in_secs,
            poll_token,
        } => LinkStart::DeviceCode {
            verification_url,
            user_code,
            expires_in_secs,
            poll_token,
        },
        LinkStartWire::TokenPrompt { instructions } => LinkStart::TokenPrompt { instructions },
    }
}

fn convert_artists(artists: Vec<ProviderArtistWire>) -> Vec<ProviderArtist> {
    artists
        .into_iter()
        .map(|a| ProviderArtist {
            id: a.id,
            name: a.name,
            role: a.role,
        })
        .collect()
}

pub(crate) fn convert_provider_item(wire: ProviderItemWire) -> Fallible<ProviderItem> {
    let kind = EntityKind::parse(&wire.kind)
        .ok_or_else(|| invalid_response(format!("unknown provider item kind {}", wire.kind)))?;
    let delivery = Delivery::parse(&wire.delivery)
        .ok_or_else(|| invalid_response(format!("unknown delivery {}", wire.delivery)))?;
    Ok(ProviderItem {
        id: wire.id,
        kind,
        title: wire.title,
        artists: convert_artists(wire.artists),
        album_ref: wire.album_ref,
        album_name: wire.album_name,
        duration_ms: wire.duration_ms,
        isrc: wire.isrc,
        art_id: wire.art_id,
        explicit: wire.explicit,
        track_number: wire.track_number,
        disc_number: wire.disc_number,
        year: wire.year,
        delivery,
        playable_formats: wire.playable_formats,
        provider_liked: wire.provider_liked,
        region: wire.region,
        meta: wire.meta.into_domain(),
    })
}

pub(crate) fn convert_provider_search(wire: ProviderSearchWire) -> Fallible<ProviderSearchPage> {
    let mut items = Vec::with_capacity(wire.items.len());
    for item in wire.items {
        items.push(convert_provider_item(item)?);
    }
    Ok(ProviderSearchPage {
        items,
        offset: wire.offset,
        limit: wire.limit,
        has_more: wire.has_more,
        next_cursor: wire.next_cursor,
        degraded: wire.degraded,
    })
}

pub(crate) fn convert_entity(wire: EntityWire) -> Fallible<FederatedEntity> {
    let kind = EntityKind::parse(&wire.kind)
        .ok_or_else(|| invalid_response(format!("unknown entity kind {}", wire.kind)))?;
    let mut sources = Vec::with_capacity(wire.sources.len());
    for link in wire.sources {
        let Some(delivery) = Delivery::parse(&link.delivery) else {
            continue;
        };
        sources.push(EntitySourceLink {
            source: link.source,
            native: link.native,
            delivery,
            origin: link.origin,
            confidence: link.confidence,
            quality_hint: link.quality_hint,
        });
    }
    Ok(FederatedEntity {
        id: wire.id,
        kind,
        title: wire.title,
        artists: convert_artists(wire.artists),
        album_ref: wire.album_ref,
        album_name: wire.album_name,
        duration_ms: wire.duration_ms,
        isrc: wire.isrc,
        art_id: wire.art_id,
        explicit: wire.explicit,
        track_number: wire.track_number,
        disc_number: wire.disc_number,
        year: wire.year,
        region: wire.region,
        playable_formats: wire.playable_formats,
        provider_liked: wire.provider_liked,
        rev: wire.rev,
        seq: wire.seq,
        sources,
        unavailable: wire.unavailable.as_deref().and_then(Unavailability::parse),
        meta: wire.meta.into_domain(),
    })
}

pub(crate) fn convert_entity_sync(wire: EntitySyncWire) -> Fallible<EntitySyncPage> {
    let next_cursor = SyncCursor::parse(&wire.next_cursor)
        .ok_or_else(|| invalid_response(format!("invalid entities cursor {}", wire.next_cursor)))?;
    let mut upserts = Vec::with_capacity(wire.upserts.len());
    for ent in wire.upserts {
        upserts.push(convert_entity(ent)?);
    }
    let tombstones = wire
        .tombstones
        .into_iter()
        .map(|t| EntityTombstone {
            seq: t.seq,
            id: t.id,
        })
        .collect();
    let aliases = wire
        .aliases
        .into_iter()
        .map(|a| EntityAlias {
            seq: a.seq,
            from_id: a.from_id,
            to_id: a.to_id,
        })
        .collect();
    Ok(EntitySyncPage {
        latest_seq: wire.latest_seq,
        next_cursor,
        has_more: wire.has_more,
        reset_required: wire.reset_required,
        upserts,
        tombstones,
        aliases,
    })
}
