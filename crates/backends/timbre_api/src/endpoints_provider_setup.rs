//! Provider setup wizard endpoints (`/config`, `/enabled`, `/auth/*`) for
//! [`TimbreApiBackend`].

use crate::client::{TimbreApiBackend, TransferOpts, encode_json_body};
use crate::events::invalid_response;
use crate::wire::federation::{CompleteLinkRequestWire, LinkStartWire, ProviderStatusWire};
use crate::wire::federation::{convert_link_start, convert_provider_status};
use crate::wire::provider_setup::{
    EnabledRequestWire, ProviderConfigWire, PutConfigRequestWire, StartAuthRequestWire,
    convert_config, parse_pending,
};
use http::Method;
use serde_json::{Map, Value};
use timbre_client_kernel::{
    ConfigUpdate, Fallible, LinkCompletion, LinkPoll, LinkStart, ProviderConfig, ProviderSetupPort,
};

const ERROR_CODE_HEADER: &str = "x-timbre-error-code";

impl ProviderSetupPort for TimbreApiBackend {
    fn provider_config(&self, provider: &str) -> Fallible<ProviderConfig> {
        let url = self.url(&["providers", provider, "config"])?;
        let wire: ProviderConfigWire = self.send_json(Method::GET, url, Vec::new(), true)?;
        Ok(convert_config(wire))
    }

    fn put_provider_config(
        &self,
        provider: &str,
        update: &ConfigUpdate,
    ) -> Fallible<ProviderConfig> {
        let url = self.url(&["providers", provider, "config"])?;
        let mut values = Map::new();
        for (key, value) in &update.values {
            let v = value
                .as_ref()
                .map_or(Value::Null, |s| Value::String(s.expose().clone()));
            values.insert(key.clone(), v);
        }
        let body = encode_json_body(&PutConfigRequestWire { values })?;
        let wire: ProviderConfigWire = self.send_json(Method::PUT, url, body, true)?;
        Ok(convert_config(wire))
    }

    fn delete_provider_config_key(&self, provider: &str, key: &str) -> Fallible<ProviderConfig> {
        let url = self.url(&["providers", provider, "config", key])?;
        let wire: ProviderConfigWire = self.send_json(Method::DELETE, url, Vec::new(), true)?;
        Ok(convert_config(wire))
    }

    fn set_provider_enabled(&self, provider: &str, enabled: bool) -> Fallible<ProviderConfig> {
        let url = self.url(&["providers", provider, "enabled"])?;
        let body = encode_json_body(&EnabledRequestWire { enabled })?;
        let wire: ProviderConfigWire = self.send_json(Method::POST, url, body, true)?;
        Ok(convert_config(wire))
    }

    fn start_provider_auth(
        &self,
        provider: &str,
        method: Option<&str>,
        redirect_uri: Option<&str>,
    ) -> Fallible<LinkStart> {
        let url = self.url(&["providers", provider, "auth", "start"])?;
        let body = encode_json_body(&StartAuthRequestWire {
            method,
            redirect_uri,
        })?;
        let wire: LinkStartWire = self.send_json(Method::POST, url, body, true)?;
        Ok(convert_link_start(wire))
    }

    fn poll_provider_auth(
        &self,
        provider: &str,
        completion: &LinkCompletion,
    ) -> Fallible<LinkPoll> {
        let url = self.url(&["providers", provider, "auth", "complete"])?;
        let path = url.path().to_owned();
        let body = encode_json_body(&CompleteLinkRequestWire {
            method: &completion.method,
            secret: completion.secret.expose(),
            state: completion.state.as_deref(),
        })?;
        let resp = self.send_raw(
            Method::POST,
            url,
            Vec::new(),
            body,
            true,
            TransferOpts::default(),
        )?;
        if (200..300).contains(&resp.status) {
            let wire: ProviderStatusWire = serde_json::from_slice(&resp.body)
                .map_err(|err| invalid_response(err.to_string()))?;
            return Ok(LinkPoll::Linked(Box::new(convert_provider_status(wire)?)));
        }
        if resp.status == 409
            && let Some((slow_down, retry_after_secs)) = parse_pending(
                resp.header(ERROR_CODE_HEADER),
                resp.header("retry-after"),
                &resp.body,
            )
        {
            return Ok(LinkPoll::Pending {
                retry_after_secs,
                slow_down,
            });
        }
        Err(self.log_and_classify(&path, resp.status, &resp.body))
    }
}
