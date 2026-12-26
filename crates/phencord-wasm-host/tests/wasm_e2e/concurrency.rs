//! End-to-end tests for plugins that start and take messages while other
//! threads call them.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeSet,
   sync::{
      Arc,
      mpsc::channel,
   },
   thread,
   time::{
      Duration,
      Instant,
   },
};

use phencord_sdk::{
   types::{
      GatewayEvent,
      SettingValue,
   },
   types_v2::{
      OpenUrlRequest,
      UrlVerdict,
   },
   types_v2_rest::{
      AttachmentPayload,
      RestInterceptClass,
      RestInterceptEvent,
   },
   types_v2_ui::{
      UiNodeSnapshot,
      UiOp,
   },
};
use phencord_wasm_host::{
   Answer,
   LivePlugins,
   MockHostBackend,
   PluginHealth,
   WasmPluginHost,
   extract_manifest_from_wasm,
};
use serde_json::json;

use crate::helpers::{
   fixtures,
   replace_manifest_section,
};

const V1: &str = "faultyPlugin";
const V2: &str = "faultyPluginV2";
/// Nothing here takes that long, a test that waits longer hangs.
const PATIENCE: Duration = Duration::from_secs(20);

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

/// An event for `user_id`, which the mock backend lists when it is handed over.
fn event_of(user_id: &str, event: GatewayEvent) -> GatewayEvent {
   GatewayEvent {
      current_user_id: Some(user_id.to_owned()),
      ..event
   }
}

/// Whose events were handed over so far, see [`event_of`].
fn handed_over(backend: &MockHostBackend) -> Vec<String> {
   let accounts = backend.snapshot().event_accounts;
   accounts
      .into_iter()
      .map(Option::unwrap_or_default)
      .collect()
}

fn css(backend: &MockHostBackend, id: &str) -> Option<String> {
   backend.snapshot().css.get(id).cloned()
}

fn frame(plugins: &LivePlugins) -> Vec<UiOp> {
   frame_of(plugins, V2, "msg")
}

fn frame_of(plugins: &LivePlugins, id: &str, name: &str) -> Vec<UiOp> {
   plugins.dispatch_ui(id, &element(name), &mut 0)
}

fn element(name: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some(name.to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   }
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
   rx.recv_timeout(PATIENCE)
      .expect("the call waits for a busy plugin")
}

/// Hands the waiting messages over on a thread of its own.
fn hand_over(plugins: &Arc<LivePlugins>) -> thread::JoinHandle<()> {
   let plugins = Arc::clone(plugins);
   thread::spawn(move || plugins.run_waiting_events(1))
}

/// Returns once no plugin takes `event` any more.
fn wait_until_off(plugins: &LivePlugins, event: &GatewayEvent) {
   let began = Instant::now();
   while plugins.queue_gateway_event(event.clone()) {
      assert!(began.elapsed() < PATIENCE, "too late");
      thread::sleep(Duration::from_millis(1));
   }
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
   let events = hand_over(&plugins);
   entered.recv_timeout(PATIENCE).unwrap();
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
   let events = hand_over(&plugins);
   entered.recv_timeout(PATIENCE).unwrap();
   let frame_of_two =
      |plugins: &LivePlugins| ["msg", "new"].map(|element| frame_of(plugins, V2, element).len());
   assert_eq!(
      without_waiting(&plugins, frame_of_two),
      [1, 0],
      "only what it drew before"
   );
   assert_eq!(backend.snapshot().refreshes, Vec::<String>::new());
   drop(release);
   events.join().unwrap();
   assert_eq!(backend.snapshot().refreshes, [V2]);
   assert_eq!(frame_of_two(&plugins), [1, 1]);
}

#[test]
fn restarted_plugin_does_not_draw_what_the_one_before_drew() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V2]));
   host.dispatch_gateway_event(&command("set_ui_ok"));
   assert_eq!(frame(&host).len(), 1);
   host.sync_enabled(&ids(&[]));
   host.sync_enabled(&ids(&[V2]));

   let plugins = Arc::clone(host.live());
   let (entered, release) = backend.hold_next_event();
   assert!(plugins.queue_gateway_event(long_event("SESSIONS_REPLACE")));
   let events = hand_over(&plugins);
   entered.recv_timeout(PATIENCE).unwrap();
   assert_eq!(without_waiting(&plugins, frame), Vec::new());
   drop(release);
   events.join().unwrap();
}

