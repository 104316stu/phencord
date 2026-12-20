//! Zero-grant Pulley64 manifest extractor for packaged WebAssembly Components.

use std::{
   sync::{
      Arc,
      Condvar,
      Mutex,
   },
   thread::{
      self,
      JoinHandle,
   },
   time::{
      Duration,
      Instant,
   },
};

use anyhow::Result;
use phencord_sdk::{
   Grant,
   NumberRange,
   PluginManifest,
   SelectChoice,
   SelectSpec,
   SettingDef,
   SettingKind,
   StringSpec,
};
use wasmtime::{
   Config,
   Engine,
   Store,
   StoreLimits,
   StoreLimitsBuilder,
   component::{
      Component,
      HasSelf,
      Linker,
   },
};

use crate::{
   bindings::{
      Plugin,
      phencord::plugin::{
         host_gateway,
         host_log,
         host_messages,
         host_settings,
         host_store,
         host_time,
         host_ui,
         host_voice,
         types as wt,
      },
   },
   validate::validate_manifest,
};

pub(crate) const FUEL_MANIFEST: u64 = 1_000_000;
pub(crate) const HOSTCALL_FUEL_MANIFEST: usize = 256 * 1024;
pub(crate) const MAX_COMPONENT_HANDLES: usize = 256;
pub(crate) const MANIFEST_EPOCH_TIMEOUT: Duration = Duration::from_millis(500);
const MAX_MEMORY_BYTES: usize = 16 * 1024 * 1024;
const MAX_MEMORIES: usize = 2;
const MAX_TABLES: usize = 16;
const MAX_TABLE_ELEMENTS: usize = 10_000;
const MAX_INSTANCES: usize = 8;
const MAX_WASM_STACK_BYTES: usize = 256 * 1024;
const MEMORY_GROWTH_RESERVATION_BYTES: u64 = 1024 * 1024;

pub(crate) struct StubHost {
   pub(crate) limits: StoreLimits,
}

impl StubHost {
   pub(crate) fn new() -> Self {
      let limits = StoreLimitsBuilder::new()
         .memory_size(MAX_MEMORY_BYTES)
         .memories(MAX_MEMORIES)
         .tables(MAX_TABLES)
         .table_elements(MAX_TABLE_ELEMENTS)
         .instances(MAX_INSTANCES)
         .trap_on_grow_failure(true)
         .build();
      Self { limits }
   }
}

impl wt::Host for StubHost {}

impl host_log::Host for StubHost {
   fn log(&mut self, _level: wt::LogLevel, _message: String) {}
}

