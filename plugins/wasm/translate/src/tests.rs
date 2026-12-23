//! Unit tests for `Translate` (`@0.2.0`).

#![forbid(unsafe_code)]

use phencord_sdk::{
   Grant,
   GrantV2,
   HttpMethod,
   HttpResponseEvent,
   ImplementedHooks,
   MenuKind,
   MenuTarget,
   PluginV2,
   SettingKind,
   SettingValue,
   UiActionEvent,
   UiAncestorInfo,
   UiColor,
   UiElement,
   UiLeafElement,
   UiNodeSnapshot,
   UiOp,
   Verdict,
   testing::{
      MockHostV2,
      TestHarnessV2,
   },
};
use serde_json::{
   Value,
   json,
};

use crate::{
   Translate,
   TranslateSettings,
   api::{
      TranslateService,
      build_translate_request,
      parse_translate_response,
   },
   parse::{
      MAX_MSG_CACHE,
      MAX_TOOLTIP_BYTES,
      clamp_tooltip,
      parse_message_payload,
   },
};

fn msg_node(anchor: &str, ancestors: Vec<UiAncestorInfo>) -> UiNodeSnapshot {
   UiNodeSnapshot {
      node_handle: 1,
      matched_target_idx: 1,
      id_name: Some(anchor.to_owned()),
      id_number: None,
      automation_id: Some(anchor.to_owned()),
      label: None,
      child_count: 0,
      background_rgba: None,
      view_id: None,
      nearest_id: None,
      ancestors,
   }
}

fn default_settings() -> TranslateSettings {
   TranslateSettings {
      received_input:              "auto".to_owned(),
      received_output:             "en".to_owned(),
      sent_input:                  "auto".to_owned(),
      sent_output:                 "es".to_owned(),
      service:                     "google".to_owned(),
      deepl_api_key:               String::new(),
      kagi_session:                String::new(),
      auto_translate:              false,
      show_auto_translate_tooltip: true,
      manage_translate_settings:   String::new(),
   }
}

#[test]
fn manifest_matches_catalog_and_has_no_local_store() {
   let m = <Translate as PluginV2>::manifest_v2();
   assert_eq!(m.base.abi_version, 2);
   assert_eq!(m.base.id, "translate");
   assert_eq!(m.base.name, "Translate");
   assert_eq!(
      m.base.description,
      "Translate messages with Google Translate, DeepL or Kagi."
   );
   assert_eq!(m.base.tags, vec!["Chat", "Utility"]);
   assert!(m.base.dependencies.is_empty());
   assert!(!m.base.needs.contains(&Grant::LocalStore));
   assert!(m.base.needs.contains(&Grant::UiSurface));
   assert!(m.needs_v2.contains(&GrantV2::HttpFetch));
   assert!(m.needs_v2.contains(&GrantV2::ContextMenus));
   assert!(m.needs_v2.contains(&GrantV2::ComposerWrite));
   assert!(!m.needs_v2.contains(&GrantV2::UiTapMouse));
   assert!(m.hooks.contains(ImplementedHooks::UI_ACTION));
   assert!(!m.hooks.contains(ImplementedHooks::UI_MOUSE));
   assert!(m.hooks.contains(ImplementedHooks::HTTP_RESPONSE));

   let keys: Vec<&str> = m.base.settings.iter().map(|s| s.key.as_str()).collect();
   assert_eq!(keys, vec![
      "receivedInput",
      "receivedOutput",
      "sentInput",
      "sentOutput",
      "service",
      "deeplApiKey",
      "kagiSession",
      "autoTranslate",
      "showAutoTranslateTooltip",
      "manageTranslateSettings",
   ]);
   match &m.base.settings[4].kind {
      SettingKind::Select(spec) => {
         assert_eq!(spec.default_val, "google");
         let vals: Vec<&str> = spec.options.iter().map(|o| o.value.as_str()).collect();
         assert_eq!(vals, vec!["google", "deepl", "deepl-pro", "kagi"]);
      },
      other => panic!("expected select for service, got {other:?}"),
   }
}