#[test]
fn long_event_after_a_short_one_holds_up_no_frame() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V2]));
   host.dispatch_gateway_event(&command("set_ui_ok"));
   let plugins = Arc::clone(host.live());

   // It comes while the event thread is at the short one.
   let (entered_short, release_short) = backend.hold_next_event();
   assert!(plugins.queue_gateway_event(command("set_url_epic")));
   let events = hand_over(&plugins);
   entered_short.recv_timeout(PATIENCE).unwrap();
   assert!(plugins.queue_gateway_event(long_event("SESSIONS_REPLACE")));
   let (entered_long, release_long) = backend.hold_next_event();
   drop(release_short);
   entered_long.recv_timeout(PATIENCE).unwrap();
   let _ = without_waiting(&plugins, frame);
   drop(release_long);
   events.join().unwrap();
   assert_eq!(backend.snapshot().refreshes, [V2]);

   // It comes while a frame is at the short one, and the frame leaves it.
   let (entered_short, release_short) = backend.hold_next_event();
   assert!(plugins.queue_gateway_event(event_of("short", command("set_url_epic"))));
   let laid_out = {
      let plugins = Arc::clone(&plugins);
      thread::spawn(move || frame(&plugins))
   };
   entered_short.recv_timeout(PATIENCE).unwrap();
   assert!(plugins.queue_gateway_event(event_of("long", long_event("SESSIONS_REPLACE"))));
   drop(release_short);
   assert_eq!(laid_out.join().unwrap().len(), 1);
   assert_eq!(handed_over(&backend).last().unwrap(), "short");
   plugins.run_waiting_events(1);
   assert_eq!(handed_over(&backend).last().unwrap(), "long");
}

#[test]
fn waiting_frame_goes_on_when_something_long_comes() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V2]));
   host.dispatch_gateway_event(&command("set_ui_ok"));
   let plugins = Arc::clone(host.live());
   assert_eq!(frame(&plugins).len(), 1);

   let (entered, release) = backend.hold_next_event();
   assert!(plugins.queue_gateway_event(command("{}")));
   let events = hand_over(&plugins);
   entered.recv_timeout(PATIENCE).unwrap();
   let (tx, drawn) = channel();
   let screen = Arc::clone(&plugins);
   thread::spawn(move || tx.send(frame(&screen).len()));
   assert!(drawn.recv_timeout(Duration::from_millis(100)).is_err());
   assert!(plugins.queue_gateway_event(long_event("SESSIONS_REPLACE")));
   assert_eq!(drawn.recv_timeout(PATIENCE), Ok(1));
   drop(release);
   events.join().unwrap();
}

#[test]
fn frame_waits_for_a_short_event_also_after_a_long_one() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V2]));
   host.dispatch_gateway_event(&command("set_ui_ok"));
   host.dispatch_gateway_event(&long_event("SESSIONS_REPLACE"));
   assert_eq!(backend.snapshot().refreshes, [V2]);

   let plugins = Arc::clone(host.live());
   let (entered, release) = backend.hold_next_event();
   assert!(plugins.queue_gateway_event(command("set_url_epic")));
   let events = hand_over(&plugins);
   entered.recv_timeout(PATIENCE).unwrap();
   let (tx, laid_out) = channel();
   thread::spawn(move || tx.send(frame(&plugins)));
   assert!(laid_out.recv_timeout(Duration::from_millis(200)).is_err());
   drop(release);
   assert_eq!(laid_out.recv_timeout(PATIENCE).unwrap().len(), 1);
   events.join().unwrap();
   assert_eq!(backend.snapshot().refreshes, [V2], "no more frames");
}

#[test]
fn many_short_events_are_long_for_a_frame() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V2]));
   host.dispatch_gateway_event(&command("set_ui_ok"));

   for _ in 0..32 {
      assert!(host.queue_gateway_event(command(&"x".repeat(1024))));
   }
   let before = handed_over(&backend);
   assert_eq!(frame(&host).len(), 1);
   assert_eq!(handed_over(&backend), before);
   host.run_waiting_events(1);
   assert_eq!(backend.snapshot().refreshes, [V2]);
}

#[test]
fn hook_call_that_takes_long_events_asks_for_a_frame() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V2]));

   assert!(host.queue_gateway_event(command("set_url_epic")));
   assert_eq!(open_url(&host), epic());
   assert_eq!(backend.snapshot().refreshes, Vec::<String>::new(), "short");

   assert!(host.queue_gateway_event(long_event("SESSIONS_REPLACE")));
   assert_eq!(open_url(&host), epic());
   assert_eq!(backend.snapshot().refreshes, [V2]);
}

