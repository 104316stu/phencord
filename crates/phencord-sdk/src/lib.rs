//! Guest and native-testable SDK for Phencord WebAssembly Component plugins.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

extern crate self as phencord_sdk;

pub mod context;
pub mod context_v2;
pub mod context_v2_wave3;
pub mod helpers;
pub mod mentions;
pub mod menu_row;
pub mod plugin;
pub mod plugin_v2;
pub mod plugin_v2_cached;
pub mod profile;
pub mod settings;
pub mod testing;
pub mod types;
pub mod types_v2;
pub mod types_v2_rest;
pub mod types_v2_system;
pub mod types_v2_ui;
pub mod types_v2_wave3;

#[cfg(target_arch = "wasm32")] pub mod wit_abi;
#[cfg(all(target_arch = "wasm32", feature = "abi-v2"))]
pub mod wit_abi_v2;

/// Fails compilation loudly on `wasm32` when a v2 plugin forgets `features =
/// ["abi-v2"]`.
#[cfg(all(target_arch = "wasm32", not(feature = "abi-v2")))]
#[macro_export]
macro_rules! export_plugin_v2 {
   ($($tt:tt)*) => {
      compile_error!(
         "ABI v2 plugins targeting wasm32-unknown-unknown must enable `phencord-sdk` feature \
             `abi-v2` (e.g. `phencord-sdk = { workspace = true, features = [\"abi-v2\"] }`)"
      );
   };
}

#[cfg(target_arch = "wasm32")] pub use wit_bindgen;

#[cfg(test)] mod tests;
#[cfg(test)] mod tests_v2;

pub use context::{
   Cx,
   GatewayHandle,
   LogHandle,
   MessagesHandle,
   StoreHandle,
   TimeHandle,
   UiHandle,
   VoiceHandle,
};
pub use context_v2::{
   ComposerHandle,
   CxV2,
   PresenceHandle,
   RestHandle,
   SystemHandle,
   UiTapHandle,
   UrlsHandle,
};
pub use context_v2_wave3::{
   ActionsHandle,
   HttpHandle,
   KeybindsHandle,
   PolicyHandle,
};
pub use helpers::{
   BoundedCache,
   deserialize_opt_id,
   filter_url_query_params,
   json_id_str,
   normalize_whitespace,
};
pub use menu_row::{
   MenuRow,
   MenuRowParent,
   MenuRowPlace,
   MenuRowStyle,
};
pub use phencord_sdk_macros::{
   Settings,
   plugin,
   plugin_v2,
};
pub use plugin::{
   HostApi,
   Plugin,
   PluginError,
};
pub use plugin_v2::{
   CachedPluginV2,
   HostApiV2,
   PluginV2,
};
pub use settings::{
   NoSettings,
   SettingReader,
   Settings,
   clamp_number,
   read_bool,
   read_number,
   read_select,
   read_string,
   validate_select,
};
pub use types::{
   ABI_VERSION,
   ALL_PLUGIN_TAGS,
   GatewayEvent,
   Grant,
   HostError,
   LogLevel,
   NarratorUtterance,
   NumberRange,
   PluginManifest,
   SelectChoice,
   SelectSpec,
   SettingDef,
   SettingKind,
   SettingValue,
   SoundDecision,
   SoundPlayEvent,
   StringSpec,
   ThemeToken,
   UiActionEvent,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
   UiSurfaceKind,
   Verdict,
   VoiceDecision,
   VoiceEvent,
   VoiceJoinCheck,
};
pub use types_v2::{
   ABI_VERSION_V2,
   ALLOWED_GATEWAY_EVENTS,
   GrantV2,
   ImplementedHooks,
   MAX_GATEWAY_EVENTS,
   OpenUrlRequest,
   PluginManifestV2,
   ToastKind,
   UiColor,
   UrlConfirmPolicy,
   UrlConfirmPrompt,
   UrlVerdict,
};
pub use types_v2_rest::{
   AttachmentPayload,
   FilenameAnonymiseMode,
   GetMessageRoute,
   GetReactionsRoute,
   GuildNotificationPatch,
   PatchGuildSettingsRoute,
   PatchMessageEmbedsRoute,
   PickerSendEvent,
   PickerVerdict,
   ReactionKind,
   RestInterceptClass,
   RestInterceptEvent,
   RestResponse,
   RestRoute,
   StoreQuery,
   StoreSnapshotEntry,
   UploadFilenamePolicy,
};
pub use types_v2_system::{
   AutoDndPolicy,
   ClientUiPolicyPatch,
   CustomIdlePolicy,
   CustomRpcSnapshot,
   LocalOverlayRequest,
   LocalOverlayTransport,
   MediaCommand,
   MediaTrackSnapshot,
   MessageAlertPolicy,
   MusicRpcSnapshot,
   NavRoute,
   NavigateStatus,
   PresenceFilterPolicy,
   RpcButton,
   SearchQueryPolicy,
   ShowAllButtonsConfig,
   SuperReactionConfig,
   TelemetryPolicy,
   UserStatus,
};
pub use types_v2_ui::{
   DispatchPhase,
   DynamicMenuItem,
   MenuKind,
   MenuTarget,
   MouseButton,
   ParentTarget,
   TextContext,
   TextRunColor,
   TextRunSpan,
   UiAncestorInfo,
   UiBoxSpec,
   UiButtonSpec,
   UiElement,
   UiIconButtonSpec,
   UiIconSpec,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiMouseBinding,
   UiMouseEvent,
   UiMouseVerdict,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
   UiTextSpec,
};
pub use types_v2_wave3::{
   ChordKey,
   HeldActionKey,
   HttpHeader,
   HttpMethod,
   HttpRequest,
   HttpResponseEvent,
   KeyChord,
   KeyModifiers,
   KeybindEvent,
};
