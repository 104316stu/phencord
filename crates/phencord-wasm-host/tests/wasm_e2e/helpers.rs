//! Shared `OnceLock` fixture compiler and binary tamper helpers for WASM E2E
//! tests.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   fs,
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Arc,
      OnceLock,
   },
};

use phencord_sdk::types::PluginManifest;
use phencord_wasm_build::{
   MANIFEST_SECTION_NAME,
   build_all_pilots,
   build_crate_to_component,
   embed_manifest_section,
   write_atomic,
};
use phencord_wasm_host::{
   MockHostBackend,
   WasmPluginHost,
};

pub const EXPECTED_V1_PLUGIN_IDS: &[&str] = &[
   "betterGifAltText",
   "biggerStreamPreview",
   "blurNsfw",
   "callTimer",
   "clearURLs",
   "clientTheme",
   "customCommands",
   "disableCallIdle",
   "fixImagesQuality",
   "iLoveSpam",
   "messageLatency",
   "messageLinkEmbeds",
   "messageLogger",
   "noReplyMention",
   "notificationVolume",
   "onePingPerDM",
   "platformIndicators",
   "relationshipNotifier",
   "secretRingTone",
   "showMeYourName",
   "streamerModeOnStream",
   "textReplace",
   "unindent",
   "userVoiceShow",
   "vcDoubleClick",
   "vcNarrator",
   "volumeBooster",
];

pub const EXPECTED_PILOT_IDS: &[&str] = &[
   "accountPanelServerProfile",
   "alwaysAnimate",
   "alwaysExpandRoles",
   "alwaysTrust",
   "anonymiseFileNames",
   "autoDndWhilePlaying.discordDesktop",
   "betterFolders",
   "betterGifAltText",
   "betterGifPicker",
   "betterRoleContext",
   "betterRoleDot",
   "betterSearch",
   "betterSessions",
   "betterSettings",
   "betterUploadButton",
   "biggerStreamPreview",
   "blurNsfw",
   "callTimer",
   "characterCounter",
   "clearURLs",
   "clientTheme",
   "colorSighted",
   "copyEmojiMarkdown",
   "copyFileContents",
   "customCommands",
   "customIdle",
   "customRPC",
   "dearrow",
   "decor",
   "directFileDownload.desktop",
   "disableCallIdle",
   "dontRoundMyTimestamps",
   "editUsers",
   "experiments",
   "expressionManager",
   "fakeProfileThemes",
   "favEmojiFirst",
   "fixImagesQuality",
   "forceOwnerCrown",
   "friendInvites",
   "fullSearchContext",
   "gameActivityToggle",
   "gifPaste",
   "greetStickerPicker",
   "hideAttachments",
   "iLoveSpam",
   "ignoreActivities",
   "imageFilename",
   "imageLink",
   "imageZoom",
   "implicitRelationships",
   "ircColors",
   "jumpToTop",
   "keepCurrentChannel",
   "loadingQuotes",
   "memberCount",
   "mentionAvatars",
   "messageClickActions",
   "messageLatency",
   "messageLinkEmbeds",
   "messageLogger",
   "moreQuickReactions",
   "musicRichPresence",
   "mutedServersActivityBadge",
   "mutualGroupDMs",
   "newGuildSettings",
   "noBlockedMessages",
   "noF1",
   "noMaskedUrlPaste",
   "noMosaic",
   "noPendingCount",
   "noProfileThemes",
   "noReplyMention",
   "noServerEmojis",
   "noSystemBadge.discordDesktop",
   "noTrack",
   "noTypingAnimation",
   "noUnblockToJump",
   "notificationVolume",
   "onePingPerDM",
   "oneko",
   "openInApp",
   "overrideForumDefaults",
   "pauseInvitesForever",
   "permissionsViewer",
   "petpet",
   "pictureInPicture",
   "plainFolderIcon",
   "platformIndicators",
   "previewMessage",
   "quickMention",
   "quickReply",
   "readAllNotificationsButton",
   "relationshipNotifier",
   "replaceGoogleSearch",
   "replyTimestamp",
   "revealAllSpoilers",
   "reverseImageSearch",
   "reviewDB",
   "roleColorEverywhere",
   "secretRingTone",
   "sendTimestamps",
   "serverInfo",
   "serverListIndicators",
   "shikiCodeblocks.desktop",
   "showAllMessageButtons",
   "showConnections",
   "showHiddenChannels",
   "showHiddenThings",
   "showMeYourName",
   "showTimeoutDuration",
   "silentMessageToggle",
   "silentTyping",
   "sortFriendRequests",
   "spotifyControls",
   "spotifyShareCommands",
   "stickerPaste",
   "streamerModeOnStream",
   "superReactionTweaks",
   "textReplace",
   "translate",
   "typingIndicator",
   "typingTweaks",
   "unindent",
   "unlockedAvatarZoom",
   "unsuppressEmbeds",
   "userMessagesPronouns",
   "userVoiceShow",
   "usrbg",
   "validReply",
   "validUser",
   "vcDoubleClick",
   "vcNarrator",
   "vencordToolbox",
   "viewIcons",
   "viewRaw",
   "voiceMessages",
   "volumeBooster",
   "whoReacted",
   "xsOverlay",
];

