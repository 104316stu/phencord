//! Unit tests for `FriendInvites`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   HostError,
   ImplementedHooks,
   RestResponse,
   RestRoute,
   ToastKind,
   Verdict,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};
use serde_json::json;

use crate::{
   FriendInvites,
   decode::{
      FriendInviteCmd,
      MAX_PARSED_INVITES,
      parse_command,
      parse_invite_list,
   },
};

#[test]
fn manifest_matches_catalog_exactly() {
   let m = FriendInvites::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "friendInvites");
   assert_eq!(m.base.name, "FriendInvites");
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Friends", "Commands"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.dependencies.is_empty());
   assert!(m.base.settings.is_empty());
   assert_eq!(m.base.needs, vec![
      Grant::OutgoingMessage,
      Grant::Notifications
   ]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::DiscordRestRead,
      GrantV2::DiscordRestWrite,
      GrantV2::ClipboardWrite,
   ]);
   assert_eq!(
      m.hooks,
      ImplementedHooks::OUTGOING_MESSAGE | ImplementedHooks::ASYNC_CALLBACKS
   );
}

#[test]
fn command_parser_matches_exact_boundaries_and_rejects_traversal() {
   assert_eq!(
      parse_command("/create friend invite"),
      Some(FriendInviteCmd::Create)
   );
   assert_eq!(
      parse_command("/friendinvite"),
      Some(FriendInviteCmd::Create)
   );
   assert_eq!(
      parse_command("/friendinvite view"),
      Some(FriendInviteCmd::List)
   );
   assert_eq!(
      parse_command("/view friend invites"),
      Some(FriendInviteCmd::List)
   );
   assert_eq!(
      parse_command("/revoke friend invites"),
      Some(FriendInviteCmd::RevokeAll)
   );
   assert_eq!(
      parse_command("/revoke friend invites https://discord.gg/AbC_123-xy"),
      Some(FriendInviteCmd::RevokeOne("AbC_123-xy".to_owned()))
   );
   assert_eq!(
      parse_command("/friendinvite revoke ../etc"),
      Some(FriendInviteCmd::InvalidCode)
   );
   assert_eq!(parse_command("/view friend invitesfoo"), None);
   assert_eq!(parse_command("hello /create friend invite"), None);
}

#[test]
fn create_invite_copies_link_and_toasts() {
   let mut h = TestHarnessV2::<FriendInvites>::new();
   h.enable().unwrap();

   let v = h.dispatch_outgoing(&json!({ "content": "/create friend invite" }).to_string());
   assert_eq!(v, Verdict::Block);
   assert_eq!(h.host().rest_requests.len(), 1);
   let (req_id, route) = h.host().rest_requests[0].clone();
   assert_eq!(route, RestRoute::CreateFriendInvite);

   h.dispatch_rest_response(
      req_id,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   json!({ "code": "AbCd_1234", "uses": 0, "max_uses": 5 }).to_string(),
      }),
   );
   assert_eq!(h.host().clipboard_writes, vec![
      "https://discord.gg/AbCd_1234"
   ]);
   assert_eq!(
      h.host().typed_toasts.last(),
      Some(&(
         "Copied friend invite: https://discord.gg/AbCd_1234".to_owned(),
         ToastKind::Success
      ))
   );

   // Non-command messages pass through untouched.
   assert_eq!(
      h.dispatch_outgoing(&json!({ "content": "just chatting" }).to_string()),
      Verdict::Pass
   );
}

#[test]
fn view_invites_and_revoke_all_respect_concurrency_and_bounds() {
   let mut h = TestHarnessV2::<FriendInvites>::new();
   h.enable().unwrap();

   assert_eq!(
      h.dispatch_outgoing(&json!({ "content": "/view friend invites" }).to_string()),
      Verdict::Block
   );
   let list_id = h.host().rest_requests[0].0;
   assert_eq!(h.host().rest_requests[0].1, RestRoute::ListFriendInvites);

   let list_body = json!([
       { "code": "inv_one", "uses": 1, "max_uses": 5 },
       { "code": "../bad", "uses": 0, "max_uses": 5 },
       { "code": "inv_two", "uses": 0, "max_uses": 0 }
   ])
   .to_string();
   h.dispatch_rest_response(
      list_id,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   list_body,
      }),
   );
   let summary = &h.host().typed_toasts.last().unwrap().0;
   assert_eq!(summary, "Friend invites: inv_one (1/5), inv_two");

   // Revoke all with 5 valid codes pumps at most 3 concurrently.
   assert_eq!(
      h.dispatch_outgoing(&json!({ "content": "/revoke friend invites" }).to_string()),
      Verdict::Block
   );
   let rev_list_id = h.host().rest_requests[1].0;
   let five = json!([
       { "code": "c1" }, { "code": "c2" }, { "code": "c3" }, { "code": "c4" }, { "code": "c5" }
   ])
   .to_string();
   h.dispatch_rest_response(
      rev_list_id,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   five,
      }),
   );
   assert_eq!(h.host().rest_requests.len(), 5);
   for idx in 2..5 {
      let rid = h.host().rest_requests[idx].0;
      h.dispatch_rest_response(
         rid,
         Ok(&RestResponse {
            status_code: 204,
            body_json:   String::new(),
         }),
      );
   }
   assert_eq!(h.host().rest_requests.len(), 7);
   let rid6 = h.host().rest_requests[5].0;
   let rid7 = h.host().rest_requests[6].0;
   h.dispatch_rest_response(
      rid6,
      Ok(&RestResponse {
         status_code: 204,
         body_json:   String::new(),
      }),
   );
   h.dispatch_rest_response(
      rid7,
      Ok(&RestResponse {
         status_code: 500,
         body_json:   String::new(),
      }),
   );
   assert_eq!(
      h.host().typed_toasts.last(),
      Some(&(
         "Revoked 4 friend invite(s), 1 failed".to_owned(),
         ToastKind::Warning
      ))
   );
}

