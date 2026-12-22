//! Unit tests for `AutoRing`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   MenuKind,
   MenuTarget,
   RestResponse,
   RestRoute,
   SettingValue,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use crate::{
   AutoRing,
   MENU_TOGGLE_ID,
   state::{
      EARLY_END_MS,
      MAX_FAILURES,
      retry_after_ms,
   },
};

const ME: &str = "100000000000000001";
const FRIEND: &str = "200000000000000002";
const OTHER: &str = "300000000000000003";
const DM: &str = "400000000000000004";
/// About how long Discord rings somebody who does not answer.
const FULL_RING_MS: u64 = 30_000;

struct Rig {
   h: TestHarnessV2<AutoRing>,
}

impl Rig {
   fn new(keep_own_calls_ringing: bool) -> Self {
      let mut h = TestHarnessV2::<AutoRing>::new();
      h.host_mut().v1.current_user_id = Some(ME.to_owned());
      h.host_mut().v1.now_ms = 1_000_000;
      h.enable().unwrap();
      h.set_setting(
         "keepOwnCallsRinging",
         SettingValue::Bool(keep_own_calls_ringing),
      );
      Self { h }
   }

   fn in_call(keep_own_calls_ringing: bool) -> Self {
      let mut rig = Self::new(keep_own_calls_ringing);
      rig.voice(ME, Some(DM), None);
      rig
   }

   fn gateway(&mut self, name: &str, payload: &Value) {
      self.h.dispatch_gateway(&GatewayEvent {
         name:            name.to_owned(),
         payload_json:    payload.to_string(),
         current_user_id: Some(ME.to_owned()),
      });
   }

   fn voice(&mut self, user: &str, channel: Option<&str>, guild: Option<&str>) {
      self.gateway(
         "VOICE_STATE_UPDATE",
         &json!({ "user_id": user, "channel_id": channel, "guild_id": guild }),
      );
   }

   fn ringing(&mut self, users: &[&str]) {
      self.gateway(
         "CALL_UPDATE",
         &json!({ "channel_id": DM, "ringing": users }),
      );
   }

   /// Moves the clock on and fires the timer, if there is one.
   fn after(&mut self, ms: u64) {
      self.h.host_mut().v1.now_ms += ms;
      let now = self.h.host().v1.now_ms;
      if let Some(id) = self.timer() {
         self.h.dispatch_timer(id, now);
      }
   }

   fn timer(&self) -> Option<u64> {
      self.h.host().active_timers.keys().next().copied()
   }

   fn target(user: &str) -> MenuTarget {
      MenuTarget {
         kind:       MenuKind::User,
         guild_id:   None,
         channel_id: None,
         message_id: None,
         user_id:    Some(user.to_owned()),
         role_id:    None,
         query_text: None,
         url:        None,
      }
   }

   fn label(&mut self, user: &str) -> Option<String> {
      self
         .h
         .dispatch_build_menu_items(&Self::target(user))
         .pop()
         .map(|item| item.label)
   }

   fn click(&mut self, user: &str) {
      self
         .h
         .dispatch_menu_click(MENU_TOGGLE_ID, &Self::target(user));
   }

   fn rings(&self) -> usize {
      self.h.host().rest_requests.len()
   }

   /// Answers the last request.
   fn answer(&mut self, status_code: u16, body: &str) {
      let id = self.h.host().rest_requests.last().unwrap().0;
      self.h.dispatch_rest_response(
         id,
         Ok(&RestResponse {
            status_code,
            body_json: body.to_owned(),
         }),
      );
   }

   fn last_toast(&self) -> &str {
      self
         .h
         .host()
         .typed_toasts
         .last()
         .map_or("", |(text, _)| text.as_str())
   }

   /// Turns Auto Ring on for `FRIEND` and lets Discord confirm the ring.
   fn ring_friend(&mut self) {
      self.click(FRIEND);
      self.answer(204, "");
      self.ringing(&[FRIEND]);
   }
}

