//! Serialized background worker (`phencord-wasm-worker`) for coalescing WASM
//! rescans, config syncs, and circuit-breaker resets off Discord's UI thread.

#![forbid(unsafe_code)]

use std::sync::{
   Arc,
   Mutex,
   OnceLock,
   PoisonError,
   atomic::{
      AtomicU64,
      Ordering,
   },
   mpsc::{
      self,
      Receiver,
      Sender,
   },
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
   health::{
      self,
      HookState,
   },
};

use super::{
   background::start_chosen,
   bridge_get,
   paths_have_wasm_file,
   rescan_disk_no_apply,
   reset_breakers_only,
   resolve_batch_config,
   snapshot::{
      clear_ui_snapshot,
      ui_snapshot,
   },
   sync_config_inner,
};
use crate::plugins::api::HookCaps;

static CONFIG_GEN: AtomicU64 = AtomicU64::new(0);

/// Allocates a strictly monotonic configuration generation stamp used to reject
/// stale config snapshots across UI, watcher, and flush threads.
pub(crate) fn next_config_gen() -> u64 {
   CONFIG_GEN.fetch_add(1, Ordering::AcqRel) + 1
}

pub(super) enum WasmCmd {
   RescanDisk {
      paths: Box<PhencordPaths>,
      cfg:   Option<(u64, Arc<PhencordConfig>)>,
   },
   SyncConfig {
      gen: u64,
      cfg: Arc<PhencordConfig>,
   },
   ResetPlugin {
      id: String,
   },
   #[cfg(test)]
   Barrier(Sender<()>),
}

#[derive(Default)]
pub(super) struct CoalescedBatch {
   pub(super) rescan:   Option<PhencordPaths>,
   pub(super) cfg:      Option<(u64, Arc<PhencordConfig>)>,
   pub(super) resets:   Vec<String>,
   #[cfg(test)]
   pub(super) barriers: Vec<Sender<()>>,
}

impl CoalescedBatch {
   fn merge_cfg(&mut self, incoming: (u64, Arc<PhencordConfig>)) {
      match self.cfg {
         Some((cur_gen, _)) if incoming.0 < cur_gen => {},
         _ => self.cfg = Some(incoming),
      }
   }

   pub(super) fn push(&mut self, cmd: WasmCmd) {
      match cmd {
         WasmCmd::RescanDisk { paths, cfg } => {
            self.rescan = Some(*paths);
            if let Some(stamped) = cfg {
               self.merge_cfg(stamped);
            }
         },
         WasmCmd::SyncConfig { gen, cfg } => {
            self.merge_cfg((gen, cfg));
         },
         WasmCmd::ResetPlugin { id } => {
            if !self.resets.iter().any(|eid| eid == &id) {
               self.resets.push(id);
            }
         },
         #[cfg(test)]
         WasmCmd::Barrier(tx) => {
            self.barriers.push(tx);
         },
      }
   }
}

/// Coalesces a dequeued command with any immediately ready follow-ups so rapid
/// switch toggles or filesystem bursts execute once against final state.
pub(super) fn coalesce_cmds(
   first: WasmCmd,
   extra: impl IntoIterator<Item = WasmCmd>,
) -> CoalescedBatch {
   let mut batch = CoalescedBatch::default();
   batch.push(first);
   for cmd in extra {
      batch.push(cmd);
   }
   batch
}

static WORKER_TX: OnceLock<Mutex<Option<Sender<WasmCmd>>>> = OnceLock::new();

fn ensure_bus_caps_for_config(cfg: &PhencordConfig) {
   let mut bus_caps = crate::plugins::active_caps();
   if cfg.fake_nitro.enabled && crate::fakenitro::was_hooked_at_boot() {
      bus_caps = bus_caps.union(
         HookCaps::OUTGOING_MESSAGE
            .union(HookCaps::EDIT_MESSAGE)
            .union(HookCaps::INCOMING_MESSAGE),
      );
   }
   crate::plugin_bus::ensure_caps(bus_caps);
}

pub(super) fn execute_batch(batch: CoalescedBatch) {
   let (effective, should_sync) = resolve_batch_config(batch.cfg);
   let mut rescan_ok = false;
   let mut need_theme_repaint = false;
   let mut need_ui_refresh = false;

   if let Some(paths) = batch.rescan {
      let (shadowed_changed, dt_changed, ok) = rescan_disk_no_apply(&paths);
      rescan_ok = ok;
      need_theme_repaint |= dt_changed;
      need_ui_refresh = true;
      if ok && shadowed_changed {
         if let Some((_, ref cfg)) = effective {
            crate::plugins::apply_native_config(cfg);
         } else {
            crate::plugins::apply_native_config(&PhencordConfig::default());
         }
      }
   }

   if !batch.resets.is_empty() {
      reset_breakers_only(&batch.resets);
      need_ui_refresh = true;
   }

   if should_sync || rescan_ok || !batch.resets.is_empty() {
      let (eff_gen, eff_cfg) =
         effective.unwrap_or_else(|| (0, Arc::new(PhencordConfig::default())));
      let (snap_changed, sync_dt_changed) = sync_config_inner(&eff_cfg, eff_gen, false);
      ensure_bus_caps_for_config(&eff_cfg);
      need_theme_repaint |= sync_dt_changed;
      need_ui_refresh |= snap_changed;
   }

   if need_theme_repaint {
      crate::ui_tap::request_theme_repaint();
   }
   if need_ui_refresh {
      crate::native_input::schedule_ui_refresh();
   }
}

