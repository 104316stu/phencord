//! Security, extension-sanitization, byte-bound, fast-path, and
//! tolerant-setting tests.

use phencord_sdk::{
   CachedPluginV2,
   Plugin,
   PluginV2,
   SettingKind,
   Settings,
   Verdict,
};
use serde_json::json;

use super::{
   AnonymiseFileNamesPlugin,
   AnonymiseFileNamesSettings,
   naming::{
      MAX_UPLOAD_FILENAME_BYTES,
      anonymise_filename,
      build_upload_policy,
   },
   tests::{
      MockUploadHost,
      apply_outgoing,
   },
};

/// Mirror of host
/// `phencord_wasm_host::security_v2_ops::sanitize_upload_filename` for
/// fixed-point tests.
fn host_sanitize(raw: &str) -> Option<String> {
   let mut cleaned = String::with_capacity(raw.len().min(MAX_UPLOAD_FILENAME_BYTES));
   for ch in raw.chars() {
      let code = ch as u32;
      let is_ctrl = code <= 0x1F || code == 0x7F;
      let is_bidi = matches!(code, 0x202A..=0x202E | 0x2066..=0x2069);
      let is_sep = matches!(ch, '/' | '\\' | ':');
      if is_ctrl || is_bidi || is_sep {
         continue;
      }
      if cleaned.len() + ch.len_utf8() > MAX_UPLOAD_FILENAME_BYTES {
         break;
      }
      cleaned.push(ch);
   }
   let trimmed = cleaned.trim_end_matches(['.', ' ']).trim_start();
   if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
      return None;
   }
   Some(trimmed.to_owned())
}

#[test]
fn extension_strips_bidi_controls_and_forbidden_chars_on_both_hooks() {
   let mut host = MockUploadHost::for_plugin();
   host.set_str("method", "1");
   host.set_str("consistent", "safe");
   let mut cached =
      CachedPluginV2::enable(AnonymiseFileNamesPlugin::default(), &mut host).expect("enable");

   for (orig, expected) in [
      ("photo.\u{202E}gnp", "safe.gnp"),
      (
         "photo.\u{2066}png\u{2069}\u{200E}\u{200F}\u{061C}",
         "safe.png",
      ),
      ("report.pdf\x00\x07\u{0085}", "safe.pdf"),
      ("clip.mp4:stream*?\"<>|", "safe.mp4stream"),
      ("weird.\u{202E}\x00:", "safe"),
   ] {
      let slot = cached
         .with_reloaded_cx(&mut host, |p, cx| p.rewrite_upload_filename(cx, orig))
         .expect("renamed");
      assert_eq!(slot, expected, "slot orig={orig:?}");
      assert_eq!(host_sanitize(&slot).as_deref(), Some(expected));

      let msg = apply_outgoing(
         &mut cached,
         &mut host,
         json!({ "attachments": [{ "id": "0", "filename": orig }] }),
      )
      .expect("outgoing rewritten");
      assert_eq!(
         msg["attachments"][0]["filename"],
         json!(expected),
         "msg orig={orig:?}"
      );

      // Second outgoing call bypasses the popped slot entry and exercises
      // `anonymise_filename` directly.
      let direct = apply_outgoing(
         &mut cached,
         &mut host,
         json!({ "attachments": [{ "id": "0", "filename": orig }] }),
      )
      .expect("direct outgoing rewritten");
      assert_eq!(
         direct["attachments"][0]["filename"],
         json!(expected),
         "direct orig={orig:?}"
      );
   }
   cached.disable(&mut host);
}

#[test]
fn filename_cap_at_128_bytes_prevents_slot_outgoing_desync_and_double_rename() {
   let long_consistent = "a".repeat(140);
   let policy = build_upload_policy(true, "1", 7.0, &long_consistent);
   assert_eq!(policy.consistent_name.len(), MAX_UPLOAD_FILENAME_BYTES);

   let plain = anonymise_filename(&policy, "pic.png", 0, 0, 0, 0).expect("plain");
   assert_eq!(plain.len(), MAX_UPLOAD_FILENAME_BYTES);
   assert!(plain.ends_with(".png"));
   assert_eq!(host_sanitize(&plain).as_deref(), Some(plain.as_str()));

   let spoiler = anonymise_filename(&policy, "SPOILER_pic.png", 0, 0, 0, 0).expect("spoiler");
   assert_eq!(spoiler.len(), MAX_UPLOAD_FILENAME_BYTES);
   assert!(spoiler.starts_with("SPOILER_") && spoiler.ends_with(".png"));
   assert_eq!(host_sanitize(&spoiler).as_deref(), Some(spoiler.as_str()));

   let long_ext = format!("file.{}", "x".repeat(150));
   let ext_capped = anonymise_filename(&policy, &long_ext, 0, 0, 0, 0).expect("long ext");
   assert_eq!(ext_capped.len(), MAX_UPLOAD_FILENAME_BYTES);
   assert_eq!(
      host_sanitize(&ext_capped).as_deref(),
      Some(ext_capped.as_str())
   );

   let emoji_policy = build_upload_policy(true, "1", 7.0, &"😀".repeat(35));
   let emoji_out = anonymise_filename(&emoji_policy, "pic.png", 0, 0, 0, 0).expect("emoji");
   assert!(emoji_out.len() <= MAX_UPLOAD_FILENAME_BYTES && emoji_out.ends_with(".png"));
   assert_eq!(
      host_sanitize(&emoji_out).as_deref(),
      Some(emoji_out.as_str())
   );

   // Slot rename followed by outgoing POST with the host-sanitized 128 B name
   // must NOT double-rename.
   let mut host = MockUploadHost::for_plugin();
   host.set_str("method", "0");
   host.set_num("randomisedLength", 12.0);
   let mut cached =
      CachedPluginV2::enable(AnonymiseFileNamesPlugin::default(), &mut host).expect("enable");
   let slot_name = cached
      .with_reloaded_cx(&mut host, |p, cx| p.rewrite_upload_filename(cx, &long_ext))
      .expect("slot");
   let host_name = host_sanitize(&slot_name).expect("host sanitize");
   assert_eq!(slot_name, host_name);
   assert!(
      apply_outgoing(
         &mut cached,
         &mut host,
         json!({ "attachments": [{ "id": "0", "filename": host_name }] }),
      )
      .is_none()
   );
   cached.disable(&mut host);
}

#[test]
fn fast_path_skips_json_without_attachments_and_method_accepts_numeric_values() {
   let schema = AnonymiseFileNamesSettings::schema();
   assert_eq!(schema.len(), 4);
   assert!(matches!(schema[1].kind, SettingKind::Select(_)));

   let mut host = MockUploadHost::for_plugin();
   for (num, expected) in [(0.0, "0"), (1.0, "1"), (2.0, "2"), (1.5, "0"), (9.0, "0")] {
      host.set_num("method", num);
      assert_eq!(
         AnonymiseFileNamesSettings::load(&host).method,
         expected,
         "num={num}"
      );
   }
   host.set_str("method", " 2 ");
   assert_eq!(AnonymiseFileNamesSettings::load(&host).method, "2");

   let mut cached =
      CachedPluginV2::enable(AnonymiseFileNamesPlugin::default(), &mut host).expect("enable");
   cached.with_v1_cx(&mut host, |p, cx| {
      assert_eq!(p.on_outgoing_message(cx, "not json at all"), Verdict::Pass);
      assert_eq!(
         p.on_outgoing_message(cx, r#"{"content":"hello"}"#),
         Verdict::Pass
      );
   });
   cached.disable(&mut host);
}