#[test]
fn menu_item_shows_only_for_somebody_who_can_be_rung() {
   let mut rig = Rig::new(false);
   assert_eq!(rig.label(FRIEND), None, "not in a call");
   rig.voice(ME, Some(DM), Some("500000000000000005"));
   assert_eq!(rig.label(FRIEND), None, "servers have no ringing");
   rig.voice(ME, Some(DM), None);
   assert_eq!(rig.label(FRIEND).as_deref(), Some("Auto Ring until joined"));
   assert_eq!(rig.label(ME), None);
   rig.voice(FRIEND, Some(DM), None);
   assert_eq!(rig.label(FRIEND), None, "already in the call");
}

#[test]
fn click_rings_at_once_and_only_that_person() {
   let mut rig = Rig::in_call(false);
   assert_eq!(rig.timer(), None, "no timer while nobody is rung");
   rig.click(FRIEND);
   assert_eq!(
      rig.h.host().rest_requests[0].1,
      RestRoute::RingCall(DM.to_owned(), vec![FRIEND.to_owned()])
   );
   assert!(rig.timer().is_some());
   assert_eq!(rig.label(FRIEND).as_deref(), Some("Stop Auto Ring"));
   assert!(rig.h.host().permission_denials_v2.is_empty());
}

#[test]
fn rings_again_only_after_the_ring_ran_out() {
   let mut rig = Rig::in_call(false);
   rig.ring_friend();
   rig.after(FULL_RING_MS);
   assert_eq!(rig.rings(), 1, "still ringing");
   rig.ringing(&[]);
   rig.after(500);
   assert_eq!(rig.rings(), 1, "waits a moment after the ring ends");
   rig.after(2_000);
   assert_eq!(rig.rings(), 2);
   rig.after(1_000);
   assert_eq!(rig.rings(), 2, "one request at a time");
   rig.answer(204, "");
   rig.after(1_000);
   assert_eq!(rig.rings(), 2, "keeps the minimum gap");
}

#[test]
fn stops_when_they_join() {
   let mut rig = Rig::in_call(false);
   rig.ring_friend();
   rig.voice(FRIEND, Some(DM), None);
   assert_eq!(rig.last_toast(), "Auto Ring stopped: they joined");
   assert_eq!(rig.timer(), None);
   rig.ringing(&[]);
   rig.after(60_000);
   assert_eq!(rig.rings(), 1);
}

#[test]
fn stops_when_the_user_leaves_or_the_call_ends() {
   for end in ["leave", "server", "delete"] {
      let mut rig = Rig::in_call(false);
      rig.ring_friend();
      match end {
         "leave" => rig.voice(ME, None, None),
         "server" => rig.voice(ME, Some(OTHER), Some("500000000000000005")),
         _ => rig.gateway("CALL_DELETE", &json!({ "channel_id": DM })),
      }
      assert_eq!(rig.timer(), None, "{end}");
      rig.after(60_000);
      assert_eq!(rig.rings(), 1, "{end}");
   }
}

#[test]
fn a_declined_or_cancelled_ring_is_not_repeated() {
   let mut rig = Rig::in_call(true);
   rig.ring_friend();
   rig.after(EARLY_END_MS - 1);
   rig.ringing(&[]);
   assert_eq!(rig.last_toast(), "Auto Ring stopped: the ring was ended");
   assert_eq!(rig.timer(), None);
   rig.after(60_000);
   assert_eq!(rig.rings(), 1);
   // Another ring in the same call does not bring it back by itself.
   rig.ringing(&[FRIEND]);
   assert_eq!(rig.timer(), None);
   rig.click(FRIEND);
   assert!(rig.timer().is_some(), "the user can ask again");
}

#[test]
fn turning_it_on_late_in_a_ring_does_not_look_like_a_decline() {
   let mut rig = Rig::in_call(false);
   rig.ringing(&[FRIEND]);
   rig.after(FULL_RING_MS - 5_000);
   rig.click(FRIEND);
   assert_eq!(rig.rings(), 0, "already ringing");
   rig.after(5_000);
   rig.ringing(&[]);
   rig.after(2_500);
   assert_eq!(rig.rings(), 1);
}