/// Runs `f` and logs its panic under the name of the thread.
pub(super) fn log_panic(thread: &str, f: impl FnOnce()) {
   if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
      let msg = payload
         .downcast_ref::<&str>()
         .copied()
         .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
         .unwrap_or("non-string panic payload");
      log::error!("wasm_plugins: {thread} panicked: {msg}");
   }
}

fn worker_loop(rx: Receiver<WasmCmd>) {
   let mut newer = None;
   #[cfg(test)]
   let mut barriers = Vec::new();
   while let Some(first) = newer.take().or_else(|| rx.recv().ok()) {
      let mut extra = Vec::new();
      while let Ok(next) = rx.try_recv() {
         extra.push(next);
      }
      #[allow(unused_mut)]
      let mut batch = coalesce_cmds(first, extra);
      #[cfg(test)]
      barriers.append(&mut batch.barriers);
      log_panic("phencord-wasm-worker", || {
         execute_batch(batch);
         // A command that comes meanwhile goes first, and what is left to start
         // follows it.
         start_chosen(|| {
            newer = rx.try_recv().ok();
            newer.is_none()
         });
      });
      #[cfg(test)]
      if newer.is_none() {
         for tx in barriers.drain(..) {
            let _ = tx.send(());
         }
      }
   }
}

fn enqueue(mut cmd: WasmCmd) {
   let slot = WORKER_TX.get_or_init(|| Mutex::new(None));
   let mut guard = slot.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(tx) = guard.as_ref() {
      match tx.send(cmd) {
         Ok(()) => return,
         Err(err) => cmd = err.0,
      }
   }
   let (tx, rx) = mpsc::channel();
   let _ = tx.send(cmd);
   match std::thread::Builder::new()
      .name("phencord-wasm-worker".to_owned())
      .spawn(move || worker_loop(rx))
   {
      Ok(_) => *guard = Some(tx),
      Err(err) => {
         log::warn!("wasm_plugins: failed to spawn phencord-wasm-worker: {err}");
         *guard = None;
      },
   }
}

/// Schedules an asynchronous `.wasm` directory rescan and config sync off
/// Discord's UI thread. Keeps zero worker threads when `plugins_dir` is empty
/// and the bridge was never initialized.
///
/// Pass `cfg = None` to keep the last known good in-memory config (e.g. when
/// `config.json` fails to parse during a `PLUGINS`-only watcher flush).
pub(crate) fn enqueue_rescan(paths: PhencordPaths, cfg: Option<(u64, Arc<PhencordConfig>)>) {
   if WORKER_TX.get().is_none() && bridge_get().is_none() && !paths_have_wasm_file(&paths) {
      clear_ui_snapshot();
      health::set_subsystem(
         "wasm_plugins",
         HookState::Skipped,
         "no .wasm plugins found (0 engine bytes)",
      );
      return;
   }
   enqueue(WasmCmd::RescanDisk {
      paths: Box::new(paths),
      cfg,
   });
}

/// Schedules an asynchronous WASM config/settings synchronization off Discord's
/// UI thread. Avoids spawning the worker when no `.wasm` plugins are known.
pub(crate) fn enqueue_sync_config(gen: u64, cfg: Arc<PhencordConfig>) {
   if WORKER_TX.get().is_none() && bridge_get().is_none() && ui_snapshot().plugins.is_empty() {
      return;
   }
   enqueue(WasmCmd::SyncConfig { gen, cfg });
}

/// Schedules a circuit-breaker reset for `id` on `phencord-wasm-worker`,
/// reconciling afterward against the newest authoritative config.
pub(crate) fn request_reset(id: String) {
   if bridge_get().is_none() {
      return;
   }
   enqueue(WasmCmd::ResetPlugin { id });
}

#[cfg(test)]
pub(crate) fn drain_worker_for_tests() {
   let Some(slot) = WORKER_TX.get() else {
      return;
   };
   let tx = slot.lock().unwrap_or_else(PoisonError::into_inner).clone();
   let Some(tx) = tx else {
      return;
   };
   let (done_tx, done_rx) = mpsc::channel();
   if tx.send(WasmCmd::Barrier(done_tx)).is_ok() {
      let _ = done_rx.recv_timeout(std::time::Duration::from_secs(5));
   }
}
