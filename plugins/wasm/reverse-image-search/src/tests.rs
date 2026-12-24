//! Unit tests for `reverseImageSearch`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   GatewayEvent,
   Grant,
   GrantV2,
   ImplementedHooks,
   MenuKind,
   MenuRowPlace,
   MenuRowStyle,
   MenuTarget,
   RestInterceptClass,
   RestInterceptEvent,
   ToastKind,
   Verdict,
   testing::TestHarnessV2,
};

use crate::{
   MAX_IMAGE_URL_BYTES,
   ReverseImageSearch,
   SearchEngine,
   build_search_url,
   cache::{
      MAX_CACHED_MESSAGES,
      MAX_IMAGES_PER_MESSAGE,
   },
   is_image_attachment,
   percent_encode_component,
   validate_https_url,
};

fn msg_target(message_id: &str) -> MenuTarget {
   MenuTarget {
      kind:       MenuKind::ChatImage,
      guild_id:   Some("100000000000000001".to_owned()),
      channel_id: Some("200000000000000002".to_owned()),
      message_id: Some(message_id.to_owned()),
      user_id:    None,
      role_id:    None,
      query_text: None,
      url:        None,
   }
}

fn image_target(kind: MenuKind, url: Option<&str>) -> MenuTarget {
   MenuTarget {
      kind,
      guild_id: Some("100000000000000001".to_owned()),
      channel_id: Some("200000000000000002".to_owned()),
      message_id: None,
      user_id: None,
      role_id: None,
      query_text: None,
      url: url.map(str::to_owned),
   }
}

fn gw_event(name: &str, payload: &str) -> GatewayEvent {
   GatewayEvent {
      name:            name.to_owned(),
      payload_json:    payload.to_owned(),
      current_user_id: None,
   }
}

#[test]
fn manifest_matches_catalog() {
   let m = ReverseImageSearch::manifest_v2();
   assert_eq!(m.base.id, "reverseImageSearch");
   assert_eq!(m.base.name, "ReverseImageSearch");
   assert_eq!(
      m.base.description,
      "Adds ImageSearch to image context menus"
   );
   assert_eq!(m.base.authors, vec!["aerosstube"]);
   assert_eq!(m.base.tags, vec!["Media", "Utility"]);
   assert!(!m.base.default_enabled);
   assert!(!m.base.requires_restart);
   assert!(m.base.settings.is_empty());
   assert_eq!(m.base.needs, vec![Grant::Gateway, Grant::Notifications]);
   assert_eq!(m.needs_v2, vec![
      GrantV2::ContextMenus,
      GrantV2::OpenUrl,
      GrantV2::ClipboardWrite,
      GrantV2::DiscordRestIntercept,
   ]);
   assert_eq!(m.gateway_events, vec![
      "MESSAGE_CREATE",
      "MESSAGE_UPDATE",
      "MESSAGE_DELETE"
   ]);
   assert!(m.hooks.contains(ImplementedHooks::GATEWAY_EVENT));
   assert!(m.hooks.contains(ImplementedHooks::MENU_CONTRIBUTOR));
   assert!(m.hooks.contains(ImplementedHooks::ASYNC_CALLBACKS));
}

#[test]
fn url_validation_rejects_non_https_and_control_chars() {
   assert!(
      validate_https_url(
         "https://cdn.discordapp.com/a/b.png?x=1&y=2",
         MAX_IMAGE_URL_BYTES
      )
      .is_some()
   );
   for bad in [
      "",
      "https://",
      "http://cdn.discordapp.com/a.png",
      "javascript:alert(1)",
      "file:///etc/passwd",
      "https://cdn.discordapp.com/a.png\nX-Injected: 1",
      "https://cdn.discordapp.com/a.png\r\n",
      "https://cdn.discordapp.com/a.png\0",
      "https://user:pass@cdn.discordapp.com/a.png",
      "https://cdn.discordapp.com\\evil/a.png",
      "https://.invalid/a.png",
      "https://cdn..invalid/a.png",
      "https://cdn.discordapp.com/\u{202E}png",
      "https://cdn.discordapp.com/a b.png",
   ] {
      assert!(
         validate_https_url(bad, MAX_IMAGE_URL_BYTES).is_none(),
         "expected rejection for {bad:?}"
      );
   }
   let oversized = format!(
      "https://cdn.discordapp.com/{}.png",
      "a".repeat(MAX_IMAGE_URL_BYTES)
   );
   assert!(validate_https_url(&oversized, MAX_IMAGE_URL_BYTES).is_none());
}