#[test]
fn own_calls_are_kept_ringing_only_when_asked_for() {
   let start = |keep: bool| {
      let mut rig = Rig::new(keep);
      rig.gateway(
         "CALL_CREATE",
         &json!({
            "channel_id": DM,
            "ringing": [FRIEND],
            "voice_states": [{ "user_id": ME }],
         }),
      );
      rig.after(FULL_RING_MS);
      rig.ringing(&[]);
      rig.after(2_500);
      rig.rings()
   };
   assert_eq!(start(false), 0);
   assert_eq!(start(true), 1, "Discord sent the first ring itself");
}

#[test]
fn rings_of_others_are_not_taken_over() {
   let mut rig = Rig::new(true);
   rig.gateway(
      "CALL_CREATE",
      &json!({
         "channel_id": DM,
         "ringing": [FRIEND],
         "voice_states": [{ "user_id": OTHER }, { "user_id": ME }],
      }),
   );
   assert_eq!(rig.timer(), None);
   // Being rung in a call the user did not join.
   let mut rig = Rig::new(true);
   rig.gateway(
      "CALL_CREATE",
      &json!({ "channel_id": DM, "ringing": [ME, FRIEND], "voice_states": [{ "user_id": OTHER }] }),
   );
   assert_eq!(rig.timer(), None);
}

#[test]
fn gives_up_after_the_time_limit() {
   let mut rig = Rig::in_call(false);
   rig.h.set_setting("maxDuration", SettingValue::Number(1.0));
   rig.ring_friend();
   rig.after(60_000);
   assert_eq!(rig.last_toast(), "Auto Ring gave up: nobody joined");
   assert_eq!((rig.rings(), rig.timer()), (1, None));
}

#[test]
fn waits_as_long_as_a_rate_limit_asks() {
   let mut rig = Rig::in_call(false);
   rig.click(FRIEND);
   rig.answer(429, r#"{"retry_after": 45.5}"#);
   rig.after(45_000);
   assert_eq!(rig.rings(), 1);
   rig.after(1_000);
   assert_eq!(rig.rings(), 2);
}

#[test]
fn stops_when_discord_refuses() {
   let mut rig = Rig::in_call(false);
   rig.click(FRIEND);
   rig.answer(400, "{}");
   assert_eq!(rig.timer(), None);
   assert_eq!(
      rig.last_toast(),
      "Auto Ring stopped: Discord refused the ring"
   );

   let mut rig = Rig::in_call(false);
   rig.click(FRIEND);
   for _ in 0..MAX_FAILURES {
      rig.answer(500, "");
      rig.after(130_000);
   }
   assert_eq!((rig.rings(), rig.timer()), (MAX_FAILURES as usize, None));
}

#[test]
fn click_turns_it_off_and_disable_leaves_nothing_behind() {
   let mut rig = Rig::in_call(true);
   rig.ring_friend();
   rig.click(FRIEND);
   assert_eq!(rig.timer(), None);
   rig.ringing(&[FRIEND]);
   assert_eq!(rig.timer(), None, "stays off for this call");

   let mut rig = Rig::in_call(false);
   rig.click(FRIEND);
   rig.h.disable();
   assert_eq!(rig.timer(), None);
   assert!(rig.h.host().menu_contributors.is_empty());
   assert_eq!(rig.h.host().cancelled_requests.len(), 1);
}

#[test]
fn toasts_can_be_turned_off_and_bad_payloads_are_ignored() {
   let mut rig = Rig::in_call(false);
   rig.h.set_setting("notify", SettingValue::Bool(false));
   for name in [
      "CALL_CREATE",
      "CALL_UPDATE",
      "CALL_DELETE",
      "VOICE_STATE_UPDATE",
   ] {
      rig.gateway(name, &json!([1, null]));
      rig.gateway(name, &json!({ "channel_id": 5 }));
   }
   rig.click(FRIEND);
   assert!(rig.h.host().typed_toasts.is_empty());
   assert_eq!(rig.rings(), 1);
}

#[test]
fn retry_after_is_bounded() {
   assert_eq!(retry_after_ms(r#"{"retry_after": 1.5}"#), 1_500);
   assert_eq!(retry_after_ms(r#"{"retry_after": 1e300}"#), 3_600_000);
   assert_eq!(retry_after_ms(r#"{"retry_after": -1}"#), 0);
   assert_eq!(retry_after_ms("not json"), 0);
}
