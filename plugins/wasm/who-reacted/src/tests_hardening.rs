//! Hardening regression tests for `WhoReacted` (429 backoff, error-TTL, emoji
//! caps, reaction cap).

#![forbid(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   HostError,
   Plugin,
   PluginV2,
   ReactionKind,
   RestResponse,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   Verdict,
};
use serde_json::json;

use crate::{
   WhoReacted,
   cache::{
      MAX_EMOJI_SEGMENT_BYTES,
      MAX_REACTIONS_PER_MSG,
      WHO_REACTED_ERROR_TTL_MS,
      WHO_REACTED_RATE_LIMIT_BACKOFF_MS,
      is_snowflake,
      is_valid_emoji_segment,
   },
   tests::TestHostV2,
};

#[test]
fn handles_http_429_backoff_and_rest_send_error_ttl() {
   let mut host = TestHostV2::new();
   host.inner.now_ms = 1_000;
   let mut plugin = WhoReacted::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let incoming = json!({
       "id": "140000000000000501",
       "channel_id": "130000000000000501",
       "reactions": [
           { "emoji": { "id": null, "name": "👍" } },
           { "emoji": { "id": null, "name": "🔥" } },
           { "emoji": { "id": null, "name": "🎉" } }
       ]
   })
   .to_string();
   assert_eq!(
      plugin.on_incoming_message(&mut Cx::new(&mut host), &incoming),
      Verdict::Pass
   );

   // HTTP 429 activates global `backoff_until_ms` so other pills pause too.
   plugin.observe_reaction_pill_with_label(
      &mut CxV2::new(&mut host),
      "140000000000000501",
      "👍",
      ReactionKind::Normal,
      None,
      1_000,
   );
   let (r1, _) = host.rest_calls.remove(0);
   plugin.on_rest_response(
      &mut CxV2::new(&mut host),
      r1,
      Ok(&RestResponse {
         status_code: 429,
         body_json:   r#"{"retry_after": 10}"#.to_owned(),
      }),
   );
   assert_eq!(
      plugin.cache().backoff_until_ms,
      Some(1_000 + WHO_REACTED_RATE_LIMIT_BACKOFF_MS)
   );
   plugin.observe_reaction_pill_with_label(
      &mut CxV2::new(&mut host),
      "140000000000000501",
      "🔥",
      ReactionKind::Normal,
      None,
      5_000,
   );
   assert!(host.rest_calls.is_empty());

   // After global backoff expires, `Err(InvalidArgument)` records error-TTL so
   // next frame skips retry.
   let after_backoff = 1_000 + WHO_REACTED_RATE_LIMIT_BACKOFF_MS + 1;
   host.inner.now_ms = after_backoff;
   host.rest_error = Some(HostError::InvalidArgument);
   plugin.observe_reaction_pill_with_label(
      &mut CxV2::new(&mut host),
      "140000000000000501",
      "🎉",
      ReactionKind::Normal,
      None,
      after_backoff,
   );
   host.rest_error = None;
   // Must stay suppressed on subsequent frames within WHO_REACTED_ERROR_TTL_MS.
   plugin.observe_reaction_pill_with_label(
      &mut CxV2::new(&mut host),
      "140000000000000501",
      "🎉",
      ReactionKind::Normal,
      None,
      after_backoff + 16,
   );
   assert!(host.rest_calls.is_empty());
   // Retries once error-TTL elapses.
   plugin.observe_reaction_pill_with_label(
      &mut CxV2::new(&mut host),
      "140000000000000501",
      "🎉",
      ReactionKind::Normal,
      None,
      after_backoff + WHO_REACTED_ERROR_TTL_MS,
   );
   assert_eq!(host.rest_calls.len(), 1);
}

