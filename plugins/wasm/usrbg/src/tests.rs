//! Unit tests for `USRBG` (`@0.2.0`).

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   HostError,
   HttpResponseEvent,
   ImplementedHooks,
   PluginV2,
   RestInterceptClass,
   RestInterceptEvent,
   SettingKind,
   SettingValue,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};
use serde_json::json;

use crate::{
   Usrbg,
   banner::parse_profile_banner,
};

const MAX: &str = "110000000000000001";
const IVY: &str = "110000000000000002";

fn around(id_name: &str, id_number: Option<u64>) -> UiAncestorInfo {
   UiAncestorInfo {
      id_name: Some(id_name.to_owned()),
      id_number,
      automation_id: None,
      label: None,
   }
}

/// The body of a profile that pops up, as Discord 2.0.102043 nests it. The
/// number of the element without a name means nobody.
fn profile_node(uid: &str) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some("profile-body".to_owned()),
      id_number:          None,
      automation_id:      Some("profile-body".to_owned()),
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          vec![
         around("el", Some(17_180_508_343_642_240_374)),
         around("profile", None),
         around("profile-popout", None),
         around("profile-loading", uid.parse().ok()),
      ],
   }
}

#[test]
fn manifest_matches_catalog() {
   let m = <Usrbg as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "usrbg");
   assert_eq!(m.base.name, "USRBG");
   assert_eq!(m.base.tags, vec!["Appearance", "Customisation"]);
   assert!(m.base.dependencies.is_empty());
   assert!(m.needs_v2.contains(&GrantV2::HttpFetch));
   assert!(!m.base.needs.contains(&Grant::Gateway));
   assert!(m.hooks.contains(ImplementedHooks::HTTP_RESPONSE));

   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec!["nitroFirst", "voiceBackground"]);
   assert!(!m.base.settings[0].requires_restart);
   assert!(!m.base.settings[1].requires_restart);
   match &m.base.settings[0].kind {
      SettingKind::Select(spec) => {
         assert_eq!(spec.default_val, "true");
         let vals: Vec<&str> = spec.options.iter().map(|o| o.value.as_str()).collect();
         assert_eq!(vals, vec!["true", "false"]);
      },
      other => panic!("expected select, got {other:?}"),
   }
}

fn answer(h: &mut TestHarnessV2<Usrbg>, status: u16, error: Option<HostError>) {
   let req_id = h.host().http_requests.last().expect("a request").0;
   h.dispatch_http_response(&HttpResponseEvent {
      req_id,
      status,
      headers: Vec::new(),
      body: vec![0xFF],
      error,
   });
}

fn is_marked(h: &mut TestHarnessV2<Usrbg>, uid: &str) -> bool {
   let ops = h.dispatch_ui(&profile_node(uid));
   let mark = matches!(
      ops.as_slice(),
      [UiOp::PushElement(UiElement::Leaf(UiLeafElement::Text(t)))] if t.text == "USRBG Banner"
   );
   assert!(mark || ops.is_empty(), "{ops:?}");
   mark
}

#[test]
fn asks_once_about_the_person_whose_profile_is_open() {
   let mut h = TestHarnessV2::<Usrbg>::new();
   h.enable().unwrap();
   assert!(h.host().http_requests.is_empty());

   assert!(!is_marked(&mut h, MAX) && !is_marked(&mut h, MAX));
   assert_eq!(h.host().http_requests.len(), 1);
   let request = &h.host().http_requests[0].1;
   assert_eq!(
      request.url,
      "https://usrbg.is-hardly.online/usrbg/v2/110000000000000001"
   );
   assert_eq!(
      request.headers[0].value, "bytes=0-0",
      "not the whole picture"
   );
   let before = h.host().v1.refresh_requests;
   answer(&mut h, 206, None);
   assert_eq!(h.host().v1.refresh_requests, before + 1);
   assert!(is_marked(&mut h, MAX) && is_marked(&mut h, MAX));

   assert!(!is_marked(&mut h, IVY));
   answer(&mut h, 404, None);
   assert!(!is_marked(&mut h, IVY));
   assert_eq!(h.host().http_requests.len(), 2);

   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert!(h.host().rest_intercept_subs.is_empty());
}

#[test]
fn waits_when_usrbg_does_not_answer() {
   let mut h = TestHarnessV2::<Usrbg>::new();
   h.enable().unwrap();
   for (status, error) in [(0, Some(HostError::Unavailable)), (429, None), (503, None)] {
      assert!(!is_marked(&mut h, MAX));
      let asked = h.host().http_requests.len();
      answer(&mut h, status, error);
      assert!(!is_marked(&mut h, MAX) && !is_marked(&mut h, IVY));
      assert_eq!(h.host().http_requests.len(), asked, "{status}");
      h.host_mut().v1.now_ms += 15_000;
   }
   is_marked(&mut h, MAX);
   answer(&mut h, 200, None);
   assert!(is_marked(&mut h, MAX));
}

#[test]
fn a_nitro_banner_comes_first_unless_the_setting_says_otherwise() {
   let mut h = TestHarnessV2::<Usrbg>::new();
   h.enable().unwrap();
   h.dispatch_rest_intercept(&RestInterceptEvent {
      class:       RestInterceptClass::UserProfile,
      status_code: 200,
      channel_id:  None,
      guild_id:    None,
      body_json:   json!({ "user": { "id": MAX, "banner": "nitro_hash" } }).to_string(),
   });
   assert!(!is_marked(&mut h, MAX));
   assert!(h.host().http_requests.is_empty(), "nothing to ask for");

   h.set_setting("nitroFirst", SettingValue::String("false".to_owned()));
   assert!(!is_marked(&mut h, MAX));
   answer(&mut h, 206, None);
   assert!(is_marked(&mut h, MAX));
}

#[test]
fn profiles_with_wrong_types_are_read() {
   let profile = json!({
       "id": [1, 2],
       "banner": { "bad": 1 },
       "user": { "id": "110000000000000009", "banner": "hash99" },
       "user_profile": ["bad"]
   });
   assert_eq!(
      parse_profile_banner(&profile.to_string()),
      Some(("110000000000000009".to_owned(), true))
   );
}

#[test]
fn the_profile_beside_a_direct_message_is_marked_too() {
   let mut h = TestHarnessV2::<Usrbg>::new();
   h.enable().unwrap();
   let beside_dm = UiNodeSnapshot {
      ancestors: vec![around("el", Some(17_180_508_343_642_240_374))],
      ..profile_node(MAX)
   };
   assert!(h.dispatch_ui(&beside_dm).is_empty());
   assert!(
      h.host().http_requests.is_empty(),
      "nobody knows whose it is"
   );

   let before = h.host().v1.refresh_requests;
   let name = UiNodeSnapshot {
      id_name: Some(format!("profile-open-username-{IVY}")),
      automation_id: None,
      ..beside_dm.clone()
   };
   for _ in 0..2 {
      assert!(h.dispatch_ui(&name).is_empty());
   }
   assert_eq!(h.host().v1.refresh_requests, before + 1);
   assert!(h.dispatch_ui(&beside_dm).is_empty());
   assert!(h.host().http_requests[0].1.url.ends_with(IVY));
   answer(&mut h, 206, None);
   let ops = h.dispatch_ui(&beside_dm);
   let [UiOp::PushElement(UiElement::Row(row))] = &ops[..] else {
      panic!("{ops:?}");
   };
   assert_eq!(row.padding_px, Some(12.0), "it keeps off the edge");
}
