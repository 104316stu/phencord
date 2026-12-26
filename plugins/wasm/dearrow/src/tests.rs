//! Unit tests for `Dearrow` (`@0.2.0`).

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   HttpResponseEvent,
   ImplementedHooks,
   PluginV2,
   SettingKind,
   SettingValue,
   TextContext,
   UiActionEvent,
   UiAncestorInfo,
   UiElement,
   UiLeafElement,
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
   MAX_WAITING,
   json_rewrite::{
      rewrite_youtube_embeds,
      scan_message,
   },
   youtube::{
      DearrowEntry,
      MAX_CACHE_ENTRIES,
      branding_url,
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
   assert!(m.base.needs.contains(&Grant::UiSurface));
   assert!(m.needs_v2.contains(&GrantV2::HttpFetch));
   assert!(!m.needs_v2.contains(&GrantV2::UiTapMouse));
   assert!(m.hooks.contains(ImplementedHooks::UI_ACTION));
   assert!(!m.hooks.contains(ImplementedHooks::UI_MOUSE));
   assert!(m.hooks.contains(ImplementedHooks::HTTP_RESPONSE));

   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "hideButton",
      "replaceElements",
      "dearrowByDefault"
   ]);
   assert!(!m.base.settings[0].requires_restart);
   assert!(!m.base.settings[1].requires_restart);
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
      Some("https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID=dQw4w9WgXcQ&time=12.5")
   );
}

const VIDEO: &str = "dQw4w9WgXcQ";
const MESSAGE: &str = "140000000000000001";

/// A message with a link and its cards, as Discord sends it.
fn message(content: &str, videos: &[&str]) -> String {
   let embeds: Vec<Value> = videos
      .iter()
      .map(|video| {
         json!({
             "url": format!("https://www.youtube.com/watch?v={video}"),
             "title": "YOU WON'T BELIEVE THIS",
             "thumbnail": {"url": "https://i.ytimg.com/vi/x/maxresdefault.jpg"}
         })
      })
      .collect();
   json!({"id": MESSAGE, "content": content, "embeds": embeds}).to_string()
}

fn answer(h: &mut TestHarnessV2<Dearrow>, title: &str) {
   let (req_id, _) = h.host().http_requests.last().unwrap().clone();
   let body = json!({"titles": [{"title": title, "original": false, "votes": 9, "locked": true}]});
   h.dispatch_http_response(&HttpResponseEvent {
      req_id,
      status: 200,
      headers: Vec::new(),
      body: body.to_string().into_bytes(),
      error: None,
   });
}

fn title(h: &mut TestHarnessV2<Dearrow>, words: &[&str]) -> Vec<String> {
   title_at(h, 0, words)
}

/// What the words of the title of the card at `place` say now. Discord draws
/// each one twice, the second time in elements of its own.
fn title_at(h: &mut TestHarnessV2<Dearrow>, place: usize, words: &[&str]) -> Vec<String> {
   let mut shown = Vec::new();
   for (i, word) in words.iter().enumerate() {
      let name = match i {
         0 => format!("embed-title-{MESSAGE}-{place}"),
         _ => format!("embed-title-{MESSAGE}-{place}.p{i}"),
      };
      let path = ["el".to_owned(), name, "{}/word/{}/{}".to_owned()];
      let mut both = [2, 3].map(|depth| {
         let ops = h.dispatch_ui_text(&UiTextSnapshot {
            matched_scope_idx: 0,
            text:              (*word).to_owned(),
            context:           TextContext::Unknown,
            has_plain_color:   true,
            id_path:           path[..depth].to_vec(),
            ancestor_divs:     0,
            runs:              Vec::new(),
         });
         match ops.as_slice() {
            [] => (*word).to_owned(),
            [UiTextOp::SetText(text)] => text.clone(),
            other => panic!("{other:?}"),
         }
      });
      assert_eq!(both[0], both[1]);
      shown.push(std::mem::take(&mut both[0]));
   }
   shown
}