#[test]
fn rejects_invalid_snowflakes_oversized_emojis_and_caps_reactions_per_msg() {
   assert!(is_snowflake("140000000000000501"));
   assert!(!is_snowflake("123456789012345"));
   assert!(!is_snowflake("1234567890123456"));
   assert!(!is_snowflake("00000000000000000"));
   assert!(!is_valid_emoji_segment(""));
   assert!(!is_valid_emoji_segment("a/../b"));
   assert!(!is_valid_emoji_segment("foo/bar"));
   assert!(!is_valid_emoji_segment(
      &"a".repeat(MAX_EMOJI_SEGMENT_BYTES + 1)
   ));

   let mut host = TestHostV2::new();
   let mut plugin = WhoReacted::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   // 50-char name + ":" + 18-digit id = 69 B (> 64 B cap).
   let long_custom_name = "e".repeat(50);
   let mut reactions = vec![json!({
       "emoji": { "id": "160000000000000501", "name": long_custom_name }
   })];
   for i in 0..(MAX_REACTIONS_PER_MSG + 10) {
      reactions.push(json!({
          "emoji": { "id": null, "name": format!("e{i}") }
      }));
   }
   let incoming = json!({
       "id": "140000000000000502",
       "channel_id": "130000000000000502",
       "reactions": reactions
   })
   .to_string();
   plugin.on_incoming_message(&mut Cx::new(&mut host), &incoming);

   assert_eq!(
      plugin
         .cache()
         .msg_emojis
         .get("140000000000000502")
         .unwrap()
         .len(),
      MAX_REACTIONS_PER_MSG
   );

   // Oversized custom emoji wire key (> 64 B) is skipped before calling
   // rest_send.
   plugin.observe_reaction_pill_with_label(
      &mut CxV2::new(&mut host),
      "140000000000000502",
      "160000000000000501",
      ReactionKind::Normal,
      None,
      2_000,
   );
   assert!(host.rest_calls.is_empty());

   // Direct oversized raw_emoji is ignored cleanly with no REST call or cache
   // entry.
   let huge_raw = "x".repeat(MAX_EMOJI_SEGMENT_BYTES + 1);
   plugin.observe_reaction_pill_with_label(
      &mut CxV2::new(&mut host),
      "140000000000000502",
      &huge_raw,
      ReactionKind::Normal,
      None,
      2_000,
   );
   assert!(host.rest_calls.is_empty());
   assert!(
      plugin
         .cache()
         .get("140000000000000502", &huge_raw)
         .is_none()
   );
}

/// A reaction as Discord 2.0.102043 draws it, in the row of its message.
fn pill(message: u64, emoji: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        0,
      matched_target_idx: 0,
      id_name:            Some(format!("reaction-{message}-{emoji}-n")),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        2,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![UiAncestorInfo {
         id_name:       Some("msg".to_owned()),
         id_number:     Some(message),
         automation_id: Some(format!("chat-messages-130000000000000002-{message}")),
         label:         None,
      }],
   }
}

fn answer(plugin: &mut WhoReacted, host: &mut TestHostV2, request: u64) {
   let body = r#"[{ "id": "110000000000000002", "username": "mia.k", "global_name": "Mia" }]"#;
   plugin.on_rest_response(
      &mut CxV2::new(host),
      request,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   body.to_owned(),
      }),
   );
}

#[test]
fn every_reaction_on_the_screen_gets_its_names() {
   const MESSAGE: u64 = 1_585_708_746_112_237_716;
   let mut host = TestHostV2::new();
   host.inner.now_ms = 1_000;
   let mut plugin = WhoReacted::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   let pills = ["A", "B", "C", "D", "E"].map(|emoji| pill(MESSAGE, emoji));
   let lay_out = |plugin: &mut WhoReacted, host: &mut TestHostV2| -> Vec<Vec<UiOp>> {
      let mut cx = CxV2::new(host);
      pills.iter().map(|p| plugin.on_ui(&mut cx, p)).collect()
   };

   // The message was loaded before the plugin was turned on. The row says its
   // channel. Three are asked for at once.
   lay_out(&mut plugin, &mut host);
   assert!(host.visible_ch_reqs.is_empty());
   assert_eq!(host.rest_calls.len(), 3);
   answer(&mut plugin, &mut host, 1);
   assert!(host.inner.refresh_requests > 0);

   // Phencord allows no more questions for a while. Nothing is lost.
   host.rest_error = Some(HostError::LimitExceeded);
   let ops = lay_out(&mut plugin, &mut host);
   let [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(text)))] = ops[0].as_slice() else {
      panic!("{:?}", ops[0]);
   };
   // Apart from the number before it.
   assert_eq!(text.text, "\u{a0}Mia");
   assert_eq!(host.rest_calls.len(), 3);
   assert_eq!(host.timers, [2_500]);
   lay_out(&mut plugin, &mut host);
   assert_eq!(host.timers, [2_500]);

   host.rest_error = None;
   host.inner.now_ms += 2_500;
   let refreshed = host.inner.refresh_requests;
   plugin.on_timer(&mut CxV2::new(&mut host), 1, 0);
   assert_eq!(host.inner.refresh_requests, refreshed + 1);
   for request in [2, 3] {
      answer(&mut plugin, &mut host, request);
   }
   lay_out(&mut plugin, &mut host);
   assert_eq!(host.rest_calls.len(), 5);
   for request in [4, 5] {
      answer(&mut plugin, &mut host, request);
   }
   assert!(
      lay_out(&mut plugin, &mut host)
         .iter()
         .all(|ops| ops.len() == 1)
   );
   // Nothing is left to wait for.
   let refreshed = host.inner.refresh_requests;
   plugin.on_timer(&mut CxV2::new(&mut host), 1, 0);
   assert_eq!(host.inner.refresh_requests, refreshed);
   plugin.apply_disable(&mut CxV2::new(&mut host));
}

