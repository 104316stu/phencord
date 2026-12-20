//! Unit tests for `Dearrow` (`@0.2.0`).

#![forbid(unsafe_code)]

use phencord_sdk::{
   DispatchPhase,
   GrantV2,
   HttpResponseEvent,
   ImplementedHooks,
   MouseButton,
   PluginV2,
   SettingKind,
   SettingValue,
   TextContext,
   UiElement,
   UiLeafElement,
   UiMouseEvent,
   UiNodeSnapshot,
   UiOp,
   UiTextOp,
   UiTextSnapshot,
   Verdict,
   testing::TestHarnessV2,
};
use serde_json::{
   Value,
   json,
};

use crate::{
   Dearrow,
   json_rewrite::{
      rewrite_youtube_embeds,
      scan_youtube_embeds,
   },
   youtube::{
      DearrowEntry,
      MAX_CACHE_ENTRIES,
      MAX_TOOLTIP_BYTES,
      branding_url,
      clamp_tooltip,
      extract_youtube_video_id,
      parse_branding_response,
   },
};

#[test]
fn manifest_matches_catalog() {
   let m = <Dearrow as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "dearrow");
   assert_eq!(m.base.name, "Dearrow");
   assert_eq!(m.base.tags, vec!["Media", "Utility"]);
   assert!(m.base.dependencies.is_empty());
   assert!(m.needs_v2.contains(&GrantV2::HttpFetch));
   assert!(m.hooks.contains(ImplementedHooks::HTTP_RESPONSE));

   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "hideButton",
      "replaceElements",
      "dearrowByDefault"
   ]);
   assert!(m.base.settings[0].requires_restart);
   assert!(m.base.settings[1].requires_restart);
   assert!(!m.base.settings[2].requires_restart);
   match &m.base.settings[1].kind {
      SettingKind::Select(spec) => {
         assert_eq!(spec.default_val, "0");
         let vals: Vec<&str> = spec.options.iter().map(|o| o.value.as_str()).collect();
         assert_eq!(vals, vec!["0", "1", "2"]);
      },
      other => panic!("expected select, got {other:?}"),
   }
}

#[test]
fn youtube_id_extraction_and_branding_parser_are_strict() {
   for url in [
      "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
      "https://youtu.be/dQw4w9WgXcQ?t=42",
      "https://m.youtube.com/shorts/dQw4w9WgXcQ",
      "https://youtube.com/live/dQw4w9WgXcQ",
      "https://www.youtube.com/embed/dQw4w9WgXcQ",
   ] {
      assert_eq!(
         extract_youtube_video_id(url).as_deref(),
         Some("dQw4w9WgXcQ"),
         "failed on {url}"
      );
   }
   for bad in [
      "https://evil.example/watch?v=dQw4w9WgXcQ",
      "https://youtube.com/watch?v=short",
      "https://youtube.com/watch?v=bad!chars!!",
      "https://user@youtube.com/watch?v=dQw4w9WgXcQ",
   ] {
      assert!(extract_youtube_video_id(bad).is_none(), "must reject {bad}");
   }

   assert_eq!(
      branding_url("dQw4w9WgXcQ").as_deref(),
      Some("https://sponsor.ajay.app/api/branding?videoID=dQw4w9WgXcQ")
   );
   for bad_id in [
      "",
      "short",
      "too_long_video_id",
      "../etc/pass",
      "dQw4w9WgXc!",
      "a/b/c/d/e/f",
   ] {
      assert_eq!(
         branding_url(bad_id),
         None,
         "branding_url must reject {bad_id:?}"
      );
   }

   let body = json!({
       "titles": [
           {"title": "Original", "original": true, "votes": 99, "locked": false},
           {"title": "Low votes", "original": false, "votes": 1, "locked": false},
           {"title": ">Clean Title\u{202E}", "original": false, "votes": 2, "locked": true},
       ],
       "thumbnails": [
           {"timestamp": 12.5, "original": false, "votes": 5, "locked": false},
       ],
       "extraField": {"ignored": true}
   });
   let parsed = parse_branding_response("dQw4w9WgXcQ", body.to_string().as_bytes()).unwrap();
   assert_eq!(parsed.title.as_deref(), Some("Clean Title"));
   assert_eq!(
      parsed.thumbnail_url.as_deref(),
      Some("https://dearrow-thumb.ajay.app/api/v2/getThumbnail?videoID=dQw4w9WgXcQ&time=12.50")
   );
}

