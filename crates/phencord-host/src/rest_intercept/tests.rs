//! Pure-safe unit tests for `rest_intercept::{filter, state, mod}`.

#![forbid(unsafe_code)]

use std::time::{
   Duration,
   Instant,
};

use phencord_sigscan::RestActionSigs;

use super::{
   apply_attach_result,
   filter::{
      ALL_CLASSES_MASK,
      METHOD_GET_TAG,
      ObservedRestEvent,
      RestInterceptClass,
      classify_request,
      is_blacklisted_path,
   },
   init,
   is_attach_complete,
   is_attached,
   is_available,
   reset_targets_for_tests,
   set_subscribed_classes,
   state::{
      self,
      IN_FLIGHT_TTL,
      MAX_IN_FLIGHT,
      MAX_OBSERVED_QUEUE,
      PANIC_BREAKER_THRESHOLD,
   },
   sync_active,
};

const CH: &str = "1300000000000000001";
const MSG: &str = "1300000000000000002";
const GUILD: &str = "1300000000000000003";
const USER: &str = "1300000000000000004";

#[test]
fn blacklist_blocks_all_sensitive_and_traversal_paths() {
   let blocked = [
      "/auth/login",
      "/api/v9/auth/sessions",
      "/api/v10/AUTH/mfa/totp",
      "/mfa/finish",
      "/users/@me/mfa/totp/enable",
      "/users/@me/billing/payment-sources",
      "/users/@me/connections/spotify",
      "/users/@me/sessions",
      "/users/@me/email",
      "/users/@me/phone",
      "/users/@me/harvest",
      "/users/@me/settings",
      "/users/@me/profile",
      "/users/%40me/billing",
      "/users/%40ME/profile",
      "/billing/subscriptions",
      "/oauth2/authorize",
      "/connections/github",
      "/entitlements/gift-codes",
      "/store/published-listings/skus",
      "/api/store/skus",
      "/api/users/@me/settings",
      "/api/handoff",
      "/api/science",
      "/api/track",
      "/api/metrics",
      "/api/v9",
      "/%61uth/login",
      "/%6dfa/finish",
      "/users/%40%6de/profile",
      "/%61pi/store/skus",
      "/channels/1300000000000000001/messages/1300000000000000002/reactions/%61uth",
      "/channels/1300000000000000001/messages/1300000000000000002/reactions/%ZZ",
      "/channels/1300000000000000001/messages/1300000000000000002/reactions/%6",
      "/remote-auth/ws",
      "/handoff",
      "/sso/login",
      "/saml/acs",
      "/webauthn/challenge",
      "/science",
      "/track",
      "/metrics",
      "/applications/1300000000000000005/tokens",
      "/channels/../auth/sessions",
      "/channels/%2e%2e/auth/sessions",
      "/channels/%2E%2E/auth/sessions",
      "/channels/1300000000000000001%2fmessages",
      "/channels/1300000000000000001%5cmessages",
      "/channels/1300000000000000001/messages%00",
      "/channels//1300000000000000001/messages",
      "channels/1300000000000000001/messages",
      "/channels/1300000000000000001/messages/./1300000000000000002",
      "/channels/1300000000000000001/messages?foo=bar\r\nX-Inject: 1",
      "/channels\\1300000000000000001/messages",
      "/channels/1300000000000000001/messages/1300000000000000002/reactions/auth",
      "/channels/1300000000000000001/messages/1300000000000000002/reactions/email",
   ];
   for path in blocked {
      assert!(is_blacklisted_path(path), "expected blacklisted: {path}");
      assert_eq!(
         classify_request(METHOD_GET_TAG, path.as_bytes(), ALL_CLASSES_MASK),
         None,
         "expected rejected: {path}"
      );
   }
}