#[test]
fn request_builders_redact_secrets_and_parse_all_providers() {
   let mut s = default_settings();
   s.service = "deepl".to_owned();
   s.deepl_api_key = "super-secret-deepl:fx".to_owned();
   s.kagi_session = "super-secret-kagi".to_owned();
   let dbg = format!("{s:?}");
   assert!(!dbg.contains("super-secret-deepl"));
   assert!(!dbg.contains("super-secret-kagi"));
   assert!(dbg.contains("<redacted>"));

   let req = build_translate_request(&s, "Hello", "en", "de").unwrap();
   assert_eq!(req.method, HttpMethod::Post);
   assert_eq!(req.url, "https://api-free.deepl.com/v2/translate");
   assert!(
      req.headers
         .iter()
         .any(|h| h.name == "authorization" && h.value == "DeepL-Auth-Key super-secret-deepl:fx")
   );

   s.service = "deepl-pro".to_owned();
   let pro = build_translate_request(&s, "Hello", "auto", "fr").unwrap();
   assert_eq!(pro.url, "https://api.deepl.com/v2/translate");

   s.service = "kagi".to_owned();
   let kagi = build_translate_request(&s, "Hello", "auto", "ja").unwrap();
   assert_eq!(kagi.url, "https://translate.kagi.com/api/translate");
   assert!(
      kagi
         .headers
         .iter()
         .any(|h| h.name == "authorization" && h.value == "super-secret-kagi")
   );

   // Empty, whitespace-only, and control-character API keys rejected for DeepL.
   s.service = "deepl".to_owned();
   for bad_key in ["", "   \t  ", "bad\r\nInject: 1"] {
      s.deepl_api_key = bad_key.to_owned();
      assert!(
         build_translate_request(&s, "hi", "auto", "en").is_err(),
         "DeepL request must reject key {bad_key:?}"
      );
   }

   // Google Translate URL & streaming parser.
   s.service = "google".to_owned();
   let g_req = build_translate_request(&s, "hello world", "auto", "ru").unwrap();
   assert_eq!(g_req.method, HttpMethod::Get);
   assert!(
      g_req
         .url
         .starts_with("https://translate.googleapis.com/translate_a/single?")
   );
   assert!(g_req.url.contains("q=hello%20world"));
   assert!(g_req.headers.iter().all(|h| h.name != "authorization"));

   let g_body = json!([
      [["Привет ", "hello ", null, null, 1], ["мир", "world"]],
      null,
      "en"
   ]);
   let g_res =
      parse_translate_response(TranslateService::Google, g_body.to_string().as_bytes()).unwrap();
   assert_eq!(g_res.text, "Привет мир");
   assert_eq!(g_res.detected_source.as_deref(), Some("en"));

   let d_body = json!({
       "translations": [{"detected_source_language": "EN", "text": "Hallo\u{202E}"}]
   });
   let d_res =
      parse_translate_response(TranslateService::DeepLFree, d_body.to_string().as_bytes()).unwrap();
   assert_eq!(d_res.text, "Hallo");
   assert_eq!(d_res.detected_source.as_deref(), Some("EN"));

   let k_body = json!({"output": "こんにちは", "detected_language": "en", "extra": [1, 2, 3]});
   let k_res =
      parse_translate_response(TranslateService::Kagi, k_body.to_string().as_bytes()).unwrap();
   assert_eq!(k_res.text, "こんにちは");
}