/// The button in the corner of the card, whether it is on.
fn button(h: &mut TestHarnessV2<Dearrow>) -> Option<bool> {
   let ancestor = |id: String| {
      UiAncestorInfo {
         id_name:       Some(id),
         id_number:     None,
         automation_id: None,
         label:         None,
      }
   };
   let element = |ancestors: Vec<UiAncestorInfo>| {
      UiNodeSnapshot {
         node_handle: 1,
         matched_target_idx: 0,
         id_name: Some("el".to_owned()),
         id_number: None,
         automation_id: None,
         label: None,
         child_count: 2,
         background_rgba: None,
         view_id: None,
         nearest_id: None,
         ancestors,
      }
   };
   let named = || ancestor(format!("embed-article-{MESSAGE}-0"));
   let deeper = element(vec![ancestor("el".to_owned()), named()]);
   assert!(h.dispatch_ui(&deeper).is_empty());
   let card = element(vec![named()]);
   match h.dispatch_ui(&card).as_slice() {
      [] => None,
      [UiOp::PushElement(UiElement::Leaf(UiLeafElement::IconButton(button)))] => {
         assert_eq!(button.target_id.as_deref(), Some(VIDEO));
         Some(button.active)
      },
      other => panic!("{other:?}"),
   }
}

fn click(h: &mut TestHarnessV2<Dearrow>) {
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "dearrow.toggle".to_owned(),
      target_id:    Some(VIDEO.to_owned()),
      payload_json: None,
   });
}

const WORDS: [&str; 4] = ["YOU ", "WON'T ", "BELIEVE ", "THIS"];

#[test]
fn a_title_on_the_screen_changes_as_soon_as_the_answer_is_there() {
   let mut h = TestHarnessV2::<Dearrow>::new();
   h.enable().unwrap();
   assert_eq!(h.dispatch_incoming(&message("", &[VIDEO])), Verdict::Pass);
   assert_eq!(title(&mut h, &WORDS), WORDS);
   assert_eq!(button(&mut h), None);

   answer(&mut h, "A calm title");
   assert_eq!(title(&mut h, &WORDS), ["A calm title", "", "", ""]);
   assert_eq!(button(&mut h), Some(true));

   click(&mut h);
   assert_eq!(title(&mut h, &WORDS), WORDS);
   assert_eq!(button(&mut h), Some(false));
}

#[test]
fn a_title_that_came_in_new_can_go_back() {
   let mut h = TestHarnessV2::<Dearrow>::new();
   h.enable().unwrap();
   // The link comes first and is enough to ask. The card follows.
   let link = format!("look <https://youtu.be/{VIDEO}> now");
   assert_eq!(h.dispatch_incoming(&message(&link, &[])), Verdict::Pass);
   assert_eq!(h.host().http_requests.len(), 1);
   answer(&mut h, "A calm title");
   assert!(matches!(
      h.dispatch_incoming(&message(&link, &[VIDEO])),
      Verdict::Modified(_)
   ));

   let new = ["A ", "calm ", "title"];
   assert_eq!(title(&mut h, &new), new);
   click(&mut h);
   assert_eq!(title(&mut h, &new), ["YOU WON'T BELIEVE THIS", "", ""]);
}

#[test]
fn a_card_of_another_page_before_the_video_keeps_its_title() {
   let mut h = TestHarnessV2::<Dearrow>::new();
   h.enable().unwrap();
   let mut msg: Value = serde_json::from_str(&message("", &[VIDEO])).unwrap();
   let news = json!({ "url": "https://example.com/news", "title": "News" });
   msg["embeds"].as_array_mut().unwrap().insert(0, news);
   h.dispatch_incoming(&msg.to_string());
   answer(&mut h, "A calm title");
   assert_eq!(title_at(&mut h, 0, &["News"]), ["News"]);
   assert_eq!(title_at(&mut h, 1, &WORDS), ["A calm title", "", "", ""]);
}

#[test]
fn every_video_of_a_channel_gets_its_turn() {
   let mut h = TestHarnessV2::<Dearrow>::new();
   h.enable().unwrap();
   let videos: Vec<String> = (0..5).map(|i| format!("video-{i}-abc")).collect();
   let names: Vec<&str> = videos.iter().map(String::as_str).collect();
   h.dispatch_incoming(&message("", &names));
   h.dispatch_incoming(&message("", &names));
   for asked in 2..=5 {
      assert_eq!(h.host().http_requests.len(), asked);
      answer(&mut h, "A calm title");
   }
   assert_eq!(h.host().http_requests.len(), 5);
}

