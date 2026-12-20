//! Additional tests for `keepCurrentChannel`: DM priority > 4096 channels and
//! monotonic deadlines.

use phencord_sdk::{
   CxV2,
   NavRoute,
   PluginV2,
};
use serde_json::json;

use super::{
   ACCT_ME,
   DM_ALICE,
   LAB_GUILD,
   MockNavHost,
   ev,
   header_node,
   sample_ready,
};
use crate::{
   KeepCurrentChannel,
   MAX_TRACKED_CHANNELS,
};

#[test]
fn preserves_dm_when_guilds_exceed_4096_channels_and_supports_16k() {
   assert_eq!(MAX_TRACKED_CHANNELS, 16_384);
   let mut host = MockNavHost {
      mono_ms: 10_000,
      unix_ms: 100_000,
      ..Default::default()
   };
   let mut p = KeepCurrentChannel::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   p.record_channel(Some(ACCT_ME), None, &DM_ALICE.to_string(), 1_000);

   let big_channels: Vec<_> = (0..5_000u64)
      .map(|i| json!({ "id": (140_000_000_000_000_000u64 + i).to_string() }))
      .collect();
   let ready = ev(
      "READY",
      json!({
          "user": { "id": ACCT_ME },
          "guilds": [{ "id": LAB_GUILD.to_string(), "channels": big_channels }],
          "private_channels": [{ "id": DM_ALICE.to_string() }]
      }),
   );
   p.handle_gateway_event(&mut CxV2::new(&mut host), &ready);
   assert_eq!(host.navigations, vec![NavRoute::DmChannel(
      DM_ALICE.to_string()
   )]);
   assert!(p.is_known_route(None, DM_ALICE));
   assert!(p.is_known_route(Some(LAB_GUILD), 140_000_000_000_004_999));
}

#[test]
fn monotonic_debounce_survives_backward_wall_clock_and_cancels_stale_visible_req() {
   let mut host = MockNavHost {
      mono_ms: 20_000,
      unix_ms: 900_000,
      ..Default::default()
   };
   let mut p = KeepCurrentChannel::default();
   p.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   p.handle_gateway_event(
      &mut CxV2::new(&mut host),
      &ev("READY", sample_ready(ACCT_ME)),
   );

   // First poll fires request #1.
   let _ = p.on_ui(&mut CxV2::new(&mut host), &header_node(false));
   assert_eq!(host.visible_requests, 1);

   // Wall clock jumps backwards drastically, monotonic advances only 100 ms ->
   // debounced.
   host.unix_ms = 1_000;
   host.mono_ms = 20_100;
   let _ = p.on_ui(&mut CxV2::new(&mut host), &header_node(false));
   assert_eq!(host.visible_requests, 1);

   // Monotonic advances past debounce (300 ms), request #1 still in flight ->
   // no overlap.
   host.mono_ms = 20_400;
   let _ = p.on_ui(&mut CxV2::new(&mut host), &header_node(false));
   assert_eq!(host.visible_requests, 1);

   // Monotonic advances past timeout (5 s) -> cancels stale #1 and fires #2.
   host.mono_ms = 25_100;
   let _ = p.on_ui(&mut CxV2::new(&mut host), &header_node(false));
   assert_eq!(host.cancelled, vec![1]);
   assert_eq!(host.visible_requests, 2);

   p.apply_disable(&mut CxV2::new(&mut host));
   assert_eq!(host.cancelled, vec![1, 2]);
}