#[test]
fn long_event_of_a_plugin_with_a_panel_asks_for_a_frame() {
   const ID: &str = "serverInfo";
   let (mut host, backend) = host_with(&[fixtures().pilot_bytes(ID)]);
   host.sync_enabled(&ids(&[ID]));
   let server = json!({ "id": "9001", "name": "Owls", "description": "x".repeat(20 * 1024) });
   host.dispatch_gateway_event(&event("GUILD_UPDATE", server.to_string()));
   assert!(host.is_active(ID));
   assert_eq!(backend.snapshot().refreshes, [ID]);
}

#[test]
fn plugins_with_little_to_read_come_first() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V1, V2]));
   // `V1` alone takes the first event, both take the second one.
   assert!(host.queue_gateway_event(event_of("long", long_event("ok"))));
   assert!(host.queue_gateway_event(event_of("short", command("{}"))));
   host.run_waiting_events(1);
   assert_eq!(handed_over(&backend), ["short", "long", "short"]);
}

#[test]
fn answers_wait_behind_the_events_before_them() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V2]));
   host.dispatch_gateway_event(&command("attachment_probe"));
   let asked = css(&backend, V2).unwrap();
   let req_id = asked
      .trim_start_matches("/* attach_req:")
      .trim_end_matches(" */")
      .parse()
      .unwrap();
   let file = |bytes| {
      Answer::Attachment(
         req_id,
         Ok(AttachmentPayload {
            content_type: None,
            bytes:        vec![0; bytes],
         }),
      )
   };

   // Nobody runs the plugin for it here, on Discord's UI thread for example.
   assert!(host.queue_gateway_event(command("attachment_probe")));
   assert!(host.queue_answer(V2, file(20 * 1024)));
   assert_eq!(css(&backend, V2).unwrap(), asked);
   host.run_waiting_events(1);
   // The event says what it asked for, and the answer came after it.
   let read = format!("/* attach:{req_id}:ok:{} */", 20 * 1024);
   assert_eq!(css(&backend, V2).unwrap(), read);
   assert_eq!(backend.snapshot().refreshes, [V2]);

   // The answer behind a trap is not for the plugin that runs after it.
   assert!(host.queue_gateway_event(command("panic_trap")));
   assert!(host.queue_answer(V2, file(1)));
   host.run_waiting_events(1);
   assert_eq!(host.plugin_health(V2), PluginHealth::NeedsRestart);
   assert!(!host.queue_answer(V2, file(1)), "nobody asked");
   assert!(!host.queue_answer(V1, file(1)), "not granted");
   host.run_waiting_events(1);
   assert_eq!(host.plugin_health(V2), PluginHealth::NeedsRestart);
}

#[test]
fn answer_that_comes_while_the_plugin_starts_reaches_it() {
   let (mut host, backend) = both_faulty();
   let plugins = Arc::clone(host.live());
   backend.set_string(V2, "mode", "ask_in_enable");
   let answer = || Answer::VisibleChannel(backend.snapshot().v2.next_req_id, None);

   // `enable()` runs for the first time.
   assert!(host.choose(&ids(&[V2])));
   let (entered, release) = backend.hold_next_css();
   let starter = Arc::clone(&plugins);
   let start = thread::spawn(move || starter.start_chosen(1, || true));
   entered.recv_timeout(PATIENCE).unwrap();
   assert!(plugins.queue_answer(V2, answer()));
   drop(release);
   start.join().unwrap();
   plugins.run_waiting_events(1);
   assert_eq!(css(&backend, V2).unwrap(), "/* visch:1:None */");

   // And once more after a trap, for a hook call.
   host.dispatch_gateway_event(&command("panic_trap"));
   assert!(!plugins.queue_answer(V2, answer()), "nobody asked");
   let (entered, release) = backend.hold_next_css();
   let caller = Arc::clone(&plugins);
   let call = thread::spawn(move || open_url(&caller));
   entered.recv_timeout(PATIENCE).unwrap();
   assert!(plugins.queue_answer(V2, answer()));
   drop(release);
   call.join().unwrap();
   plugins.run_waiting_events(1);
   assert_eq!(css(&backend, V2).unwrap(), "/* visch:2:None */");
}