#[test]
fn percent_encoding_and_all_engines() {
   let img = "https://cdn.discordapp.com/attachments/1/2/cat & dog.png?ex=ab&is=cd#frag";
   assert!(validate_https_url(img, MAX_IMAGE_URL_BYTES).is_none());
   let encoded = percent_encode_component("a-b_c.d~e/f?g=1&h=2");
   assert_eq!(encoded, "a-b_c.d~e%2Ff%3Fg%3D1%26h%3D2");

   let valid_img = "https://cdn.discordapp.com/attachments/1/2/cat%20dog.png?ex=ab&is=cd";
   let expected_enc = "https%3A%2F%2Fcdn.discordapp.com%2Fattachments%2F1%2F2%2Fcat%2520dog.png%3Fex%3Dab%26is%3Dcd";
   assert_eq!(
      build_search_url(SearchEngine::Google, valid_img).as_deref(),
      Some(format!("https://lens.google.com/uploadbyurl?url={expected_enc}").as_str())
   );
   assert_eq!(
      build_search_url(SearchEngine::SauceNao, valid_img).as_deref(),
      Some(format!("https://saucenao.com/search.php?url={expected_enc}").as_str())
   );
   assert_eq!(
      build_search_url(SearchEngine::TinEye, valid_img).as_deref(),
      Some(format!("https://www.tineye.com/search?url={expected_enc}").as_str())
   );
   assert_eq!(
      build_search_url(SearchEngine::Yandex, valid_img).as_deref(),
      Some(format!("https://yandex.com/images/search?rpt=imageview&url={expected_enc}").as_str())
   );
   assert_eq!(
      build_search_url(SearchEngine::Iqdb, valid_img).as_deref(),
      Some(format!("https://iqdb.org/?url={expected_enc}").as_str())
   );
   assert_eq!(
      build_search_url(SearchEngine::Bing, valid_img).as_deref(),
      Some(
         format!(
            "https://www.bing.com/images/search?view=detailv2&iss=sbi&q=imgurl:{expected_enc}"
         )
         .as_str()
      )
   );
   assert_eq!(
      build_search_url(SearchEngine::ImgOps, valid_img).as_deref(),
      Some(format!("https://imgops.com/start?url={expected_enc}").as_str())
   );
   assert!(build_search_url(SearchEngine::TinEye, "http://example.com/a.png").is_none());
}

#[test]
fn image_attachment_detection() {
   assert!(is_image_attachment(
      "https://cdn.discordapp.com/1/file.bin",
      Some("image/png")
   ));
   assert!(is_image_attachment(
      "https://cdn.discordapp.com/1/photo.JPEG?size=512",
      None
   ));
   assert!(is_image_attachment(
      "https://cdn.discordapp.com/1/anim.webp#top",
      None
   ));
   assert!(!is_image_attachment(
      "https://cdn.discordapp.com/1/doc.pdf",
      Some("application/pdf")
   ));
   assert!(!is_image_attachment(
      "http://cdn.discordapp.com/1/photo.png",
      None
   ));
   assert!(!is_image_attachment("https://cdn.discordapp.com", None));
}

