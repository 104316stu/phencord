//! Native Discord Local RPC IPC bridge (`discord-ipc-0..9`) for `CustomRPC` &
//! `MusicRichPresence`.
//!
//! Strictly lazy: spawns zero threads and makes zero network or socket
//! connections until at least one RPC plugin (`CustomRPC` or
//! `MusicRichPresence`) is enabled. Automatically clears the active
//! Discord activity, closes the IPC connection, and exits the worker thread
//! when disabled.
//!
//! Compiled entirely under `#[forbid(unsafe_code)]`: Unix uses pure-safe
//! `UnixStream` + `rustix` (`transport_unix`), while Windows delegates
//! overlapped pipe FFI to `crate::win_pipe`.

mod music;
mod protocol;
mod transport;
#[cfg(unix)] mod transport_unix;
mod worker;

#[cfg(test)] mod tests;
#[cfg(test)] mod tests_server;
#[cfg(test)] mod tests_transport;
#[cfg(test)] mod tests_worker;

use std::sync::{
   Arc,
   LazyLock,
};

#[allow(unused_imports)]
pub use music::{
   is_safe_music_api_url,
   listenbrainz_api_base,
   music_activity_for,
   music_activity_from_typed,
   parse_lastfm_track,
   parse_listenbrainz_track,
};
#[allow(unused_imports)]
pub use protocol::{
   encode_ipc_frame,
   reply_error,
   to_ipc_activity_payload,
};
use serde_json::Value;
use worker::RpcController;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomRpcSnapshot {
   pub active:   bool,
   pub app_id:   String,
   pub activity: Option<Value>,
}

#[derive(Clone, Default, PartialEq)]
pub struct MusicRpcSnapshot {
   pub active:           bool,
   pub backend:          String,
   pub username:         String,
   pub api_key:          String,
   pub custom_endpoint:  String,
   pub app_id:           String,
   pub hide_when_paused: bool,
   /// The configuration the activity is built from (`MusicRichPresence`
   /// settings).
   pub settings:         Option<Arc<phencord_common::PhencordConfig>>,
}

impl std::fmt::Debug for MusicRpcSnapshot {
   fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
      f.debug_struct("MusicRpcSnapshot")
         .field("active", &self.active)
         .field("backend", &self.backend)
         .field("username", &self.username)
         .field(
            "api_key",
            &if self.api_key.is_empty() {
               ""
            } else {
               "<redacted>"
            },
         )
         .field("custom_endpoint", &self.custom_endpoint)
         .field("app_id", &self.app_id)
         .field("hide_when_paused", &self.hide_when_paused)
         .field("settings", &self.settings.as_ref().map(|_| "<config>"))
         .finish()
   }
}

/// Typed `MusicRichPresence` configuration sent by ABI v2 WASM plugins
/// without cloning `PhencordConfig`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MusicTypedConfig {
   pub provider:             String,
   pub username:             String,
   pub api_base:             Option<String>,
   pub share_username:       bool,
   pub clickable_links:      bool,
   pub status_display_type:  u8,
   pub name_format:          u8,
   pub missing_art:          u8,
   pub show_logo:            bool,
   pub show_album_cover:     bool,
   pub app_name:             String,
   pub activity_type:        u8,
   pub hide_when_paused:     bool,
   pub show_timestamps:      bool,
   pub use_listening_status: bool,
}

static CONTROLLER: LazyLock<Arc<RpcController>> = LazyLock::new(RpcController::new_production);

/// Publishes updated `CustomRPC` configuration to the lazy local IPC worker.
#[cfg_attr(test, allow(dead_code))]
pub fn update_custom_rpc(snapshot: CustomRpcSnapshot) {
   CONTROLLER.update_custom_rpc(snapshot);
}

/// Publishes updated `MusicRichPresence` configuration to the lazy local IPC
/// worker.
#[cfg_attr(test, allow(dead_code))]
pub fn update_music_rpc(snapshot: MusicRpcSnapshot) {
   CONTROLLER.update_music_rpc(snapshot, None);
}

/// Publishes updated `MusicRichPresence` configuration with explicit typed
/// settings (zero `PhencordConfig` cloning).
#[cfg_attr(test, allow(dead_code))]
pub fn update_music_rpc_typed(snapshot: MusicRpcSnapshot, typed: MusicTypedConfig) {
   CONTROLLER.update_music_rpc(snapshot, Some(typed));
}

/// Application ids of the activities Phencord itself publishes over RPC:
/// `(CustomRPC, music)`.
pub fn own_rpc_app_ids() -> (Option<u64>, Option<u64>) {
   CONTROLLER.own_rpc_app_ids()
}