#[test]
fn allowlist_accepts_only_get_on_four_classes_and_strips_query_and_fragment() {
   let ch_path = format!("/api/v9/channels/{CH}/messages?limit=50&token=secret#frag");
   let got = classify_request(METHOD_GET_TAG, ch_path.as_bytes(), ALL_CLASSES_MASK).unwrap();
   assert_eq!(got.class, RestInterceptClass::ChannelMessages);
   assert_eq!(got.channel_id, Some(1_300_000_000_000_000_001));
   assert_eq!(got.guild_id, None);
   assert_eq!(got.sanitized_path, format!("/channels/{CH}/messages"));

   let msg_path = format!("/channels/{CH}/messages/{MSG}");
   let got_msg = classify_request(METHOD_GET_TAG, msg_path.as_bytes(), ALL_CLASSES_MASK).unwrap();
   assert_eq!(got_msg.class, RestInterceptClass::ChannelMessages);
   assert_eq!(got_msg.channel_id, Some(1_300_000_000_000_000_001));

   let react_path = format!("/channels/{CH}/messages/{MSG}/reactions/%F0%9F%91%8D?limit=10");
   let got_react =
      classify_request(METHOD_GET_TAG, react_path.as_bytes(), ALL_CLASSES_MASK).unwrap();
   assert_eq!(got_react.class, RestInterceptClass::MessageReactions);
   assert_eq!(got_react.channel_id, Some(1_300_000_000_000_000_001));
   assert_eq!(
      got_react.sanitized_path,
      format!("/channels/{CH}/messages/{MSG}/reactions/%F0%9F%91%8D")
   );

   for suffix in ["", "/profile", "/preview"] {
      let g_path = format!("/guilds/{GUILD}{suffix}");
      let got_g = classify_request(METHOD_GET_TAG, g_path.as_bytes(), ALL_CLASSES_MASK).unwrap();
      assert_eq!(got_g.class, RestInterceptClass::GuildProfile);
      assert_eq!(got_g.guild_id, Some(1_300_000_000_000_000_003));
      assert_eq!(got_g.channel_id, None);
   }

   let u_path = format!("/users/{USER}/profile?guild_id={GUILD}&with_mutual_guilds=true");
   let got_u = classify_request(METHOD_GET_TAG, u_path.as_bytes(), ALL_CLASSES_MASK).unwrap();
   assert_eq!(got_u.class, RestInterceptClass::UserProfile);
   assert_eq!(got_u.guild_id, Some(1_300_000_000_000_000_003));
   assert_eq!(got_u.sanitized_path, format!("/users/{USER}/profile"));

   // Non-GET methods rejected even on allowlisted paths.
   for method in [0u8, 2, 3, 4, 8, 99] {
      assert_eq!(
         classify_request(method, msg_path.as_bytes(), ALL_CLASSES_MASK),
         None
      );
   }

   // Unsubscribed class bit rejected.
   assert_eq!(
      classify_request(
         METHOD_GET_TAG,
         msg_path.as_bytes(),
         RestInterceptClass::GuildProfile.bit()
      ),
      None
   );
   // Invalid / short snowflakes rejected.
   assert_eq!(
      classify_request(METHOD_GET_TAG, b"/users/12345/profile", ALL_CLASSES_MASK),
      None
   );
   assert_eq!(
      classify_request(
         METHOD_GET_TAG,
         b"/channels/00000000000000000/messages",
         ALL_CLASSES_MASK
      ),
      None
   );
   // Oversized reaction segment rejected.
   let huge_emoji = "a".repeat(129);
   let huge_react = format!("/channels/{CH}/messages/{MSG}/reactions/{huge_emoji}");
   assert_eq!(
      classify_request(METHOD_GET_TAG, huge_react.as_bytes(), ALL_CLASSES_MASK),
      None
   );
}

