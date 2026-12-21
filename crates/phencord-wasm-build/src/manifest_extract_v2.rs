//! Zero-grant Pulley64 ABI v2 (`@0.2.0` frozen and `@0.3.0`) manifest
//! extractor and v1/v2/v3 auto-detection.

use anyhow::{
   Result,
   bail,
};
use phencord_sdk::{
   GrantV2,
   ImplementedHooks,
   PluginManifest,
   PluginManifestV2,
};
use wasmtime::{
   Store,
   component::{
      Component,
      HasSelf,
      Linker,
   },
};

use crate::{
   bindings_v2::{
      PluginV2 as PluginV2Frozen,
      base::PluginV2Base as PluginV2FrozenBase,
      phencord::plugin0_2_0::types_v2 as wt2,
   },
   bindings_v3::{
      PluginV2 as PluginV3,
      base::PluginV2Base as PluginV3Base,
      phencord::plugin0_3_0::types_v2 as wt3,
   },
   manifest_extract::{
      EpochTimer,
      FUEL_MANIFEST,
      HOSTCALL_FUEL_MANIFEST,
      MANIFEST_EPOCH_TIMEOUT,
      MAX_COMPONENT_HANDLES,
      StubHost,
      build_manifest_engine,
      convert_manifest,
      wt_ctx,
   },
   package::{
      MANIFEST_SECTION_NAME,
      MANIFEST_V2_SECTION_NAME,
   },
   validate::{
      MAX_WASM_BYTES,
      count_top_level_custom_sections,
      validate_manifest_v2,
   },
};

#[path = "manifest_extract_v2_frozen_stubs.rs"]
mod frozen_stubs;
#[path = "manifest_extract_v2_stubs.rs"] mod stubs;

/// Manifest extracted from an `@0.1.0`, frozen `@0.2.0`, or `@0.3.0`
/// WebAssembly Component.
#[derive(Clone, Debug, PartialEq)]
pub enum ExtractedManifest {
   V1(PluginManifest),
   V2(PluginManifestV2),
   V3(PluginManifestV2),
}

impl ExtractedManifest {
   pub fn base(&self) -> &PluginManifest {
      match self {
         Self::V1(m) => m,
         Self::V2(m) | Self::V3(m) => &m.base,
      }
   }

   pub fn into_base(self) -> PluginManifest {
      match self {
         Self::V1(m) => m,
         Self::V2(m) | Self::V3(m) => m.base,
      }
   }

   pub fn abi_version(&self) -> u32 {
      self.base().abi_version
   }
}

fn component_uses_v3(engine: &wasmtime::Engine, component: &Component) -> bool {
   let ctype = component.component_type();
   let found = ctype
      .imports(engine)
      .chain(ctype.exports(engine))
      .any(|(name, _)| name.starts_with("phencord:plugin/") && name.ends_with("@0.3.0"));
   found
}

fn component_uses_v2(engine: &wasmtime::Engine, component: &Component) -> bool {
   let ctype = component.component_type();
   let found = ctype
      .imports(engine)
      .chain(ctype.exports(engine))
      .any(|(name, _)| name.starts_with("phencord:plugin/") && name.ends_with("@0.2.0"));
   found
}

/// Auto-detects `@0.1.0` (`manifest`), frozen `@0.2.0`, and `@0.3.0`
/// (`manifest-v2`) components and extracts the manifest.
pub fn extract_any_manifest(component_wasm: &[u8]) -> Result<ExtractedManifest> {
   let engine = build_manifest_engine()?;
   extract_any_manifest_with_engine(&engine, component_wasm)
}

/// Auto-detects and extracts the manifest using a caller-owned Pulley64
/// [`wasmtime::Engine`] so batch packaging can reuse one engine per worker.
pub(crate) fn extract_any_manifest_with_engine(
   engine: &wasmtime::Engine,
   component_wasm: &[u8],
) -> Result<ExtractedManifest> {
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

   let component = Component::from_binary(engine, component_wasm).map_err(|e| {
      wt_ctx(
         "failed to compile wasm component for manifest extraction",
         e,
      )
   })?;

   let is_v2 = component
      .component_type()
      .exports(engine)
      .any(|(name, _)| name == "manifest-v2");
   if is_v2 {
      if component_uses_v3(engine, &component) || !component_uses_v2(engine, &component) {
         extract_v3_from_component(engine, &component).map(ExtractedManifest::V3)
      } else {
         extract_v2_frozen_from_component(engine, &component).map(ExtractedManifest::V2)
      }
   } else {
      crate::manifest_extract::extract_v1_from_component(engine, &component)
         .map(ExtractedManifest::V1)
   }
}