#[test]
fn fetches_rewrites_embeds_sets_ui_text_toggles_and_cleans_up() {
   let mut h = TestHarnessV2::<Dearrow>::new();
   h.enable().unwrap();
   assert_eq!(h.host().ui_text_scopes.len(), 1);
   assert_eq!(h.host().ui_targets.len(), 1);

   let msg = json!({
        "id": "140000000000000001",
        "keep_me": {"nested": [1, 2, 3]},
        "embeds": [{
            "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "title": "CLICKBAIT!!!",
            "thumbnail": {"url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg", "width": 1280}
        }]
    })
    .to_string();

   // First pass triggers fetch without mutating.
   assert_eq!(h.dispatch_incoming(&msg), Verdict::Pass);
   assert_eq!(h.host().http_requests.len(), 1);
   let (req_id, req) = h.host().http_requests[0].clone();
   assert_eq!(
      req.url,
      "https://sponsor.ajay.app/api/branding?videoID=dQw4w9WgXcQ"
   );

   h.dispatch_http_response(&HttpResponseEvent {
        req_id,
        status: 200,
        headers: Vec::new(),
        body: json!({
            "titles": [{"title": "Never Gonna Give You Up", "original": false, "votes": 10, "locked": true}],
            "thumbnails": [{"timestamp": 3.0, "original": false, "votes": 4, "locked": false}]
        })
        .to_string()
        .into_bytes(),
        error: None,
    });

   // Second pass rewrites both title and thumbnail while preserving unknown
   // fields.
   match h.dispatch_incoming(&msg) {
      Verdict::Modified(out) => {
         let v: Value = serde_json::from_str(&out).unwrap();
         assert_eq!(v["keep_me"]["nested"][2], 3);
         assert_eq!(v["embeds"][0]["title"], "Never Gonna Give You Up");
         assert_eq!(
            v["embeds"][0]["thumbnail"]["url"],
            "https://dearrow-thumb.ajay.app/api/v2/getThumbnail?videoID=dQw4w9WgXcQ&time=3.00"
         );
         assert_eq!(v["embeds"][0]["thumbnail"]["width"], 1280);
      },
      other => panic!("expected Modified, got {other:?}"),
   }

   // `on_ui_text` replaces embed-title-* text.
   let ops = h.dispatch_ui_text(&UiTextSnapshot {
      matched_scope_idx: 0,
      text:              "CLICKBAIT!!!".to_owned(),
      context:           TextContext::Unknown,
      has_plain_color:   true,
      id_path:           vec!["embed-title-dQw4w9WgXcQ".to_owned()],
      ancestor_divs:     0,
      runs:              Vec::new(),
   });
   assert_eq!(ops, vec![UiTextOp::SetText(
      "Never Gonna Give You Up".to_owned()
   )]);

   // `on_ui` pushes toggle button; clicking toggles back to original.
   let node = UiNodeSnapshot {
      node_handle:        1,
      matched_target_idx: 0,
      id_name:            Some("embed-title-dQw4w9WgXcQ".to_owned()),
      id_number:          None,
      automation_id:      None,
      label:              None,
      child_count:        0,
      background_rgba:    None,
      view_id:            None,
      nearest_id:         None,
      ancestors:          Vec::new(),
   };
   let ui_ops = h.dispatch_ui(&node);
   assert!(matches!(
       &ui_ops[0],
       UiOp::PushElement(UiElement::Leaf(UiLeafElement::Button(b))) if b.label == "Original"
   ));
   h.dispatch_ui_mouse_action(&UiMouseEvent {
      action_id:    "dearrow.toggle".to_owned(),
      target_id:    Some("dQw4w9WgXcQ".to_owned()),
      button:       MouseButton::Left,
      phase:        DispatchPhase::Bubble,
      shift:        false,
      ctrl:         false,
      alt:          false,
      meta:         false,
      payload_json: None,
      clicks:       1,
   });
   assert_eq!(h.dispatch_incoming(&msg), Verdict::Pass);

   // replaceElements = "2" rewrites thumbnail only, leaving title untouched.
   h.dispatch_ui_mouse_action(&UiMouseEvent {
      action_id:    "dearrow.toggle".to_owned(),
      target_id:    Some("dQw4w9WgXcQ".to_owned()),
      button:       MouseButton::Left,
      phase:        DispatchPhase::Bubble,
      shift:        false,
      ctrl:         false,
      alt:          false,
      meta:         false,
      payload_json: None,
      clicks:       1,
   });
   h.set_setting("replaceElements", SettingValue::String("2".to_owned()));
   match h.dispatch_incoming(&msg) {
      Verdict::Modified(out) => {
         let v: Value = serde_json::from_str(&out).unwrap();
         assert_eq!(v["embeds"][0]["title"], "CLICKBAIT!!!");
         assert!(
            v["embeds"][0]["thumbnail"]["url"]
               .as_str()
               .unwrap()
               .starts_with("https://dearrow-thumb.ajay.app/")
         );
      },
      other => panic!("expected Modified, got {other:?}"),
   }

   // hideButton clears ui_targets.
   h.set_setting("hideButton", SettingValue::Bool(true));
   assert!(h.host().ui_targets.is_empty());

   // Bounds & tooltip clamp & disable cleanup.
   assert!(clamp_tooltip(&"z".repeat(400)).len() <= MAX_TOOLTIP_BYTES);
   for i in 0..=MAX_CACHE_ENTRIES {
      let vid = format!("vid{i:08}");
      let m = json!({"embeds": [{"url": format!("https://youtu.be/{vid}")}]}).to_string();
      let _ = h.dispatch_incoming(&m);
   }
   h.disable();
   assert!(h.host().ui_text_scopes.is_empty());
   assert!(h.host().ui_targets.is_empty());
   assert!(!h.host().cancelled_http.is_empty());
}

