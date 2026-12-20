//! Unit tests for `anonymiseFileNames` ABI v2 plugin.

use std::collections::{
   BTreeMap,
   BTreeSet,
};

use phencord_sdk::{
   ABI_VERSION_V2,
   CachedPluginV2,
   CxV2,
   FilenameAnonymiseMode,
   Grant,
   GrantV2,
   HostApi,
   HostApiV2,
   HostError,
   ImplementedHooks,
   LogLevel,
   NarratorUtterance,
   PluginV2,
   SettingReader,
   SettingValue,
   ThemeToken,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
   UploadFilenamePolicy,
   Verdict,
};
use serde_json::{
   Value,
   json,
};

use super::{
   AnonymiseFileNamesPlugin,
   AnonymiseFileNamesSettings,
   state::RECENT_UPLOAD_TTL_MS,
};

#[derive(Default)]
pub(super) struct MockUploadHost {
   grants:                  BTreeSet<Grant>,
   grants_v2:               BTreeSet<GrantV2>,
   now_ms:                  u64,
   unix_ms:                 u64,
   settings:                BTreeMap<String, SettingValue>,
   upload_policy:           Option<UploadFilenamePolicy>,
   upload_callback_enabled: bool,
   permission_denials:      Vec<&'static str>,
}

impl MockUploadHost {
   pub(super) fn for_plugin() -> Self {
      let m = AnonymiseFileNamesPlugin::manifest_v2();
      Self {
         grants: m.base.needs.into_iter().collect(),
         grants_v2: m.needs_v2.into_iter().collect(),
         now_ms: 10_000,
         unix_ms: 1_700_000_000_000,
         ..Self::default()
      }
   }

   fn set_bool(&mut self, k: &str, v: bool) {
      self.settings.insert(k.to_owned(), SettingValue::Bool(v));
   }

   pub(super) fn set_str(&mut self, k: &str, v: &str) {
      self
         .settings
         .insert(k.to_owned(), SettingValue::String(v.to_owned()));
   }

   pub(super) fn set_num(&mut self, k: &str, v: f64) {
      self.settings.insert(k.to_owned(), SettingValue::Number(v));
   }
}

impl SettingReader for MockUploadHost {
   fn get_bool(&self, k: &str) -> Option<bool> {
      match self.settings.get(k) {
         Some(SettingValue::Bool(v)) => Some(*v),
         _ => None,
      }
   }
   fn get_string(&self, k: &str) -> Option<String> {
      match self.settings.get(k) {
         Some(SettingValue::String(v)) => Some(v.clone()),
         _ => None,
      }
   }
   fn get_number(&self, k: &str) -> Option<f64> {
      match self.settings.get(k) {
         Some(SettingValue::Number(v)) => Some(*v),
         _ => None,
      }
   }
}