#[test]
fn a_video_without_a_better_title_has_no_button() {
   let mut h = TestHarnessV2::<Dearrow>::new();
   h.enable().unwrap();
   h.dispatch_incoming(&message("", &[VIDEO]));
   let (req_id, _) = h.host().http_requests[0].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id,
      status: 200,
      headers: Vec::new(),
      body: br#"{"titles": [], "thumbnails": []}"#.to_vec(),
      error: None,
   });
   assert_eq!(button(&mut h), None);
   assert_eq!(title(&mut h, &WORDS), WORDS);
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
            "thumbnail": {
                "url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg",
                "proxy_url": "https://images-ext-1.discordapp.net/external/a/https/i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg",
                "width": 1280
            }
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
            "https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID=dQw4w9WgXcQ&time=3"
         );
         assert_eq!(
            v["embeds"][0]["thumbnail"]["proxy_url"],
            v["embeds"][0]["thumbnail"]["url"]
         );
         assert_eq!(v["embeds"][0]["thumbnail"]["width"], 1280);
      },
      other => panic!("expected Modified, got {other:?}"),
   }

   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "dearrow.toggle".to_owned(),
      target_id:    Some("dQw4w9WgXcQ".to_owned()),
      payload_json: None,
   });
   assert_eq!(h.dispatch_incoming(&msg), Verdict::Pass);

   // replaceElements = "2" rewrites thumbnail only, leaving title untouched.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "dearrow.toggle".to_owned(),
      target_id:    Some("dQw4w9WgXcQ".to_owned()),
      payload_json: None,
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

   // Bounds & disable cleanup.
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
      Some("https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID=dQw4w9WgXcQ&time=5")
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
   let found = scan_message(&weird_msg.to_string()).embeds.unwrap();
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
      Some("https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID=dQw4w9WgXcQ&time=7.5")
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
   assert_eq!(
      h.dispatch_incoming(&message("https://youtu.be/dQw4w9WgXcQ", &[VIDEO])),
      Verdict::Pass
   );
   assert!(h.host().http_requests.is_empty());
   assert_eq!(button(&mut h), Some(false));

   // First toggle click switches to Dearrow and fetches immediately.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "dearrow.toggle".to_owned(),
      target_id:    Some("dQw4w9WgXcQ".to_owned()),
      payload_json: None,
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
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "dearrow.toggle".to_owned(),
      target_id:    Some("dQw4w9WgXcQ".to_owned()),
      payload_json: None,
   });
   assert_eq!(h.host().http_requests.len(), 1);
   assert_eq!(h.dispatch_incoming(&msg), Verdict::Pass);
}