#[test]
fn branding_parser_handles_null_fields_null_elements_and_drains() {
   let null_titles = json!({
       "titles": null,
       "thumbnails": [null, {"timestamp": 5.0, "original": false, "votes": 2, "locked": false}]
   });
   let parsed_a =
      parse_branding_response("dQw4w9WgXcQ", null_titles.to_string().as_bytes()).unwrap();
   assert_eq!(parsed_a.title, None);
   assert_eq!(
      parsed_a.thumbnail_url.as_deref(),
      Some("https://dearrow-thumb.ajay.app/api/v2/getThumbnail?videoID=dQw4w9WgXcQ&time=5.00")
   );

   let null_thumbs = json!({
       "titles": [null, {"title": "Clean", "original": false, "votes": 3, "locked": false}],
       "thumbnails": null
   });
   let parsed_b =
      parse_branding_response("dQw4w9WgXcQ", null_thumbs.to_string().as_bytes()).unwrap();
   assert_eq!(parsed_b.title.as_deref(), Some("Clean"));
   assert_eq!(parsed_b.thumbnail_url, None);

   let mut titles = Vec::new();
   for i in 0..30 {
      titles
         .push(json!({"title": format!("T{i}"), "original": false, "votes": i, "locked": false}));
   }
   let parsed_c = parse_branding_response(
      "dQw4w9WgXcQ",
      json!({"titles": titles}).to_string().as_bytes(),
   )
   .unwrap();
   assert_eq!(parsed_c.title.as_deref(), Some("T15"));
}