#[test]
fn streaming_list_caps_at_32_and_disable_cancels_pending() {
   let mut raw = Vec::new();
   for i in 0..50 {
      raw.push(json!({ "code": format!("code_{i}"), "extra": [1, 2, 3] }));
   }
   let parsed = parse_invite_list(&serde_json::to_string(&raw).unwrap());
   assert_eq!(parsed.len(), MAX_PARSED_INVITES);

   let mut h = TestHarnessV2::<FriendInvites>::with_host(MockHostV2::new(
      [Grant::OutgoingMessage, Grant::Notifications],
      [GrantV2::DiscordRestRead, GrantV2::DiscordRestWrite],
   ));
   h.enable().unwrap();
   let _ = h.dispatch_outgoing(&json!({ "content": "/friendinvite" }).to_string());
   let req_id = h.host().rest_requests[0].0;
   // Create succeeds even without ClipboardWrite (falls back to Info toast).
   h.dispatch_rest_response(
      req_id,
      Ok(&RestResponse {
         status_code: 200,
         body_json:   json!({ "code": "no_clip" }).to_string(),
      }),
   );
   assert_eq!(h.host().typed_toasts.last().unwrap().1, ToastKind::Info);

   let _ = h.dispatch_outgoing(&json!({ "content": "/friendinvite revoke good_1" }).to_string());
   let rev_id = h.host().rest_requests[1].0;
   h.dispatch_rest_response(rev_id, Err(HostError::Internal));
   assert_eq!(h.host().typed_toasts.last().unwrap().1, ToastKind::Failure);

   let _ = h.dispatch_outgoing(&json!({ "content": "/view friend invites" }).to_string());
   let cancel_id = h.host().rest_requests[2].0;
   h.disable();
   assert!(h.host().cancelled_requests.contains(&cancel_id));
}

#[test]
fn invite_list_skips_nulls_and_drains_past_cap() {
   let with_nulls = json!([
       null,
       { "code": "inv_one", "uses": 1, "max_uses": 5 },
       null,
       { "code": "inv_two", "uses": 0, "max_uses": 10 },
       null
   ])
   .to_string();
   let parsed = parse_invite_list(&with_nulls);
   assert_eq!(parsed.len(), 2);
   assert_eq!(parsed[0].code.as_deref(), Some("inv_one"));
   assert_eq!(parsed[1].code.as_deref(), Some("inv_two"));

   let mut raw = vec![serde_json::Value::Null];
   for i in 0..50 {
      if i % 5 == 0 {
         raw.push(serde_json::Value::Null);
      }
      raw.push(json!({ "code": format!("code_{i}"), "extra": [1, 2, 3] }));
   }
   raw.push(serde_json::Value::Null);
   let capped = parse_invite_list(&serde_json::to_string(&raw).unwrap());
   assert_eq!(capped.len(), MAX_PARSED_INVITES);
   assert_eq!(capped[0].code.as_deref(), Some("code_0"));
   assert_eq!(
      capped[MAX_PARSED_INVITES - 1].code.as_deref(),
      Some("code_31")
   );
}

#[test]
fn the_codes_of_all_invites_fit_into_a_toast() {
   let mut h = TestHarnessV2::<FriendInvites>::new();
   h.enable().unwrap();
   // Discord allows five and shows two lines of a toast.
   let codes = [
      "aB3dE5fG7h",
      "bC4eF6gH8i",
      "cD5fG7hI9j",
      "dE6gH8iJ1k",
      "eF7hI9jK2l",
   ];
   for (count, expected) in [
      (2, "Friend invites: aB3dE5fG7h (0/5), bC4eF6gH8i (0/5)"),
      (3, "Friend invites: aB3dE5fG7h, bC4eF6gH8i, cD5fG7hI9j"),
      (
         5,
         "aB3dE5fG7h, bC4eF6gH8i, cD5fG7hI9j, dE6gH8iJ1k, eF7hI9jK2l",
      ),
   ] {
      h.dispatch_outgoing(&json!({ "content": "/view friend invites" }).to_string());
      let list = codes[..count]
         .iter()
         .map(|code| json!({ "code": code, "uses": 0, "max_uses": 5 }));
      let request = h.host().rest_requests.last().unwrap().0;
      h.dispatch_rest_response(
         request,
         Ok(&RestResponse {
            status_code: 200,
            body_json:   serde_json::Value::from_iter(list).to_string(),
         }),
      );
      assert_eq!(h.host().typed_toasts.last().unwrap().0, expected);
   }
}
