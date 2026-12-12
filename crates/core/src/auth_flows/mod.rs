//! Pure provider setup wizard logic shared by every UI shell.

mod device;
mod links;
mod plan;

pub use device::{DevicePollEnd, run_device_poll};
pub use links::{TextSpan, is_safe_link, link_label, split_links};
pub use plan::{
    DEFAULT_LOOPBACK_PORT, DEFAULT_REDIRECT_PATH, RedirectPlan, SetupBadge, build_update,
    clean_pasted_secret, configure_first, first_help_url, group_fields, initial_draft,
    parse_loopback, primary_hint, redirect_plan, sign_in_label,
};