/// Extracts and validates `manifest-v2()` from a frozen `@0.2.0` or `@0.3.0`
/// component.
pub fn extract_manifest_v2(component_wasm: &[u8]) -> Result<PluginManifestV2> {
   match extract_any_manifest(component_wasm)? {
      ExtractedManifest::V2(m) | ExtractedManifest::V3(m) => Ok(m),
      ExtractedManifest::V1(_) => bail!("component exports ABI v1 `manifest`, not `manifest-v2`"),
   }
}

fn new_manifest_store(engine: &wasmtime::Engine) -> Result<Store<StubHost>> {
   let mut store = Store::new(engine, StubHost::new());
   store.limiter(|state| &mut state.limits);
   store.set_hostcall_fuel(HOSTCALL_FUEL_MANIFEST);
   store.set_max_component_handles(MAX_COMPONENT_HANDLES);
   store.epoch_deadline_trap();
   store.set_epoch_deadline(1);
   store
      .set_fuel(FUEL_MANIFEST)
      .map_err(|e| wt_ctx("failed to set v2 manifest extraction fuel budget", e))?;
   Ok(store)
}

fn extract_v2_frozen_from_component(
   engine: &wasmtime::Engine,
   component: &Component,
) -> Result<PluginManifestV2> {
   let mut linker = Linker::new(engine);
   PluginV2Frozen::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state)
      .map_err(|e| wt_ctx("failed to link zero-grant frozen v2 stub host imports", e))?;

   let mut store = new_manifest_store(engine)?;
   let _timer = EpochTimer::start(engine.clone(), MANIFEST_EPOCH_TIMEOUT)?;
   let instance_pre = linker
      .instantiate_pre(component)
      .map_err(|e| wt_ctx("failed to pre-instantiate frozen v2 wasm component", e))?;
   let instance = instance_pre.instantiate(&mut store).map_err(|e| {
      wt_ctx(
         "failed to instantiate frozen v2 wasm component for manifest extraction",
         e,
      )
   })?;
   let base = PluginV2FrozenBase::new(&mut store, &instance).map_err(|e| {
      wt_ctx(
         "failed to bind frozen plugin-v2-base exports for manifest extraction",
         e,
      )
   })?;
   let raw = base
      .call_manifest_v2(&mut store)
      .map_err(|e| wt_ctx("component export `manifest-v2()` trapped or failed", e))?;

   let manifest = PluginManifestV2 {
      base:           convert_manifest(raw.base),
      needs_v2:       raw
         .needs_v2
         .into_iter()
         .map(convert_grant_v2_frozen)
         .collect(),
      gateway_events: raw.gateway_events,
      hooks:          convert_hooks_frozen(raw.hooks),
   };
   validate_manifest_v2(&manifest)?;
   Ok(manifest)
}

fn extract_v3_from_component(
   engine: &wasmtime::Engine,
   component: &Component,
) -> Result<PluginManifestV2> {
   let mut linker = Linker::new(engine);
   PluginV3::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state)
      .map_err(|e| wt_ctx("failed to link zero-grant v3 stub host imports", e))?;

   let mut store = new_manifest_store(engine)?;
   let _timer = EpochTimer::start(engine.clone(), MANIFEST_EPOCH_TIMEOUT)?;
   let instance_pre = linker
      .instantiate_pre(component)
      .map_err(|e| wt_ctx("failed to pre-instantiate v3 wasm component", e))?;
   let instance = instance_pre.instantiate(&mut store).map_err(|e| {
      wt_ctx(
         "failed to instantiate v3 wasm component for manifest extraction",
         e,
      )
   })?;
   let base = PluginV3Base::new(&mut store, &instance).map_err(|e| {
      wt_ctx(
         "failed to bind v3 plugin-v2-base exports for manifest extraction",
         e,
      )
   })?;
   let raw = base
      .call_manifest_v2(&mut store)
      .map_err(|e| wt_ctx("component export `manifest-v2()` trapped or failed", e))?;

   let manifest = PluginManifestV2 {
      base:           convert_manifest(raw.base),
      needs_v2:       raw.needs_v2.into_iter().map(convert_grant_v3).collect(),
      gateway_events: raw.gateway_events,
      hooks:          convert_hooks_v3(raw.hooks),
   };
   validate_manifest_v2(&manifest)?;
   Ok(manifest)
}

