//! Unit tests for `mentionAvatars` URL allowlist, bounded FIFO cache,
//! `@`-prefix stripping helpers, and lazy hook gating.

#![forbid(unsafe_code)]

use std::sync::PoisonError;

use phencord_sigscan::Wave3HookSigs;

use super::{
   MentionAvatarsTargets,
   MentionKind,
   lookup_mention_icon_url,
   parse_mention_id,
   strip_leading_at,
   strip_leading_at_in_shared_string,
   strip_static_at_for_tests,
   sync_mention_avatars_for_tests,
};
use crate::plugin_bus::{
   mention_avatars_cache::{
      MAX_AVATAR_URL_BYTES,
      MAX_ROLE_ICONS,
      MAX_USER_AVATARS,
      MentionAvatarsCache,
      apply_mention_avatars_snapshot_json,
      cache_counts,
      clear_mention_avatars,
      lookup_role_icon,
      lookup_user_avatar,
      validate_discord_media_url,
   },
   wave3_hooks::Wave3InstallSummary,
   wave3_policy::{
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
      POLICY_MENTION_AVATARS,
      is_policy_enabled,
      mention_avatars_show_at,
      mention_avatars_show_role_icons,
      reset_policy_state,
      set_policy_state,
   },
};

#[test]
fn url_allowlist_accepts_only_clean_discord_cdn_https() {
   for ok in [
      "https://cdn.discordapp.com/avatars/123456789012345678/abc_def.png?size=32",
      "https://cdn.discordapp.com/avatars/123456789012345678/a_deadbeef.gif?size=32",
      "https://cdn.discordapp.com/embed/avatars/0.png",
      "https://cdn.discordapp.com/role-icons/987654321098765432/hash123.webp?size=32&quality=lossless",
      "https://media.discordapp.net/avatars/123/xyz.png",
   ] {
      assert_eq!(
         validate_discord_media_url(ok),
         Some(ok),
         "should allow {ok}"
      );
   }

   let overlong = format!(
      "https://cdn.discordapp.com/avatars/1/{}.png",
      "a".repeat(MAX_AVATAR_URL_BYTES)
   );
   for bad in [
      "",
      "http://cdn.discordapp.com/avatars/1/a.png",
      "https://cdn.discordapp.com.evil.com/avatars/1/a.png",
      "https://cdn.discordapp.com:443/avatars/1/a.png",
      "https://evil.example/avatars/1/a.png",
      "https://user@cdn.discordapp.com/avatars/1/a.png",
      "https://cdn.discordapp.com/avatars/1/../secret.png",
      "https://cdn.discordapp.com/avatars/1/%2e%2e/secret.png",
      "https://cdn.discordapp.com/avatars/1/a%2fb.png",
      "https://cdn.discordapp.com/avatars/1/a%5cb.png",
      "https://cdn.discordapp.com//avatars/1/a.png",
      "https://cdn.discordapp.com/avatars/1/a.png\\",
      "https://cdn.discordapp.com/avatars/1/",
      "https://cdn.discordapp.com/avatars/1/a.png#frag",
      "https://cdn.discordapp.com/avatars/1/a.png?",
      "https://cdn.discordapp.com/avatars/1/a.png?x=%2e%2e",
      "https://cdn.discordapp.com/avatars/1/a b.png",
      "https://cdn.discordapp.com/avatars/1/а.png",
      "\\\\server\\share\\avatar.png",
      "//cdn.discordapp.com/avatars/1/a.png",
      "javascript:alert(1)",
      overlong.as_str(),
   ] {
      assert_eq!(validate_discord_media_url(bad), None, "should reject {bad}");
   }
}

