//! Provider setup wizard port: operator config, enable switch, and link
//! start/poll with loopback redirects. Every method defaults to "unsupported".

use crate::failure::{ClientFailure, Fallible, RecoveryKind, codes};
use crate::model_federation::{ConfigUpdate, LinkCompletion, LinkPoll, LinkStart, ProviderConfig};

/// Setup routes (`/api/v1/providers/{id}/config|enabled|auth/*`).
pub trait ProviderSetupPort {
    /// Read the setup view (`GET .../config`, `providers.manage`).
    ///
    /// # Errors
    /// Returns a classified failure (`providers.forbidden` for non-managers).
    fn provider_config(&self, _provider: &str) -> Fallible<ProviderConfig> {
        Err(unsupported())
    }

    /// Store config values and restart only this plugin (`PUT .../config`).
    ///
    /// # Errors
    /// Returns a classified failure when validation or the vault rejects it.
    fn put_provider_config(
        &self,
        _provider: &str,
        _update: &ConfigUpdate,
    ) -> Fallible<ProviderConfig> {
        Err(unsupported())
    }

    /// Remove one stored value (`DELETE .../config/{KEY}`).
    ///
    /// # Errors
    /// Returns a classified failure when the key cannot be removed.
    fn delete_provider_config_key(&self, _provider: &str, _key: &str) -> Fallible<ProviderConfig> {
        Err(unsupported())
    }

    /// Switch the plugin on or off (`POST .../enabled`).
    ///
    /// # Errors
    /// Returns a classified failure when the switch is refused.
    fn set_provider_enabled(&self, _provider: &str, _enabled: bool) -> Fallible<ProviderConfig> {
        Err(unsupported())
    }

    /// Start a link flow with an optional loopback `redirect_uri` (`POST .../auth/start`).
    ///
    /// # Errors
    /// Returns a classified failure when the flow cannot start.
    fn start_provider_auth(
        &self,
        _provider: &str,
        _method: Option<&str>,
        _redirect_uri: Option<&str>,
    ) -> Fallible<LinkStart> {
        Err(unsupported())
    }

    /// Complete or poll a link flow (`POST .../auth/complete`); a device flow
    /// still waiting for the user yields [`LinkPoll::Pending`].
    ///
    /// # Errors
    /// Returns a classified failure for every other refusal.
    fn poll_provider_auth(
        &self,
        _provider: &str,
        _completion: &LinkCompletion,
    ) -> Fallible<LinkPoll> {
        Err(unsupported())
    }
}

fn unsupported() -> Box<ClientFailure> {
    Box::new(ClientFailure::new(
        codes::PORT_UNAVAILABLE,
        RecoveryKind::Internal,
        "Provider setup is not supported by this backend.",
    ))
}