fn convert_hooks_frozen(raw: wt2::ImplementedHooks) -> ImplementedHooks {
   let mut out = ImplementedHooks::EMPTY;
   for (wit_flag, sdk_flag) in [
      (
         wt2::ImplementedHooks::GATEWAY_EVENT,
         ImplementedHooks::GATEWAY_EVENT,
      ),
      (
         wt2::ImplementedHooks::OUTGOING_MESSAGE,
         ImplementedHooks::OUTGOING_MESSAGE,
      ),
      (
         wt2::ImplementedHooks::EDIT_MESSAGE,
         ImplementedHooks::EDIT_MESSAGE,
      ),
      (
         wt2::ImplementedHooks::INCOMING_MESSAGE,
         ImplementedHooks::INCOMING_MESSAGE,
      ),
      (
         wt2::ImplementedHooks::VOICE_EVENT,
         ImplementedHooks::VOICE_EVENT,
      ),
      (
         wt2::ImplementedHooks::UI_ACTION,
         ImplementedHooks::UI_ACTION,
      ),
      (wt2::ImplementedHooks::TICK, ImplementedHooks::TICK),
      (wt2::ImplementedHooks::URL_EVAL, ImplementedHooks::URL_EVAL),
      (
         wt2::ImplementedHooks::UI_LAYOUT,
         ImplementedHooks::UI_LAYOUT,
      ),
      (wt2::ImplementedHooks::UI_TEXT, ImplementedHooks::UI_TEXT),
      (wt2::ImplementedHooks::UI_MOUSE, ImplementedHooks::UI_MOUSE),
      (
         wt2::ImplementedHooks::PICKER_SEND,
         ImplementedHooks::PICKER_SEND,
      ),
      (
         wt2::ImplementedHooks::UPLOAD_FILENAME,
         ImplementedHooks::UPLOAD_FILENAME,
      ),
      (
         wt2::ImplementedHooks::ASYNC_CALLBACKS,
         ImplementedHooks::ASYNC_CALLBACKS,
      ),
      (
         wt2::ImplementedHooks::MENU_CONTRIBUTOR,
         ImplementedHooks::MENU_CONTRIBUTOR,
      ),
      (
         wt2::ImplementedHooks::TIMER_CALLBACK,
         ImplementedHooks::TIMER_CALLBACK,
      ),
   ] {
      if raw.contains(wit_flag) {
         out.insert(sdk_flag);
      }
   }
   out
}

fn convert_hooks_v3(raw: wt3::ImplementedHooks) -> ImplementedHooks {
   let mut out = ImplementedHooks::EMPTY;
   for (wit_flag, sdk_flag) in [
      (
         wt3::ImplementedHooks::GATEWAY_EVENT,
         ImplementedHooks::GATEWAY_EVENT,
      ),
      (
         wt3::ImplementedHooks::OUTGOING_MESSAGE,
         ImplementedHooks::OUTGOING_MESSAGE,
      ),
      (
         wt3::ImplementedHooks::EDIT_MESSAGE,
         ImplementedHooks::EDIT_MESSAGE,
      ),
      (
         wt3::ImplementedHooks::INCOMING_MESSAGE,
         ImplementedHooks::INCOMING_MESSAGE,
      ),
      (
         wt3::ImplementedHooks::VOICE_EVENT,
         ImplementedHooks::VOICE_EVENT,
      ),
      (
         wt3::ImplementedHooks::UI_ACTION,
         ImplementedHooks::UI_ACTION,
      ),
      (wt3::ImplementedHooks::TICK, ImplementedHooks::TICK),
      (wt3::ImplementedHooks::URL_EVAL, ImplementedHooks::URL_EVAL),
      (
         wt3::ImplementedHooks::UI_LAYOUT,
         ImplementedHooks::UI_LAYOUT,
      ),
      (wt3::ImplementedHooks::UI_TEXT, ImplementedHooks::UI_TEXT),
      (wt3::ImplementedHooks::UI_MOUSE, ImplementedHooks::UI_MOUSE),
      (
         wt3::ImplementedHooks::PICKER_SEND,
         ImplementedHooks::PICKER_SEND,
      ),
      (
         wt3::ImplementedHooks::UPLOAD_FILENAME,
         ImplementedHooks::UPLOAD_FILENAME,
      ),
      (
         wt3::ImplementedHooks::ASYNC_CALLBACKS,
         ImplementedHooks::ASYNC_CALLBACKS,
      ),
      (
         wt3::ImplementedHooks::MENU_CONTRIBUTOR,
         ImplementedHooks::MENU_CONTRIBUTOR,
      ),
      (
         wt3::ImplementedHooks::TIMER_CALLBACK,
         ImplementedHooks::TIMER_CALLBACK,
      ),
      (
         wt3::ImplementedHooks::HTTP_RESPONSE,
         ImplementedHooks::HTTP_RESPONSE,
      ),
      (wt3::ImplementedHooks::KEYBIND, ImplementedHooks::KEYBIND),
   ] {
      if raw.contains(wit_flag) {
         out.insert(sdk_flag);
      }
   }
   out
}