#[test]
fn gateway_rest_menu_and_click_flow() {
   let mut h = TestHarnessV2::<ReverseImageSearch>::new();
   h.enable().unwrap();
   assert_eq!(h.host().menu_contributors, vec![
      MenuKind::ChatImage,
      MenuKind::MediaViewer
   ]);
   assert!(!h.host().url_intercept);
   assert_eq!(h.host().rest_intercept_subs, vec![
      RestInterceptClass::ChannelMessages
   ]);

   let mid = "300000000000000003";
   h.dispatch_gateway(&gw_event(
      "MESSAGE_CREATE",
      r#"{
            "id": "300000000000000003",
            "attachments": [
                {"url": "https://cdn.discordapp.com/1/doc.txt", "content_type": "text/plain"},
                {"url": "http://insecure.example/a.png", "content_type": "image/png"},
                {"url": "https://cdn.discordapp.com/1/pic.png?ex=1", "content_type": "image/png"}
            ],
            "embeds": [
                {"type": "rich", "image": {"url": "https://media.discordapp.net/2/embed.webp"}}
            ]
        }"#,
   ));

   let cached = h.plugin().cached_image_urls(mid).unwrap();
   assert_eq!(cached, &[
      "https://cdn.discordapp.com/1/pic.png?ex=1".to_owned(),
      "https://media.discordapp.net/2/embed.webp".to_owned(),
   ]);

   // Without the address of the clicked image it is the first of the message.
   let items = h.dispatch_build_menu_items(&msg_target(mid));
   let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
   assert_eq!(labels, [
      "Google", "Yandex", "SauceNAO", "IQDB", "Bing", "TinEye", "ImgOps", "All"
   ]);
   for item in &items {
      let style = MenuRowStyle::decode(item.sublabel.as_deref());
      let parent = style.parent.expect("a row of the submenu");
      assert_eq!(
         (parent.id.as_str(), parent.label.as_str()),
         ("search-image", "Search Image")
      );
      assert_eq!(parent.icon.as_deref(), Some("MagnifyingGlass"));
      assert!(matches!(style.place, MenuRowPlace::After(rows) if rows[0] == "open-native-link"));
   }

   h.dispatch_menu_click(SearchEngine::SauceNao.item_id(), &msg_target(mid));
   assert_eq!(
      h.host().open_urls.last().map(String::as_str),
      build_search_url(
         SearchEngine::SauceNao,
         "https://cdn.discordapp.com/1/pic.png?ex=1"
      )
      .as_deref()
   );
   assert!(h.host().clipboard_writes.is_empty());
   assert!(h.host().typed_toasts.is_empty());

   // The clicked image counts, in the chat and in the large viewer.
   let direct_url = "https://media.discordapp.net/attachments/1/2/direct.png";
   for kind in [MenuKind::ChatImage, MenuKind::MediaViewer] {
      let mut target = image_target(kind, Some(direct_url));
      target.message_id = Some(mid.to_owned());
      assert_eq!(h.dispatch_build_menu_items(&target).len(), 8);
      let before = h.host().open_urls.len();
      h.dispatch_menu_click("search-image-all", &target);
      let expected: Vec<String> = SearchEngine::ALL
         .iter()
         .filter_map(|&engine| build_search_url(engine, direct_url))
         .collect();
      assert_eq!(expected.len(), 7);
      assert_eq!(h.host().open_urls[before..], expected);
   }
   // Not every message with an image: only the menu of the image itself.
   let mut text = msg_target(mid);
   text.kind = MenuKind::Message;
   assert!(h.dispatch_build_menu_items(&text).is_empty());
   assert!(
      h.dispatch_build_menu_items(&image_target(MenuKind::MediaViewer, None))
         .is_empty()
   );
   let bad_img = image_target(MenuKind::ChatImage, Some("http://insecure.example/x.png"));
   assert!(h.dispatch_build_menu_items(&bad_img).is_empty());
   // Unsafe target.url must not fall back to cached message image.
   let mut bad_msg = msg_target(mid);
   bad_msg.url = Some("javascript:alert(1)".to_owned());
   assert!(h.dispatch_build_menu_items(&bad_msg).is_empty());

   // Non-image update clears cached entry.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_UPDATE",
      r#"{"id": "300000000000000003", "attachments": [], "embeds": []}"#,
   ));
   assert!(h.plugin().cached_image_urls(mid).is_none());
   assert!(h.dispatch_build_menu_items(&msg_target(mid)).is_empty());

   // REST intercept array caches messages cleanly and ignores non-2xx
   // responses.
   let rest_mid = "400000000000000004";
   assert_eq!(
        h.dispatch_rest_intercept(&RestInterceptEvent {
            class: RestInterceptClass::ChannelMessages,
            status_code: 403,
            channel_id: None,
            guild_id: None,
            body_json: r#"[{"id":"400000000000000004","embeds":[{"type":"image","url":"https://example.com/blocked.png"}]}]"#.to_owned(),
        }),
        Verdict::Pass
    );
   assert!(h.plugin().cached_image_urls(rest_mid).is_none());

   assert_eq!(
        h.dispatch_rest_intercept(&RestInterceptEvent {
            class: RestInterceptClass::ChannelMessages,
            status_code: 200,
            channel_id: Some("200000000000000002".to_owned()),
            guild_id: None,
            body_json: r#"[{"id":"400000000000000004","embeds":[{"type":"image","url":"https://example.com/art.png"}]}]"#.to_owned(),
        }),
        Verdict::Pass
    );
   assert_eq!(
      h.plugin().cached_image_urls(rest_mid),
      Some(&["https://example.com/art.png".to_owned()][..])
   );
   assert_eq!(h.dispatch_build_menu_items(&msg_target(rest_mid)).len(), 8);

   h.dispatch_gateway(&gw_event(
      "MESSAGE_DELETE",
      r#"{"id":"400000000000000004"}"#,
   ));
   assert!(h.plugin().cached_image_urls(rest_mid).is_none());

   // Malformed payloads are ignored without panicking.
   h.dispatch_gateway(&gw_event("MESSAGE_CREATE", "{not-json"));
   h.dispatch_gateway(&gw_event("MESSAGE_UPDATE", "null"));
   h.dispatch_gateway(&gw_event("MESSAGE_DELETE", "[]"));
   h.dispatch_rest_intercept(&RestInterceptEvent {
      class:       RestInterceptClass::ChannelMessages,
      status_code: 200,
      channel_id:  None,
      guild_id:    None,
      body_json:   "garbage".to_owned(),
   });

   h.disable();
   assert!(h.host().menu_contributors.is_empty());
   assert!(h.host().rest_intercept_subs.is_empty());
   assert_eq!(h.plugin().cache_len(), 0);
}

