//! Zero-grant Pulley64 ABI v2 manifest extractor and v1/v2 auto-detection.

use anyhow::{bail, Result};
use phencord_sdk::{GrantV2, ImplementedHooks, PluginManifest, PluginManifestV2};
use wasmtime::component::{Component, HasSelf, Linker};
use wasmtime::Store;

use crate::bindings::phencord::plugin::types as wt;
use crate::bindings_v2::phencord::plugin0_2_0::{
    host_actions, host_composer, host_http, host_keybinds, host_policy, host_presence, host_rest,
    host_system, host_ui_tap, host_urls, types_v2 as wt2,
};
use crate::bindings_v2::base::PluginV2Base;
use crate::bindings_v2::PluginV2;
use crate::manifest_extract::{
    build_manifest_engine, convert_manifest, wt_ctx, EpochTimer, StubHost, FUEL_MANIFEST,
    HOSTCALL_FUEL_MANIFEST, MANIFEST_EPOCH_TIMEOUT, MAX_COMPONENT_HANDLES,
};
use crate::package::{MANIFEST_SECTION_NAME, MANIFEST_V2_SECTION_NAME};
use crate::validate::{count_top_level_custom_sections, validate_manifest_v2, MAX_WASM_BYTES};

/// Manifest extracted from either an `@0.1.0` or `@0.2.0` WebAssembly Component.
#[derive(Clone, Debug, PartialEq)]
pub enum ExtractedManifest {
    V1(PluginManifest),
    V2(PluginManifestV2),
}

impl ExtractedManifest {
    pub fn base(&self) -> &PluginManifest {
        match self {
            Self::V1(m) => m,
            Self::V2(m) => &m.base,
        }
    }

    pub fn into_base(self) -> PluginManifest {
        match self {
            Self::V1(m) => m,
            Self::V2(m) => m.base,
        }
    }

    pub fn abi_version(&self) -> u32 {
        self.base().abi_version
    }
}

impl wt2::Host for StubHost {}

