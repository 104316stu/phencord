//! Threads that start plugins and hand them messages, so that neither Discord's
//! `main()` nor its gateway client nor its UI thread waits for that.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   num::NonZeroUsize,
   sync::{
      Mutex,
      PoisonError,
      mpsc::{
         Receiver,
         SyncSender,
         TrySendError,
         sync_channel,
      },
   },
   thread,
   time::{
      Duration,
      Instant,
   },
};

use phencord_common::PhencordConfig;
use phencord_sdk::{
   types_v2::GrantV2,
   types_v2_system::TelemetryPolicy,
};
use phencord_wasm_host::WasmPluginHost;

use super::{
   bridge_get,
   enabled_ids_for_host,
   live::{
      self,
      StartPublisher,
   },
   registry::has_active_grant_v2,
   restart,
   sync_config,
   v2_backend_policy,
   worker::log_panic,
};

/// How often the worker publishes started plugins while it starts more.
const PUBLISH_INTERVAL: Duration = Duration::from_millis(30);
/// How long an update may take to compile plugins. The next start of Discord
/// compiles the rest.
const PRECOMPILE_LIMIT: Duration = Duration::from_secs(30);
const NO_TRACK_ID: &str = "noTrack";

/// Wakes the thread that hands messages to the plugins.
static EVENT_THREAD: Mutex<Option<SyncSender<()>>> = Mutex::new(None);

/// Half of the processors: Discord starts at the same time.
fn helper_threads(max: usize) -> usize {
   let processors = thread::available_parallelism().map_or(1, NonZeroUsize::get);
   (processors / 2).clamp(1, max)
}

/// Chooses the plugins to run during boot, before Discord has threads of its
/// own. Returns whether `phencord-wasm-worker` has to start some.
///
/// Their grants count from here on, so the hooks they need are attached during
/// boot, and `READY` waits for them.
pub(crate) fn choose_for_boot(cfg: &PhencordConfig) -> bool {
   let Some(lock) = bridge_get() else {
      return false;
   };
   restart::note_boot(cfg);
   let chosen = {
      let mut st = lock.lock().unwrap_or_else(PoisonError::into_inner);
      st.swap_config(cfg);
      let chosen = st.host.as_mut().is_some_and(|host| {
         let enabled = enabled_ids_for_host(host, cfg);
         let chosen = host.choose(&enabled);
         block_uploads_early(host, cfg);
         chosen
      });
      if chosen {
         st.publish_atomics();
      }
      chosen
   };
   if !chosen {
      sync_config(cfg);
      return false;
   }
   v2_backend_policy::flush_deferred_policy_side_effects();
   if has_active_grant_v2(GrantV2::UiTapLayout) || has_active_grant_v2(GrantV2::UiTapText) {
      crate::ui_tap::attach_at_boot();
   }
   if has_active_grant_v2(GrantV2::ContextMenus) {
      crate::menus::ensure_wasm_hooks(true, true, true);
   }
   true
}

/// Sets the policy of a chosen `NoTrack` for it. Discord may send its first
/// analytics before the plugin runs.
fn block_uploads_early(host: &WasmPluginHost, cfg: &PhencordConfig) {
   let sets_policy = host
      .manifest_v2(NO_TRACK_ID)
      .is_some_and(|m| m.needs_v2.contains(&GrantV2::TelemetryPolicy));
   if !sets_policy || !host.is_starting(NO_TRACK_ID) {
      return;
   }
   let policy = TelemetryPolicy {
      block_uploads:       cfg.plugin_setting_bool(NO_TRACK_ID, "disableAnalytics", true),
      block_crash_reports: !cfg.plugin_setting_bool(NO_TRACK_ID, "enableSentry", false),
   };
   let _ = v2_backend_policy::set_telemetry_policy(NO_TRACK_ID, Some(&policy));
}

/// Starts the chosen plugins on this thread. `go_on` runs after each and stops
/// with `false`, the next call goes on from there.
pub(super) fn start_chosen(mut go_on: impl FnMut() -> bool) {
   let Some(plugins) = live::get() else {
      return;
   };
   let started = Instant::now();
   let mut published = started;
   let publisher = StartPublisher::new(&plugins);
   let tried = plugins.start_chosen(helper_threads(6), || {
      if published.elapsed() >= PUBLISH_INTERVAL {
         publisher.publish();
         published = Instant::now();
      }
      hand_over_events();
      go_on()
   });
   publisher.finish();
   if tried == 0 {
      return;
   }
   log::info!(
      "wasm_plugins: started {tried} plugins in {:.1} ms",
      started.elapsed().as_secs_f64() * 1000.0
   );
   // Discord may show the window already and have no reason for a new frame.
   // Nobody can ask for one on Linux.
   crate::ui_tap::request_theme_repaint();
}

/// Compiles the plugins in use as an update brings them, by id, so that Discord
/// does not have to after the restart. `progress` gets how many are done, and
/// of how many.
pub(crate) fn precompile_update(
   update: BTreeMap<String, Vec<u8>>,
   progress: impl Fn(usize, usize) + Sync,
) {
   let Some(plugins) = live::get() else {
      return;
   };
   let began = Instant::now();
   let go_on = |done, total| {
      progress(done, total);
      began.elapsed() < PRECOMPILE_LIMIT
   };
   if let Err(err) = plugins.precompile(update, helper_threads(6), go_on) {
      log::warn!("wasm_plugins: the update is not compiled ahead: {err}");
   }
}

/// Has the waiting messages handed to the plugins.
pub(super) fn hand_over_events() {
   wake_event_thread();
   // Tests look at the plugins right afterwards.
   #[cfg(test)]
   wait_for_event_thread();
}

fn run_waiting_events() {
   if let Some(plugins) = live::get() {
      plugins.run_waiting_events(helper_threads(4));
      live::publish(&plugins);
      plugins.fold_session();
   }
}

/// Has the event thread hand over what waits, and publish what changed.
pub(super) fn wake_event_thread() {
   {
      let mut waker = EVENT_THREAD.lock().unwrap_or_else(PoisonError::into_inner);
      // A wake-up that is still queued comes after the event, too.
      if let Some(Ok(()) | Err(TrySendError::Full(()))) = waker.as_ref().map(|tx| tx.try_send(())) {
         return;
      }
      let (tx, rx) = sync_channel(1);
      let _ = tx.try_send(());
      let spawned = thread::Builder::new()
         .name("phencord-wasm-events".to_owned())
         .spawn(move || event_loop(&rx));
      match spawned {
         Ok(_) => {
            *waker = Some(tx);
            return;
         },
         Err(err) => {
            log::warn!("wasm_plugins: failed to spawn phencord-wasm-events: {err}");
            *waker = None;
         },
      }
   }
   run_waiting_events();
}

/// Returns after a run that began after the last wake-up.
#[cfg(test)]
fn wait_for_event_thread() {
   let waker = EVENT_THREAD
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone();
   if let Some(waker) = waker {
      // There is room for the first one once the run for the wake-up began, and
      // for the second one once that run ended.
      let _ = waker.send(());
      let _ = waker.send(());
   }
}

fn event_loop(rx: &Receiver<()>) {
   while rx.recv().is_ok() {
      log_panic("phencord-wasm-events", run_waiting_events);
   }
}