#[test]
fn message_menu_draft_composer_replace_chip_and_cleanup() {
   let mut h = TestHarnessV2::<Translate>::new();
   h.enable().unwrap();
   assert_eq!(h.host().menu_contributors, vec![MenuKind::Message]);
   assert_eq!(h.host().ui_targets.len(), 2);

   // The chat bar gets a single "Language" button, before Discord's own.
   let bar_ops = h.dispatch_ui(&UiNodeSnapshot {
      matched_target_idx: 0,
      id_name: None,
      automation_id: None,
      ..msg_node("", Vec::new())
   });
   assert_eq!(bar_ops.len(), 1);
   assert!(matches!(
       &bar_ops[0],
       UiOp::InsertElement(ins) if ins.index == 0 && matches!(&ins.element,
          UiElement::Row(row) if matches!(&row.children[..],
             [UiLeafElement::IconButton(b)] if b.icon_name == "Language"))
   ));

   // Clicking "Language" reads composer text, fetches translation, and replaces
   // composer.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "translate.chatbar".to_owned(),
      target_id:    None,
      payload_json: None,
   });
   let comp_req = h.host().next_req_id;
   h.set_setting("sentOutput", SettingValue::String("es".to_owned()));
   h.dispatch_composer_text(comp_req, Some("hello"));
   assert_eq!(h.host().http_requests.len(), 1);
   let (draft_http_id, _) = h.host().http_requests[0].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  draft_http_id,
      status:  200,
      headers: Vec::new(),
      body:    br#"[[["hola","hello"]],null,"en"]"#.to_vec(),
      error:   None,
   });
   assert_eq!(h.host().composer_replaces, vec!["hola"]);

   // Incoming message -> context menu -> http fetch ->
   // message-accessories-after chip -> dismiss button.
   let mid = "140000000000000042";
   let payload = json!({"id": mid, "content": "bonjour", "ignored": {"nested": [1, 2, 3]}});
   assert_eq!(h.dispatch_incoming(&payload.to_string()), Verdict::Pass);
   assert_eq!(
      parse_message_payload(&payload.to_string())
         .unwrap()
         .id
         .as_deref(),
      Some(mid)
   );

   let mt = MenuTarget {
      kind:       MenuKind::Message,
      guild_id:   None,
      channel_id: Some("130000000000000001".to_owned()),
      message_id: Some(mid.to_owned()),
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   };
   let items = h.dispatch_build_menu_items(&mt);
   assert_eq!(items.len(), 1);
   assert_eq!(items[0].item_id, "translate.msg");
   h.dispatch_menu_click("translate.msg", &mt);
   let (msg_http_id, _) = h.host().http_requests[1].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  msg_http_id,
      status:  200,
      headers: Vec::new(),
      body:    br#"[[["hello","bonjour"]],null,"fr"]"#.to_vec(),
      error:   None,
   });
   assert_eq!(h.plugin().cached_translation(mid), Some("hello"));

   let anc = vec![UiAncestorInfo {
      id_name:       Some(format!("message-row-{mid}")),
      id_number:     None,
      automation_id: None,
      label:         None,
   }];
   let chip_ops = h.dispatch_ui(&msg_node("message-accessories-after", anc.clone()));
   assert_eq!(chip_ops.len(), 1);
   assert!(matches!(&chip_ops[0], UiOp::PushElement(UiElement::Row(_))));

   // Missing ancestor yields no chip.
   assert!(
      h.dispatch_ui(&msg_node("message-accessories-after", Vec::new()))
         .is_empty()
   );

   // Dismiss button via on_ui_action_v2 removes chip.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "translate.dismiss".to_owned(),
      target_id:    Some(mid.to_owned()),
      payload_json: None,
   });
   assert!(h.plugin().cached_translation(mid).is_none());
   assert!(
      h.dispatch_ui(&msg_node("message-accessories-after", anc))
         .is_empty()
   );

   // In-flight cancel on disable & tooltip clamp.
   let mut h2 =
      TestHarnessV2::with_plugin(Translate::default(), MockHostV2::for_plugin::<Translate>());
   h2.enable().unwrap();
   let tip = clamp_tooltip(&format!("{}x\u{202E}", "é".repeat(200)));
   assert!(tip.len() <= MAX_TOOLTIP_BYTES);
   assert!(!tip.contains('\u{202E}'));

   for i in 0..=MAX_MSG_CACHE {
      let id = format!("{}", 140_000_000_000_000_000u64 + i as u64);
      h2.dispatch_incoming(&json!({"id": id, "content": "hi"}).to_string());
   }
   let last = format!("{}", 140_000_000_000_000_000u64 + MAX_MSG_CACHE as u64);
   let mt_last = MenuTarget {
      message_id: Some(last),
      ..mt
   };
   h2.dispatch_menu_click("translate.msg", &mt_last);
   assert_eq!(h2.host().http_requests.len(), 1);
   let req_id = h2.host().http_requests[0].0;
   h2.disable();
   assert!(h2.host().cancelled_http.contains(&req_id));
   assert!(h2.host().ui_targets.is_empty());
   assert!(h2.host().menu_contributors.is_empty());
}

