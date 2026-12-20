//! Component compilation, static import audit, instantiation, manifest
//! verification, and guarded calls.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   atomic::AtomicU64,
};

use phencord_sdk::{
   types::{
      GatewayEvent,
      HostError,
      PluginManifest,
      SettingValue,
      UiActionEvent,
      Verdict,
      VoiceDecision,
      VoiceEvent,
   },
   types_v2::{
      OpenUrlRequest,
      UrlVerdict,
   },
   types_v2_rest::{
      AttachmentPayload,
      PickerSendEvent,
      PickerVerdict,
      RestInterceptEvent,
      RestResponse,
      StoreSnapshotEntry,
   },
   types_v2_ui::{
      DynamicMenuItem,
      MenuTarget,
      UiMouseEvent,
      UiMouseVerdict,
      UiNodeSnapshot,
      UiOp,
      UiTextOp,
      UiTextSnapshot,
   },
};
use wasmtime::{
   Engine,
   Store,
   component::{
      Component,
      HasSelf,
      Linker,
   },
};

use crate::{
   backend::HostBackend,
   bindings::Plugin,
   convert::{
      gateway_event_to_wit,
      manifest_from_wit,
      setting_value_to_wit,
      ui_action_to_wit,
      verdict_from_wit,
      voice_decision_from_wit,
      voice_event_to_wit,
   },
   engine::{
      EngineRuntime,
      EpochWatchdog,
   },
   instance_v2::{
      ActiveInstanceV2,
      instantiate_and_verify_v2,
   },
   limits::{
      BUDGET_EVENT,
      BUDGET_HOT_VOICE,
      BUDGET_LIFECYCLE,
      BUDGET_MANIFEST,
      CallBudget,
      HOSTCALL_FUEL_BYTES,
      MAX_COMPONENT_HANDLES,
   },
   manifest::{
      DiscoveredManifest,
      GrantSet,
      HostInitError,
      cross_check_manifests,
      is_allowed_import,
      is_allowed_import_v2,
   },
   store_state::PluginStoreState,
};

/// Live instantiated WASM component (either frozen `@0.1.0` or additive
/// `@0.2.0`).
pub(crate) enum ActiveInstance {
   V1(Box<ActiveInstanceV1>),
   V2(Box<ActiveInstanceV2>),
}

pub(crate) struct ActiveInstanceV1 {
   store:    Store<PluginStoreState>,
   bindings: Plugin,
}

pub(crate) fn fmt_wt_err(err: wasmtime::Error) -> String {
   format!("{err:#}")
}

/// Compiles portable component bytes for Pulley64 and enforces the
/// ABI-appropriate import allowlist.
pub(crate) fn compile_and_audit_for_abi(
   engine: &Engine,
   wasm_bytes: &[u8],
   abi_version: u32,
) -> Result<Arc<Component>, HostInitError> {
   let component = Component::from_binary(engine, wasm_bytes)
      .map_err(|e| HostInitError::Compile(fmt_wt_err(e)))?;

   let allow: fn(&str) -> bool = if abi_version >= 2 {
      is_allowed_import_v2
   } else {
      is_allowed_import
   };
   for (import_name, _) in component.component_type().imports(engine) {
      if !allow(import_name) {
         return Err(HostInitError::DisallowedImport(import_name.to_owned()));
      }
   }

   Ok(Arc::new(component))
}

pub(crate) fn new_verification_store(
   engine: &Engine,
   plugin_id: String,
   backend: Arc<dyn HostBackend>,
   permission_denials: Arc<AtomicU64>,
   state_revision: Arc<AtomicU64>,
) -> Store<PluginStoreState> {
   let mut state = PluginStoreState::new(plugin_id, GrantSet::EMPTY, backend, permission_denials);
   state.state_revision = state_revision;
   let mut store = Store::new(engine, state);
   store.limiter(|s| &mut s.limits);
   store.epoch_deadline_trap();
   store.set_hostcall_fuel(HOSTCALL_FUEL_BYTES);
   store.set_max_component_handles(MAX_COMPONENT_HANDLES);
   store
}

pub(crate) fn promote_verified_grants(store: &mut Store<PluginStoreState>, grants: GrantSet) {
   let data = store.data_mut();
   data.grants = grants;
   data.revoke_on_drop = true;
}

pub(crate) fn arm_call(
   store: &mut Store<PluginStoreState>,
   budget: CallBudget,
) -> wasmtime::Result<()> {
   store.set_fuel(budget.fuel)?;
   store.set_epoch_deadline(budget.epoch_ticks);
   Ok(())
}

