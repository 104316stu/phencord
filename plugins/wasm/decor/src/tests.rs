//! Unit tests for `Decor` (`@0.2.0`).

#![forbid(unsafe_code)]

use phencord_sdk::{
   DispatchPhase,
   Grant,
   GrantV2,
   HttpResponseEvent,
   ImplementedHooks,
   MouseButton,
   PluginV2,
   SettingValue,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiMouseEvent,
   UiNodeSnapshot,
   UiOp,
   testing::TestHarnessV2,
};
use serde_json::json;

use crate::{
   Decor,
   api::{
      MAX_DECORATIONS,
      MAX_PRESETS,
      MAX_TOOLTIP_BYTES,
      MAX_USER_DECORS,
      clamp_tooltip,
      is_valid_decoration_hash,
      parse_presets_response,
      parse_user_decorations_map,
      validate_decoration_target,
   },
};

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
      ancestors:          vec![UiAncestorInfo {
         id_name:       Some(format!("user-profile-{uid}")),
         id_number:     None,
         automation_id: None,
         label:         None,
      }],
   }
}

#[test]
fn manifest_matches_catalog() {
   let m = <Decor as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "decor");
   assert_eq!(m.base.name, "Decor");
   assert_eq!(m.base.tags, vec!["Appearance", "Customisation"]);
   assert!(m.base.dependencies.is_empty());
   assert!(m.needs_v2.contains(&GrantV2::HttpFetch));
   assert!(m.needs_v2.contains(&GrantV2::OpenUrl));
   assert!(m.base.needs.contains(&Grant::Gateway));
   assert!(!m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::HTTP_RESPONSE));

   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec!["changeDecoration", "agreedToGuidelines"]);
}

#[test]
fn validates_hashes_urls_and_parses_presets_and_users() {
   assert!(is_valid_decoration_hash("abcd_1234-ef"));
   assert!(!is_valid_decoration_hash("../bad"));
   assert!(!is_valid_decoration_hash("a"));
   assert_eq!(
      validate_decoration_target("abcd1234").as_deref(),
      Some("https://cdn.decor.fieryflames.dev/abcd1234.png")
   );
   assert_eq!(
      validate_decoration_target("https://cdn.decor.fieryflames.dev/custom_hash.png").as_deref(),
      Some("https://cdn.decor.fieryflames.dev/custom_hash.png")
   );
   assert!(validate_decoration_target("https://evil.example/a.png").is_none());
   assert!(validate_decoration_target("https://cdn.decor.fieryflames.dev/../a.png").is_none());

   let presets = json!([
       {
           "id": "p1",
           "name": "Autumn\u{202E}",
           "decorations": [
               {"hash": "deadbeef12", "animated": true},
               {"hash": "../bad", "animated": false}
           ],
           "ignored": 42
       }
   ]);
   let parsed = parse_presets_response(presets.to_string().as_bytes());
   assert_eq!(parsed.len(), 1);
   assert_eq!(parsed[0].hash, "deadbeef12");
   assert_eq!(parsed[0].preset_name, "Autumn");
   assert!(parsed[0].animated);

   let users = json!({
       "110000000000000001": "hash_ok_123",
       "110000000000000002": null,
       "bad": "hash_ok_456"
   });
   let map = parse_user_decorations_map(users.to_string().as_bytes());
   assert_eq!(map.len(), 2);
   assert_eq!(map[0].1.as_deref(), Some("hash_ok_123"));
   assert_eq!(map[1].1, None);
   assert!(clamp_tooltip(&"d".repeat(400)).len() <= MAX_TOOLTIP_BYTES);
}