#[test]
fn cached_and_duplicate_videos_do_not_stall_waiting_videos() {
   let mut h = TestHarnessV2::<Dearrow>::new();
   h.enable().unwrap();
   let answer_at = |h: &mut TestHarnessV2<Dearrow>, index: usize, title: &str| {
      let req_id = h.host().http_requests[index].0;
      let body =
         json!({"titles": [{"title": title, "original": false, "votes": 9, "locked": true}]});
      h.dispatch_http_response(&HttpResponseEvent {
         req_id,
         status: 200,
         headers: Vec::new(),
         body: body.to_string().into_bytes(),
         error: None,
      });
   };
   let v0 = "video-0-abc";
   let v1 = "video-1-abc";
   let v2 = "video-2-abc";
   let v3 = "video-3-abc";
   let v4 = "video-4-abc";
   // Cache v0 and v1 first.
   h.dispatch_incoming(&message("", &[v0, v1]));
   assert_eq!(h.host().http_requests.len(), 2);
   answer_at(&mut h, 0, "Cached 0");
   answer_at(&mut h, 1, "Cached 1");

   // v2 and v3 fill both slots; duplicate v3 and cached v0, v1 come before v4.
   let link3 = format!("https://youtu.be/{v3}");
   h.dispatch_incoming(&message("", &[v2]));
   h.dispatch_incoming(&message(&link3, &[v3]));
   h.dispatch_incoming(&message("", &[v0, v1, v4]));
   assert_eq!(h.host().http_requests.len(), 4);

   // Completing v2 must immediately start v4 instead of stalling on v3/v0/v1.
   answer_at(&mut h, 2, "Calm 2");
   assert_eq!(h.host().http_requests.len(), 5);
   assert!(h.host().http_requests[4].1.url.ends_with(v4));
   answer_at(&mut h, 3, "Calm 3");
   answer_at(&mut h, 4, "Calm 4");
   assert_eq!(h.host().http_requests.len(), 5);

   // Already-cached videos must not occupy waiting slots and crowd out new
   // ones.
   let cached: Vec<String> = (0..MAX_WAITING).map(|i| format!("cch{i:08}")).collect();
   for id in &cached {
      let before = h.host().http_requests.len();
      h.dispatch_incoming(&message("", &[id]));
      answer_at(&mut h, before, "Cached");
   }
   let base = h.host().http_requests.len();
   let fill_a = "fill-a-1234";
   let fill_b = "fill-b-1234";
   let fresh = "fresh-12345";
   h.dispatch_incoming(&message("", &[fill_a, fill_b]));
   for id in &cached {
      h.dispatch_incoming(&message("", &[id]));
   }
   h.dispatch_incoming(&message("", &[fresh]));
   answer_at(&mut h, base, "Fill A");
   assert_eq!(h.host().http_requests.len(), base + 3);
   assert!(h.host().http_requests[base + 2].1.url.ends_with(fresh));
   answer_at(&mut h, base + 1, "Fill B");
   answer_at(&mut h, base + 2, "Fresh");

   // After a 429 the video itself is asked for again, before those that wait.
   let v5 = "video-5-abc";
   let v6 = "video-6-abc";
   let v7 = "video-7-abc";
   let v8 = "video-8-abc";
   let before_429 = h.host().http_requests.len();
   h.host_mut().v1.now_ms = 1_000;
   h.dispatch_incoming(&message("", &[v5, v6, v7, v8]));
   assert_eq!(h.host().http_requests.len(), before_429 + 2);
   let req5 = h.host().http_requests[before_429].0;
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  req5,
      status:  429,
      headers: Vec::new(),
      body:    Vec::new(),
      error:   None,
   });
   assert_eq!(h.host().http_requests.len(), before_429 + 2);
   // After backoff expires, completing v6 fills both free slots with v5 and v7.
   h.host_mut().v1.now_ms = 20_000;
   let req6 = h.host().http_requests[before_429 + 1].0;
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  req6,
      status:  200,
      headers: Vec::new(),
      body:    br#"{"titles": [], "thumbnails": []}"#.to_vec(),
      error:   None,
   });
   assert_eq!(h.host().http_requests.len(), before_429 + 4);
   assert!(h.host().http_requests[before_429 + 2].1.url.ends_with(v5));
   assert!(h.host().http_requests[before_429 + 3].1.url.ends_with(v7));
}