#[test]
fn in_flight_enforces_cap_and_ttl_and_queue_drops_oldest() {
   let _g = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   state::reset_for_tests();
   set_subscribed_classes(ALL_CLASSES_MASK);

   let base = Instant::now();
   let meta = classify_request(
      METHOD_GET_TAG,
      format!("/guilds/{GUILD}").as_bytes(),
      ALL_CLASSES_MASK,
   )
   .unwrap();

   for i in 0..MAX_IN_FLIGHT {
      state::insert_in_flight_at(0x1000 + i, meta.clone(), base);
   }
   assert_eq!(state::in_flight_len(), MAX_IN_FLIGHT);

   // After TTL expires, inserting a new item sweeps expired entries first.
   let later = base + IN_FLIGHT_TTL + Duration::from_secs(1);
   state::insert_in_flight_at(0x9999, meta.clone(), later);
   assert_eq!(state::in_flight_len(), 1);

   // When all entries are fresh, cap stays at MAX_IN_FLIGHT.
   for i in 0..MAX_IN_FLIGHT + 10 {
      state::insert_in_flight_at(
         0x20000 + i,
         meta.clone(),
         later + Duration::from_millis(i as u64),
      );
   }
   assert_eq!(state::in_flight_len(), MAX_IN_FLIGHT);

   // Subscribing only to GuildProfile keeps GuildProfile and drops others.
   set_subscribed_classes(RestInterceptClass::ChannelMessages.bit());
   assert_eq!(state::in_flight_len(), 0);

   // Bounded queue drops oldest entries beyond cap 64.
   for i in 0..(MAX_OBSERVED_QUEUE + 5) {
      state::push_observed(ObservedRestEvent {
         class:          RestInterceptClass::GuildProfile,
         status_code:    200,
         channel_id:     None,
         guild_id:       Some(i as u64),
         sanitized_path: format!("/guilds/{GUILD}"),
         body_json:      format!("{{\"n\":{i}}}"),
      });
   }
   let drained = state::drain_observed_events();
   assert_eq!(drained.len(), MAX_OBSERVED_QUEUE);
   assert_eq!(drained[0].guild_id, Some(5));
   assert_eq!(
      drained.last().unwrap().guild_id,
      Some((MAX_OBSERVED_QUEUE + 4) as u64)
   );
   assert!(state::drain_observed_events().is_empty());
   state::reset_for_tests();
}

#[test]
fn init_is_lazy_and_panic_breaker_trips_at_threshold() {
   let _g = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   state::reset_for_tests();
   set_subscribed_classes(ALL_CLASSES_MASK);
   reset_targets_for_tests();

   let mut rest = RestActionSigs::default();
   init(0x10_0000, &rest);
   assert!(!is_available());
   assert!(!is_attached());
   assert_eq!(sync_active(true, false), (false, false));
   assert!(!is_attached());

   rest.box_request_future_rva = Some(0x1000);
   rest.request_future_vtable_rva = Some(0x2000);
   rest.request_future_drop_rva = Some(0x3000);
   rest.request_future_poll_rva = Some(0x4000);
   rest.request_future_size = Some(0x1EF8);
   rest.request_future_align = Some(8);
   rest.request_future_state_off = Some(0x1EF0);
   init(0x10_0000, &rest);
   assert!(is_available());
   // `init` and `sync_active(false, ...)` attach zero hooks.
   assert!(!is_attached());
   assert_eq!(sync_active(false, false), (false, false));
   assert!(!is_attached());

   set_subscribed_classes(ALL_CLASSES_MASK);
   for i in 1..PANIC_BREAKER_THRESHOLD {
      state::record_panic();
      assert!(
         !state::POISONED.load(std::sync::atomic::Ordering::Acquire),
         "iteration {i}"
      );
   }
   state::record_panic();
   assert!(state::POISONED.load(std::sync::atomic::Ordering::Acquire));
   assert_eq!(
      state::SUBSCRIBED_CLASSES.load(std::sync::atomic::Ordering::Acquire),
      0
   );
   assert_eq!(sync_active(true, false), (false, true));
   state::reset_for_tests();
   reset_targets_for_tests();
}

