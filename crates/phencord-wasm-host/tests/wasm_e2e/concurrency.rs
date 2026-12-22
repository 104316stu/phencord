//! End-to-end tests for plugins that start and take gateway events while other
//! threads call them.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeSet,
   sync::{
      Arc,
      mpsc::channel,
   },
   thread,
   time::Duration,
};

use phencord_sdk::{
   types::GatewayEvent,
   types_v2::{
      OpenUrlRequest,
      UrlVerdict,
   },
   types_v2_ui::{
      UiNodeSnapshot,
      UiOp,
   },
};
use phencord_wasm_host::{
   LivePlugins,
   MockHostBackend,
   PluginHealth,
   WasmPluginHost,
};

use crate::helpers::fixtures;

const V1: &str = "faultyPlugin";
const V2: &str = "faultyPluginV2";

fn host_with(wasm: &[Vec<u8>]) -> (WasmPluginHost, Arc<MockHostBackend>) {
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);
   for bytes in wasm {
      host.register_wasm_bytes(bytes.clone()).expect("register");
   }
   (host, backend)
}

fn both_faulty() -> (WasmPluginHost, Arc<MockHostBackend>) {
   host_with(&[
      fixtures().faulty_bytes.clone(),
      fixtures().faulty_v2_bytes.clone(),
   ])
}

fn ids(ids: &[&str]) -> BTreeSet<String> {
   ids.iter().map(|id| (*id).to_owned()).collect()
}

fn event(name: &str, payload_json: impl Into<String>) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload_json.into(),
      current_user_id: None,
   }
}

/// An event only [`V2`] subscribes to besides [`V1`], which gets all of them.
fn command(command: &str) -> GatewayEvent {
   event("SESSIONS_REPLACE", command)
}

fn long_event(name: &str) -> GatewayEvent {
   event(name, "x".repeat(64 * 1024))
}

fn frame(plugins: &LivePlugins) -> Vec<UiOp> {
   let node = UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some("msg".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   };
   plugins.dispatch_ui(V2, &node, &mut 0)
}

fn open_url(plugins: &LivePlugins) -> UrlVerdict {
   plugins.dispatch_open_url(&OpenUrlRequest {
      url:    "https://example.com/".to_owned(),
      scheme: "https".to_owned(),
      host:   Some("example.com".to_owned()),
   })
}

fn epic() -> UrlVerdict {
   UrlVerdict::Rewrite("com.epicgames.launcher://apps/fn".to_owned())
}

/// Runs `f` on a thread of its own, and fails instead of hanging when it waits
/// for something this test holds up.
fn without_waiting<R: Send + 'static>(
   plugins: &Arc<LivePlugins>,
   f: impl FnOnce(&LivePlugins) -> R + Send + 'static,
) -> R {
   let plugins = Arc::clone(plugins);
   let (tx, rx) = channel();
   thread::spawn(move || tx.send(f(&plugins)));
   rx.recv_timeout(Duration::from_secs(20))
      .expect("the call waits for a busy plugin")
}

#[test]
fn busy_plugin_holds_up_neither_other_plugins_nor_frames() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V1, V2]));
   host.dispatch_gateway_event(&command("set_ui_ok"));
   host.dispatch_gateway_event(&command("set_url_epic"));
   let plugins = Arc::clone(host.live());
   assert_eq!(frame(&plugins).len(), 1);

   // `V1` alone takes this event and is stuck in it.
   let (entered, release) = backend.hold_next_event();
   assert!(plugins.queue_gateway_event(long_event("ok")));
   let events = {
      let plugins = Arc::clone(&plugins);
      thread::spawn(move || plugins.run_waiting_events(2))
   };
   entered.recv().unwrap();
   assert_eq!(without_waiting(&plugins, open_url), epic());
   assert_eq!(without_waiting(&plugins, frame).len(), 1);
   drop(release);
   events.join().unwrap();
   // `V1` draws nothing, nobody missed a frame.
   assert_eq!(backend.snapshot().refreshes, Vec::<String>::new());

   // `V2` is stuck: a frame goes on without it, and one more follows.
   host.disable_plugin(V1);
   let (entered, release) = backend.hold_next_event();
   assert!(plugins.queue_gateway_event(long_event("SESSIONS_REPLACE")));
   let events = {
      let plugins = Arc::clone(&plugins);
      thread::spawn(move || plugins.run_waiting_events(2))
   };
   entered.recv().unwrap();
   assert_eq!(without_waiting(&plugins, frame), Vec::new());
   assert_eq!(backend.snapshot().refreshes, Vec::<String>::new());
   drop(release);
   events.join().unwrap();
   assert_eq!(backend.snapshot().refreshes, [V2]);
   assert_eq!(frame(&plugins).len(), 1);
}