#[test]
fn fetches_presets_users_badges_oauth_and_cleans_up() {
   let mut h = TestHarnessV2::<Decor>::new();
   h.enable().unwrap();
   assert_eq!(h.host().ui_targets.len(), 1);
   assert_eq!(h.host().http_requests.len(), 1);
   let (presets_id, p_req) = h.host().http_requests[0].clone();
   assert_eq!(
      p_req.url,
      "https://decor.fieryflames.dev/api/decorations/presets"
   );

   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  presets_id,
      status:  200,
      headers: Vec::new(),
      body:    json!([{"name": "Pack", "decorations": [{"hash": "abc12345", "animated": false}]}])
         .to_string()
         .into_bytes(),
      error:   None,
   });
   assert_eq!(h.plugin().preset_count(), 1);

   // Viewing profile without guidelines shows notice + Authorize button,
   // fetches user decor.
   let ops = h.dispatch_ui(&profile_node("110000000000000001"));
   assert_eq!(ops.len(), 1);
   assert_eq!(h.host().http_requests.len(), 2);
   let (user_id_req, u_req) = h.host().http_requests[1].clone();
   assert_eq!(
      u_req.url,
      "https://decor.fieryflames.dev/api/users?ids=110000000000000001"
   );

   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  user_id_req,
      status:  200,
      headers: Vec::new(),
      body:    json!({"110000000000000001": "userhash99"})
         .to_string()
         .into_bytes(),
      error:   None,
   });
   assert_eq!(
      h.plugin()
         .user_decoration_url("110000000000000001")
         .as_deref(),
      Some("https://cdn.decor.fieryflames.dev/userhash99.png")
   );

   let ops2 = h.dispatch_ui(&profile_node("110000000000000001"));
   let UiOp::PushElement(UiElement::Row(row)) = &ops2[0] else {
      panic!("expected Row");
   };
   assert!(
      row.children
         .iter()
         .any(|c| matches!(c, UiLeafElement::Text(t) if t.text == "Decor Active"))
   );
   assert!(h.host().v1.badges.contains_key("decor-active"));

   // Setting changeDecoration + agreedToGuidelines publishes CSS URL.
   h.set_setting("agreedToGuidelines", SettingValue::Bool(true));
   h.set_setting(
      "changeDecoration",
      SettingValue::String("customhash01".to_owned()),
   );
   assert!(
      h.host()
         .v1
         .css
         .as_deref()
         .unwrap()
         .contains("https://cdn.decor.fieryflames.dev/customhash01.png")
   );

   // OAuth button opens Decor authorize URL.
   h.dispatch_ui_mouse_action(&UiMouseEvent {
      action_id:    "decor.auth".to_owned(),
      target_id:    None,
      button:       MouseButton::Left,
      phase:        DispatchPhase::Bubble,
      shift:        false,
      ctrl:         false,
      alt:          false,
      meta:         false,
      payload_json: None,
      clicks:       1,
   });
   assert_eq!(h.host().open_urls.len(), 1);
   assert!(h.host().open_urls[0].starts_with("https://discord.com/api/oauth2/authorize"));

   // Capacity bound check for user_decorations.
   let mut big = serde_json::Map::new();
   for i in 0..(MAX_USER_DECORS + 10) {
      big.insert(
         format!("{}", 110_000_000_000_000_000u64 + i as u64),
         json!("validhash"),
      );
   }
   let parsed_big =
      parse_user_decorations_map(&serde_json::Value::Object(big).to_string().into_bytes());
   assert_eq!(parsed_big.len(), MAX_USER_DECORS);

   h.disable();
   assert!(h.host().ui_targets.is_empty());
   assert_eq!(h.plugin().preset_count(), 0);
}