/// Instantiates either a v0.1 or v0.2 component, verifies its manifest, and
/// calls `enable()`.
pub(crate) fn instantiate_and_verify_discovered(
   runtime: &EngineRuntime,
   component: &Component,
   discovered: &DiscoveredManifest,
   grants: GrantSet,
   backend: Arc<dyn HostBackend>,
   permission_denials: Arc<AtomicU64>,
   state_revision: Arc<AtomicU64>,
) -> Result<ActiveInstance, (HostInitError, bool)> {
   match discovered {
      DiscoveredManifest::V1(manifest) => {
         instantiate_and_verify_v1(
            runtime,
            component,
            manifest,
            grants,
            backend,
            permission_denials,
            state_revision,
         )
         .map(|i| ActiveInstance::V1(Box::new(i)))
      },
      DiscoveredManifest::V2(manifest_v2) => {
         instantiate_and_verify_v2(
            runtime,
            component,
            manifest_v2,
            grants,
            backend,
            permission_denials,
            state_revision,
         )
         .map(|i| ActiveInstance::V2(Box::new(i)))
      },
   }
}

fn instantiate_and_verify_v1(
   runtime: &EngineRuntime,
   component: &Component,
   section_manifest: &PluginManifest,
   grants: GrantSet,
   backend: Arc<dyn HostBackend>,
   permission_denials: Arc<AtomicU64>,
   state_revision: Arc<AtomicU64>,
) -> Result<ActiveInstanceV1, (HostInitError, bool)> {
   let mut store = new_verification_store(
      &runtime.engine,
      section_manifest.id.clone(),
      backend,
      permission_denials,
      state_revision,
   );

   let mut linker: Linker<PluginStoreState> = Linker::new(&runtime.engine);
   Plugin::add_to_linker::<_, HasSelf<_>>(&mut linker, |s| s)
      .map_err(|e| (HostInitError::Instantiate(fmt_wt_err(e)), false))?;

   if let Err(e) = arm_call(&mut store, BUDGET_LIFECYCLE) {
      return Err((HostInitError::Instantiate(fmt_wt_err(e)), false));
   }
   let bindings = {
      let _in_flight = runtime.watchdog.enter();
      Plugin::instantiate(&mut store, component, &linker)
   }
   .map_err(|e| {
      (
         HostInitError::Trap(format!("instantiate failed: {e:#}")),
         true,
      )
   })?;

   if let Err(e) = arm_call(&mut store, BUDGET_MANIFEST) {
      return Err((HostInitError::Instantiate(fmt_wt_err(e)), false));
   }
   let wit_manifest = {
      let _in_flight = runtime.watchdog.enter();
      bindings.call_manifest(&mut store)
   }
   .map_err(|e| {
      (
         HostInitError::Trap(format!("manifest() trapped: {e:#}")),
         true,
      )
   })?;

   let runtime_manifest = manifest_from_wit(wit_manifest);
   if let Err(err) = cross_check_manifests(section_manifest, &runtime_manifest) {
      return Err((err, true));
   }

   promote_verified_grants(&mut store, grants);
   if let Err(e) = arm_call(&mut store, BUDGET_LIFECYCLE) {
      store.data_mut().cleanup_resources();
      return Err((HostInitError::Instantiate(fmt_wt_err(e)), false));
   }
   let enable_result = {
      let _in_flight = runtime.watchdog.enter();
      bindings.call_enable(&mut store)
   };
   match enable_result {
      Ok(Ok(())) => Ok(ActiveInstanceV1 { store, bindings }),
      Ok(Err(msg)) => {
         store.data_mut().cleanup_resources();
         Err((HostInitError::EnableFailed(msg), false))
      },
      Err(trap) => {
         store.data_mut().cleanup_resources();
         Err((
            HostInitError::Trap(format!("enable() trapped: {trap:#}")),
            true,
         ))
      },
   }
}

impl ActiveInstanceV1 {
   fn shutdown(mut self, watchdog: &EpochWatchdog) {
      if arm_call(&mut self.store, BUDGET_LIFECYCLE).is_ok() {
         let _in_flight = watchdog.enter();
         if let Err(err) = self.bindings.call_disable(&mut self.store) {
            log::warn!(
               "wasm plugin `{}` disable() trapped: {err:#}",
               self.store.data().plugin_id
            );
         }
      }
      self.store.data_mut().cleanup_resources();
   }

   fn cleanup_after_trap(mut self) {
      self.store.data_mut().cleanup_resources();
   }
}