impl host_urls::Host for StubHost {
    fn set_url_intercept_enabled(&mut self, _enabled: bool) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_url_confirm_policy(
        &mut self,
        _policy: Option<host_urls::UrlConfirmPolicy>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
}

impl host_ui_tap::Host for StubHost {
    fn set_ui_targets(&mut self, _targets: Vec<host_ui_tap::UiTarget>) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_ui_text_scopes(
        &mut self,
        _scopes: Vec<host_ui_tap::UiTarget>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn notify_view(&mut self, _view_id: u64) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn register_menu_contributor(
        &mut self,
        _kinds: Vec<host_ui_tap::MenuKind>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn unregister_menu_contributors(&mut self) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn publish_panel_snapshot(
        &mut self,
        _panel_id: String,
        _snapshot_json: String,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn clear_panel_snapshot(&mut self, _panel_id: String) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
}

impl host_composer::Host for StubHost {
    fn request_composer_text(&mut self) -> Result<u64, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn composer_insert(&mut self, _text: String, _focus: bool) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn composer_mention(&mut self, _channel_id: String, _user_id: String) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn composer_replace(&mut self, _text: String) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_picker_send_policy(
        &mut self,
        _intercept_gif: bool,
        _intercept_sticker: bool,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_upload_filename_policy(
        &mut self,
        _policy: Option<host_composer::UploadFilenamePolicy>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_upload_filename_callback(&mut self, _enabled: bool) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
}

impl host_rest::Host for StubHost {
    fn rest_send(&mut self, _route: host_rest::RestRoute) -> Result<u64, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn cancel_request(&mut self, _req_id: u64) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn subscribe_rest_responses(
        &mut self,
        _classes: Vec<host_rest::RestInterceptClass>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn is_valid_attachment_url(&mut self, _url: String) -> bool {
        false
    }
    fn fetch_attachment(&mut self, _url: String) -> Result<u64, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn store_read(&mut self, _queries: Vec<host_rest::StoreQuery>) -> Result<u64, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
}

impl host_presence::Host for StubHost {
    fn set_typing_suppression(
        &mut self,
        _enabled: bool,
        _excluded_channel_ids: Vec<String>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_message_alert_mute(
        &mut self,
        _policy: Option<host_presence::MessageAlertPolicy>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_custom_idle_policy(
        &mut self,
        _policy: Option<host_presence::CustomIdlePolicy>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_presence_filter(
        &mut self,
        _policy: Option<host_presence::PresenceFilterPolicy>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_auto_dnd_policy(
        &mut self,
        _policy: Option<host_presence::AutoDndPolicy>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_status(
        &mut self,
        _status: host_presence::UserStatus,
        _duration_ms: Option<u64>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn restore_status_on_disable(
        &mut self,
        _status: Option<host_presence::UserStatus>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn request_presence_publish(&mut self) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn own_rpc_app_ids(&mut self) -> Result<Vec<String>, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
}

impl host_system::Host for StubHost {
    fn set_client_ui_policy(
        &mut self,
        _patch: host_system::ClientUiPolicyPatch,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_experiments_enabled(&mut self, _enabled: bool) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_input_policy(
        &mut self,
        _no_f1: Option<bool>,
        _no_middle_click_paste: Option<bool>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_system_badge_suppressed(&mut self, _suppressed: bool) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn show_typed_toast(&mut self, _body: String, _kind: wt2::ToastKind) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn copy_text(&mut self, _text: String) -> Result<bool, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn navigate(
        &mut self,
        _route: host_system::NavRoute,
    ) -> Result<host_system::NavigateStatus, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn request_visible_channel(&mut self) -> Result<u64, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn local_utc_offset_at(&mut self, _unix_secs: i64) -> Result<Option<i32>, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_timer(&mut self, _interval_ms: u64, _repeating: bool) -> Result<u64, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn cancel_timer(&mut self, _timer_id: u64) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn get_media_snapshot(&mut self) -> Result<Option<host_system::MediaTrackSnapshot>, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn request_media_refresh(&mut self) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn send_media_command(
        &mut self,
        _cmd: host_system::MediaCommand,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn update_custom_rpc(
        &mut self,
        _snapshot: Option<host_system::CustomRpcSnapshot>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn update_music_rpc(
        &mut self,
        _snapshot: Option<host_system::MusicRpcSnapshot>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn validate_listenbrainz_base(&mut self, _url: String) -> Result<Option<String>, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn send_local_overlay_notification(
        &mut self,
        _req: host_system::LocalOverlayRequest,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_telemetry_policy(
        &mut self,
        _policy: Option<host_system::TelemetryPolicy>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn open_url(&mut self, _url: String) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
}

impl host_http::Host for StubHost {
    fn is_allowed_http_url(&mut self, _url: String) -> bool {
        false
    }
    fn http_fetch(&mut self, _req: host_http::HttpRequest) -> Result<u64, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn cancel_http(&mut self, _req_id: u64) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
}

impl host_actions::Host for StubHost {
    fn send_message(
        &mut self,
        _channel_id: String,
        _content: String,
        _reply_to_message_id: Option<String>,
        _gesture_token: Option<u64>,
    ) -> Result<u64, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn edit_message(
        &mut self,
        _channel_id: String,
        _message_id: String,
        _content: String,
        _gesture_token: u64,
    ) -> Result<u64, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn delete_message(
        &mut self,
        _channel_id: String,
        _message_id: String,
        _gesture_token: u64,
    ) -> Result<u64, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_reaction(
        &mut self,
        _channel_id: String,
        _message_id: String,
        _emoji: String,
        _add: bool,
        _gesture_token: Option<u64>,
    ) -> Result<u64, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn mark_channel_read(&mut self, _channel_id: String) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn mark_guilds_read(&mut self, _guild_ids: Vec<String>) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn save_bytes_to_downloads(
        &mut self,
        _filename: String,
        _data: Vec<u8>,
    ) -> Result<bool, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn save_attachment_to_downloads(
        &mut self,
        _url: String,
        _filename_hint: Option<String>,
    ) -> Result<u64, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
}

impl host_keybinds::Host for StubHost {
    fn set_keybinds(&mut self, _chords: Vec<host_keybinds::KeyChord>) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn is_action_key_held(
        &mut self,
        _key: host_keybinds::HeldActionKey,
    ) -> Result<bool, wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
}

impl host_policy::Host for StubHost {
    fn set_client_ui_policy(
        &mut self,
        _bits: u32,
        _zoom_x100: Option<u32>,
        _friend_sort_mode: Option<u8>,
    ) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
    fn set_oneko_config(&mut self, _enabled: bool, _speed: f32) -> Result<(), wt::HostError> {
        Err(wt::HostError::PermissionDenied)
    }
}

/// Auto-detects v0.1 (`manifest`) vs v0.2 (`manifest-v2`) components and extracts the manifest.
pub fn extract_any_manifest(component_wasm: &[u8]) -> Result<ExtractedManifest> {
    if component_wasm.len() > MAX_WASM_BYTES {
        bail!(
            "wasm component is {} bytes, exceeding limit of {MAX_WASM_BYTES} bytes",
            component_wasm.len()
        );
    }
    let v1_sections = count_top_level_custom_sections(component_wasm, MANIFEST_SECTION_NAME)?;
    if v1_sections > 1 {
        bail!("component contains {v1_sections} top-level `{MANIFEST_SECTION_NAME}` custom sections");
    }
    let v2_sections = count_top_level_custom_sections(component_wasm, MANIFEST_V2_SECTION_NAME)?;
    if v2_sections > 1 {
        bail!(
            "component contains {v2_sections} top-level `{MANIFEST_V2_SECTION_NAME}` custom sections"
        );
    }

    let engine = build_manifest_engine()?;
    let component = Component::from_binary(&engine, component_wasm)
        .map_err(|e| wt_ctx("failed to compile wasm component for manifest extraction", e))?;

    let is_v2 = component
        .component_type()
        .exports(&engine)
        .any(|(name, _)| name == "manifest-v2");
    if is_v2 {
        extract_v2_from_component(&engine, &component).map(ExtractedManifest::V2)
    } else {
        crate::manifest_extract::extract_v1_from_component(&engine, &component)
            .map(ExtractedManifest::V1)
    }
}

/// Extracts and validates `manifest-v2()` from an ABI v2 component.
pub fn extract_manifest_v2(component_wasm: &[u8]) -> Result<PluginManifestV2> {
    match extract_any_manifest(component_wasm)? {
        ExtractedManifest::V2(m) => Ok(m),
        ExtractedManifest::V1(_) => bail!("component exports ABI v1 `manifest`, not `manifest-v2`"),
    }
}

fn extract_v2_from_component(
    engine: &wasmtime::Engine,
    component: &Component,
) -> Result<PluginManifestV2> {
    let mut linker = Linker::new(engine);
    PluginV2::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state)
        .map_err(|e| wt_ctx("failed to link zero-grant v2 stub host imports", e))?;

    let mut store = Store::new(engine, StubHost::new());
    store.limiter(|state| &mut state.limits);
    store.set_hostcall_fuel(HOSTCALL_FUEL_MANIFEST);
    store.set_max_component_handles(MAX_COMPONENT_HANDLES);
    store.epoch_deadline_trap();
    store.set_epoch_deadline(1);
    store
        .set_fuel(FUEL_MANIFEST)
        .map_err(|e| wt_ctx("failed to set v2 manifest extraction fuel budget", e))?;

    let _timer = EpochTimer::start(engine.clone(), MANIFEST_EPOCH_TIMEOUT)?;
    let instance_pre = linker
        .instantiate_pre(component)
        .map_err(|e| wt_ctx("failed to pre-instantiate v2 wasm component", e))?;
    let instance = instance_pre
        .instantiate(&mut store)
        .map_err(|e| wt_ctx("failed to instantiate v2 wasm component for manifest extraction", e))?;
    let base = PluginV2Base::new(&mut store, &instance)
        .map_err(|e| wt_ctx("failed to bind plugin-v2-base exports for manifest extraction", e))?;
    let raw = base
        .call_manifest_v2(&mut store)
        .map_err(|e| wt_ctx("component export `manifest-v2()` trapped or failed", e))?;

    let manifest = PluginManifestV2 {
        base: convert_manifest(raw.base),
        needs_v2: raw.needs_v2.into_iter().map(convert_grant_v2).collect(),
        gateway_events: raw.gateway_events,
        hooks: convert_hooks(raw.hooks),
    };
    validate_manifest_v2(&manifest)?;
    Ok(manifest)
}

fn convert_hooks(raw: wt2::ImplementedHooks) -> ImplementedHooks {
    let mut out = ImplementedHooks::EMPTY;
    let map = [
        (wt2::ImplementedHooks::GATEWAY_EVENT, ImplementedHooks::GATEWAY_EVENT),
        (wt2::ImplementedHooks::OUTGOING_MESSAGE, ImplementedHooks::OUTGOING_MESSAGE),
        (wt2::ImplementedHooks::EDIT_MESSAGE, ImplementedHooks::EDIT_MESSAGE),
        (wt2::ImplementedHooks::INCOMING_MESSAGE, ImplementedHooks::INCOMING_MESSAGE),
        (wt2::ImplementedHooks::VOICE_EVENT, ImplementedHooks::VOICE_EVENT),
        (wt2::ImplementedHooks::UI_ACTION, ImplementedHooks::UI_ACTION),
        (wt2::ImplementedHooks::TICK, ImplementedHooks::TICK),
        (wt2::ImplementedHooks::URL_EVAL, ImplementedHooks::URL_EVAL),
        (wt2::ImplementedHooks::UI_LAYOUT, ImplementedHooks::UI_LAYOUT),
        (wt2::ImplementedHooks::UI_TEXT, ImplementedHooks::UI_TEXT),
        (wt2::ImplementedHooks::UI_MOUSE, ImplementedHooks::UI_MOUSE),
        (wt2::ImplementedHooks::PICKER_SEND, ImplementedHooks::PICKER_SEND),
        (wt2::ImplementedHooks::UPLOAD_FILENAME, ImplementedHooks::UPLOAD_FILENAME),
        (wt2::ImplementedHooks::ASYNC_CALLBACKS, ImplementedHooks::ASYNC_CALLBACKS),
        (wt2::ImplementedHooks::MENU_CONTRIBUTOR, ImplementedHooks::MENU_CONTRIBUTOR),
        (wt2::ImplementedHooks::TIMER_CALLBACK, ImplementedHooks::TIMER_CALLBACK),
        (wt2::ImplementedHooks::HTTP_RESPONSE, ImplementedHooks::HTTP_RESPONSE),
        (wt2::ImplementedHooks::KEYBIND, ImplementedHooks::KEYBIND),
    ];
    for (wit_flag, sdk_flag) in map {
        if raw.contains(wit_flag) {
            out.insert(sdk_flag);
        }
    }
    out
}

fn convert_grant_v2(g: wt2::GrantV2) -> GrantV2 {
    match g {
        wt2::GrantV2::OpenUrl => GrantV2::OpenUrl,
        wt2::GrantV2::UiTapLayout => GrantV2::UiTapLayout,
        wt2::GrantV2::UiTapText => GrantV2::UiTapText,
        wt2::GrantV2::UiTapMouse => GrantV2::UiTapMouse,
        wt2::GrantV2::ContextMenus => GrantV2::ContextMenus,
        wt2::GrantV2::SettingsPanelSnapshot => GrantV2::SettingsPanelSnapshot,
        wt2::GrantV2::ComposerRead => GrantV2::ComposerRead,
        wt2::GrantV2::ComposerWrite => GrantV2::ComposerWrite,
        wt2::GrantV2::PickerSend => GrantV2::PickerSend,
        wt2::GrantV2::UploadFilename => GrantV2::UploadFilename,
        wt2::GrantV2::DiscordRestRead => GrantV2::DiscordRestRead,
        wt2::GrantV2::DiscordRestWrite => GrantV2::DiscordRestWrite,
        wt2::GrantV2::DiscordRestIntercept => GrantV2::DiscordRestIntercept,
        wt2::GrantV2::AttachmentFetch => GrantV2::AttachmentFetch,
        wt2::GrantV2::DiscordStoreRead => GrantV2::DiscordStoreRead,
        wt2::GrantV2::ClientUiPolicy => GrantV2::ClientUiPolicy,
        wt2::GrantV2::ClientExperiments => GrantV2::ClientExperiments,
        wt2::GrantV2::InputPolicy => GrantV2::InputPolicy,
        wt2::GrantV2::TypingPolicy => GrantV2::TypingPolicy,
        wt2::GrantV2::MessageAlertPolicy => GrantV2::MessageAlertPolicy,
        wt2::GrantV2::PresenceControl => GrantV2::PresenceControl,
        wt2::GrantV2::SystemBadge => GrantV2::SystemBadge,
        wt2::GrantV2::ClipboardWrite => GrantV2::ClipboardWrite,
        wt2::GrantV2::Navigation => GrantV2::Navigation,
        wt2::GrantV2::LocalTimezone => GrantV2::LocalTimezone,
        wt2::GrantV2::Timers => GrantV2::Timers,
        wt2::GrantV2::MediaControl => GrantV2::MediaControl,
        wt2::GrantV2::RpcIpc => GrantV2::RpcIpc,
        wt2::GrantV2::LocalNotifier => GrantV2::LocalNotifier,
        wt2::GrantV2::TelemetryPolicy => GrantV2::TelemetryPolicy,
        wt2::GrantV2::HttpFetch => GrantV2::HttpFetch,
        wt2::GrantV2::MessageActions => GrantV2::MessageActions,
        wt2::GrantV2::ReadStateActions => GrantV2::ReadStateActions,
        wt2::GrantV2::Keybind => GrantV2::Keybind,
        wt2::GrantV2::DownloadsWrite => GrantV2::DownloadsWrite,
        wt2::GrantV2::ClientPolicy => GrantV2::ClientPolicy,
    }
}
