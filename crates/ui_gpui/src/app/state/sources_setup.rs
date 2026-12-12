//! Headless state of the Sources setup wizard: the open Configure section,
//! save/toggle progress, and the running interactive sign-in flow.

use crate::app::motion::MotionSlot;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// Which interactive sign-in is running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthFlowKind {
    /// Asking the server to start the flow.
    Starting,
    /// Browser opened; waiting for the loopback redirect.
    Loopback {
        /// Authorization URL, for reopening.
        url: String,
    },
    /// Device code shown; polling in the background.
    Device {
        /// Verification page.
        verification_url: String,
        /// Code the user types.
        user_code: String,
        /// Code expiry.
        expires_at: Instant,
    },
    /// Client-owned login window open; capturing in the background.
    Window {
        /// Login page.
        login_url: String,
        /// Provider guidance.
        instructions: String,
    },
    /// Login in the system browser, then paste.
    BrowserPaste {
        /// Login page.
        login_url: String,
        /// Provider guidance.
        instructions: String,
    },
    /// Paste a token.
    Paste {
        /// Provider guidance.
        instructions: String,
        /// Where to get the value, from the provider's first config `help_url`.
        help_url: Option<String>,
        /// Wire method sent with the pasted value.
        method: String,
    },
}

impl AuthFlowKind {
    /// Whether this step mounts the paste input.
    pub const fn needs_input(&self) -> bool {
        matches!(self, Self::BrowserPaste { .. } | Self::Paste { .. })
    }
}

/// A running sign-in flow; the cancel flag stops its background worker.
#[derive(Clone, Debug)]
pub struct AuthFlow {
    /// Provider id.
    pub provider_id: String,
    /// Provider display name.
    pub display_name: String,
    /// Current step.
    pub kind: AuthFlowKind,
    /// Shared with the background worker.
    pub cancel: Arc<AtomicBool>,
    /// Flow start, for the waiting indicator.
    pub started_at: Instant,
    /// Inline error.
    pub error: Option<String>,
    /// A paste submit is in flight.
    pub submitting: bool,
    /// Until when the copy button shows "Copied".
    pub copied_until: Option<Instant>,
}

impl AuthFlow {
    /// Start a flow with a fresh cancel flag.
    pub fn new(provider_id: String, display_name: String, kind: AuthFlowKind) -> Self {
        Self {
            provider_id,
            display_name,
            kind,
            cancel: Arc::new(AtomicBool::new(false)),
            started_at: Instant::now(),
            error: None,
            submitting: false,
            copied_until: None,
        }
    }

    /// Stop the background worker.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Setup wizard state inside `SourcesUiState`.
#[derive(Debug, Default)]
pub struct SetupWizardState {
    /// Provider whose Configure section is open.
    pub expanded: Option<String>,
    /// Spring entrance of the Configure section.
    pub configure_motion: MotionSlot,
    /// Spring entrance of the sign-in card.
    pub flow_motion: MotionSlot,
    /// `PUT /config` or a key reset is in flight.
    pub saving: bool,
    /// Inline Configure error.
    pub config_error: Option<String>,
    /// Inline Configure success note.
    pub config_notice: Option<String>,
    /// Providers with an enable switch call in flight.
    pub toggling: HashSet<String>,
    /// Providers whose setup routes answered `providers.forbidden`.
    pub manage_denied: HashSet<String>,
    /// Running sign-in flow.
    pub flow: Option<AuthFlow>,
    /// Inline error on one provider card: `(provider_id, message)`.
    pub card_error: Option<(String, String)>,
}

impl SetupWizardState {
    /// Cancel and drop the running flow.
    pub fn end_flow(&mut self) {
        if let Some(flow) = self.flow.take() {
            flow.cancel();
        }
        self.flow_motion.clear();
    }

    /// Whether the running flow belongs to `provider_id` and is still current.
    pub fn flow_is(&self, provider_id: &str, cancel: &Arc<AtomicBool>) -> bool {
        self.flow
            .as_ref()
            .is_some_and(|f| f.provider_id == provider_id && Arc::ptr_eq(&f.cancel, cancel))
    }

    /// Close Configure and forget its transient notes.
    pub fn collapse(&mut self) {
        self.expanded = None;
        self.configure_motion.clear();
        self.saving = false;
        self.config_error = None;
        self.config_notice = None;
    }

    /// Whether the current user may manage `provider_id`.
    pub fn may_manage(&self, provider_id: &str) -> bool {
        !self.manage_denied.contains(provider_id)
    }

    /// Whether the running flow mounts the paste input.
    pub fn needs_input(&self) -> bool {
        self.flow.as_ref().is_some_and(|f| f.kind.needs_input())
    }
}