#[test]
fn plugin_reads_the_rest_answers_it_subscribed_to() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V2]));
   let started = css(&backend, V2);
   let rest = |class, bytes| {
      Arc::new(RestInterceptEvent {
         class,
         status_code: 200,
         channel_id: None,
         guild_id: None,
         body_json: "x".repeat(bytes),
      })
   };
   let read = |class, bytes| {
      let waits = host.queue_rest_event(V2, &rest(class, bytes));
      host.run_waiting_events(1);
      waits
   };
   assert!(read(RestInterceptClass::ChannelMessages, 3));
   assert_eq!(css(&backend, V2), started, "not subscribed yet");
   host.dispatch_gateway_event(&command("read_messages"));
   assert!(read(RestInterceptClass::UserProfile, 3));
   assert_eq!(css(&backend, V2), started);
   assert!(read(RestInterceptClass::ChannelMessages, 256 * 1024));
   let last = "/* ChannelMessages:262144 */";
   assert_eq!(css(&backend, V2).unwrap(), last);
   assert_eq!(backend.snapshot().refreshes, [V2]);

   assert!(!read(RestInterceptClass::ChannelMessages, 256 * 1024 + 1));
   assert_eq!(css(&backend, V2).unwrap(), last);
   assert!(!host.queue_rest_event(V1, &rest(RestInterceptClass::ChannelMessages, 3)));
}