#[test]
fn cache_bounds_evict_oldest_and_cap_images_per_message() {
   let mut h = TestHarnessV2::<ReverseImageSearch>::new();
   h.enable().unwrap();

   for i in 0..=(MAX_CACHED_MESSAGES + 10) {
      let id = format!("{:018}", 500_000_000_000_000_000u64 + i as u64);
      let payload = format!(
         r#"{{"id":"{id}","attachments":[{{"url":"https://cdn.discordapp.com/img/{i}.png","content_type":"image/png"}}]}}"#
      );
      h.dispatch_gateway(&gw_event("MESSAGE_CREATE", &payload));
   }
   assert_eq!(h.plugin().cache_len(), MAX_CACHED_MESSAGES);
   assert!(h.plugin().cached_image_urls("050000000000000000").is_none());

   let many_id = "600000000000000006";
   let mut atts = Vec::new();
   for i in 0..24 {
      atts.push(format!(
         r#"{{"url":"https://cdn.discordapp.com/many/{i}.png","content_type":"image/png"}}"#
      ));
   }
   let payload = format!(r#"{{"id":"{many_id}","attachments":[{}]}}"#, atts.join(","));
   h.dispatch_gateway(&gw_event("MESSAGE_CREATE", &payload));
   assert_eq!(
      h.plugin().cached_image_urls(many_id).unwrap().len(),
      MAX_IMAGES_PER_MESSAGE
   );
}

#[test]
fn proxy_url_https_fallback_and_partial_update_preserve_attachments() {
   let mut h = TestHarnessV2::<ReverseImageSearch>::new();
   h.enable().unwrap();

   // `http://` primary URL falls back to `https://` proxy_url for attachments, embeds, and thumbnails.
   let mid = "700000000000000007";
   h.dispatch_gateway(&gw_event(
      "MESSAGE_CREATE",
      r#"{
            "id": "700000000000000007",
            "attachments": [
                {
                    "url": "http://insecure.example/a.png",
                    "proxy_url": "https://media.discordapp.net/attachments/1/2/a.png",
                    "content_type": "image/png"
                },
                {
                    "url": "https://cdn.discordapp.com/dup.png",
                    "proxy_url": "https://media.discordapp.net/dup.png",
                    "content_type": "image/png"
                },
                {
                    "url": "https://cdn.discordapp.com/dup.png",
                    "proxy_url": "https://media.discordapp.net/dup-should-not-appear.png",
                    "content_type": "image/png"
                }
            ],
            "embeds": [
                {
                    "type": "rich",
                    "image": {
                        "url": "http://insecure.example/emb.webp",
                        "proxy_url": "https://media.discordapp.net/emb.webp"
                    },
                    "thumbnail": {
                        "url": "http://insecure.example/thumb.png",
                        "proxy_url": "https://media.discordapp.net/thumb.png"
                    }
                }
            ]
        }"#,
   ));
   assert_eq!(h.plugin().cached_image_urls(mid).unwrap(), &[
      "https://media.discordapp.net/attachments/1/2/a.png".to_owned(),
      "https://cdn.discordapp.com/dup.png".to_owned(),
      "https://media.discordapp.net/emb.webp".to_owned(),
      "https://media.discordapp.net/thumb.png".to_owned(),
   ]);

   // Partial MESSAGE_UPDATE with non-image embeds and omitted attachments keeps
   // attachment URLs while clearing the old embed URLs.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_UPDATE",
      r#"{
            "id": "700000000000000007",
            "embeds": [{"type": "link", "url": "https://example.com/article"}]
        }"#,
   ));
   assert_eq!(h.plugin().cached_image_urls(mid).unwrap(), &[
      "https://media.discordapp.net/attachments/1/2/a.png".to_owned(),
      "https://cdn.discordapp.com/dup.png".to_owned(),
   ]);

   // Partial MESSAGE_UPDATE with empty attachments clears attachments cleanly.
   h.dispatch_gateway(&gw_event(
      "MESSAGE_UPDATE",
      r#"{"id": "700000000000000007", "attachments": []}"#,
   ));
   assert!(h.plugin().cached_image_urls(mid).is_none());
}

#[test]
fn open_url_error_falls_back_to_clipboard_and_toast() {
   let mut h = TestHarnessV2::<ReverseImageSearch>::new();
   h.enable().unwrap();
   h.host_mut().grants_v2.remove(&GrantV2::OpenUrl);

   let url = "https://cdn.discordapp.com/1/fallback.png";
   let target = image_target(MenuKind::ChatImage, Some(url));
   h.dispatch_menu_click(SearchEngine::Google.item_id(), &target);
   assert!(h.host().open_urls.is_empty());
   assert_eq!(
      h.host().clipboard_writes.last().map(String::as_str),
      build_search_url(SearchEngine::Google, url).as_deref()
   );
   assert_eq!(
      h.host().typed_toasts.last(),
      Some(&(
         "Copied the search link to the clipboard".to_owned(),
         ToastKind::Success
      ))
   );
}