#[test]
fn insert_and_subscribe_respect_active_mask_and_poisoned_breaker() {
   let _g = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   state::reset_for_tests();

   let meta = classify_request(
      METHOD_GET_TAG,
      format!("/guilds/{GUILD}").as_bytes(),
      ALL_CLASSES_MASK,
   )
   .unwrap();
   let now = Instant::now();

   // Refused when unsubscribed or subscribed to a different class.
   state::insert_in_flight_at(0x1001, meta.clone(), now);
   assert_eq!(state::in_flight_len(), 0);
   set_subscribed_classes(RestInterceptClass::ChannelMessages.bit());
   state::insert_in_flight_at(0x1002, meta.clone(), now);
   assert_eq!(state::in_flight_len(), 0);

   // Accepted when matching class bit is active.
   set_subscribed_classes(RestInterceptClass::GuildProfile.bit());
   state::insert_in_flight_at(0x1003, meta.clone(), now);
   assert_eq!(state::in_flight_len(), 1);

   // Once poisoned, `set_subscribed_classes` is a no-op and inserts fail
   // closed.
   for _ in 0..PANIC_BREAKER_THRESHOLD {
      state::record_panic();
   }
   assert!(state::POISONED.load(std::sync::atomic::Ordering::Acquire));
   assert_eq!(state::in_flight_len(), 0);
   set_subscribed_classes(ALL_CLASSES_MASK);
   assert_eq!(
      state::SUBSCRIBED_CLASSES.load(std::sync::atomic::Ordering::Acquire),
      0
   );
   state::insert_in_flight_at(0x1004, meta, now);
   assert_eq!(state::in_flight_len(), 0);
   assert_eq!(
      state::IN_FLIGHT_COUNT.load(std::sync::atomic::Ordering::Acquire),
      0
   );
   state::reset_for_tests();
}

#[test]
fn init_rejects_invalid_rvas_and_apply_attach_result_tracks_partial_state() {
   let _g = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   state::reset_for_tests();
   reset_targets_for_tests();

   let valid = RestActionSigs {
      box_request_future_rva: Some(0x1000),
      request_future_vtable_rva: Some(0x2000),
      request_future_drop_rva: Some(0x3000),
      request_future_poll_rva: Some(0x4000),
      request_future_size: Some(0x1EF8),
      request_future_align: Some(8),
      request_future_state_off: Some(0x1EF0),
      ..RestActionSigs::default()
   };
   init(0x10_0000, &valid);
   assert!(is_available());

   for (poll, drop) in [(0, 0x3000), (0x4000, 0), (0x4000, 0x4000)] {
      let mut bad = valid.clone();
      bad.request_future_poll_rva = Some(poll);
      bad.request_future_drop_rva = Some(drop);
      init(0x10_0000, &valid);
      assert!(is_available());
      init(0x10_0000, &bad);
      assert!(
         !is_available(),
         "expected rejected RVAs poll={poll:#x} drop={drop:#x}"
      );
   }

   // Drop `Busy` with `poll` not yet attached leaves `is_attached() == false`.
   reset_targets_for_tests();
   assert_eq!(
      apply_attach_result(
         Err(phencord_hook::HookError::Busy { addr: 0x104000 }),
         false,
         false
      ),
      (true, false)
   );
   assert!(!is_attached());
   assert!(!is_attach_complete());

   // Drop `Busy` after `poll` attached reports `is_attached() == true`.
   assert_eq!(
      apply_attach_result(
         Err(phencord_hook::HookError::Busy { addr: 0x103000 }),
         true,
         true
      ),
      (true, true)
   );
   assert!(is_attached());
   assert!(!is_attach_complete());

   // Drop `UnsupportedInstruction` (`Ok(false)`) latches completion so later
   // `sync_active(true, false)` short-circuits without re-probing.
   assert_eq!(apply_attach_result(Ok(false), true, false), (false, false));
   assert!(is_attached());
   assert!(is_attach_complete());
   assert_eq!(sync_active(true, false), (false, false));

   state::reset_for_tests();
   reset_targets_for_tests();
}
