//! Component Model ABI v2 (`@0.2.0` frozen and `@0.3.0`) instantiation,
//! verification, and core calls.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   atomic::AtomicU64,
};

use phencord_sdk::{
   types::{
      GatewayEvent,
      SettingValue,
      UiActionEvent,
      Verdict,
      VoiceDecision,
      VoiceEvent,
   },
   types_v2::PluginManifestV2,
};
use wasmtime::{
   Store,
   component::{
      Component,
      HasSelf,
      Instance,
      InstancePre,
      Linker,
   },
};

use crate::{
   backend::HostBackend,
   bindings_v2::{
      PluginV2 as PluginV2Frozen,
      base::PluginV2Base as PluginV2FrozenBase,
   },
   bindings_v3::{
      PluginV2 as PluginV3,
      base::PluginV2Base as PluginV3Base,
      exports::phencord::plugin0_3_0::{
         guest_async,
         guest_composer,
         guest_keybinds,
         guest_menus,
         guest_timers,
         guest_ui_tap,
         guest_urls,
      },
   },
   convert::{
      gateway_event_to_wit,
      setting_value_to_wit,
      ui_action_to_wit,
      verdict_from_wit,
      voice_decision_from_wit,
      voice_event_to_wit,
   },
   convert_v2::manifest_v2_from_wit,
   convert_v2_frozen::manifest_v2_to_v3,
   engine::{
      EngineRuntime,
      EpochWatchdog,
   },
   instance::{
      arm_call,
      arm_call_with_store,
      fmt_wt_err,
      new_verification_store,
      promote_verified_grants,
   },
   instance_v2_frozen::{
      FrozenV2Exports,
      load_frozen_v2_exports,
   },
   limits::{
      BUDGET_EVENT,
      BUDGET_HOT_VOICE,
      BUDGET_LIFECYCLE,
      BUDGET_MANIFEST,
   },
   manifest::{
      GrantSet,
      HostInitError,
      WitPackageVersion,
      cross_check_manifests_v2,
   },
   manifest_v2::detect_v2_wit_version,
   security_v2::gateway_event_budget,
   store_state::PluginStoreState,
};

/// Optional `guest-*@0.3.0` interface handles bound strictly for exported
/// interfaces.
#[derive(Default)]
pub(crate) struct V3OptionalExports {
   pub urls:     Option<guest_urls::Guest>,
   pub ui_tap:   Option<guest_ui_tap::Guest>,
   pub menus:    Option<guest_menus::Guest>,
   pub composer: Option<guest_composer::Guest>,
   pub async_cb: Option<guest_async::Guest>,
   pub timers:   Option<guest_timers::Guest>,
   pub keybinds: Option<guest_keybinds::Guest>,
}

pub(crate) enum V2OptionalExports {
   FrozenV2(FrozenV2Exports),
   V3(V3OptionalExports),
}

pub(crate) enum V2Base {
   FrozenV2(PluginV2FrozenBase),
   V3(PluginV3Base),
}

macro_rules! dispatch_base {
   ($base:expr, $method:ident ( $($arg:expr),* $(,)? )) => {
      match $base {
         V2Base::FrozenV2(b) => b.$method($($arg),*),
         V2Base::V3(b) => b.$method($($arg),*),
      }
   };
}

fn load_v3_optional_exports(
   pre: &InstancePre<PluginStoreState>,
   store: &mut Store<PluginStoreState>,
   instance: &Instance,
) -> wasmtime::Result<V3OptionalExports> {
   let comp = pre.component();
   let urls = if comp
      .get_export_index(None, "phencord:plugin/guest-urls@0.3.0")
      .is_some()
   {
      Some(guest_urls::GuestIndices::new(pre)?.load(&mut *store, instance)?)
   } else {
      None
   };
   let ui_tap = if comp
      .get_export_index(None, "phencord:plugin/guest-ui-tap@0.3.0")
      .is_some()
   {
      Some(guest_ui_tap::GuestIndices::new(pre)?.load(&mut *store, instance)?)
   } else {
      None
   };
   let menus = if comp
      .get_export_index(None, "phencord:plugin/guest-menus@0.3.0")
      .is_some()
   {
      Some(guest_menus::GuestIndices::new(pre)?.load(&mut *store, instance)?)
   } else {
      None
   };
   let composer = if comp
      .get_export_index(None, "phencord:plugin/guest-composer@0.3.0")
      .is_some()
   {
      Some(guest_composer::GuestIndices::new(pre)?.load(&mut *store, instance)?)
   } else {
      None
   };
   let async_cb = if comp
      .get_export_index(None, "phencord:plugin/guest-async@0.3.0")
      .is_some()
   {
      Some(guest_async::GuestIndices::new(pre)?.load(&mut *store, instance)?)
   } else {
      None
   };
   let timers = if comp
      .get_export_index(None, "phencord:plugin/guest-timers@0.3.0")
      .is_some()
   {
      Some(guest_timers::GuestIndices::new(pre)?.load(&mut *store, instance)?)
   } else {
      None
   };
   let keybinds = if comp
      .get_export_index(None, "phencord:plugin/guest-keybinds@0.3.0")
      .is_some()
   {
      Some(guest_keybinds::GuestIndices::new(pre)?.load(&mut *store, instance)?)
   } else {
      None
   };
   Ok(V3OptionalExports {
      urls,
      ui_tap,
      menus,
      composer,
      async_cb,
      timers,
      keybinds,
   })
}

