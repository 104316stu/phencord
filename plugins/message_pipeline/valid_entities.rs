//! ValidReply and ValidUser plugins.
//!
//! Both need Discord to fetch something it has not loaded (the replied-to message, an unknown user)
//! and put it into its own state. Phencord has no hook on Phoenix's REST client or state for that yet,
//! so both attach nothing and change no message (listed as not working yet). Inserting cached copies
//! into received JSON did not load anything new, and added mentions turned silent mentions into pings.

use crate::plugins::api::{HookCaps, NativePlugin, PluginSpec};

// ===========================================================================
// 15. ValidReply
// ===========================================================================

static VALID_REPLY_SPEC: PluginSpec = PluginSpec {
    id: "validReply",
    name: "ValidReply",
    description: "Fixes \"Message could not be loaded\" upon hovering over the reply",
    authors: &["aerosstube"],
    tags: &["Chat", "Utility"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::NONE,
    settings: &[],
};

pub(super) struct ValidReplyPlugin;

impl ValidReplyPlugin {
    pub(super) fn new() -> Self {
        Self
    }
}

impl NativePlugin for ValidReplyPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &VALID_REPLY_SPEC
    }
}

// ===========================================================================
// 16. ValidUser
// ===========================================================================

static VALID_USER_SPEC: PluginSpec = PluginSpec {
    id: "validUser",
    name: "ValidUser",
    description: "Fix mentions for unknown users showing up as '@unknown-user' (hover over a mention to fix it)",
    authors: &["aerosstube"],
    tags: &["Chat", "Utility"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::NONE,
    settings: &[],
};

pub(super) struct ValidUserPlugin;

impl ValidUserPlugin {
    pub(super) fn new() -> Self {
        Self
    }
}

impl NativePlugin for ValidUserPlugin {
    fn spec(&self) -> &'static PluginSpec {
        &VALID_USER_SPEC
    }
}
