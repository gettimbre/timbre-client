//! Tier-1 native Timbre `/api/v1` [`timbre_client_kernel::Backend`] implementation.

pub mod client;
mod endpoints;
mod endpoints_activity;
mod endpoints_diagnostics;
mod endpoints_media;
mod endpoints_provider_catalog;
mod endpoints_provider_setup;
mod endpoints_providers;
mod endpoints_updates;
mod events;
mod wire;

pub use client::{
    DEFAULT_CLIENT_LABEL, MAX_MEDIA_TRANSFER_BYTES, MEDIA_TRANSFER_TIMEOUT, TimbreApiBackend,
    TimbreApiConfig,
};
pub use endpoints_media::OpenedTimedStream;
pub use events::{failures, log_events};
