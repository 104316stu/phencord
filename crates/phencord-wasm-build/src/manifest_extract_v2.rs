//! Zero-grant Pulley64 ABI v2 manifest extractor and v1/v2 auto-detection.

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
      PluginV2,
      base::PluginV2Base,
      phencord::plugin0_2_0::types_v2 as wt2,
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

#[path = "manifest_extract_v2_stubs.rs"] mod stubs;

/// Manifest extracted from either an `@0.1.0` or `@0.2.0` WebAssembly
/// Component.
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

/// Auto-detects v0.1 (`manifest`) vs v0.2 (`manifest-v2`) components and
/// extracts the manifest.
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
   let component = Component::from_binary(&engine, component_wasm).map_err(|e| {
      wt_ctx(
         "failed to compile wasm component for manifest extraction",
         e,
      )
   })?;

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
   let instance = instance_pre.instantiate(&mut store).map_err(|e| {
      wt_ctx(
         "failed to instantiate v2 wasm component for manifest extraction",
         e,
      )
   })?;
   let base = PluginV2Base::new(&mut store, &instance).map_err(|e| {
      wt_ctx(
         "failed to bind plugin-v2-base exports for manifest extraction",
         e,
      )
   })?;
   let raw = base
      .call_manifest_v2(&mut store)
      .map_err(|e| wt_ctx("component export `manifest-v2()` trapped or failed", e))?;

   let manifest = PluginManifestV2 {
      base:           convert_manifest(raw.base),
      needs_v2:       raw.needs_v2.into_iter().map(convert_grant_v2).collect(),
      gateway_events: raw.gateway_events,
      hooks:          convert_hooks(raw.hooks),
   };
   validate_manifest_v2(&manifest)?;
   Ok(manifest)
}

fn convert_hooks(raw: wt2::ImplementedHooks) -> ImplementedHooks {
   let mut out = ImplementedHooks::EMPTY;
   let map = [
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
      (
         wt2::ImplementedHooks::HTTP_RESPONSE,
         ImplementedHooks::HTTP_RESPONSE,
      ),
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