#[test]
fn page_that_loads_during_the_start_is_not_lost() {
   const ID: &str = "noBlockedMessages";
   const BLOCKED: u64 = 80_351_110_224_678_912;
   let (mut host, _backend) = host_with(&[fixtures().pilot_bytes(ID)]);
   assert!(host.choose(&ids(&[ID])));

   let ready = json!({
      "relationships": [{ "id": BLOCKED.to_string(), "type": 2 }],
   });
   assert!(host.queue_gateway_event(event("READY", ready.to_string())));
   let message = |n: u64| {
      json!({
         "id": (1_100_000_000_000_000_000 + n).to_string(),
         "author": { "id": (BLOCKED + n % 2).to_string(), "username": "somebody" },
         "content": "x".repeat(2000),
         "embeds": [{ "title": "\"quoted\"", "description": "y".repeat(200) }],
      })
   };
   let page = json!((0..100).map(message).collect::<Vec<_>>()).to_string();
   assert!(
      (200_000..256 * 1024).contains(&page.len()),
      "{}",
      page.len()
   );
   assert!(host.queue_rest_event(
      ID,
      &Arc::new(RestInterceptEvent {
         class:       RestInterceptClass::ChannelMessages,
         status_code: 200,
         channel_id:  Some("1".to_owned()),
         guild_id:    None,
         body_json:   page,
      })
   ));

   host.start_chosen(1, || true);
   host.run_waiting_events(1);
   assert_eq!(host.plugin_health(ID), PluginHealth::Active);
   let drawn = |n: u64| {
      let message = UiNodeSnapshot {
         id_number: Some(1_100_000_000_000_000_000 + n),
         ..element("msg")
      };
      host.dispatch_ui(ID, &message, &mut 0)
   };
   assert_eq!(drawn(98), [UiOp::Hide]);
   assert_eq!(drawn(99), Vec::new());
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

   assert!(host.queue_gateway_event(event_of("long", long_event("SESSIONS_REPLACE"))));
   assert_eq!(frame(&host).len(), 1);
   assert_eq!(handed_over(&backend), [""], "only the command");
   host.run_waiting_events(1);
   assert_eq!(handed_over(&backend), ["", "long"]);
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
   assert_eq!(wanted.iter().filter(|id| host.is_active(id)).count(), 1);
   assert_eq!(wanted.iter().filter(|id| host.is_starting(id)).count(), 3);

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
fn plugin_switched_off_during_the_start_of_others_does_not_start() {
   let (mut host, backend) = both_faulty();
   host.choose(&ids(&[V1, V2]));
   let plugins = Arc::clone(host.live());
   let (started_tx, started) = channel();
   let (go_on, told) = channel::<()>();
   let start = thread::spawn(move || {
      plugins.start_chosen(1, || {
         let _ = started_tx.send(());
         let _ = told.recv();
         true
      })
   });
   started.recv_timeout(PATIENCE).unwrap();
   // The one that may hide something from other people starts first.
   assert!(host.is_active(V2) && host.is_starting(V1));

   assert!(!host.choose(&ids(&[V2])));
   drop(go_on);
   start.join().unwrap();
   assert!(host.is_active(V2));
   assert!(!host.is_active(V1) && !host.is_starting(V1));
   assert_eq!(css(&backend, V1), None);
}

#[test]
fn only_so_many_events_wait_for_a_plugin() {
   let (mut host, _backend) = both_faulty();
   host.choose(&ids(&[V2]));
   assert!(host.queue_gateway_event(command("set_url_file")));
   assert!(host.queue_gateway_event(command("set_ui_ok")));
   for _ in 2..4095 {
      assert!(host.queue_gateway_event(command("{}")));
   }
   assert!(host.queue_gateway_event(command("set_url_epic")));
   assert!(!host.queue_gateway_event(command("set_url_file")), "full");

   assert_eq!(host.start_chosen(1, || true), 1);
   // The first and the last one that fit arrived, the one too many did not.
   assert_eq!(open_url(&host), epic());
   assert_eq!(frame(&host).len(), 1);
   assert!(
      host.queue_gateway_event(command("set_url_file")),
      "room again"
   );
}

#[test]
fn events_of_a_failed_start_do_not_reach_the_next_one() {
   let (mut host, backend) = both_faulty();
   backend.set_string(V1, "mode", "bad_enable");
   host.choose(&ids(&[V1]));
   assert!(host.queue_gateway_event(event("panic_trap", "{}")));
   host.start_chosen(1, || true);
   assert_eq!(host.plugin_health(V1), PluginHealth::Disabled);

   backend.set_string(V1, "mode", "ok");
   assert!(host.choose(&ids(&[V1])));
   assert_eq!(host.start_chosen(1, || true), 1);
   host.run_waiting_events(1);
   assert_eq!(host.plugin_health(V1), PluginHealth::Active);
}

#[test]
fn events_after_a_trap_reach_the_restarted_plugin() {
   let (mut host, _backend) = both_faulty();
   host.sync_enabled(&ids(&[V2]));
   assert!(host.queue_gateway_event(command("panic_trap")));
   assert!(host.queue_gateway_event(command("set_url_epic")));
   host.run_waiting_events(1);
   assert_eq!(host.plugin_health(V2), PluginHealth::Active);
   assert_eq!(open_url(&host), epic());
}

#[test]
fn only_a_trap_restarts_a_plugin() {
   let (mut host, backend) = both_faulty();
   let setting = SettingValue::Bool(true);
   // Neither one that is off nor one that waits for its turn.
   host.dispatch_setting_changed(V2, "mode", &setting);
   assert!(!host.is_active(V2) && !host.has_engine());
   host.choose(&ids(&[V2]));
   host.dispatch_setting_changed(V2, "mode", &setting);
   assert!(!host.is_active(V2) && host.is_starting(V2));

   // A timer of the instance that trapped is no reason either.
   host.start_chosen(1, || true);
   host.dispatch_gateway_event(&command("panic_trap"));
   assert_eq!(host.plugin_health(V2), PluginHealth::NeedsRestart);
   host.dispatch_timer(V2, 7, 1_000);
   assert_eq!(host.plugin_health(V2), PluginHealth::NeedsRestart);
   assert_eq!(css(&backend, V2), None);
   host.dispatch_setting_changed(V2, "mode", &setting);
   assert_eq!(host.plugin_health(V2), PluginHealth::Active);
}

#[test]
fn events_run_in_order_as_the_account_they_came_for() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V1]));
   let accounts: Vec<String> = (0..1000).map(|n| n.to_string()).collect();
   thread::scope(|scope| {
      for _ in 0..2 {
         scope.spawn(|| {
            while handed_over(&backend).len() < accounts.len() {
               host.run_waiting_events(2);
            }
         });
      }
      for account in &accounts {
         assert!(host.queue_gateway_event(event_of(account, event("ok", "{}"))));
      }
   });
   assert!(handed_over(&backend) == accounts, "out of order");
}

#[test]
fn state_revision_tells_about_every_change() {
   let (mut host, _backend) = both_faulty();
   let plugins = Arc::clone(host.live());
   let mut last = plugins.state_revision();
   let mut changed = || {
      let now = plugins.state_revision();
      std::mem::replace(&mut last, now) != now
   };
   host.choose(&ids(&[V1]));
   assert!(changed(), "chosen");
   host.start_chosen(1, || true);
   assert!(changed(), "started");
   host.choose(&ids(&[V1]));
   host.dispatch_gateway_event(&event("ok", "{}"));
   assert!(!changed(), "still running");
   host.dispatch_gateway_event(&event("panic_trap", "{}"));
   assert!(changed(), "trapped");
   host.disable_plugin(V1);
   assert!(changed(), "off");
   host.disable_plugin(V1);
   assert!(!changed(), "still off");
}