#[test]
fn hook_calls_come_after_the_events_before_them() {
   let (mut host, _backend) = both_faulty();
   host.sync_enabled(&ids(&[V2]));
   assert_eq!(open_url(&host), UrlVerdict::Pass);

   assert!(host.queue_gateway_event(command("set_url_file")));
   assert!(host.queue_gateway_event(command("set_url_epic")));
   assert_eq!(open_url(&host), epic());

   assert_eq!(frame(&host), Vec::new());
   assert!(host.queue_gateway_event(command("set_ui_ok")));
   assert_eq!(frame(&host).len(), 1);
}

#[test]
fn frame_does_not_wait_for_long_events_nobody_took_yet() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V2]));
   host.dispatch_gateway_event(&command("set_ui_ok"));

   assert!(host.queue_gateway_event(long_event("SESSIONS_REPLACE")));
   let (entered, release) = backend.hold_next_event();
   // Were the frame to take the events, it would be stuck in the first one.
   assert_eq!(without_waiting(host.live(), frame).len(), 1);
   assert!(entered.try_recv().is_err());
   drop(release);
   host.run_waiting_events(1);
   assert_eq!(backend.snapshot().refreshes, [V2]);
}

#[test]
fn events_wait_for_a_chosen_plugin_until_it_runs() {
   let (mut host, _backend) = both_faulty();
   assert!(!host.queue_gateway_event(command("set_url_epic")), "off");
   assert!(host.active_grants().is_empty());

   assert!(host.choose(&ids(&[V2])));
   assert!(host.is_starting(V2) && !host.is_active(V2));
   assert!(!host.active_grants().is_empty(), "its hooks attach early");
   assert!(host.queue_gateway_event(command("set_url_epic")));
   host.run_waiting_events(1);
   assert_eq!(open_url(&host), UrlVerdict::Pass, "not started");

   assert_eq!(host.start_chosen(2, || true), 1);
   assert!(host.is_active(V2) && !host.is_starting(V2));
   assert_eq!(open_url(&host), epic());

   // Switched off before it started, a plugin takes its events with it.
   host.sync_enabled(&ids(&[]));
   host.choose(&ids(&[V2]));
   assert!(host.queue_gateway_event(command("set_url_epic")));
   assert!(!host.choose(&ids(&[])));
   assert_eq!(host.start_chosen(2, || true), 0);
   assert!(!host.is_active(V2));
   host.sync_enabled(&ids(&[V2]));
   assert_eq!(open_url(&host), UrlVerdict::Pass);
}

#[test]
fn starting_stops_when_told_and_goes_on_later() {
   let pilots = ["alwaysAnimate", "noF1", "noMosaic"];
   let mut wasm: Vec<_> = pilots.iter().map(|id| fixtures().pilot_bytes(id)).collect();
   wasm.push(fixtures().faulty_bytes.clone());
   let (mut host, backend) = host_with(&wasm);
   let mut wanted = ids(&pilots);
   wanted.insert(V1.to_owned());

   host.choose(&wanted);
   assert_eq!(host.start_chosen(3, || false), 1);
   assert!(host.is_active(V1), "plugins that hear messages come first");
   assert!(pilots.iter().all(|id| host.is_starting(id)));

   // A plugin that cannot start does not keep the others from it. The start
   // takes long enough for two more threads to join.
   host.sync_enabled(&ids(&[]));
   backend.set_string(V1, "mode", "panic_enable");
   host.choose(&wanted);
   let slowly = || {
      thread::sleep(Duration::from_millis(110));
      true
   };
   assert_eq!(host.start_chosen(3, slowly), 4);
   assert!(matches!(
      host.plugin_health(V1),
      PluginHealth::Tripped { .. }
   ));
   assert!(!host.is_starting(V1));
   assert!(pilots.iter().all(|id| host.is_active(id)));
   assert!(!host.choose(&wanted), "a tripped plugin stays off");
   assert_eq!(host.start_chosen(3, || true), 0);
}

#[test]
fn switching_a_plugin_off_waits_for_its_call() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V1]));
   let plugins = Arc::clone(host.live());
   let (entered, release) = backend.hold_next_event();
   assert!(plugins.queue_gateway_event(event("ok", "{}")));
   assert!(plugins.queue_gateway_event(event("panic_trap", "{}")));
   let events = {
      let plugins = Arc::clone(&plugins);
      thread::spawn(move || plugins.run_waiting_events(1))
   };
   entered.recv().unwrap();

   let (off_tx, off) = channel();
   let switch = thread::spawn(move || {
      host.disable_plugin(V1);
      let _ = off_tx.send(());
      host
   });
   assert!(off.recv_timeout(Duration::from_millis(200)).is_err());
   drop(release);
   events.join().unwrap();
   let host = switch.join().unwrap();
   assert!(!host.is_active(V1));
   assert_eq!(host.plugin_health(V1), PluginHealth::Disabled);
   assert!(!plugins.queue_gateway_event(event("ok", "{}")));
   assert!(!backend.snapshot().css.contains_key(V1));
}
