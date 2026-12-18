//! `GET /api/v1/diagnostics/bundle` and `POST /api/v1/diagnostics/reports`.

use crate::client::{TimbreApiBackend, TransferOpts};
use http::Method;
use timbre_client_kernel::Fallible;

impl TimbreApiBackend {
    /// Raw diagnostics bundle of the server; the caller redacts it.
    ///
    /// Returns `Ok(None)` when the server predates the route (`404`) or the
    /// session may not read it (`403`).
    ///
    /// # Errors
    /// Returns a classified failure for any other non-success answer.
    pub fn diagnostics_bundle(&self) -> Fallible<Option<String>> {
        let url = self.url(&["diagnostics", "bundle"])?;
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
            200..=299 => Ok(Some(String::from_utf8_lossy(&resp.body).into_owned())),
            403 | 404 => Ok(None),
            status => Err(self.log_and_classify(&path, status, &resp.body)),
        }
    }

    /// Deliver an already redacted JSON report. `Ok(false)` means the server
    /// has no report route.
    ///
    /// # Errors
    /// Returns a classified failure for any other non-success answer.
    pub fn submit_diagnostics_report(&self, body: String) -> Fallible<bool> {
        let url = self.url(&["diagnostics", "reports"])?;
        let path = url.path().to_owned();
        let resp = self.send_raw(
            Method::POST,
            url,
            Vec::new(),
            body.into_bytes(),
            true,
            TransferOpts::default(),
        )?;
        match resp.status {
            200..=299 => Ok(true),
            403..=405 => Ok(false),
            status => Err(self.log_and_classify(&path, status, &resp.body)),
        }
    }
}