pub struct BuiltFixtures {
   pub pilots_dir:               PathBuf,
   pub pilots:                   BTreeMap<String, Vec<u8>>,
   pub faulty_bytes:             Vec<u8>,
   pub faulty_v2_bytes:          Vec<u8>,
   pub frozen_v2_bytes:          Vec<u8>,
   pub slim_v2_bytes:            Vec<u8>,
   pub wave3a_v2_bytes:          Vec<u8>,
   pub wave3a_msg_only_v2_bytes: Vec<u8>,
   pub wave3a_dl_only_v2_bytes:  Vec<u8>,
}

impl BuiltFixtures {
   pub fn pilot_bytes(&self, id: &str) -> Vec<u8> {
      self
         .pilots
         .get(id)
         .unwrap_or_else(|| panic!("missing compiled pilot `{id}`"))
         .clone()
   }
}

pub fn fixtures() -> &'static BuiltFixtures {
   static FIXTURES: OnceLock<BuiltFixtures> = OnceLock::new();
   FIXTURES.get_or_init(compile_all_fixtures)
}

fn workspace_root() -> PathBuf {
   let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
   manifest_dir
      .parent()
      .and_then(Path::parent)
      .expect("crates/phencord-wasm-host sits two levels below workspace root")
      .to_path_buf()
}