#[test]
fn streaming_parsers_stay_aligned_on_wrong_types_and_cap_depth() {
   let weird_msg = json!({
       "embeds": [
           null,
           42,
           ["bad"],
           {"url": {"nested": [1]}, "title": ["x"]},
           {"url": "https://youtu.be/dQw4w9WgXcQ", "title": {"bad": true}},
           {"title": "Kept Title", "url": "https://youtu.be/abcDEF12345"}
       ]
   });
   let found = scan_youtube_embeds(&weird_msg.to_string());
   assert_eq!(found.len(), 2);
   assert_eq!(found[0].video_id, "dQw4w9WgXcQ");
   assert_eq!(found[0].original_title, None);
   assert_eq!(found[1].video_id, "abcDEF12345");
   assert_eq!(found[1].original_title.as_deref(), Some("Kept Title"));

   let weird_branding = json!({
       "titles": [
           null,
           "nope",
           {"original": [1, 2], "locked": {"a": 1}, "votes": "bad", "title": "Aligned Title"},
           {"title": [], "original": false, "votes": 99}
       ],
       "thumbnails": [
           "bad",
           {"original": {}, "locked": [], "votes": [5], "timestamp": 7.5}
       ]
   });
   let parsed =
      parse_branding_response("dQw4w9WgXcQ", weird_branding.to_string().as_bytes()).unwrap();
   assert_eq!(parsed.title.as_deref(), Some("Aligned Title"));
   assert_eq!(
      parsed.thumbnail_url.as_deref(),
      Some("https://dearrow-thumb.ajay.app/api/v2/getThumbnail?videoID=dQw4w9WgXcQ&time=7.50")
   );

   let map_titles = json!({"titles": {"bad": 1}, "thumbnails": [{"timestamp": 2.0}]});
   let parsed_map =
      parse_branding_response("dQw4w9WgXcQ", map_titles.to_string().as_bytes()).unwrap();
   assert_eq!(parsed_map.title, None);
   assert!(parsed_map.thumbnail_url.is_some());

   // Deeply nested JSON past MAX_JSON_DEPTH returns None without recursing or
   // rewriting.
   let mut entries = std::collections::HashMap::new();
   let entry = DearrowEntry {
      title:         Some("Clean".to_owned()),
      thumbnail_url: None,
   };
   entries.insert("dQw4w9WgXcQ", &entry);
   let deep = format!(
      r#"{{"embeds":[{{"url":"https://youtu.be/dQw4w9WgXcQ","title":"Raw"}}],"pad":{}{}}}"#,
      "[".repeat(70),
      "]".repeat(70)
   );
   assert_eq!(rewrite_youtube_embeds(&deep, &entries, true, false), None);
}

#[test]
fn toggle_fetches_on_first_click_when_dearrow_by_default_is_false() {
   let mut h = TestHarnessV2::<Dearrow>::new();
   h.set_setting("dearrowByDefault", SettingValue::Bool(false));
   h.enable().unwrap();

   let msg = json!({
       "id": "140000000000000002",
       "embeds": [{
           "url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
           "title": "CLICKBAIT!!!"
       }]
   })
   .to_string();

   // Incoming message does not prefetch when dearrowByDefault = false.
   assert_eq!(h.dispatch_incoming(&msg), Verdict::Pass);
   assert!(h.host().http_requests.is_empty());

   // First toggle click switches to Dearrow and fetches immediately.
   h.dispatch_ui_mouse_action(&UiMouseEvent {
      action_id:    "dearrow.toggle".to_owned(),
      target_id:    Some("dQw4w9WgXcQ".to_owned()),
      button:       MouseButton::Left,
      phase:        DispatchPhase::Bubble,
      shift:        false,
      ctrl:         false,
      alt:          false,
      meta:         false,
      payload_json: None,
      clicks:       1,
   });
   assert_eq!(h.host().http_requests.len(), 1);
   let (req_id, req) = h.host().http_requests[0].clone();
   assert_eq!(
      req.url,
      "https://sponsor.ajay.app/api/branding?videoID=dQw4w9WgXcQ"
   );

   h.dispatch_http_response(&HttpResponseEvent {
      req_id,
      status: 200,
      headers: Vec::new(),
      body: json!({
          "titles": [{"title": "Clean Title", "original": false, "votes": 10, "locked": true}]
      })
      .to_string()
      .into_bytes(),
      error: None,
   });

   // DeArrow replacement is active right after the first click's response.
   match h.dispatch_incoming(&msg) {
      Verdict::Modified(out) => {
         let v: Value = serde_json::from_str(&out).unwrap();
         assert_eq!(v["embeds"][0]["title"], "Clean Title");
      },
      other => panic!("expected Modified, got {other:?}"),
   }

   // Clicking again switches back to original without issuing another fetch.
   h.dispatch_ui_mouse_action(&UiMouseEvent {
      action_id:    "dearrow.toggle".to_owned(),
      target_id:    Some("dQw4w9WgXcQ".to_owned()),
      button:       MouseButton::Left,
      phase:        DispatchPhase::Bubble,
      shift:        false,
      ctrl:         false,
      alt:          false,
      meta:         false,
      payload_json: None,
      clicks:       1,
   });
   assert_eq!(h.host().http_requests.len(), 1);
   assert_eq!(h.dispatch_incoming(&msg), Verdict::Pass);
}
