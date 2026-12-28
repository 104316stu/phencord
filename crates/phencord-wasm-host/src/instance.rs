//! Component compilation, static import audit, instantiation, manifest
//! verification, and guarded calls.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   atomic::AtomicU64,
};

use phencord_sdk::types::PluginManifest;
use wasmtime::{
   Engine,
   Store,
   component::{
      Component,
      HasSelf,
      Linker,
   },
};

#[path = "instance_dispatch.rs"] mod dispatch;

use crate::{
   backend::HostBackend,
   bindings::Plugin,
   convert::manifest_from_wit,
   engine::{
      EngineRuntime,
      EpochWatchdog,
   },
   instance_v2::{
      ActiveInstanceV2,
      instantiate_and_verify_v2,
   },
   limits::{
      BUDGET_LIFECYCLE,
      BUDGET_MANIFEST,
      CallBudget,
      HOSTCALL_FUEL_BYTES,
      MAX_COMPONENT_HANDLES,
      MAX_STORE_TOTAL_BYTES,
      MAX_STORE_VALUE_BYTES,
   },
   manifest::{
      DiscoveredManifest,
      GrantSet,
      HostInitError,
      WitPackageVersion,
      cross_check_manifests,
      is_allowed_import,
      is_allowed_import_v2,
      is_allowed_import_v3,
   },
   manifest_v2::detect_v2_wit_version,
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

/// Compiles or maps portable component bytes for Pulley64 and enforces the
/// ABI-appropriate import allowlist.
pub(crate) fn compile_and_audit_for_abi(
   runtime: &EngineRuntime,
   wasm_bytes: &[u8],
   wasm_sha256: &[u8; 32],
   abi_version: u32,
) -> Result<Arc<Component>, HostInitError> {
   let engine = &runtime.engine;
   let component = match &runtime.code_files {
      Some(code_files) => code_files.load(engine, wasm_bytes, wasm_sha256),
      None => Component::from_binary(engine, wasm_bytes),
   }
   .map_err(|e| HostInitError::Compile(fmt_wt_err(e)))?;

   let ctype = component.component_type();
   let allow: fn(&str) -> bool = if abi_version >= 2 {
      match detect_v2_wit_version(
         ctype.imports(engine).map(|(n, _)| n),
         ctype.exports(engine).map(|(n, _)| n),
      ) {
         WitPackageVersion::V0_2 => is_allowed_import_v2,
         WitPackageVersion::V0_3 | WitPackageVersion::V0_1 => is_allowed_import_v3,
      }
   } else {
      is_allowed_import
   };
   for (import_name, _) in ctype.imports(engine) {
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

/// How much longer than its budget says a call may take on the clock.
const WAIT_FACTOR: u64 = 10;

pub(crate) fn arm_call(
   store: &mut Store<PluginStoreState>,
   budget: CallBudget,
) -> wasmtime::Result<()> {
   store.set_fuel(budget.fuel)?;
   // The fuel already ends a call that does too much. The clock also runs while
   // a busy PC lets the thread wait, which is not the fault of the plugin. And
   // the epoch may move on right after the call starts.
   store.set_epoch_deadline(budget.epoch_ticks * WAIT_FACTOR + 1);
   Ok(())
}

/// Same as [`arm_call`] for a call in which the plugin works through what it
/// saved: all of it when it starts or ends, else as much as one value may have.
pub(crate) fn arm_call_with_store(
   store: &mut Store<PluginStoreState>,
   budget: CallBudget,
) -> wasmtime::Result<()> {
   let most = if budget == BUDGET_LIFECYCLE {
      MAX_STORE_TOTAL_BYTES
   } else {
      MAX_STORE_VALUE_BYTES
   };
   let bytes = store.data_mut().saved_bytes().min(most);
   arm_call(store, budget.reading(bytes))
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
   if let Err(e) = arm_call_with_store(&mut store, BUDGET_LIFECYCLE) {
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
      if arm_call_with_store(&mut self.store, BUDGET_LIFECYCLE).is_ok() {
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