#[test]
fn reactions_that_had_to_wait_are_asked_for_after_empty_answers() {
   const MESSAGE: u64 = 1_585_708_746_112_237_716;
   let mut host = TestHostV2::new();
   let mut plugin = WhoReacted::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();
   let pills = ["A", "B", "C", "D"].map(|emoji| pill(MESSAGE, emoji));
   for pill in &pills {
      plugin.on_ui(&mut CxV2::new(&mut host), pill);
   }
   assert_eq!(host.rest_calls.len(), 3);
   let nobody = RestResponse {
      status_code: 200,
      body_json:   "[]".to_owned(),
   };
   plugin.on_rest_response(&mut CxV2::new(&mut host), 1, Ok(&nobody));
   assert_eq!(host.inner.refresh_requests, 1);
   plugin.on_ui(&mut CxV2::new(&mut host), &pills[3]);
   assert_eq!(host.rest_calls.len(), 4);
}

#[test]
fn single_rate_limited_reaction_still_arms_retry_timer() {
   const MESSAGE: u64 = 1_585_708_746_112_237_799;
   let mut host = TestHostV2::new();
   host.inner.now_ms = 1_000;
   let mut plugin = WhoReacted::default();
   plugin.apply_enable(&mut CxV2::new(&mut host)).unwrap();

   let only = pill(MESSAGE, "🔥");
   host.rest_error = Some(HostError::LimitExceeded);
   assert!(plugin.on_ui(&mut CxV2::new(&mut host), &only).is_empty());
   assert!(host.rest_calls.is_empty());
   assert_eq!(host.timers, [2_500]);

   host.rest_error = None;
   host.inner.now_ms += 2_500;
   let refreshed = host.inner.refresh_requests;
   plugin.on_timer(&mut CxV2::new(&mut host), 1, 0);
   assert_eq!(host.inner.refresh_requests, refreshed + 1);

   assert!(plugin.on_ui(&mut CxV2::new(&mut host), &only).is_empty());
   assert_eq!(host.rest_calls.len(), 1);

   // HTTP 429 on that single request arms the backoff timer and waits for it.
   let refreshed = host.inner.refresh_requests;
   plugin.on_rest_response(
      &mut CxV2::new(&mut host),
      1,
      Ok(&RestResponse {
         status_code: 429,
         body_json:   "{}".to_owned(),
      }),
   );
   assert_eq!(host.inner.refresh_requests, refreshed);
   assert_eq!(host.timers, [2_500, WHO_REACTED_RATE_LIMIT_BACKOFF_MS]);

   host.inner.now_ms += WHO_REACTED_RATE_LIMIT_BACKOFF_MS;
   plugin.on_timer(&mut CxV2::new(&mut host), 2, 0);
   assert_eq!(host.inner.refresh_requests, refreshed + 1);

   assert!(plugin.on_ui(&mut CxV2::new(&mut host), &only).is_empty());
   assert_eq!(host.rest_calls.len(), 2);
   answer(&mut plugin, &mut host, 2);
   let ops = plugin.on_ui(&mut CxV2::new(&mut host), &only);
   assert!(matches!(
      ops.as_slice(),
      [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(t)))] if t.text == "\u{a0}Mia"
   ));
}
