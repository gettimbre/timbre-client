//! Device-code auto polling: wait the advised interval, poll, stop on a linked
//! account, any refusal, the code expiry, or cancel.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use timbre_client_kernel::{ClientFailure, Fallible, LinkPoll, ProviderStatus};

/// Why a device poll loop ended without a linked account.
#[derive(Debug)]
pub enum DevicePollEnd {
    /// The caller set the cancel flag.
    Cancelled,
    /// The user code expired.
    Expired,
    /// The server refused with something other than a wait.
    Failed(Box<ClientFailure>),
}

/// Poll `poll` until it links, sleeping through `sleep` in slices of at most
/// 200 ms so `cancel` stays responsive. The first poll waits `first_wait`.
///
/// # Errors
/// Returns [`DevicePollEnd`] for cancel, expiry, or a server refusal.
pub fn run_device_poll(
    mut poll: impl FnMut() -> Fallible<LinkPoll>,
    mut sleep: impl FnMut(Duration),
    cancel: &AtomicBool,
    first_wait: Duration,
    expires_at: Instant,
) -> Result<ProviderStatus, DevicePollEnd> {
    let mut wait = first_wait;
    loop {
        let until = Instant::now() + wait;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(DevicePollEnd::Cancelled);
            }
            let now = Instant::now();
            if now >= expires_at {
                return Err(DevicePollEnd::Expired);
            }
            if now >= until {
                break;
            }
            sleep(
                until
                    .saturating_duration_since(now)
                    .min(Duration::from_millis(200)),
            );
        }
        match poll() {
            Ok(LinkPoll::Linked(status)) => return Ok(*status),
            Ok(LinkPoll::Pending {
                retry_after_secs, ..
            }) => wait = Duration::from_secs(retry_after_secs.clamp(1, 120)),
            Err(err) => return Err(DevicePollEnd::Failed(err)),
        }
    }
}
