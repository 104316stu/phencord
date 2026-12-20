//! Public constants, settings, and internal state/payload types for
//! `accountPanelServerProfile`.

#![forbid(unsafe_code)]

use serde::Serialize;

use crate::decode::{
   CachedGuildProfile,
   CachedGuildSummary,
};

/// Verified GPUI account-panel `Div` / `Stateful<Div>` anchors (`2.0.101686`).
pub const ANCHOR_ACCOUNT_TRIGGER: &str = "user-panel-account-trigger";
pub const ANCHOR_ACCOUNT_TARGET: &str = "account-target";
pub const ANCHOR_ACCOUNT_ROW: &str = "account-row";
pub const ACTION_ALT_CLICK: &str = "apsp-account-alt-click";
pub const ACTION_PRIMARY_CLICK: &str = "apsp-account-primary-click";
pub const ITEM_VIEW_SERVER_PROFILE: &str = "phencord-apsp-view-server-profile";
pub const ITEM_VIEW_MAIN_PROFILE: &str = "phencord-apsp-view-main-profile";
pub const PANEL_ID: &str = "accountPanelServerProfile";
/// Owner-gated `publish_panel_snapshot` channel handled by `wasm_bridge`.
pub const OPEN_PROFILE_PANEL_ID: &str = "accountPanelServerProfile:openProfile";

pub(crate) const MAX_CACHED_GUILDS: usize = 32;
pub(crate) const MAX_CACHED_PROFILES: usize = 32;
pub(crate) const MAX_PENDING_REQUESTS: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProfileMode {
   #[default]
   Main,
   Server,
}

#[derive(Clone, Debug)]
pub(crate) enum PendingStore {
   Channel { open_on_resolve: bool },
   Guild { expected_gid: String },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OpenProfileRequest<'a> {
   #[serde(skip_serializing_if = "Option::is_none")]
   pub(crate) user_id:  Option<&'a str>,
   pub(crate) guild_id: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PanelSnapshot<'a> {
   pub(crate) prioritize_server_profile: bool,
   pub(crate) mode:                      ProfileMode,
   pub(crate) active_guild_id:           Option<&'a str>,
   pub(crate) active_guild:              Option<&'a CachedGuildSummary>,
   pub(crate) active_profile:            Option<&'a CachedGuildProfile>,
}

/// Settings schema matching `plugins/catalog/entries_a.rs` 1-to-1.
#[derive(Clone, Debug, Default, PartialEq, Eq, phencord_sdk::Settings)]
pub struct AccountPanelServerProfileSettings {
   #[setting(
      key = "prioritizeServerProfile",
      label = "Prioritize Server Profile",
      description = "Prioritize Server Profile when left clicking your account panel",
      default = false
   )]
   pub prioritize_server_profile: bool,
}