fn convert_grant_v2_frozen(g: wt2::GrantV2) -> GrantV2 {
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
   }
}

fn convert_grant_v3(g: wt3::GrantV2) -> GrantV2 {
   match g {
      wt3::GrantV2::OpenUrl => GrantV2::OpenUrl,
      wt3::GrantV2::UiTapLayout => GrantV2::UiTapLayout,
      wt3::GrantV2::UiTapText => GrantV2::UiTapText,
      wt3::GrantV2::UiTapMouse => GrantV2::UiTapMouse,
      wt3::GrantV2::ContextMenus => GrantV2::ContextMenus,
      wt3::GrantV2::SettingsPanelSnapshot => GrantV2::SettingsPanelSnapshot,
      wt3::GrantV2::ComposerRead => GrantV2::ComposerRead,
      wt3::GrantV2::ComposerWrite => GrantV2::ComposerWrite,
      wt3::GrantV2::PickerSend => GrantV2::PickerSend,
      wt3::GrantV2::UploadFilename => GrantV2::UploadFilename,
      wt3::GrantV2::DiscordRestRead => GrantV2::DiscordRestRead,
      wt3::GrantV2::DiscordRestWrite => GrantV2::DiscordRestWrite,
      wt3::GrantV2::DiscordRestIntercept => GrantV2::DiscordRestIntercept,
      wt3::GrantV2::AttachmentFetch => GrantV2::AttachmentFetch,
      wt3::GrantV2::DiscordStoreRead => GrantV2::DiscordStoreRead,
      wt3::GrantV2::ClientUiPolicy => GrantV2::ClientUiPolicy,
      wt3::GrantV2::ClientExperiments => GrantV2::ClientExperiments,
      wt3::GrantV2::InputPolicy => GrantV2::InputPolicy,
      wt3::GrantV2::TypingPolicy => GrantV2::TypingPolicy,
      wt3::GrantV2::MessageAlertPolicy => GrantV2::MessageAlertPolicy,
      wt3::GrantV2::PresenceControl => GrantV2::PresenceControl,
      wt3::GrantV2::SystemBadge => GrantV2::SystemBadge,
      wt3::GrantV2::ClipboardWrite => GrantV2::ClipboardWrite,
      wt3::GrantV2::Navigation => GrantV2::Navigation,
      wt3::GrantV2::LocalTimezone => GrantV2::LocalTimezone,
      wt3::GrantV2::Timers => GrantV2::Timers,
      wt3::GrantV2::MediaControl => GrantV2::MediaControl,
      wt3::GrantV2::RpcIpc => GrantV2::RpcIpc,
      wt3::GrantV2::LocalNotifier => GrantV2::LocalNotifier,
      wt3::GrantV2::TelemetryPolicy => GrantV2::TelemetryPolicy,
      wt3::GrantV2::HttpFetch => GrantV2::HttpFetch,
      wt3::GrantV2::MessageActions => GrantV2::MessageActions,
      wt3::GrantV2::ReadStateActions => GrantV2::ReadStateActions,
      wt3::GrantV2::Keybind => GrantV2::Keybind,
      wt3::GrantV2::DownloadsWrite => GrantV2::DownloadsWrite,
      wt3::GrantV2::ClientPolicy => GrantV2::ClientPolicy,
   }
}
