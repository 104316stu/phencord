//! Unified Host-Resident Plugin Registry, Compact Declarative Catalog &
//! Strictly Lazy Lifecycle Manager.
//!
//! Host-resident `Native` plugins (3 total):
//! - `plugins/fakenitro/mod.rs` — native FakeNitro (emoji/sticker/GoLive/client
//!   themes)
//! - `plugins/embeds/mod.rs` — native FixSpotifyEmbeds and BetterYouTubeEmbeds
//!
//! Compact declarative catalog (`plugins/catalog/`):
//! - 16 non-Native user stub entries (`12` `UnsupportedOnPhoenix`, `4`
//!   `BuiltIntoDiscord`) preserving all 11 `SettingDef` keys
//! - 1 hidden platform-unavailable marker (`noMiddleClickPaste`)
//!
//! **Lazy loading guarantee:** disabled plugins NEVER invoke `on_enable()`,
//! NEVER attach native hooks, NEVER register CSS/theme tokens, and NEVER
//! execute on message/UI hot paths.

#[forbid(unsafe_code)]
#[path = "../../../../plugins/api.rs"]
pub mod api;

#[path = "../../../../plugins/fakenitro/mod.rs"]
pub mod fakenitro;

#[forbid(unsafe_code)]
#[path = "../../../../plugins/embeds/mod.rs"]
pub(crate) mod embeds;

#[forbid(unsafe_code)] mod availability;
#[forbid(unsafe_code)] mod catalog;
#[forbid(unsafe_code)] mod dispatch;
#[forbid(unsafe_code)] mod host_helpers;
#[forbid(unsafe_code)] mod lifecycle;
#[forbid(unsafe_code)] mod registry;
#[forbid(unsafe_code)] mod support;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_accounts;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_availability;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_availability_boot;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_availability_menus;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_availability_partial;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_availability_rules;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_catalog;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_inventory;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_lifecycle;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_pipeline;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_probes;
#[cfg(test)]
#[forbid(unsafe_code)]
mod tests_support_marks;
#[forbid(unsafe_code)] mod ui_dispatch;

pub use availability::set_runtime_scan;
#[cfg(test)]
pub(crate) use availability::{
   TargetPlatform,
   UnavailabilityKind,
   set_platform_for_tests,
};
pub(crate) use dispatch::dispatch_outgoing_message_outcome;
#[allow(unused_imports)]
pub use dispatch::{
   account_of_state,
   dispatch_edit_message,
   dispatch_gateway_event,
   dispatch_gateway_event_from,
   dispatch_incoming_message,
   dispatch_outgoing_message,
   note_ready_account,
   signed_in_accounts,
};
#[cfg(test)]
pub(crate) use dispatch::{
   note_enabled_at_runtime_for_tests,
   waiting_for_ready_for_tests,
};
pub use host_helpers::{
   chat_input,
   message_pipeline,
   network_urls,
   notifications_state,
   permissions_rpc_dev,
   ui_rendering_a,
   ui_rendering_b,
   voice_audio,
};
#[allow(unused_imports)]
pub use lifecycle::{
   BootSummary,
   active_count,
   is_active,
};
pub use lifecycle::{
   active_caps,
   apply_config,
   apply_native_config,
   fakenitro_should_install,
   has_active_cap,
   init_at_boot_with_fakenitro,
   needs_restart,
};
#[cfg(test)]
pub use lifecycle::{
   init_at_boot,
   reset_for_tests,
};
#[allow(unused_imports)] pub use registry::all_native_specs;
pub(crate) use registry::legacy_aliases;
pub use registry::{
   FAKENITRO_SPEC,
   all_specs_including_fakenitro,
   canonical_plugin_id,
   find_spec,
   is_enabled,
};
#[cfg_attr(
   not(any(target_os = "macos", target_os = "windows")),
   allow(unused_imports)
)]
pub use registry::{
   is_no_f1_active,
   is_no_middle_click_paste_active,
};
#[cfg(test)] pub use support::plugin_partial_notice;
pub use support::{
   PluginSupport,
   plugin_modal_notice,
   plugin_support,
};
pub use ui_dispatch::{
   UiPlugin,
   call_on_ui,
   call_on_ui_action,
   call_on_ui_text,
   is_ui_plugin_active,
   ui_plugins,
};