impl host_time::Host for StubHost {
   fn now_ms(&mut self) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn unix_ms(&mut self) -> Result<u64, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_settings::Host for StubHost {
   fn get_bool(&mut self, _key: String) -> Option<bool> {
      None
   }

   fn get_string(&mut self, _key: String) -> Option<String> {
      None
   }

   fn get_number(&mut self, _key: String) -> Option<f64> {
      None
   }
}

impl host_store::Host for StubHost {
   fn get(&mut self, _key: String) -> Result<Option<String>, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn set(&mut self, _key: String, _value: String) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn remove(&mut self, _key: String) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn clear(&mut self) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_gateway::Host for StubHost {
   fn current_user_id(&mut self) -> Result<Option<String>, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn is_own_account(&mut self, _user_id: String) -> Result<bool, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn is_foreign_user(&mut self, _user_id: String) -> Result<bool, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_messages::Host for StubHost {
   fn active_channel_id(&mut self) -> Result<Option<String>, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn active_guild_id(&mut self) -> Result<Option<String>, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn emit_local_notice(
      &mut self,
      _channel_id: String,
      _body: String,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_voice::Host for StubHost {
   fn set_call_idle_policy(
      &mut self,
      _suppress_dm_disconnect: bool,
      _suppress_afk_move: bool,
   ) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn set_notification_volume_scale(&mut self, _scale: Option<f32>) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn set_volume_boost(&mut self, _multiplier: Option<f64>) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn os_double_click_ms(&mut self) -> Result<Option<u64>, wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn request_streamer_mode(&mut self, _enable: bool) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn narrator_speak(&mut self, _utterance: wt::NarratorUtterance) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn narrator_stop(&mut self) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

impl host_ui::Host for StubHost {
   fn show_toast(&mut self, _title: String, _body: String) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn upsert_badge(&mut self, _badge: wt::UiBadge) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn remove_badge(&mut self, _id: String) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn upsert_panel_item(&mut self, _item: wt::UiPanelItem) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn remove_panel_item(&mut self, _id: String) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn register_menu_item(&mut self, _item: wt::UiMenuItem) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn unregister_menu_item(&mut self, _id: String) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn set_css(&mut self, _css: String) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn clear_css(&mut self) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn set_semantic_tokens(&mut self, _tokens: Vec<wt::ThemeToken>) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn clear_semantic_tokens(&mut self) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }

   fn request_refresh(&mut self) -> Result<(), wt::HostError> {
      Err(wt::HostError::PermissionDenied)
   }
}

pub(crate) fn wt_ctx(msg: &'static str, err: wasmtime::Error) -> anyhow::Error {
   anyhow::anyhow!("{msg}: {err:#}")
}

pub(crate) struct EpochTimer {
   shared: Arc<(Mutex<bool>, Condvar)>,
   handle: Option<JoinHandle<()>>,
}

impl EpochTimer {
   pub(crate) fn start(engine: Engine, timeout: Duration) -> Result<Self> {
      let shared = Arc::new((Mutex::new(false), Condvar::new()));
      let worker_shared = Arc::clone(&shared);
      let handle = thread::Builder::new()
         .name("phencord-build-epoch".to_owned())
         .spawn(move || {
            let deadline = Instant::now() + timeout;
            let (lock, cv) = &*worker_shared;
            let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !*done {
               let now = Instant::now();
               if now >= deadline {
                  engine.increment_epoch();
                  return;
               }
               let wait_for = deadline.saturating_duration_since(now);
               let (next, _) = cv
                  .wait_timeout(done, wait_for)
                  .unwrap_or_else(|e| e.into_inner());
               done = next;
            }
         })?;
      Ok(Self {
         shared,
         handle: Some(handle),
      })
   }
}

impl Drop for EpochTimer {
   fn drop(&mut self) {
      let (lock, cv) = &*self.shared;
      let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
      *done = true;
      cv.notify_all();
      drop(done);
      if let Some(handle) = self.handle.take() {
         let _ = handle.join();
      }
   }
}

pub(crate) fn build_manifest_engine() -> Result<Engine> {
   let mut cfg = Config::new();
   cfg.target("pulley64")
      .map_err(|e| wt_ctx("failed to configure pulley64 target", e))?;
   cfg.wasm_component_model(true);
   cfg.consume_fuel(true);
   cfg.epoch_interruption(true);
   cfg.signals_based_traps(false);
   cfg.memory_guard_size(0);
   cfg.memory_reservation(0);
   cfg.memory_reservation_for_growth(MEMORY_GROWTH_RESERVATION_BYTES);
   cfg.memory_init_cow(false);
   cfg.memory_guaranteed_dense_image_size(0);
   cfg.max_wasm_stack(MAX_WASM_STACK_BYTES);
   cfg.wasm_shared_everything_threads(false);
   cfg.wasm_memory64(false);
   cfg.wasm_relaxed_simd(false);
   cfg.wasm_multi_memory(false);
   cfg.wasm_tail_call(false);
   cfg.debug_info(false);
   Engine::new(&cfg).map_err(|e| {
      wt_ctx(
         "failed to initialize Pulley64 engine for manifest extraction",
         e,
      )
   })
}

/// Instantiates `component_wasm` inside a zero-grant Pulley64 sandbox and
/// returns its base manifest.
///
/// Auto-detects `@0.1.0` (`manifest`), frozen `@0.2.0`, and `@0.3.0`
/// (`manifest-v2`) components.
pub fn extract_manifest(component_wasm: &[u8]) -> Result<PluginManifest> {
   crate::manifest_extract_v2::extract_any_manifest(component_wasm).map(|m| m.into_base())
}

pub(crate) fn extract_v1_from_component(
   engine: &Engine,
   component: &Component,
) -> Result<PluginManifest> {
   let mut linker = Linker::new(engine);
   Plugin::add_to_linker::<_, HasSelf<_>>(&mut linker, |state| state)
      .map_err(|e| wt_ctx("failed to link zero-grant stub host imports", e))?;

   let mut store = Store::new(engine, StubHost::new());
   store.limiter(|state| &mut state.limits);
   store.set_hostcall_fuel(HOSTCALL_FUEL_MANIFEST);
   store.set_max_component_handles(MAX_COMPONENT_HANDLES);
   store.epoch_deadline_trap();
   store.set_epoch_deadline(1);
   store
      .set_fuel(FUEL_MANIFEST)
      .map_err(|e| wt_ctx("failed to set manifest extraction fuel budget", e))?;

   let _timer = EpochTimer::start(engine.clone(), MANIFEST_EPOCH_TIMEOUT)?;
   let instance = Plugin::instantiate(&mut store, component, &linker).map_err(|e| {
      wt_ctx(
         "failed to instantiate wasm component for manifest extraction",
         e,
      )
   })?;
   let raw = instance
      .call_manifest(&mut store)
      .map_err(|e| wt_ctx("component export `manifest()` trapped or failed", e))?;

   let manifest = convert_manifest(raw);
   validate_manifest(&manifest)?;
   Ok(manifest)
}

fn convert_grant(grant: wt::Grant) -> Grant {
   match grant {
      wt::Grant::Gateway => Grant::Gateway,
      wt::Grant::OutgoingMessage => Grant::OutgoingMessage,
      wt::Grant::EditMessage => Grant::EditMessage,
      wt::Grant::IncomingMessage => Grant::IncomingMessage,
      wt::Grant::DynamicTheme => Grant::DynamicTheme,
      wt::Grant::Notifications => Grant::Notifications,
      wt::Grant::LocalStore => Grant::LocalStore,
      wt::Grant::Sound => Grant::Sound,
      wt::Grant::VoiceVolume => Grant::VoiceVolume,
      wt::Grant::VoiceCallIdle => Grant::VoiceCallIdle,
      wt::Grant::VoiceJoin => Grant::VoiceJoin,
      wt::Grant::StreamerMode => Grant::StreamerMode,
      wt::Grant::Narrator => Grant::Narrator,
      wt::Grant::UiSurface => Grant::UiSurface,
      wt::Grant::Time => Grant::Time,
   }
}

fn convert_setting_def(def: wt::SettingDef) -> SettingDef {
   let kind = match def.kind {
      wt::SettingKind::BoolVal(v) => SettingKind::Bool(v),
      wt::SettingKind::SelectVal(spec) => {
         SettingKind::Select(SelectSpec {
            default_val: spec.default_val,
            options:     spec
               .options
               .into_iter()
               .map(|c| {
                  SelectChoice {
                     label: c.label,
                     value: c.value,
                  }
               })
               .collect(),
         })
      },
      wt::SettingKind::StringVal(spec) => {
         SettingKind::String(StringSpec {
            default_val: spec.default_val,
            placeholder: spec.placeholder,
         })
      },
      wt::SettingKind::NumberVal(range) => {
         SettingKind::Number(NumberRange {
            default_val: range.default_val,
            min:         range.min,
            max:         range.max,
            step:        range.step,
            unit:        range.unit,
         })
      },
   };
   SettingDef {
      key: def.key,
      label: def.label,
      description: def.description,
      kind,
      requires_restart: def.requires_restart,
   }
}

pub(crate) fn convert_manifest(raw: wt::PluginManifest) -> PluginManifest {
   PluginManifest {
      abi_version:      raw.abi_version,
      id:               raw.id,
      name:             raw.name,
      version:          raw.version,
      description:      raw.description,
      authors:          raw.authors,
      tags:             raw.tags,
      default_enabled:  raw.default_enabled,
      requires_restart: raw.requires_restart,
      dependencies:     raw.dependencies,
      needs:            raw.needs.into_iter().map(convert_grant).collect(),
      settings:         raw.settings.into_iter().map(convert_setting_def).collect(),
   }
}
