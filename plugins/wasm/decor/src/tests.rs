//! Unit tests for `Decor` (`@0.2.0`).

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   HttpResponseEvent,
   ImplementedHooks,
   PluginV2,
   SettingValue,
   UiActionEvent,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   profile::OpenProfile,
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
         id_name:       Some(format!("popout-frame-{uid}")),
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
   assert!(!m.needs_v2.contains(&GrantV2::UiTapMouse));
   assert!(m.base.needs.contains(&Grant::Gateway));
   assert!(m.base.needs.contains(&Grant::UiSurface));
   assert!(m.hooks.contains(ImplementedHooks::UI_ACTION));
   assert!(!m.hooks.contains(ImplementedHooks::UI_MOUSE));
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
   h.host_mut().v1.current_user_id = Some("110000000000000001".to_owned());
   h.enable().unwrap();
   assert_eq!(h.host().ui_targets, OpenProfile::targets());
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
   // Both stand below each other, side by side they are too wide.
   let ops = h.dispatch_ui(&profile_node("110000000000000001"));
   assert!(matches!(
      ops.as_slice(),
      [UiOp::PushElement(UiElement::Column(column))] if matches!(
         column.children.as_slice(),
         [UiLeafElement::Text(_), UiLeafElement::Button(_)]
      )
   ));
   assert_eq!(h.host().http_requests.len(), 2);
   let (user_id_req, u_req) = h.host().http_requests[1].clone();
   assert_eq!(
      u_req.url,
      r"https://decor.fieryflames.dev/api/users?ids=%5B%22110000000000000001%22%5D"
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
   let UiOp::PushElement(UiElement::Column(row)) = &ops2[0] else {
      panic!("expected Column");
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
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "decor.auth".to_owned(),
      target_id:    None,
      payload_json: None,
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
   assert!(h.dispatch_ui(&profile_node(other_id)).is_empty());
   h.set_setting("agreedToGuidelines", SettingValue::Bool(false));
   assert!(h.dispatch_ui(&profile_node(other_id)).is_empty());
   h.set_setting("agreedToGuidelines", SettingValue::Bool(true));
   assert!(!h.host().v1.badges.contains_key("decor-active"));

   // Local account without a remote Decor entry still receives changeDecoration
   // fallback.
   let self_ops = h.dispatch_ui(&profile_node(self_id));
   let UiOp::PushElement(UiElement::Column(self_row)) = &self_ops[0] else {
      panic!("expected Column for self user");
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

/// Discord numbers elements without a name too, and the numbers look like
/// people.
#[test]
fn the_number_of_a_nameless_element_is_nobody() {
   let own = "110000000000000001";
   let mut h = TestHarnessV2::<Decor>::new();
   h.host_mut().v1.current_user_id = Some(own.to_owned());
   h.enable().unwrap();
   let mut node = profile_node(own);
   node.ancestors.insert(0, UiAncestorInfo {
      id_name:       Some("el".to_owned()),
      id_number:     Some(348_851_386_974_745_083),
      automation_id: None,
      label:         None,
   });
   assert_eq!(h.dispatch_ui(&node).len(), 1, "the own profile");
   let (_, asked) = h.host().http_requests.last().unwrap();
   assert!(asked.url.contains(own), "{}", asked.url);
}

#[test]
fn resolves_dm_sidebar_profiles_and_skips_nested_profile_bodies() {
   let dm_user = "110000000000000009";
   let mut h = TestHarnessV2::<Decor>::new();
   h.enable().unwrap();
   let presets_req = h.host().http_requests[0].0;
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  presets_req,
      status:  200,
      headers: Vec::new(),
      body:    b"[]".to_vec(),
      error:   None,
   });

   let dm_body = UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some("profile-body".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   };
   let dm_username = UiNodeSnapshot {
      node_handle:        2,
      matched_target_idx: 1,
      id_name:            Some(format!("profile-open-username-{dm_user}")),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   };

   // Before seeing the DM sidebar username, profile-body resolves nobody.
   assert!(h.dispatch_ui(&dm_body).is_empty());
   assert_eq!(h.host().http_requests.len(), 1);

   // Seeing the username asks for a refresh so profile-body is drawn with the
   // user.
   let before_refresh = h.host().v1.refresh_requests;
   assert!(h.dispatch_ui(&dm_username).is_empty());
   assert!(h.host().v1.refresh_requests > before_refresh);

   // Next profile-body fetches Decor for dm_user.
   assert!(h.dispatch_ui(&dm_body).is_empty());
   assert_eq!(h.host().http_requests.len(), 2);
   let (user_req, req) = h.host().http_requests[1].clone();
   assert!(req.url.contains(dm_user), "{}", req.url);
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  user_req,
      status:  200,
      headers: Vec::new(),
      body:    json!({ dm_user: "dmhash77" }).to_string().into_bytes(),
      error:   None,
   });

   // Renders with DM sidebar padding; nested profile-body is skipped.
   let ops = h.dispatch_ui(&dm_body);
   assert!(matches!(
      ops.as_slice(),
      [UiOp::PushElement(UiElement::Column(col))] if col.padding_px == Some(12.0)
   ));
   let mut nested = dm_body.clone();
   nested.ancestors.push(UiAncestorInfo {
      id_name:       Some("profile-body".to_owned()),
      id_number:     None,
      automation_id: None,
      label:         None,
   });
   assert!(h.dispatch_ui(&nested).is_empty());

   // Disable clears OpenProfile so re-enabling does not reuse dm_user.
   h.disable();
   h.enable().unwrap();
   let presets_req2 = h.host().http_requests.last().unwrap().0;
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  presets_req2,
      status:  200,
      headers: Vec::new(),
      body:    b"[]".to_vec(),
      error:   None,
   });
   let reqs_before = h.host().http_requests.len();
   assert!(h.dispatch_ui(&dm_body).is_empty());
   assert_eq!(h.host().http_requests.len(), reqs_before);
}