#[test]
fn auto_translate_outgoing_substitutes_cache_and_never_uploads_on_miss() {
   let mut h = TestHarnessV2::<Translate>::new();
   h.enable().unwrap();
   h.set_setting("autoTranslate", SettingValue::Bool(true));
   h.set_setting("sentOutput", SettingValue::String("es".to_owned()));

   // Cache miss: passes untranslated and emits zero external HTTP requests.
   let outgoing = json!({
      "id": "140000000000000100",
      "content": "good morning",
      "attachments": [{ "id": "0", "filename": "wave.png" }],
      "flags": 4,
      "nonce": "55555"
   });
   assert_eq!(h.dispatch_outgoing(&outgoing.to_string()), Verdict::Pass);
   assert!(h.host().http_requests.is_empty());
   assert_eq!(h.host().typed_toasts.len(), 1, "says so");

   // Populate draft cache via the explicit composer Translate button.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "translate.chatbar".to_owned(),
      target_id:    None,
      payload_json: None,
   });
   let comp_req = h.host().next_req_id;
   h.dispatch_composer_text(comp_req, Some("good morning"));
   assert_eq!(h.host().http_requests.len(), 1);
   let (req_id, _) = h.host().http_requests[0].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id,
      status: 200,
      headers: Vec::new(),
      body: br#"[[["buenos dias","good morning"]],null,"en"]"#.to_vec(),
      error: None,
   });

   // Cache hit: rewrites content in-place and preserves all other fields.
   let verdict = h.dispatch_outgoing(&outgoing.to_string());
   let Verdict::Modified(rewritten) = verdict else {
      panic!("expected Verdict::Modified on cache hit, got {verdict:?}");
   };
   let parsed: Value = serde_json::from_str(&rewritten).unwrap();
   assert_eq!(parsed["content"], "buenos dias");
   assert_eq!(parsed["id"], "140000000000000100");
   assert_eq!(parsed["attachments"], outgoing["attachments"]);
   assert_eq!(parsed["flags"], 4);
   assert_eq!(parsed["nonce"], "55555");
   assert_eq!(h.host().http_requests.len(), 1);

   // Different target language is a cache miss: passes with zero new HTTP
   // calls.
   h.set_setting("sentOutput", SettingValue::String("fr".to_owned()));
   assert_eq!(h.dispatch_outgoing(&outgoing.to_string()), Verdict::Pass);
   assert_eq!(h.host().http_requests.len(), 1);
   h.set_setting("sentOutput", SettingValue::String("es".to_owned()));

   // Over-256-byte message sharing a cached prefix must not be substituted.
   let long_prefix = "a".repeat(256);
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "translate.chatbar".to_owned(),
      target_id:    None,
      payload_json: None,
   });
   let comp_req2 = h.host().next_req_id;
   h.dispatch_composer_text(comp_req2, Some(&long_prefix));
   assert_eq!(h.host().http_requests.len(), 2);
   let (req_id2, _) = h.host().http_requests[1].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  req_id2,
      status:  200,
      headers: Vec::new(),
      body:    br#"[[["short","aaa"]],null,"en"]"#.to_vec(),
      error:   None,
   });
   let long_msg = json!({ "content": format!("{long_prefix}-extra") }).to_string();
   assert_eq!(h.dispatch_outgoing(&long_msg), Verdict::Pass);
   assert_eq!(h.host().http_requests.len(), 2);

   // Disabling autoTranslate in settings passes even cached drafts.
   h.set_setting("autoTranslate", SettingValue::Bool(false));
   assert_eq!(h.dispatch_outgoing(&outgoing.to_string()), Verdict::Pass);
}