#[test]
fn a_channel_full_of_videos_gets_all_its_titles() {
   let mut h = TestHarnessV2::<Dearrow>::new();
   h.enable().unwrap();
   let asked = |h: &TestHarnessV2<Dearrow>| -> Vec<String> {
      let id = |url: &str| url[url.len() - 11..].to_owned();
      let requests = h.host().http_requests.iter();
      requests.map(|(_, request)| id(&request.url)).collect()
   };
   let answer_to = |h: &mut TestHarnessV2<Dearrow>, index: usize| {
      let req_id = h.host().http_requests[index].0;
      h.dispatch_http_response(&HttpResponseEvent {
         req_id,
         status: 200,
         headers: Vec::new(),
         body: br#"{"titles": [], "thumbnails": []}"#.to_vec(),
         error: None,
      });
   };
   let videos: Vec<String> = (0..7).map(|i| format!("video-{i}-abc")).collect();
   // Four requests pass at once, then one every six seconds.
   h.host_mut().http_left = Some(4);
   for id in &videos {
      h.dispatch_incoming(&message("", &[id]));
   }
   assert_eq!(asked(&h), videos[..2]);
   answer_to(&mut h, 0);
   answer_to(&mut h, 1);
   assert_eq!(asked(&h), videos[..4]);
   answer_to(&mut h, 2);
   answer_to(&mut h, 3);
   let timer = |h: &TestHarnessV2<Dearrow>| {
      let timers: Vec<_> = h.host().active_timers.clone().into_iter().collect();
      let [(id, (6_000, false))] = timers[..] else {
         panic!("one timer for six seconds, not {timers:?}");
      };
      id
   };
   for next in 5..=7 {
      let id = timer(&h);
      // Nobody asks in the pause, whatever comes.
      h.host_mut().http_left = Some(1);
      h.dispatch_incoming(&message("", &[&videos[6]]));
      assert_eq!(asked(&h), videos[..next - 1]);
      h.host_mut().active_timers.remove(&id);
      h.dispatch_timer(id, 0);
      assert_eq!(asked(&h), videos[..next]);
      answer_to(&mut h, next - 1);
   }
   assert!(h.host().active_timers.is_empty());

   // Switched off in a pause, it does not go on.
   h.host_mut().http_left = Some(0);
   h.dispatch_incoming(&message("", &["one-more-ab"]));
   let id = timer(&h);
   h.disable();
   assert_eq!(h.host().cancelled_timers.last(), Some(&id));
   h.host_mut().http_left = None;
   h.dispatch_timer(id, 0);
   assert_eq!(asked(&h), videos);
}

#[test]
fn the_pause_of_the_website_takes_the_place_of_the_short_one() {
   let mut h = TestHarnessV2::<Dearrow>::new();
   h.enable().unwrap();
   h.host_mut().http_left = Some(2);
   h.dispatch_incoming(&message("", &["video-0-abc", "video-1-abc", "video-2-abc"]));
   for (index, status) in [(0, 200), (1, 429)] {
      let req_id = h.host().http_requests[index].0;
      h.dispatch_http_response(&HttpResponseEvent {
         req_id,
         status,
         headers: Vec::new(),
         body: br#"{"titles": [], "thumbnails": []}"#.to_vec(),
         error: None,
      });
   }
   let timers: Vec<_> = h.host().active_timers.clone().into_iter().collect();
   let [(timer, (15_000, false))] = timers[..] else {
      panic!("only the pause of the website, not {timers:?}");
   };
   h.host_mut().http_left = None;
   h.dispatch_timer(timer, 0);
   // The one that was refused comes first.
   let asked = &h.host().http_requests[2..];
   let asked: Vec<_> = asked.iter().map(|(_, request)| &request.url).collect();
   assert_eq!(asked.len(), 2);
   assert!(asked[0].ends_with("video-1-abc") && asked[1].ends_with("video-2-abc"));
}

#[test]
fn editing_out_a_youtube_embed_clears_its_title_and_button() {
   let mut h = TestHarnessV2::<Dearrow>::new();
   h.enable().unwrap();
   h.dispatch_incoming(&message("", &[VIDEO]));
   answer(&mut h, "A calm title");
   assert_eq!(title(&mut h, &WORDS), ["A calm title", "", "", ""]);
   assert_eq!(button(&mut h), Some(true));

   // Partial update without embeds keeps the cached title.
   h.dispatch_incoming(&json!({ "id": MESSAGE, "pinned": true }).to_string());
   assert_eq!(title(&mut h, &WORDS), ["A calm title", "", "", ""]);
   assert_eq!(button(&mut h), Some(true));

   // Editing the message to an unrelated link removes the stale YouTube title.
   h.dispatch_incoming(
      &json!({
         "id": MESSAGE,
         "content": "https://example.com/news",
         "embeds": [{ "url": "https://example.com/news", "title": "News" }]
      })
      .to_string(),
   );
   assert_eq!(title(&mut h, &["News"]), ["News"]);
   assert_eq!(button(&mut h), None);

   // Editing a message that still mentions youtube in text but dropped the
   // embed.
   h.dispatch_incoming(&message("", &[VIDEO]));
   assert_eq!(button(&mut h), Some(true));
   h.dispatch_incoming(
      &json!({
         "id": MESSAGE,
         "content": "removed the youtube link",
         "embeds": []
      })
      .to_string(),
   );
   assert_eq!(button(&mut h), None);
}