#[test]
fn plugins_stop_with_the_host_and_not_with_its_last_reader() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V1, V2]));
   host.dispatch_gateway_event(&command("set_url_epic"));
   let plugins = Arc::clone(host.live());
   assert_eq!(open_url(&plugins), epic());

   drop(host);
   assert_eq!(open_url(&plugins), UrlVerdict::Pass);
   assert!(!plugins.queue_gateway_event(event("ok", "{}")));
   assert!(backend.snapshot().css.is_empty());
}

#[test]
fn switching_a_plugin_off_waits_for_its_call_and_for_nothing_else() {
   let (mut host, backend) = both_faulty();
   host.sync_enabled(&ids(&[V1]));
   let plugins = Arc::clone(host.live());
   let (entered, release) = backend.hold_next_event();
   assert!(plugins.queue_gateway_event(event_of("first", event("ok", "{}"))));
   assert!(plugins.queue_gateway_event(event_of("second", event("ok", "{}"))));
   let events = hand_over(&plugins);
   entered.recv_timeout(PATIENCE).unwrap();

   let (off_tx, off) = channel();
   let switch = thread::spawn(move || {
      host.disable_plugin(V1);
      let _ = off_tx.send(());
      host
   });
   assert!(off.recv_timeout(Duration::from_millis(200)).is_err());
   wait_until_off(&plugins, &event("ok", "{}"));
   drop(release);
   events.join().unwrap();
   let host = switch.join().unwrap();
   assert_eq!(handed_over(&backend), ["first"]);
   assert!(!host.is_active(V1));
   assert_eq!(host.plugin_health(V1), PluginHealth::Disabled);
   assert_eq!(css(&backend, V1), None);
}

#[test]
fn plugin_switched_off_while_it_starts_stays_off() {
   let (mut host, backend) = both_faulty();
   let plugins = Arc::clone(host.live());
   assert!(host.choose(&ids(&[V2])));
   let (entered, release) = backend.hold_next_css();
   let starter = Arc::clone(&plugins);
   let start = thread::spawn(move || starter.start_chosen(1, || true));
   entered.recv_timeout(PATIENCE).unwrap();

   let switch = thread::spawn(move || {
      host.disable_plugin(V2);
      host
   });
   wait_until_off(&plugins, &command("{}"));
   drop(release);
   assert_eq!(start.join().unwrap(), 1);
   let host = switch.join().unwrap();
   assert!(!host.is_active(V2));
   assert_eq!(host.plugin_health(V2), PluginHealth::Disabled);
   assert_eq!(css(&backend, V2), None);
}

#[test]
fn replacing_and_removing_a_plugin_wait_for_its_call() {
   for replaced in [true, false] {
      let dir = std::env::temp_dir().join(format!(
         "phencord-replaced-{replaced}-{}",
         std::process::id()
      ));
      std::fs::create_dir_all(&dir).unwrap();
      let file = dir.join("faulty.wasm");
      let wasm = &fixtures().faulty_bytes;
      std::fs::write(&file, wasm).unwrap();
      let (mut host, backend) = host_with(&[]);
      host.scan_dir(&dir).unwrap();
      host.sync_enabled(&ids(&[V1]));

      let plugins = Arc::clone(host.live());
      let (entered, release) = backend.hold_next_event();
      assert!(plugins.queue_gateway_event(event("ok", "{}")));
      let events = hand_over(&plugins);
      entered.recv_timeout(PATIENCE).unwrap();
      if replaced {
         let mut manifest = extract_manifest_from_wasm(wasm).unwrap();
         manifest.version = "9.9.9".to_owned();
         std::fs::write(&file, replace_manifest_section(wasm, &manifest)).unwrap();
      } else {
         std::fs::remove_file(&file).unwrap();
      }
      let (done_tx, done) = channel();
      let scanned = dir.clone();
      let scan = thread::spawn(move || {
         host.scan_dir(&scanned).unwrap();
         let _ = done_tx.send(());
         host
      });
      // Else the old one would take the resources of the new one with it.
      assert!(done.recv_timeout(Duration::from_millis(200)).is_err());
      drop(release);
      events.join().unwrap();
      let host = scan.join().unwrap();
      assert_eq!(host.has_discovered(V1), replaced);
      assert!(!host.is_active(V1));
      assert_eq!(css(&backend, V1), None);
      let _ = std::fs::remove_dir_all(&dir);
   }
}