fn compile_all_fixtures() -> BuiltFixtures {
   let root = workspace_root();
   let pilot_target_dir = std::env::var_os("CARGO_TARGET_DIR")
      .map(PathBuf::from)
      .unwrap_or_else(|| root.join("target"));
   let out_dir = pilot_target_dir.join("wasm-plugins-test");
   let faulty_out_dir = out_dir.join("fixtures");
   let faulty_target_dir = out_dir.join("faulty-target");
   let faulty_manifest = root
      .join("crates")
      .join("phencord-wasm-host")
      .join("test-fixtures")
      .join("faulty-plugin")
      .join("Cargo.toml");
   let faulty_v2_manifest = root
      .join("crates")
      .join("phencord-wasm-host")
      .join("test-fixtures")
      .join("faulty-plugin-v2")
      .join("Cargo.toml");
   let frozen_v2_manifest = root
      .join("crates")
      .join("phencord-wasm-host")
      .join("test-fixtures")
      .join("frozen-v2-compat")
      .join("Cargo.toml");
   let slim_v2_manifest = root
      .join("crates")
      .join("phencord-wasm-host")
      .join("test-fixtures")
      .join("slim-plugin-v2")
      .join("Cargo.toml");
   let wave3a_v2_manifest = root
      .join("crates")
      .join("phencord-wasm-host")
      .join("test-fixtures")
      .join("wave3a-plugin-v2")
      .join("Cargo.toml");
   let wave3a_msg_only_v2_manifest = root
      .join("crates")
      .join("phencord-wasm-host")
      .join("test-fixtures")
      .join("wave3a-msg-only-v2")
      .join("Cargo.toml");
   let wave3a_dl_only_v2_manifest = root
      .join("crates")
      .join("phencord-wasm-host")
      .join("test-fixtures")
      .join("wave3a-dl-only-v2")
      .join("Cargo.toml");

   // Remove stale top-level .wasm files so scan_dir tests see only the 140
   // built plugins.
   if let Ok(entries) = fs::read_dir(&out_dir) {
      for entry in entries.flatten() {
         let path = entry.path();
         if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("wasm") {
            let _ = fs::remove_file(path);
         }
      }
   }

   let built_pilots = build_all_pilots(&root, &out_dir, &pilot_target_dir, None)
      .expect("build all 140 wasm components");
   assert_eq!(
      built_pilots.len(),
      EXPECTED_PILOT_IDS.len(),
      "expected exactly 140 compiled plugins"
   );

   println!("=== Compiled WASM Component Sizes ===");
   let mut pilots = BTreeMap::new();
   for (path, manifest) in built_pilots {
      let bytes = fs::read(&path).expect("read compiled pilot wasm");
      println!(
         "  {:<24} {:>8} B ({:>6.2} KiB)  {}",
         manifest.id,
         bytes.len(),
         bytes.len() as f64 / 1024.0,
         path.display()
      );
      pilots.insert(manifest.id, bytes);
   }

   let (faulty_bytes, faulty_manifest_data) =
      build_crate_to_component(&faulty_manifest, "faulty-plugin", &faulty_target_dir)
         .expect("build faulty-plugin wasm component");
   let faulty_path = faulty_out_dir.join("faulty-plugin.wasm");
   write_atomic(&faulty_path, &faulty_bytes).expect("write faulty-plugin.wasm");
   println!(
      "  {:<24} {:>8} B ({:>6.2} KiB)  {}",
      faulty_manifest_data.id,
      faulty_bytes.len(),
      faulty_bytes.len() as f64 / 1024.0,
      faulty_path.display()
   );

   let (faulty_v2_bytes, faulty_v2_manifest_data) =
      build_crate_to_component(&faulty_v2_manifest, "faulty-plugin-v2", &faulty_target_dir)
         .expect("build faulty-plugin-v2 wasm component");
   let faulty_v2_path = faulty_out_dir.join("faulty-plugin-v2.wasm");
   write_atomic(&faulty_v2_path, &faulty_v2_bytes).expect("write faulty-plugin-v2.wasm");
   println!(
      "  {:<24} {:>8} B ({:>6.2} KiB)  {}",
      faulty_v2_manifest_data.id,
      faulty_v2_bytes.len(),
      faulty_v2_bytes.len() as f64 / 1024.0,
      faulty_v2_path.display()
   );

   let (frozen_v2_bytes, frozen_v2_manifest_data) =
      build_crate_to_component(&frozen_v2_manifest, "frozen-v2-compat", &faulty_target_dir)
         .expect("build frozen-v2-compat wasm component");
   let frozen_v2_path = faulty_out_dir.join("frozen-v2-compat.wasm");
   write_atomic(&frozen_v2_path, &frozen_v2_bytes).expect("write frozen-v2-compat.wasm");
   println!(
      "  {:<24} {:>8} B ({:>6.2} KiB)  {}",
      frozen_v2_manifest_data.id,
      frozen_v2_bytes.len(),
      frozen_v2_bytes.len() as f64 / 1024.0,
      frozen_v2_path.display()
   );

   let (slim_v2_bytes, slim_v2_manifest_data) =
      build_crate_to_component(&slim_v2_manifest, "slim-plugin-v2", &faulty_target_dir)
         .expect("build slim-plugin-v2 wasm component");
   let slim_v2_path = faulty_out_dir.join("slim-plugin-v2.wasm");
   write_atomic(&slim_v2_path, &slim_v2_bytes).expect("write slim-plugin-v2.wasm");
   println!(
      "  {:<24} {:>8} B ({:>6.2} KiB)  {}",
      slim_v2_manifest_data.id,
      slim_v2_bytes.len(),
      slim_v2_bytes.len() as f64 / 1024.0,
      slim_v2_path.display()
   );

   let (wave3a_v2_bytes, wave3a_v2_manifest_data) =
      build_crate_to_component(&wave3a_v2_manifest, "wave3a-plugin-v2", &faulty_target_dir)
         .expect("build wave3a-plugin-v2 wasm component");
   let wave3a_v2_path = faulty_out_dir.join("wave3a-plugin-v2.wasm");
   write_atomic(&wave3a_v2_path, &wave3a_v2_bytes).expect("write wave3a-plugin-v2.wasm");
   println!(
      "  {:<24} {:>8} B ({:>6.2} KiB)  {}",
      wave3a_v2_manifest_data.id,
      wave3a_v2_bytes.len(),
      wave3a_v2_bytes.len() as f64 / 1024.0,
      wave3a_v2_path.display()
   );

   let (wave3a_msg_only_v2_bytes, wave3a_msg_only_manifest_data) = build_crate_to_component(
      &wave3a_msg_only_v2_manifest,
      "wave3a-msg-only-v2",
      &faulty_target_dir,
   )
   .expect("build wave3a-msg-only-v2 wasm component");
   let wave3a_msg_only_v2_path = faulty_out_dir.join("wave3a-msg-only-v2.wasm");
   write_atomic(&wave3a_msg_only_v2_path, &wave3a_msg_only_v2_bytes)
      .expect("write wave3a-msg-only-v2.wasm");
   println!(
      "  {:<24} {:>8} B ({:>6.2} KiB)  {}",
      wave3a_msg_only_manifest_data.id,
      wave3a_msg_only_v2_bytes.len(),
      wave3a_msg_only_v2_bytes.len() as f64 / 1024.0,
      wave3a_msg_only_v2_path.display()
   );

   let (wave3a_dl_only_v2_bytes, wave3a_dl_only_manifest_data) = build_crate_to_component(
      &wave3a_dl_only_v2_manifest,
      "wave3a-dl-only-v2",
      &faulty_target_dir,
   )
   .expect("build wave3a-dl-only-v2 wasm component");
   let wave3a_dl_only_v2_path = faulty_out_dir.join("wave3a-dl-only-v2.wasm");
   write_atomic(&wave3a_dl_only_v2_path, &wave3a_dl_only_v2_bytes)
      .expect("write wave3a-dl-only-v2.wasm");
   println!(
      "  {:<24} {:>8} B ({:>6.2} KiB)  {}",
      wave3a_dl_only_manifest_data.id,
      wave3a_dl_only_v2_bytes.len(),
      wave3a_dl_only_v2_bytes.len() as f64 / 1024.0,
      wave3a_dl_only_v2_path.display()
   );

   BuiltFixtures {
      pilots_dir: out_dir,
      pilots,
      faulty_bytes,
      faulty_v2_bytes,
      frozen_v2_bytes,
      slim_v2_bytes,
      wave3a_v2_bytes,
      wave3a_msg_only_v2_bytes,
      wave3a_dl_only_v2_bytes,
   }
}