#[test]
fn cache_enforces_fifo_bounds_in_place_update_and_clear() {
   let mut cache = MentionAvatarsCache::with_limits(2, 2);
   let u1 = "https://cdn.discordapp.com/avatars/1/a.png";
   let u1_new = "https://cdn.discordapp.com/avatars/1/b.png";
   let u2 = "https://cdn.discordapp.com/avatars/2/a.png";
   let u3 = "https://cdn.discordapp.com/avatars/3/a.png";

   assert!(!cache.set_user_avatar(0, u1));
   assert!(!cache.set_user_avatar(1, "http://evil.com/a.png"));
   assert!(cache.set_user_avatar(1, u1));
   assert!(cache.set_user_avatar(2, u2));
   assert!(cache.set_user_avatar(1, u1_new));
   assert_eq!(cache.counts(), (2, 0));
   assert!(cache.set_user_avatar(3, u3)); // evicts 1
   assert_eq!(cache.user_avatar(1), None);
   assert_eq!(cache.user_avatar(2).as_deref(), Some(u2));
   assert_eq!(cache.user_avatar(3).as_deref(), Some(u3));

   let r1 = "https://cdn.discordapp.com/role-icons/10/a.png";
   let r2 = "https://cdn.discordapp.com/role-icons/20/a.png";
   let r3 = "https://cdn.discordapp.com/role-icons/30/a.png";
   assert!(cache.set_role_icon(10, r1));
   assert!(cache.set_role_icon(20, r2));
   assert!(cache.set_role_icon(30, r3));
   assert_eq!(cache.counts(), (2, 2));
   assert_eq!(cache.role_icon(10), None);
   assert_eq!(cache.role_icon(20).as_deref(), Some(r2));
   assert_eq!(cache.role_icon(30).as_deref(), Some(r3));

   cache.clear_all();
   assert_eq!(cache.counts(), (0, 0));
   assert_eq!(cache.user_avatar(2), None);
   assert_eq!(cache.role_icon(20), None);

   // Verify default constants are non-zero sensible bounds.
   assert_eq!(MAX_USER_AVATARS, 2048);
   assert_eq!(MAX_ROLE_ICONS, 512);
}

#[test]
fn snapshot_json_updates_clears_and_rejects_oversized_batches() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   reset_policy_state();
   clear_mention_avatars();

   let ok_json = serde_json::json!({
      "enabled": true,
      "show_at_symbol": false,
      "show_role_icons": false,
      "replace": true,
      "users": {
         "101": "https://cdn.discordapp.com/avatars/101/h1.png?size=32",
         "102": "http://cdn.discordapp.com/avatars/102/bad.png"
      },
      "roles": {
         "201": "https://cdn.discordapp.com/role-icons/201/r1.png?size=32"
      }
   })
   .to_string();
   assert_eq!(
      apply_mention_avatars_snapshot_json(&ok_json),
      Ok((true, false, false))
   );
   assert!(!mention_avatars_show_at());
   assert!(!mention_avatars_show_role_icons());
   assert_eq!(cache_counts(), (1, 1));
   assert_eq!(
      lookup_user_avatar(101).as_deref(),
      Some("https://cdn.discordapp.com/avatars/101/h1.png?size=32")
   );
   assert_eq!(lookup_user_avatar(102), None);
   assert_eq!(
      lookup_role_icon(201).as_deref(),
      Some("https://cdn.discordapp.com/role-icons/201/r1.png?size=32")
   );

   // With `show_role_icons == false`, mention lookup hides role icons.
   set_policy_state(
      POLICY_MENTION_AVATARS,
      DEFAULT_AVATAR_ZOOM_X100,
      FRIEND_SORT_DEFAULT,
   );
   assert!(lookup_mention_icon_url(MentionKind::User(101)).is_some());
   assert_eq!(lookup_mention_icon_url(MentionKind::Role(201)), None);

   // Disabling policy bit wipes cache and resets option flags.
   reset_policy_state();
   assert!(!is_policy_enabled(POLICY_MENTION_AVATARS));
   assert!(mention_avatars_show_at());
   assert!(mention_avatars_show_role_icons());
   assert_eq!(cache_counts(), (0, 0));

   assert!(apply_mention_avatars_snapshot_json("not-json").is_err());
   let mut huge_users = serde_json::Map::new();
   for i in 1..=(MAX_USER_AVATARS + 1) {
      huge_users.insert(
         i.to_string(),
         serde_json::Value::String(format!("https://cdn.discordapp.com/avatars/{i}/a.png")),
      );
   }
   let huge_json = serde_json::json!({
      "enabled": true,
      "users": huge_users
   })
   .to_string();
   assert!(apply_mention_avatars_snapshot_json(&huge_json).is_err());
}

