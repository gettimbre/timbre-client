//! `GET /api/v1/updates`: read-only, admin-only update status.

use crate::client::{TimbreApiBackend, TransferOpts};
use crate::events::invalid_response;
use crate::wire::updates::{UpdatesWire, convert_updates};
use http::Method;
use timbre_client_kernel::{Fallible, ServerUpdateStatus};

impl TimbreApiBackend {
    /// Server and plugin update status for an admin session.
    ///
    /// Returns `Ok(None)` when the server predates the route (`404`) or the
    /// session is not an admin (`403`), so callers simply hide the block.
    ///
    /// # Errors
    /// Returns a classified failure for any other non-success answer or an
    /// unreadable body.
    pub fn server_updates(&self) -> Fallible<Option<ServerUpdateStatus>> {
        let url = self.url(&["updates"])?;
        let path = url.path().to_owned();
        let resp = self.send_raw(
            Method::GET,
            url,
            Vec::new(),
            Vec::new(),
            true,
            TransferOpts::default(),
        )?;
        match resp.status {
            200 => serde_json::from_slice::<UpdatesWire>(&resp.body)
                .map(|wire| Some(convert_updates(wire)))
                .map_err(|err| invalid_response(err.to_string())),
            403 | 404 => Ok(None),
            status => Err(self.log_and_classify(&path, status, &resp.body)),
        }
    }
}
