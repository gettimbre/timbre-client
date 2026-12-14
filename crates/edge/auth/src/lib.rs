//! Tier-1 interactive account-link adapters: OAuth loopback redirect capture
//! and browser-session capture over the local `DevTools` protocol.

mod browser;
mod capture;
mod loopback;
mod requests;
mod ws;

pub use browser::{CaptureError, capture_session, find_browser};
pub use capture::{
    Cookie, cookie_header, domain_matches, evaluate_cookies, is_safe_login_url,
    is_scoped_cookie_domain, match_header, parse_cookies, scoped_cookie_header,
};
pub use loopback::{CallbackError, LoopbackListener, evaluate_callback, query_for_path};