#[test]
fn rejects_css_injection_urls_and_drains_null_or_oversized_presets() {
   let css_payload = r#"https://cdn.decor.fieryflames.dev/a");color:red;("#;
   for bad in [
      css_payload,
      "https://cdn.decor.fieryflames.dev/a'b.png",
      "https://cdn.decor.fieryflames.dev/a(b).png",
      "https://cdn.decor.fieryflames.dev/a;color:red",
      "https://cdn.decor.fieryflames.dev/a{b}.png",
      "https://cdn.decor.fieryflames.dev/a\\b.png",
      "https://cdn.decor.fieryflames.dev/a<b>.png",
      "https://cdn.decor.fieryflames.dev/a b.png",
      "https://cdn.decor.fieryflames.dev/a\nb.png",
      "https://cdn.decor.fieryflames.dev//evil.png",
   ] {
      assert!(
         validate_decoration_target(bad).is_none(),
         "must reject {bad:?}"
      );
   }

   let mut h = TestHarnessV2::<Decor>::new();
   h.enable().unwrap();
   h.set_setting("agreedToGuidelines", SettingValue::Bool(true));
   h.set_setting(
      "changeDecoration",
      SettingValue::String(css_payload.to_owned()),
   );
   let css = h.host().v1.css.as_deref().unwrap_or_default();
   assert!(!css.contains("--phencord-decor-active-url"));
   assert!(!css.contains("color:red"));

   let with_nulls = json!([
       null,
       {
           "name": "NullDecs",
           "decorations": null
       },
       {
           "name": "Mixed",
           "decorations": [null, {"hash": "goodhash1", "animated": false}]
       }
   ]);
   let parsed_nulls = parse_presets_response(with_nulls.to_string().as_bytes());
   assert_eq!(parsed_nulls.len(), 1);
   assert_eq!(parsed_nulls[0].hash, "goodhash1");

   let presets_overflow: Vec<_> = (0..(MAX_PRESETS + 5))
        .map(|i| json!({"name": format!("P{i}"), "decorations": [{"hash": format!("hash{i:04}"), "animated": false}]}))
        .collect();
   let parsed_presets = parse_presets_response(json!(presets_overflow).to_string().as_bytes());
   assert_eq!(parsed_presets.len(), MAX_PRESETS);

   let decs_overflow: Vec<_> = (0..(MAX_DECORATIONS + 10))
      .map(|i| json!({"hash": format!("item{i:04}"), "animated": false}))
      .collect();
   let parsed_decs = parse_presets_response(
      json!([{"name": "Big", "decorations": decs_overflow}])
         .to_string()
         .as_bytes(),
   );
   assert_eq!(parsed_decs.len(), MAX_DECORATIONS);
}

#[test]
fn presets_and_user_maps_stay_aligned_on_wrong_types() {
   let weird_presets = json!([
       "bad",
       {"name": [1, 2], "decorations": {"not": "seq"}},
       {
           "name": {"bad": true},
           "decorations": [
               42,
               {"hash": ["bad"], "animated": {"a": 1}},
               {"animated": "yes", "hash": "aligned01"}
           ]
       }
   ]);
   let parsed = parse_presets_response(weird_presets.to_string().as_bytes());
   assert_eq!(parsed.len(), 1);
   assert_eq!(parsed[0].hash, "aligned01");
   assert_eq!(parsed[0].preset_name, "");
   assert!(!parsed[0].animated);

   let weird_users = json!({
       "110000000000000001": {"nested": [1, 2]},
       "110000000000000002": ["bad"],
       "110000000000000003": "goodhash99"
   });
   let users = parse_user_decorations_map(weird_users.to_string().as_bytes());
   assert_eq!(users.len(), 3);
   assert_eq!(users[0].1, None);
   assert_eq!(users[1].1, None);
   assert_eq!(users[2].1.as_deref(), Some("goodhash99"));
}

#[test]
fn local_change_decoration_fallback_only_applies_to_own_account() {
   let self_id = "110000000000000001";
   let other_id = "110000000000000002";

   let mut h = TestHarnessV2::<Decor>::new();
   h.host_mut().v1.current_user_id = Some(self_id.to_owned());
   h.enable().unwrap();
   h.set_setting("agreedToGuidelines", SettingValue::Bool(true));
   h.set_setting(
      "changeDecoration",
      SettingValue::String("customhash01".to_owned()),
   );

   // Seed both accounts with no remote Decor entry.
   let other_ops = h.dispatch_ui(&profile_node(other_id));
   let UiOp::PushElement(UiElement::Row(other_row)) = &other_ops[0] else {
      panic!("expected Row for other user");
   };
   assert!(
      other_row
         .children
         .iter()
         .all(|c| !matches!(c, UiLeafElement::Text(t) if t.text == "Decor Active"))
   );
   assert!(!h.host().v1.badges.contains_key("decor-active"));

   // Local account without a remote Decor entry still receives changeDecoration
   // fallback.
   let self_ops = h.dispatch_ui(&profile_node(self_id));
   let UiOp::PushElement(UiElement::Row(self_row)) = &self_ops[0] else {
      panic!("expected Row for self user");
   };
   assert!(
      self_row
         .children
         .iter()
         .any(|c| matches!(c, UiLeafElement::Text(t) if t.text == "Decor Active"))
   );
   assert_eq!(
      h.host()
         .v1
         .badges
         .get("decor-active")
         .map(|b| b.target_id.as_str()),
      Some(self_id)
   );
}
