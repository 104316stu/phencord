//! Plugins with a log of messages start with a full one, and read all of it.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeMap,
   BTreeSet,
};

use phencord_wasm_host::PluginHealth;
use serde_json::json;

use crate::late_start::gateway_plugins;

const NOW: u64 = 1_800_000_000;
const BLOCKS: u64 = 44;
const BLOCK_BYTES: usize = 10 * 1024;

/// A log that is as long as it may get. Every third line is a day too old.
fn log(line: impl Fn(u64) -> String) -> BTreeMap<String, String> {
   let mut id = 1_500_000_000_000_000_000_u64;
   (0..BLOCKS)
      .map(|block| {
         let mut text = block.to_string();
         while text.len() < BLOCK_BYTES {
            id += 1;
            let age = if id.is_multiple_of(3) { 30 } else { 1 };
            text.push_str(&format!("\n{id}\t{}\t{}", NOW - age * 3_600, line(id)));
         }
         (format!("log.{block}"), text)
      })
      .collect()
}

#[test]
fn a_full_log_is_read_within_the_time_of_a_call() {
   let (mut host, backend, _) = gateway_plugins();
   backend.set_unix_ms(NOW * 1_000);
   let kept = log(|id| {
      let author =
         json!({ "id": "100000000000000002", "username": "someone", "avatar": "0123456789abcdef" });
      let json =
         json!({ "author": author, "content": format!("What was said in {id}, with an ü.") });
      format!("200000000000000001\tR*\t{json}")
   });
   let logged = log(|id| format!("E\tWhat it said before {id}\tand before that\t{NOW}"));
   backend.with_state_mut(|state| {
      state.stores.insert("keepDeleted".to_owned(), kept);
      state.stores.insert("messageLogger".to_owned(), logged);
   });
   let ids: BTreeSet<String> = ["keepDeleted", "messageLogger"].map(str::to_owned).into();
   host.choose(&ids);
   host.start_chosen(4, || true);
   for id in &ids {
      assert_eq!(
         host.plugin_health(id),
         PluginHealth::Active,
         "{id} at the start"
      );
   }
   // Both read on with every message Discord reads, and one also with a timer.
   for n in 1..=120_u64 {
      backend.advance_ms(1_000);
      let timers = backend.snapshot().v2.active_timers;
      for (owner, timers) in timers {
         for timer in timers.into_keys() {
            host.dispatch_timer(&owner, timer, n * 1_000);
         }
      }
      let author = json!({ "id": "100000000000000003", "username": "other" });
      let message = json!({
         "id": (1_600_000_000_000_000_000 + n).to_string(), "channel_id": "200000000000000001",
         "author": author, "content": "Hello"
      });
      host.dispatch_incoming_message(&message.to_string());
      for id in &ids {
         assert_eq!(
            host.plugin_health(id),
            PluginHealth::Active,
            "{id} after {n} messages"
         );
      }
   }
   let timers = backend.snapshot().v2.active_timers;
   assert!(
      timers.values().all(|t| t.is_empty()),
      "still reading: {timers:?}"
   );
}
