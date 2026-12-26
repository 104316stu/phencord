use phencord_sdk::{
   Grant,
   GrantV2,
   ImplementedHooks,
   SettingKind,
   SettingValue,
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

use super::*;

#[test]
fn manifest_matches_native_spec() {
   let manifest_v2 = FixImagesQuality::manifest_v2();
   assert_eq!(manifest_v2.needs_v2, vec![GrantV2::ClientPolicy]);
   assert_eq!(manifest_v2.hooks, ImplementedHooks::INCOMING_MESSAGE);
   assert!(manifest_v2.gateway_events.is_empty());
   let manifest = manifest_v2.base;
   assert_eq!(manifest.abi_version, 2);
   assert_eq!(manifest.id, "fixImagesQuality");
   assert_eq!(manifest.name, "FixImagesQuality");
   assert_eq!(manifest.authors, vec!["aerosstube"]);
   assert_eq!(manifest.tags, vec!["Media", "Appearance"]);
   assert!(!manifest.default_enabled);
   assert!(!manifest.requires_restart);
   assert_eq!(manifest.needs, vec![Grant::IncomingMessage]);
   assert_eq!(manifest.settings.len(), 1);
   let setting = &manifest.settings[0];
   assert_eq!(setting.key, "originalImagesInChat");
   assert_eq!(setting.label, "Original Images In Chat");
   assert_eq!(setting.kind, SettingKind::Bool(false));
   assert!(!setting.requires_restart);
}

#[test]
fn fix_images_quality_honors_original_images_in_chat() {
   let mut harness = TestHarnessV2::<FixImagesQuality>::new();
   harness.enable().expect("enable");

   let file = "https://cdn.discordapp.com/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc";
   let text = "see https://media.discordapp.net/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&width=300&height=200";
   let msg_json = json!({
        "content": text,
        "attachments": [{
            "content_type": "image/png",
            "url": file,
            "proxy_url": "https://media.discordapp.net/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&width=400&height=300"
        }],
        "embeds": [{
            "url": "https://example.com/post",
            "image": {
                "url": "https://example.com/hero.jpg",
                "proxy_url": "https://media.discordapp.net/attachments/1/2/hero.jpg?width=640&height=360"
            }
        }]
    })
    .to_string();

   let Verdict::Modified(updated_json) = harness.dispatch_incoming(&msg_json) else {
      panic!("expected Modified");
   };
   let msg: Value = serde_json::from_str(&updated_json).expect("valid json");
   assert_eq!(msg["content"], text);
   assert_eq!(msg["attachments"][0]["url"], file);
   assert_eq!(msg["embeds"][0]["url"], "https://example.com/post");
   assert_eq!(
      msg["embeds"][0]["image"]["url"],
      "https://example.com/hero.jpg"
   );
   assert_eq!(
      msg["attachments"][0]["proxy_url"].as_str(),
      Some(
         "https://media.discordapp.net/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&format=webp&quality=lossless"
      )
   );
   assert_eq!(
      msg["embeds"][0]["image"]["proxy_url"].as_str(),
      Some("https://media.discordapp.net/attachments/1/2/hero.jpg?format=webp&quality=lossless")
   );
   // Idempotent on second pass.
   assert_eq!(harness.dispatch_incoming(&updated_json), Verdict::Pass);

   let preview = |name: &str| {
      format!(
         "https://media.discordapp.net/attachments/1/2/{name}?ex=aa&is=bb&hm=cc&width=400&height=300"
      )
   };
   let sized_json = json!({
        "attachments": [
            { "content_type": "image/jpeg", "width": 1600, "height": 900, "proxy_url": preview("a.jpg") },
            { "content_type": "image/jpeg", "width": 4000, "height": 3000, "proxy_url": preview("b.jpg") },
            { "content_type": "image/gif", "width": 400, "height": 300, "proxy_url": preview("c.gif") }
        ],
        "embeds": [{ "image": { "width": 2000, "height": 1200, "proxy_url": preview("d.png") } }]
    })
    .to_string();
   let Verdict::Modified(sized_out) = harness.dispatch_incoming(&sized_json) else {
      panic!("expected Modified");
   };
   let sized: Value = serde_json::from_str(&sized_out).expect("valid json");
   let cdn =
      |name: &str| format!("https://cdn.discordapp.com/attachments/1/2/{name}?ex=aa&is=bb&hm=cc");
   let kept = |rest: &str| format!("https://media.discordapp.net/attachments/1/2/{rest}");
   assert_eq!(sized["attachments"][0]["proxy_url"], cdn("a.jpg"));
   assert_eq!(
      sized["attachments"][1]["proxy_url"],
      kept("b.jpg?ex=aa&is=bb&hm=cc&format=webp&quality=lossless")
   );
   assert_eq!(
      sized["attachments"][2]["proxy_url"],
      kept("c.gif?ex=aa&is=bb&hm=cc&quality=lossless")
   );
   assert_eq!(sized["embeds"][0]["image"]["proxy_url"], cdn("d.png"));

   harness.set_setting("originalImagesInChat", SettingValue::Bool(true));
   let msg2_json = json!({
        "content": text,
        "attachments": [{
            "content_type": "image/png",
            "proxy_url": "https://media.discordapp.net/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc&format=webp&width=300&height=200"
        }]
    })
    .to_string();
   let Verdict::Modified(msg2_out) = harness.dispatch_incoming(&msg2_json) else {
      panic!("expected Modified");
   };
   let msg2: Value = serde_json::from_str(&msg2_out).expect("valid json");
   assert_eq!(msg2["content"], text);
   assert_eq!(
      msg2["attachments"][0]["proxy_url"].as_str(),
      Some("https://cdn.discordapp.com/attachments/1/2/pic.png?ex=aa&is=bb&hm=cc")
   );
}

#[test]
fn handles_thumbnails_external_discord_com_and_lifecycle() {
   let mut harness = TestHarnessV2::<FixImagesQuality>::new();
   harness.enable().expect("enable");

   let thumb_msg = json!({
       "attachments": [{
           "content_type": "application/pdf",
           "url": "https://cdn.discordapp.com/attachments/1/2/doc.pdf",
           "proxy_url": "https://media.discordapp.net/attachments/1/2/doc.pdf?width=100"
       }],
       "embeds": [{
           "thumbnail": {
               "proxy_url": "https://media.discord.com/attachments/1/2/thumb.png?size=64"
           }
       }]
   })
   .to_string();

   let Verdict::Modified(out) = harness.dispatch_incoming(&thumb_msg) else {
      panic!("expected Modified");
   };
   let parsed: Value = serde_json::from_str(&out).expect("valid json");
   // Non-image attachment left unchanged.
   assert_eq!(
      parsed["attachments"][0]["proxy_url"],
      "https://media.discordapp.net/attachments/1/2/doc.pdf?width=100"
   );
   assert_eq!(
      parsed["embeds"][0]["thumbnail"]["proxy_url"],
      "https://media.discord.com/attachments/1/2/thumb.png?format=webp&quality=lossless"
   );

   // Switching originalImagesInChat works at once.
   harness.set_setting("originalImagesInChat", SettingValue::Bool(true));
   let Verdict::Modified(orig_out) = harness.dispatch_incoming(&thumb_msg) else {
      panic!("expected Modified");
   };
   let orig: Value = serde_json::from_str(&orig_out).expect("valid json");
   assert_eq!(
      orig["embeds"][0]["thumbnail"]["proxy_url"],
      "https://cdn.discord.com/attachments/1/2/thumb.png"
   );

   // External paths stay on media.* host even when originalImagesInChat is
   // true.
   assert_eq!(
      rewrite_image_url(
         "https://media.discordapp.net/external/abc/https/example.com/img.png?width=300",
         true
      )
      .as_deref(),
      Some("https://media.discordapp.net/external/abc/https/example.com/img.png")
   );

   let mut harness = TestHarnessV2::<FixImagesQuality>::new();
   assert_eq!(harness.dispatch_incoming(&thumb_msg), Verdict::Pass);
   harness.enable().expect("enable");
   assert_eq!(harness.dispatch_incoming("{bad-json"), Verdict::Pass);
   harness.disable();
   assert_eq!(harness.dispatch_incoming(&thumb_msg), Verdict::Pass);
}

#[test]
fn previews_stay_lossless_only_while_the_plugin_is_on() {
   let mut harness = TestHarnessV2::<FixImagesQuality>::new();
   assert_eq!(harness.host().wave3_client_policy, None);
   harness.enable().expect("enable");
   assert_eq!(
      harness.host().wave3_client_policy,
      Some((POLICY_LOSSLESS_PREVIEWS, None, None))
   );
   assert_eq!(POLICY_LOSSLESS_PREVIEWS, 1 << 30);
   harness.disable();
   assert_eq!(harness.host().wave3_client_policy, Some((0, None, None)));

   let mut denied = TestHarnessV2::<FixImagesQuality>::with_host(MockHostV2::empty());
   assert!(denied.enable().is_err());
}