impl ActiveInstance {
   pub fn shutdown(self, watchdog: &EpochWatchdog) {
      match self {
         Self::V1(i) => i.shutdown(watchdog),
         Self::V2(i) => i.shutdown(watchdog),
      }
   }

   pub fn cleanup_after_trap(self) {
      match self {
         Self::V1(i) => i.cleanup_after_trap(),
         Self::V2(i) => i.cleanup_after_trap(),
      }
   }

   pub fn call_on_setting_changed(
      &mut self,
      wd: &EpochWatchdog,
      key: &str,
      value: &SettingValue,
   ) -> Result<(), String> {
      match self {
         Self::V1(i) => {
            arm_call(&mut i.store, BUDGET_LIFECYCLE).map_err(fmt_wt_err)?;
            let wit_val = setting_value_to_wit(value);
            let _g = wd.enter();
            i.bindings
               .call_on_setting_changed(&mut i.store, key, &wit_val)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_setting_changed(wd, key, value),
      }
   }

   pub fn call_on_gateway_event(
      &mut self,
      wd: &EpochWatchdog,
      event: &GatewayEvent,
   ) -> Result<(), String> {
      match self {
         Self::V1(i) => {
            arm_call(&mut i.store, BUDGET_EVENT).map_err(fmt_wt_err)?;
            let wit_ev = gateway_event_to_wit(event);
            let _g = wd.enter();
            i.bindings
               .call_on_gateway_event(&mut i.store, &wit_ev)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_gateway_event(wd, event),
      }
   }

   pub fn call_on_outgoing_message(
      &mut self,
      wd: &EpochWatchdog,
      s: &str,
   ) -> Result<Verdict, String> {
      match self {
         Self::V1(i) => {
            arm_call(&mut i.store, BUDGET_EVENT).map_err(fmt_wt_err)?;
            let _g = wd.enter();
            i.bindings
               .call_on_outgoing_message(&mut i.store, s)
               .map(verdict_from_wit)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_outgoing_message(wd, s),
      }
   }

   pub fn call_on_edit_message(&mut self, wd: &EpochWatchdog, s: &str) -> Result<Verdict, String> {
      match self {
         Self::V1(i) => {
            arm_call(&mut i.store, BUDGET_EVENT).map_err(fmt_wt_err)?;
            let _g = wd.enter();
            i.bindings
               .call_on_edit_message(&mut i.store, s)
               .map(verdict_from_wit)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_edit_message(wd, s),
      }
   }

   pub fn call_on_incoming_message(
      &mut self,
      wd: &EpochWatchdog,
      s: &str,
   ) -> Result<Verdict, String> {
      match self {
         Self::V1(i) => {
            arm_call(&mut i.store, BUDGET_EVENT).map_err(fmt_wt_err)?;
            let _g = wd.enter();
            i.bindings
               .call_on_incoming_message(&mut i.store, s)
               .map(verdict_from_wit)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_incoming_message(wd, s),
      }
   }

   pub fn call_on_voice_event(
      &mut self,
      wd: &EpochWatchdog,
      event: &VoiceEvent,
   ) -> Result<VoiceDecision, String> {
      match self {
         Self::V1(i) => {
            arm_call(&mut i.store, BUDGET_HOT_VOICE).map_err(fmt_wt_err)?;
            let wit_ev = voice_event_to_wit(event);
            let _g = wd.enter();
            i.bindings
               .call_on_voice_event(&mut i.store, &wit_ev)
               .map(voice_decision_from_wit)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_voice_event(wd, event),
      }
   }

   pub fn call_on_ui_action(
      &mut self,
      wd: &EpochWatchdog,
      action: &UiActionEvent,
   ) -> Result<(), String> {
      match self {
         Self::V1(i) => {
            arm_call(&mut i.store, BUDGET_EVENT).map_err(fmt_wt_err)?;
            let wit_a = ui_action_to_wit(action);
            let _g = wd.enter();
            i.bindings
               .call_on_ui_action(&mut i.store, &wit_a)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_ui_action(wd, action),
      }
   }

   pub fn call_on_tick(&mut self, wd: &EpochWatchdog, now_ms: u64) -> Result<(), String> {
      match self {
         Self::V1(i) => {
            arm_call(&mut i.store, BUDGET_EVENT).map_err(fmt_wt_err)?;
            let _g = wd.enter();
            i.bindings
               .call_on_tick(&mut i.store, now_ms)
               .map_err(fmt_wt_err)
         },
         Self::V2(i) => i.call_on_tick(wd, now_ms),
      }
   }

   pub fn call_evaluate_open_url(
      &mut self,
      wd: &EpochWatchdog,
      req: &OpenUrlRequest,
   ) -> Result<UrlVerdict, String> {
      match self {
         Self::V1(_) => Ok(UrlVerdict::Pass),
         Self::V2(i) => i.call_evaluate_open_url(wd, req),
      }
   }
   pub fn call_on_ui(
      &mut self,
      wd: &EpochWatchdog,
      node: &UiNodeSnapshot,
   ) -> Result<Vec<UiOp>, String> {
      match self {
         Self::V1(_) => Ok(Vec::new()),
         Self::V2(i) => i.call_on_ui(wd, node),
      }
   }
   pub fn call_on_ui_text(
      &mut self,
      wd: &EpochWatchdog,
      snap: &UiTextSnapshot,
   ) -> Result<Vec<UiTextOp>, String> {
      match self {
         Self::V1(_) => Ok(Vec::new()),
         Self::V2(i) => i.call_on_ui_text(wd, snap),
      }
   }
   pub fn call_on_ui_mouse_action(
      &mut self,
      wd: &EpochWatchdog,
      ev: &UiMouseEvent,
   ) -> Result<UiMouseVerdict, String> {
      match self {
         Self::V1(_) => Ok(UiMouseVerdict::default()),
         Self::V2(i) => i.call_on_ui_mouse_action(wd, ev),
      }
   }
   pub fn call_build_menu_items(
      &mut self,
      wd: &EpochWatchdog,
      t: &MenuTarget,
   ) -> Result<Vec<DynamicMenuItem>, String> {
      match self {
         Self::V1(_) => Ok(Vec::new()),
         Self::V2(i) => i.call_build_menu_items(wd, t),
      }
   }
   pub fn call_on_menu_click(
      &mut self,
      wd: &EpochWatchdog,
      item_id: &str,
      t: &MenuTarget,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_menu_click(wd, item_id, t),
      }
   }
   pub fn call_on_picker_send(
      &mut self,
      wd: &EpochWatchdog,
      ev: &PickerSendEvent,
   ) -> Result<PickerVerdict, String> {
      match self {
         Self::V1(_) => Ok(PickerVerdict::Pass),
         Self::V2(i) => i.call_on_picker_send(wd, ev),
      }
   }
   pub fn call_rewrite_upload_filename(
      &mut self,
      wd: &EpochWatchdog,
      name: &str,
   ) -> Result<Option<String>, String> {
      match self {
         Self::V1(_) => Ok(None),
         Self::V2(i) => i.call_rewrite_upload_filename(wd, name),
      }
   }
   pub fn call_on_rest_response(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      res: Result<&RestResponse, HostError>,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_rest_response(wd, req_id, res),
      }
   }
   pub fn call_on_rest_intercept(
      &mut self,
      wd: &EpochWatchdog,
      ev: &RestInterceptEvent,
   ) -> Result<Verdict, String> {
      match self {
         Self::V1(_) => Ok(Verdict::Pass),
         Self::V2(i) => i.call_on_rest_intercept(wd, ev),
      }
   }
   pub fn call_on_attachment_response(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      res: Result<&AttachmentPayload, HostError>,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_attachment_response(wd, req_id, res),
      }
   }
   pub fn call_on_store_response(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_store_response(wd, req_id, res),
      }
   }
   pub fn call_on_composer_text(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      text: Option<&str>,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_composer_text(wd, req_id, text),
      }
   }
   pub fn call_on_visible_channel(
      &mut self,
      wd: &EpochWatchdog,
      req_id: u64,
      ch: Option<&str>,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_visible_channel(wd, req_id, ch),
      }
   }
   pub fn call_on_timer(
      &mut self,
      wd: &EpochWatchdog,
      timer_id: u64,
      now_ms: u64,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_timer(wd, timer_id, now_ms),
      }
   }
   pub fn call_on_http_response(
      &mut self,
      wd: &EpochWatchdog,
      ev: &phencord_sdk::types_v2_wave3::HttpResponseEvent,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_http_response(wd, ev),
      }
   }
   pub fn call_on_keybind(
      &mut self,
      wd: &EpochWatchdog,
      ev: &phencord_sdk::types_v2_wave3::KeybindEvent,
   ) -> Result<(), String> {
      match self {
         Self::V1(_) => Ok(()),
         Self::V2(i) => i.call_on_keybind(wd, ev),
      }
   }
}