#[test]
fn overlong_drafts_sharing_prefix_never_collide_or_corrupt_256b_outgoing() {
   let mut h = TestHarnessV2::<Translate>::new();
   h.enable().unwrap();
   h.set_setting("autoTranslate", SettingValue::Bool(true));
   h.set_setting("sentOutput", SettingValue::String("es".to_owned()));

   let prefix = "p".repeat(256);
   let draft_a = format!("{prefix} part A");
   let draft_b = format!("{prefix} part B");

   // Translate first >256-byte draft.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "translate.chatbar".to_owned(),
      target_id:    None,
      payload_json: None,
   });
   let comp_a = h.host().next_req_id;
   h.dispatch_composer_text(comp_a, Some(&draft_a));
   assert_eq!(h.host().http_requests.len(), 1);
   let (http_a, _) = h.host().http_requests[0].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  http_a,
      status:  200,
      headers: Vec::new(),
      body:    br#"[[["translated A","raw A"]],null,"en"]"#.to_vec(),
      error:   None,
   });
   assert_eq!(h.host().composer_replaces, vec!["translated A"]);

   // Second >256-byte draft sharing the same 256-byte prefix must not collide.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "translate.chatbar".to_owned(),
      target_id:    None,
      payload_json: None,
   });
   let comp_b = h.host().next_req_id;
   h.dispatch_composer_text(comp_b, Some(&draft_b));
   assert_eq!(h.host().http_requests.len(), 2);
   let (http_b, _) = h.host().http_requests[1].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  http_b,
      status:  200,
      headers: Vec::new(),
      body:    br#"[[["translated B","raw B"]],null,"en"]"#.to_vec(),
      error:   None,
   });
   assert_eq!(h.host().composer_replaces, vec![
      "translated A",
      "translated B"
   ]);

   // Distinct 256-byte outgoing message equal to the prefix stays untouched.
   let prefix_msg = json!({ "content": prefix }).to_string();
   assert_eq!(h.dispatch_outgoing(&prefix_msg), Verdict::Pass);

   // Exact 256-byte draft IS cached and does not poison >256-byte drafts.
   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "translate.chatbar".to_owned(),
      target_id:    None,
      payload_json: None,
   });
   let comp_p = h.host().next_req_id;
   h.dispatch_composer_text(comp_p, Some(&prefix));
   assert_eq!(h.host().http_requests.len(), 3);
   let (http_p, _) = h.host().http_requests[2].clone();
   h.dispatch_http_response(&HttpResponseEvent {
      req_id:  http_p,
      status:  200,
      headers: Vec::new(),
      body:    br#"[[["translated prefix","raw P"]],null,"en"]"#.to_vec(),
      error:   None,
   });
   match h.dispatch_outgoing(&prefix_msg) {
      Verdict::Modified(out) => {
         let parsed: Value = serde_json::from_str(&out).unwrap();
         assert_eq!(parsed["content"], "translated prefix");
      },
      other => panic!("expected Verdict::Modified for exact 256B hit, got {other:?}"),
   }

   h.dispatch_ui_action(&UiActionEvent {
      action_id:    "translate.chatbar".to_owned(),
      target_id:    None,
      payload_json: None,
   });
   let comp_a2 = h.host().next_req_id;
   h.dispatch_composer_text(comp_a2, Some(&draft_a));
   assert_eq!(h.host().http_requests.len(), 4);
   assert_eq!(h.host().composer_replaces.len(), 3);
}