impl HostApi for MockUploadHost {
   fn log(&mut self, _: LogLevel, _: &str) {}
   fn now_ms(&mut self) -> Result<u64, HostError> {
      if !self.grants.contains(&Grant::Time) {
         return Err(HostError::PermissionDenied);
      }
      Ok(self.now_ms)
   }
   fn unix_ms(&mut self) -> Result<u64, HostError> {
      if !self.grants.contains(&Grant::Time) {
         return Err(HostError::PermissionDenied);
      }
      Ok(self.unix_ms)
   }
   fn store_get(&mut self, _: &str) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn store_set(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn store_remove(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn store_clear(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn current_user_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn is_own_account(&mut self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn is_foreign_user(&mut self, _: &str) -> Result<bool, HostError> {
      Ok(false)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, HostError> {
      Ok(None)
   }
   fn emit_local_notice(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_call_idle_policy(&mut self, _: bool, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn set_notification_volume_scale(&mut self, _: Option<f32>) -> Result<(), HostError> {
      Ok(())
   }
   fn set_volume_boost(&mut self, _: Option<f64>) -> Result<(), HostError> {
      Ok(())
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, HostError> {
      Ok(None)
   }
   fn request_streamer_mode(&mut self, _: bool) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_speak(&mut self, _: &NarratorUtterance) -> Result<(), HostError> {
      Ok(())
   }
   fn narrator_stop(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn show_toast(&mut self, _: &str, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_badge(&mut self, _: &UiBadge) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_badge(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn upsert_panel_item(&mut self, _: &UiPanelItem) -> Result<(), HostError> {
      Ok(())
   }
   fn remove_panel_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn register_menu_item(&mut self, _: &UiMenuItem) -> Result<(), HostError> {
      Ok(())
   }
   fn unregister_menu_item(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn set_css(&mut self, _: &str) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_css(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn set_semantic_tokens(&mut self, _: &[ThemeToken]) -> Result<(), HostError> {
      Ok(())
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), HostError> {
      Ok(())
   }
   fn request_refresh(&mut self) -> Result<(), HostError> {
      Ok(())
   }
}

impl HostApiV2 for MockUploadHost {
   fn set_upload_filename_policy(
      &mut self,
      policy: Option<&UploadFilenamePolicy>,
   ) -> Result<(), HostError> {
      if !self.grants_v2.contains(&GrantV2::UploadFilename) {
         self
            .permission_denials
            .push("host-composer::set-upload-filename-policy");
         return Err(HostError::PermissionDenied);
      }
      self.upload_policy = policy.cloned();
      Ok(())
   }

   fn set_upload_filename_callback(&mut self, enabled: bool) -> Result<(), HostError> {
      if !self.grants_v2.contains(&GrantV2::UploadFilename) {
         self
            .permission_denials
            .push("host-composer::set-upload-filename-callback");
         return Err(HostError::PermissionDenied);
      }
      self.upload_callback_enabled = enabled;
      Ok(())
   }
}

pub(super) fn apply_outgoing(
   cached: &mut CachedPluginV2<AnonymiseFileNamesPlugin>,
   host: &mut MockUploadHost,
   payload: Value,
) -> Option<Value> {
   let raw = payload.to_string();
   let verdict = cached.with_reloaded_v1_cx(host, |p, cx| {
      phencord_sdk::Plugin::on_outgoing_message(p, cx, &raw)
   });
   match verdict {
      Verdict::Modified(s) => Some(serde_json::from_str(&s).expect("valid json")),
      _ => None,
   }
}

#[test]
fn manifest_matches_native_spec_and_grants() {
   let manifest = <AnonymiseFileNamesPlugin as PluginV2>::manifest_v2();
   assert_eq!(manifest.base.abi_version, ABI_VERSION_V2);
   assert_eq!(manifest.base.id, "anonymiseFileNames");
   assert_eq!(manifest.base.name, "AnonymiseFileNames");
   assert_eq!(manifest.base.description, "Anonymise uploaded file names");
   assert_eq!(manifest.base.authors, vec!["aerosstube"]);
   assert_eq!(manifest.base.tags, vec!["Privacy", "Utility"]);
   assert!(!manifest.base.default_enabled);
   assert!(!manifest.base.requires_restart);
   assert_eq!(manifest.base.needs, vec![
      Grant::OutgoingMessage,
      Grant::Time
   ]);
   assert_eq!(manifest.needs_v2, vec![GrantV2::UploadFilename]);
   assert_eq!(
      manifest.hooks,
      ImplementedHooks::OUTGOING_MESSAGE | ImplementedHooks::UPLOAD_FILENAME
   );
   let keys: Vec<&str> = manifest
      .base
      .settings
      .iter()
      .map(|s| s.key.as_str())
      .collect();
   assert_eq!(keys, vec![
      "anonymiseByDefault",
      "method",
      "randomisedLength",
      "consistent"
   ]);
}

#[test]
fn anonymise_file_names_all_three_methods_and_toggle() {
   let mut host = MockUploadHost::for_plugin();
   let mut cached =
      CachedPluginV2::enable(AnonymiseFileNamesPlugin::default(), &mut host).expect("enable");

   // Method "0": Random Characters preserving extension & SPOILER_ prefix.
   host.set_str("method", "0");
   host.set_num("randomisedLength", 10.0);
   let out0 = apply_outgoing(
      &mut cached,
      &mut host,
      json!({
          "attachments": [
              { "id": "0", "filename": "secret_screenshot.png" },
              { "id": "1", "filename": "SPOILER_private.jpg" }
          ]
      }),
   )
   .expect("method 0 rewrites");
   let f0 = out0["attachments"][0]["filename"].as_str().unwrap_or("");
   assert!(f0.ends_with(".png"), "got {f0}");
   let stem0 = f0.strip_suffix(".png").unwrap_or("");
   assert_eq!(stem0.len(), 10);
   assert!(stem0.bytes().all(|b| b.is_ascii_alphanumeric()));

   let f1 = out0["attachments"][1]["filename"].as_str().unwrap_or("");
   assert!(
      f1.starts_with("SPOILER_") && f1.ends_with(".jpg"),
      "got {f1}"
   );
   let stem1 = f1
      .strip_prefix("SPOILER_")
      .and_then(|s| s.strip_suffix(".jpg"))
      .unwrap_or("");
   assert_eq!(stem1.len(), 10);

   // Method "1": Consistent filename.
   host.set_str("method", "1");
   host.set_str("consistent", "upload");
   let out1 = apply_outgoing(
      &mut cached,
      &mut host,
      json!({
          "attachments": [
              { "id": "0", "filename": "my_document.pdf" },
              { "id": "1", "filename": "README" }
          ]
      }),
   )
   .expect("method 1 rewrites");
   assert_eq!(out1["attachments"][0]["filename"], json!("upload.pdf"));
   assert_eq!(out1["attachments"][1]["filename"], json!("upload"));

   // Method "2": Timestamp from host `unix_ms`.
   host.set_str("method", "2");
   let out2 = apply_outgoing(
      &mut cached,
      &mut host,
      json!({ "attachments": [{ "id": "0", "filename": "photo.webp" }] }),
   )
   .expect("method 2 rewrites");
   let f2 = out2["attachments"][0]["filename"].as_str().unwrap_or("");
   assert_eq!(f2, "1700000000000.webp");

   // Disabled via `anonymiseByDefault = false`.
   host.set_bool("anonymiseByDefault", false);
   assert!(
      apply_outgoing(
         &mut cached,
         &mut host,
         json!({ "attachments": [{ "id": "0", "filename": "keep_me.txt" }] }),
      )
      .is_none()
   );
   cached.disable(&mut host);
}

#[test]
fn upload_slot_rename_matches_outgoing_prevents_double_rename_and_sanitizes() {
   let mut host = MockUploadHost::for_plugin();
   host.set_str("method", "0");
   host.set_num("randomisedLength", 9.0);
   let mut cached =
      CachedPluginV2::enable(AnonymiseFileNamesPlugin::default(), &mut host).expect("enable");

   let slot_name = cached
      .with_reloaded_cx(&mut host, |p, cx| {
         p.rewrite_upload_filename(cx, "SPOILER_private_photo.png")
      })
      .expect("renamed");
   assert!(slot_name.starts_with("SPOILER_") && slot_name.ends_with(".png"));
   assert_eq!(
      slot_name
         .strip_prefix("SPOILER_")
         .unwrap()
         .strip_suffix(".png")
         .unwrap()
         .len(),
      9
   );

   // Subsequent outgoing message POST with the same original filename reuses
   // the exact slot name.
   let msg = apply_outgoing(
      &mut cached,
      &mut host,
      json!({
          "content": "hi",
          "attachments": [{ "id": "0", "filename": "SPOILER_private_photo.png" }]
      }),
   )
   .expect("reuses slot name");
   assert_eq!(msg["attachments"][0]["filename"], slot_name);

   // Already-anonymized filename is NOT double-randomized within TTL, and
   // expires after TTL.
   assert!(
      apply_outgoing(
         &mut cached,
         &mut host,
         json!({
             "content": "hi",
             "attachments": [{ "id": "0", "filename": slot_name }]
         }),
      )
      .is_none()
   );
   host.now_ms += RECENT_UPLOAD_TTL_MS;
   assert!(
      apply_outgoing(
         &mut cached,
         &mut host,
         json!({
             "content": "hi",
             "attachments": [{ "id": "0", "filename": slot_name }]
         }),
      )
      .is_some()
   );

   // Consistent method sanitizes traversal, separators, trailing spaces/dots,
   // and falls back to `image`.
   host.set_str("method", "1");
   for (raw, expected) in [
      ("../clean/name", "cleanname.txt"),
      ("foo/ ", "foo.txt"),
      (".. .", "image.txt"),
   ] {
      host.set_str("consistent", raw);
      let renamed = cached.with_reloaded_cx(&mut host, |p, cx| {
         p.rewrite_upload_filename(cx, "notes.txt")
      });
      assert_eq!(renamed.as_deref(), Some(expected), "raw={raw:?}");
   }

   // Slot rename keys remain bounded at 64 entries.
   for i in 0..80 {
      let _ = cached.with_reloaded_cx(&mut host, |p, cx| {
         p.rewrite_upload_filename(cx, &format!("file_{i}.txt"))
      });
   }
   cached.with_cx(&mut host, |p, _| assert!(p.slot_rename_key_count() <= 64));
   cached.disable(&mut host);
}

#[test]
fn enable_v2_pushes_policy_callback_and_enforces_upload_grant() {
   let mut host = MockUploadHost::for_plugin();
   let mut plugin = AnonymiseFileNamesPlugin::default();
   let settings = AnonymiseFileNamesSettings {
      anonymise_by_default: true,
      method:               "1".to_owned(),
      randomised_length:    12.0,
      consistent:           "../anon".to_owned(),
   };
   {
      let mut cx = CxV2::with_settings(&mut host, settings.clone());
      plugin.enable_v2(&mut cx).expect("enable_v2");
   }
   assert_eq!(
      host.upload_policy,
      Some(UploadFilenamePolicy {
         mode:                 FilenameAnonymiseMode::Consistent,
         name_length:          12,
         consistent_name:      "anon".to_owned(),
         anonymise_by_default: true,
      })
   );
   assert!(host.upload_callback_enabled);

   let off = AnonymiseFileNamesSettings {
      anonymise_by_default: false,
      ..settings
   };
   {
      let mut cx = CxV2::with_settings(&mut host, off);
      plugin.on_setting_changed_v2(&mut cx, "anonymiseByDefault", &SettingValue::Bool(false));
   }
   assert!(!host.upload_callback_enabled);
   assert_eq!(
      host.upload_policy.as_ref().map(|p| p.anonymise_by_default),
      Some(false)
   );

   {
      let mut cx = CxV2::with_settings(&mut host, AnonymiseFileNamesSettings::default());
      plugin.disable_v2(&mut cx);
   }
   assert!(host.upload_policy.is_none());
   assert!(!host.upload_callback_enabled);

   let mut denied = MockUploadHost::default();
   let mut cx = CxV2::with_settings(&mut denied, AnonymiseFileNamesSettings::default());
   assert!(plugin.enable_v2(&mut cx).is_err());
   assert_eq!(denied.permission_denials, vec![
      "host-composer::set-upload-filename-policy"
   ]);
}