pub(crate) struct ActiveInstanceV2 {
   pub(super) store:   Store<PluginStoreState>,
   pub(super) base:    V2Base,
   pub(super) exports: V2OptionalExports,
}

pub(crate) fn instantiate_and_verify_v2(
   runtime: &EngineRuntime,
   component: &Component,
   section_manifest: &PluginManifestV2,
   grants: GrantSet,
   backend: Arc<dyn HostBackend>,
   permission_denials: Arc<AtomicU64>,
   state_revision: Arc<AtomicU64>,
) -> Result<ActiveInstanceV2, (HostInitError, bool)> {
   let mut store = new_verification_store(
      &runtime.engine,
      section_manifest.base.id.clone(),
      backend,
      permission_denials,
      state_revision,
   );

   let ctype = component.component_type();
   let wit_ver = detect_v2_wit_version(
      ctype.imports(&runtime.engine).map(|(n, _)| n),
      ctype.exports(&runtime.engine).map(|(n, _)| n),
   );

   let mut linker: Linker<PluginStoreState> = Linker::new(&runtime.engine);
   match wit_ver {
      WitPackageVersion::V0_2 => PluginV2Frozen::add_to_linker::<_, HasSelf<_>>(&mut linker, |s| s),
      WitPackageVersion::V0_3 | WitPackageVersion::V0_1 => {
         PluginV3::add_to_linker::<_, HasSelf<_>>(&mut linker, |s| s)
      },
   }
   .map_err(|e| (HostInitError::Instantiate(fmt_wt_err(e)), false))?;

   let instance_pre = linker
      .instantiate_pre(component)
      .map_err(|e| (HostInitError::Instantiate(fmt_wt_err(e)), false))?;

   if let Err(e) = arm_call(&mut store, BUDGET_LIFECYCLE) {
      return Err((HostInitError::Instantiate(fmt_wt_err(e)), false));
   }
   let instance = {
      let _in_flight = runtime.watchdog.enter();
      instance_pre.instantiate(&mut store)
   }
   .map_err(|e| {
      (
         HostInitError::Trap(format!("v2 instantiate failed: {e:#}")),
         true,
      )
   })?;

   let (base, exports) = match wit_ver {
      WitPackageVersion::V0_2 => {
         let b = PluginV2FrozenBase::new(&mut store, &instance)
            .map_err(|e| (HostInitError::Instantiate(fmt_wt_err(e)), false))?;
         let ex = load_frozen_v2_exports(&instance_pre, &mut store, &instance)
            .map_err(|e| (HostInitError::Instantiate(fmt_wt_err(e)), false))?;
         (V2Base::FrozenV2(b), V2OptionalExports::FrozenV2(ex))
      },
      WitPackageVersion::V0_3 | WitPackageVersion::V0_1 => {
         let b = PluginV3Base::new(&mut store, &instance)
            .map_err(|e| (HostInitError::Instantiate(fmt_wt_err(e)), false))?;
         let ex = load_v3_optional_exports(&instance_pre, &mut store, &instance)
            .map_err(|e| (HostInitError::Instantiate(fmt_wt_err(e)), false))?;
         (V2Base::V3(b), V2OptionalExports::V3(ex))
      },
   };

   if let Err(e) = arm_call(&mut store, BUDGET_MANIFEST) {
      return Err((HostInitError::Instantiate(fmt_wt_err(e)), false));
   }
   let wit_manifest = {
      let _in_flight = runtime.watchdog.enter();
      match &base {
         V2Base::FrozenV2(b) => b.call_manifest_v2(&mut store).map(manifest_v2_to_v3),
         V2Base::V3(b) => b.call_manifest_v2(&mut store),
      }
   }
   .map_err(|e| {
      (
         HostInitError::Trap(format!("manifest-v2() trapped: {e:#}")),
         true,
      )
   })?;

   let runtime_manifest = manifest_v2_from_wit(wit_manifest);
   if let Err(err) = cross_check_manifests_v2(section_manifest, &runtime_manifest) {
      return Err((err, true));
   }

   promote_verified_grants(&mut store, grants);
   if let Err(e) = arm_call_with_store(&mut store, BUDGET_LIFECYCLE) {
      store.data_mut().cleanup_resources();
      return Err((HostInitError::Instantiate(fmt_wt_err(e)), false));
   }
   let enable_result = {
      let _in_flight = runtime.watchdog.enter();
      dispatch_base!(&base, call_enable(&mut store))
   };
   match enable_result {
      Ok(Ok(())) => {
         Ok(ActiveInstanceV2 {
            store,
            base,
            exports,
         })
      },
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

impl ActiveInstanceV2 {
   pub fn shutdown(mut self, watchdog: &EpochWatchdog) {
      if arm_call_with_store(&mut self.store, BUDGET_LIFECYCLE).is_ok() {
         let _in_flight = watchdog.enter();
         if let Err(err) = dispatch_base!(&self.base, call_disable(&mut self.store)) {
            log::warn!(
               "wasm v2 plugin `{}` disable() trapped: {err:#}",
               self.store.data().plugin_id
            );
         }
      }
      self.store.data_mut().cleanup_resources();
   }

   pub fn cleanup_after_trap(mut self) {
      self.store.data_mut().cleanup_resources();
   }

   pub fn call_on_setting_changed(
      &mut self,
      wd: &EpochWatchdog,
      key: &str,
      value: &SettingValue,
   ) -> Result<(), String> {
      arm_call_with_store(&mut self.store, BUDGET_LIFECYCLE).map_err(fmt_wt_err)?;
      let wit_val = setting_value_to_wit(value);
      let _g = wd.enter();
      dispatch_base!(
         &self.base,
         call_on_setting_changed(&mut self.store, key, &wit_val)
      )
      .map_err(fmt_wt_err)
   }

   pub fn call_on_gateway_event(
      &mut self,
      wd: &EpochWatchdog,
      event: &GatewayEvent,
   ) -> Result<(), String> {
      arm_call(&mut self.store, gateway_event_budget(event)).map_err(fmt_wt_err)?;
      let wit_ev = gateway_event_to_wit(event);
      let _g = wd.enter();
      dispatch_base!(&self.base, call_on_gateway_event(&mut self.store, &wit_ev))
         .map_err(fmt_wt_err)
   }

   pub fn call_on_outgoing_message(
      &mut self,
      wd: &EpochWatchdog,
      s: &str,
   ) -> Result<Verdict, String> {
      arm_call(&mut self.store, BUDGET_EVENT.reading(s.len())).map_err(fmt_wt_err)?;
      let _g = wd.enter();
      dispatch_base!(&self.base, call_on_outgoing_message(&mut self.store, s))
         .map(verdict_from_wit)
         .map_err(fmt_wt_err)
   }

   pub fn call_on_edit_message(&mut self, wd: &EpochWatchdog, s: &str) -> Result<Verdict, String> {
      arm_call(&mut self.store, BUDGET_EVENT.reading(s.len())).map_err(fmt_wt_err)?;
      let _g = wd.enter();
      dispatch_base!(&self.base, call_on_edit_message(&mut self.store, s))
         .map(verdict_from_wit)
         .map_err(fmt_wt_err)
   }

   pub fn call_on_incoming_message(
      &mut self,
      wd: &EpochWatchdog,
      s: &str,
   ) -> Result<Verdict, String> {
      arm_call_with_store(&mut self.store, BUDGET_EVENT.reading(s.len())).map_err(fmt_wt_err)?;
      let _g = wd.enter();
      dispatch_base!(&self.base, call_on_incoming_message(&mut self.store, s))
         .map(verdict_from_wit)
         .map_err(fmt_wt_err)
   }

   pub fn call_on_voice_event(
      &mut self,
      wd: &EpochWatchdog,
      event: &VoiceEvent,
   ) -> Result<VoiceDecision, String> {
      arm_call(&mut self.store, BUDGET_HOT_VOICE).map_err(fmt_wt_err)?;
      let wit_ev = voice_event_to_wit(event);
      let _g = wd.enter();
      dispatch_base!(&self.base, call_on_voice_event(&mut self.store, &wit_ev))
         .map(voice_decision_from_wit)
         .map_err(fmt_wt_err)
   }

   pub fn call_on_ui_action(
      &mut self,
      wd: &EpochWatchdog,
      action: &UiActionEvent,
   ) -> Result<(), String> {
      arm_call_with_store(&mut self.store, BUDGET_EVENT).map_err(fmt_wt_err)?;
      let wit_a = ui_action_to_wit(action);
      let _g = wd.enter();
      dispatch_base!(&self.base, call_on_ui_action(&mut self.store, &wit_a)).map_err(fmt_wt_err)
   }

   pub fn call_on_tick(&mut self, wd: &EpochWatchdog, now_ms: u64) -> Result<(), String> {
      arm_call_with_store(&mut self.store, BUDGET_EVENT).map_err(fmt_wt_err)?;
      let _g = wd.enter();
      dispatch_base!(&self.base, call_on_tick(&mut self.store, now_ms)).map_err(fmt_wt_err)
   }
}