#[test]
fn mention_id_parsing_and_at_stripping_behave_accurately() {
   assert_eq!(
      parse_mention_id("user-mention:123456"),
      Some(MentionKind::User(123456))
   );
   assert_eq!(
      parse_mention_id("role-mention:987654"),
      Some(MentionKind::Role(987654))
   );
   for bad in [
      "",
      "user-mention:0",
      "role-mention:0",
      "role-mention:everyone",
      "channel-mention:123",
      "user-mention:abc",
      "mention-pill",
   ] {
      assert_eq!(parse_mention_id(bad), None, "unexpected match for {bad}");
   }

   assert_eq!(strip_leading_at("@alice"), "alice");
   assert_eq!(strip_leading_at("@@alice"), "@alice");
   assert_eq!(strip_leading_at("alice"), "alice");
   assert_eq!(strip_leading_at("@"), "");
   assert_eq!(strip_leading_at(""), "");

   let mut inline = [0u8; 24];
   inline[0] = 6;
   inline[1..7].copy_from_slice(b"@alice");
   assert!(strip_leading_at_in_shared_string(&mut inline));
   assert_eq!(inline[0], 5);
   assert_eq!(&inline[1..6], b"alice");
   assert_eq!(inline[6], 0);
   assert!(!strip_leading_at_in_shared_string(&mut inline));

   let mut arc = [0u8; 24];
   arc[0] = 0x19;
   assert!(!strip_leading_at_in_shared_string(&mut arc));
   let mut none = [0u8; 24];
   none[0] = 0xFF;
   assert!(!strip_leading_at_in_shared_string(&mut none));

   let lit = "@bob";
   assert_eq!(
      strip_static_at_for_tests(lit),
      Some((lit.as_ptr() as usize + 1, 3))
   );
   assert_eq!(strip_static_at_for_tests("bob"), None);
}

#[test]
fn sync_mention_avatars_hooks_is_lazy_and_skips_missing_targets() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   reset_policy_state();

   let targets = MentionAvatarsTargets {
      bounds_overlay_rva:    Some(0x1000),
      div_children_rva:      Some(0x2000),
      bind_user_mention_rva: Some(0x3000),
   };
   assert_eq!(
      sync_mention_avatars_for_tests(targets, false),
      Wave3InstallSummary::default()
   );
   assert_eq!(
      sync_mention_avatars_for_tests(MentionAvatarsTargets::default(), true),
      Wave3InstallSummary {
         installed: 0,
         skipped:   1,
         failed:    0,
      }
   );
}

#[test]
fn from_sigs_resolves_all_targets_and_fails_closed_on_partial_pair() {
   assert!(MentionAvatarsTargets::from_sigs(&Wave3HookSigs::default()).is_empty());

   let full = Wave3HookSigs {
      mention_bounds_overlay_rva: Some(0x933_2ED8),
      mention_div_children_rva: Some(0x9DC_ABCC),
      bind_user_mention_rva: Some(0x66E_E764),
      ..Wave3HookSigs::default()
   };
   let resolved = MentionAvatarsTargets::from_sigs(&full);
   assert!(!resolved.is_empty());
   assert_eq!(resolved, MentionAvatarsTargets {
      bounds_overlay_rva:    Some(0x933_2ED8),
      div_children_rva:      Some(0x9DC_ABCC),
      bind_user_mention_rva: Some(0x66E_E764),
   });

   let only_overlay = Wave3HookSigs {
      mention_bounds_overlay_rva: Some(0x933_2ED8),
      ..Wave3HookSigs::default()
   };
   assert!(MentionAvatarsTargets::from_sigs(&only_overlay).is_empty());

   let only_children = Wave3HookSigs {
      mention_div_children_rva: Some(0x9DC_ABCC),
      ..Wave3HookSigs::default()
   };
   assert!(MentionAvatarsTargets::from_sigs(&only_children).is_empty());

   let overlay_and_bind = Wave3HookSigs {
      mention_bounds_overlay_rva: Some(0x933_2ED8),
      bind_user_mention_rva: Some(0x66E_E764),
      ..Wave3HookSigs::default()
   };
   assert_eq!(
      MentionAvatarsTargets::from_sigs(&overlay_and_bind),
      MentionAvatarsTargets {
         bounds_overlay_rva:    None,
         div_children_rva:      None,
         bind_user_mention_rva: Some(0x66E_E764),
      }
   );

   let only_bind = Wave3HookSigs {
      bind_user_mention_rva: Some(0x66E_E764),
      ..Wave3HookSigs::default()
   };
   assert_eq!(
      MentionAvatarsTargets::from_sigs(&only_bind),
      MentionAvatarsTargets {
         bounds_overlay_rva:    None,
         div_children_rva:      None,
         bind_user_mention_rva: Some(0x66E_E764),
      }
   );
}