#[test]
fn streaming_parsers_skip_null_elements_and_drain_after_limits() {
   let g_nulls = br#"[[null,["Hola ","Hello "],null,["mundo","world"]],null,"es"]"#;
   let g_res = parse_translate_response(TranslateService::Google, g_nulls).unwrap();
   assert_eq!(g_res.text, "Hola mundo");
   assert_eq!(g_res.detected_source.as_deref(), Some("es"));

   let mut segs = Vec::new();
   for _ in 0..150 {
      segs.push(json!(["abcd", "x"]));
   }
   let g_over = json!([segs, null, "fr"]).to_string();
   let g_over_res = parse_translate_response(TranslateService::Google, g_over.as_bytes()).unwrap();
   assert_eq!(g_over_res.text.len(), 128 * 4);
   assert_eq!(g_over_res.detected_source.as_deref(), Some("fr"));

   let g_long_segs: Vec<_> = (0..10).map(|_| json!(["a".repeat(300), "x"])).collect();
   let g_long = json!([g_long_segs, null, "de"]).to_string();
   let g_long_res = parse_translate_response(TranslateService::Google, g_long.as_bytes()).unwrap();
   assert_eq!(g_long_res.text.len(), 2_000);
   assert_eq!(g_long_res.detected_source.as_deref(), Some("de"));

   let d_nulls = json!({
       "translations": [null, {"text": "Hallo", "detected_source_language": "EN"}, {"text": "Extra"}]
   });
   let d_res =
      parse_translate_response(TranslateService::DeepLFree, d_nulls.to_string().as_bytes())
         .unwrap();
   assert_eq!(d_res.text, "Hallo");
   assert_eq!(d_res.detected_source.as_deref(), Some("EN"));
}

#[test]
fn streaming_parsers_stay_aligned_on_wrong_types() {
   let g_weird =
      json!([[42, {"bad": 1}, [{"nested": 1}, "orig"], ["Bonjour", "Hello"]], null, {"bad": [1]}]);
   let g_res =
      parse_translate_response(TranslateService::Google, g_weird.to_string().as_bytes()).unwrap();
   assert_eq!(g_res.text, "Bonjour");
   assert_eq!(g_res.detected_source, None);

   let d_weird = json!({
       "translations": [
           "bad",
           {"detected_source_language": [1, 2], "text": {"bad": true}},
           {"detected_source_language": "DE", "text": "Hallo"}
       ]
   });
   assert!(
      parse_translate_response(TranslateService::DeepLFree, d_weird.to_string().as_bytes())
         .is_none()
   );

   let d_aligned = json!({
       "translations": [
           {"detected_source_language": [1, 2], "text": "Hallo"}
       ]
   });
   let d_res = parse_translate_response(
      TranslateService::DeepLFree,
      d_aligned.to_string().as_bytes(),
   )
   .unwrap();
   assert_eq!(d_res.text, "Hallo");
   assert_eq!(d_res.detected_source, None);

   let k_weird = json!({"detected_language": {"x": [1]}, "output": "Ciao"});
   let k_res =
      parse_translate_response(TranslateService::Kagi, k_weird.to_string().as_bytes()).unwrap();
   assert_eq!(k_res.text, "Ciao");
   assert_eq!(k_res.detected_source, None);

   let msg_weird = parse_message_payload(r#"{"id":[1,2],"content":"hi"}"#).unwrap();
   assert_eq!(msg_weird.id, None);
   assert_eq!(msg_weird.content, "hi");
   let msg_weird2 =
      parse_message_payload(r#"{"content":{"a":1},"id":"140000000000000042"}"#).unwrap();
   assert_eq!(msg_weird2.id.as_deref(), Some("140000000000000042"));
   assert_eq!(msg_weird2.content, "");
}

#[test]
fn chat_bar_button_is_green_while_auto_translate_is_on() {
   let plugin = Translate::default();
   let mut settings = default_settings();
   let mut colors = Vec::new();
   for on in [false, true] {
      settings.auto_translate = on;
      let UiOp::InsertElement(insert) = plugin.build_chat_bar_button(&settings) else {
         panic!("no button");
      };
      let UiElement::Row(row) = insert.element else {
         panic!("no row");
      };
      let [UiLeafElement::IconButton(button)] = &row.children[..] else {
         panic!("no icon button");
      };
      assert_eq!(button.tooltip.as_deref(), Some("Open Translate Modal"));
      colors.push(button.color.clone());
   }
   assert_eq!(colors, [
      Some(UiColor::SemanticToken("icon-default".to_owned())),
      Some(UiColor::Rgba(0x23A5_5AFF)),
   ]);
}