pub fn host_with_faulty_v2() -> (WasmPluginHost, Arc<MockHostBackend>) {
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);
   host
      .register_wasm_bytes(fixtures().faulty_v2_bytes.clone())
      .expect("register faulty-plugin-v2 wasm");
   (host, backend)
}

pub fn host_with_slim_v2() -> (WasmPluginHost, Arc<MockHostBackend>) {
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);
   host
      .register_wasm_bytes(fixtures().slim_v2_bytes.clone())
      .expect("register slim-plugin-v2 wasm");
   (host, backend)
}

pub fn host_with_wave3a_v2() -> (WasmPluginHost, Arc<MockHostBackend>) {
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);
   host
      .register_wasm_bytes(fixtures().wave3a_v2_bytes.clone())
      .expect("register wave3a-plugin-v2 wasm");
   (host, backend)
}

pub fn host_with_pilot(id: &str) -> (WasmPluginHost, Arc<MockHostBackend>) {
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);
   host
      .register_wasm_bytes(fixtures().pilot_bytes(id))
      .expect("register pilot wasm");
   (host, backend)
}

pub fn host_with_faulty() -> (WasmPluginHost, Arc<MockHostBackend>) {
   let backend = Arc::new(MockHostBackend::new());
   let mut host = WasmPluginHost::new(Arc::clone(&backend) as Arc<_>);
   host
      .register_wasm_bytes(fixtures().faulty_bytes.clone())
      .expect("register faulty-plugin wasm");
   (host, backend)
}

/// Replaces the top-level `"phencord-manifest-v1"` custom section with
/// `forged`.
pub fn replace_manifest_section(component_bytes: &[u8], forged: &PluginManifest) -> Vec<u8> {
   assert!(
      component_bytes.len() >= 8 && &component_bytes[..4] == b"\0asm",
      "expected valid wasm component header"
   );
   let mut stripped = Vec::with_capacity(component_bytes.len());
   stripped.extend_from_slice(&component_bytes[..8]);

   let mut pos = 8;
   let mut removed = false;
   while pos < component_bytes.len() {
      let section_start = pos;
      let section_id = component_bytes[pos];
      pos += 1;
      let section_len = read_leb_u32(component_bytes, &mut pos) as usize;
      let payload_start = pos;
      let payload_end = payload_start
         .checked_add(section_len)
         .expect("section length overflow");
      assert!(payload_end <= component_bytes.len(), "truncated section");

      let is_manifest_section = if section_id == 0 {
         let mut cursor = payload_start;
         let name_len = read_leb_u32(component_bytes, &mut cursor) as usize;
         let name_end = cursor.checked_add(name_len).expect("name length overflow");
         assert!(name_end <= payload_end, "truncated custom section name");
         &component_bytes[cursor..name_end] == MANIFEST_SECTION_NAME.as_bytes()
      } else {
         false
      };

      if is_manifest_section {
         removed = true;
      } else {
         stripped.extend_from_slice(&component_bytes[section_start..payload_end]);
      }
      pos = payload_end;
   }

   assert!(removed, "original component must contain manifest section");
   embed_manifest_section(&stripped, forged).expect("embed forged manifest section")
}

fn read_leb_u32(bytes: &[u8], pos: &mut usize) -> u32 {
   let mut result = 0u32;
   let mut shift = 0u32;
   loop {
      let byte = *bytes.get(*pos).expect("unexpected EOF reading LEB128");
      *pos += 1;
      result |= u32::from(byte & 0x7F) << shift;
      if (byte & 0x80) == 0 {
         return result;
      }
      shift += 7;
      assert!(shift < 35, "LEB128 u32 overflow");
   }
}
