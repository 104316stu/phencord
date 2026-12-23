//! Wasmtime Pulley64 host runtime and capability sandbox for Phencord WASM
//! plugins.

#![deny(unsafe_code)]

mod backend;
mod bindings;
mod bindings_v2;
mod bindings_v3;
mod breaker;
mod convert;
mod convert_v2;
mod convert_v2_frozen;
mod convert_v2_frozen_io;
mod convert_v2_rest;
mod convert_v2_system;
mod convert_v2_ui;
mod convert_v2_wave3;
mod engine;
mod host;
mod imports_core;
mod imports_discord;
mod imports_v2_actions;
mod imports_v2_composer_rest;
mod imports_v2_frozen;
mod imports_v2_http;
mod imports_v2_presence_system;
mod imports_v2_urls_ui;
mod instance;
mod instance_v2;
mod instance_v2_calls;
mod instance_v2_frozen;
mod limits;
mod manifest;
mod manifest_v2;
mod manifest_validate;
mod mock_backend;
mod mock_backend_impl;
mod mock_backend_v2;
pub mod security_v2;
pub mod security_v2_http;
pub mod security_v2_ops;
pub mod security_v2_validate;
pub mod security_v2_wave3;
mod session;
mod store_state;
mod store_state_v2;

#[cfg(test)] mod tests;

pub use backend::HostBackend;
pub use breaker::{
   BREAKER_MAX_TRAPS,
   BREAKER_WINDOW_MS,
   BreakerOutcome,
   CircuitBreaker,
   PluginHealth,
};
pub use engine::{
   EPOCH_TICK_INTERVAL,
   EpochWatchdog,
   InFlightGuard,
   build_pulley_engine,
   build_pulley_engine_with_cache,
};
pub use host::{
   Answer,
   DiscoveredPlugin,
   LivePlugins,
   PluginSource,
   ScanReport,
   WasmPluginHost,
};
pub use limits::{
   BUDGET_EVENT,
   BUDGET_HOT_VOICE,
   BUDGET_LIFECYCLE,
   BUDGET_MANIFEST,
   CallBudget,
   DENIAL_WARN_WINDOW_MS,
   HOSTCALL_FUEL_BYTES,
   LOG_WINDOW_MS,
   MAX_BADGES,
   MAX_COMPONENT_HANDLES,
   MAX_CSS_BYTES,
   MAX_DENIAL_WARNS_PER_WINDOW,
   MAX_DISCOVERED_PLUGINS,
   MAX_ID_BYTES,
   MAX_INSTANCES,
   MAX_LOG_BYTES,
   MAX_LOGS_PER_WINDOW,
   MAX_MEMORIES,
   MAX_MEMORY_BYTES,
   MAX_MENU_ITEMS,
   MAX_MESSAGE_GROWTH_BYTES,
   MAX_MODIFIED_MESSAGE_BYTES,
   MAX_NARRATOR_OPS_PER_WINDOW,
   MAX_NARRATOR_RATE,
   MAX_NARRATOR_VOLUME,
   MAX_NOTICE_BYTES,
   MAX_NOTICES_PER_WINDOW,
   MAX_PANEL_ITEMS,
   MAX_REFRESHES_PER_WINDOW,
   MAX_SOUND_DECISION_VOLUME,
   MAX_STORE_KEY_BYTES,
   MAX_STORE_KEYS,
   MAX_STORE_MUTATIONS_PER_WINDOW,
   MAX_STORE_TOTAL_BYTES,
   MAX_STORE_VALUE_BYTES,
   MAX_STREAMER_MODE_OPS_PER_WINDOW,
   MAX_TABLE_ELEMENTS,
   MAX_TABLES,
   MAX_TEXT_BYTES,
   MAX_THEME_TOKENS,
   MAX_TOASTS_PER_WINDOW,
   MAX_VOICE_DECISION_VOLUME,
   MIN_NARRATOR_RATE,
   NARRATOR_WINDOW_MS,
   NOTICE_WINDOW_MS,
   REFRESH_WINDOW_MS,
   STORE_MUTATION_WINDOW_MS,
   STREAMER_MODE_WINDOW_MS,
   TOAST_WINDOW_MS,
   TokenBucket,
   build_store_limits,
   truncate_utf8,
};
pub use manifest::{
   ALLOWED_IMPORTS_V2,
   ALLOWED_IMPORTS_V3,
   AtomicGrantSet,
   DiscoveredManifest,
   GrantSet,
   HostInitError,
   MANIFEST_SECTION_NAME,
   MANIFEST_V2_SECTION_NAME,
   MAX_MANIFEST_BYTES,
   MAX_PLUGIN_ID_LEN,
   MAX_SETTING_KEY_LEN,
   MAX_WASM_BYTES,
   WitPackageVersion,
   cross_check_manifests,
   cross_check_manifests_v2,
   extract_discovered_manifest_from_wasm,
   extract_manifest_from_wasm,
   is_allowed_import,
   is_allowed_import_v2,
   is_allowed_import_v3,
   is_valid_plugin_id,
   validate_manifest,
   validate_manifest_v2,
};
pub use mock_backend::{
   MockHostBackend,
   MockHostState,
};
pub use mock_backend_v2::MockHostStateV2;
pub use session::MAX_GATEWAY_LARGE_PAYLOAD_BYTES;
