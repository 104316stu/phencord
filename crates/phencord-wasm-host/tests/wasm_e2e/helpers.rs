//! Shared `OnceLock` fixture compiler and binary tamper helpers for WASM E2E
//! tests.

#![forbid(unsafe_code)]

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   fmt::Write as _,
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
   BUNDLE_SCHEMA_VERSION,
   BundleManifest,
   MANIFEST_SECTION_NAME,
   PLUGINS_MANIFEST_FILENAME,
   build_all_pilots,
   build_crate_to_component,
   embed_manifest_section,
   is_valid_artifact_name,
   write_atomic,
};
use phencord_wasm_host::{
   Answer,
   LivePlugins,
   MockHostBackend,
   WasmPluginHost,
};
use sha2::{
   Digest,
   Sha256,
};

const PREBUILT_DIR_ENV: &str = "PHENCORD_WASM_E2E_PREBUILT_DIR";
const WASM_COMPONENT_MAGIC: [u8; 8] = [0x00, b'a', b's', b'm', 0x0D, 0x00, 0x01, 0x00];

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
   "autoRing",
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
   "hideSoundboardMute",
   "iLoveSpam",
   "ignoreActivities",
   "imageFilename",
   "imageLink",
   "imageZoom",
   "implicitRelationships",
   "ircColors",
   "jumpToTop",
   "keepCurrentChannel",
   "keepDeleted",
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
   "noAds",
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
   "profileHistory",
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

fn sha256_hex(bytes: &[u8]) -> String {
   let mut out = String::with_capacity(64);
   for byte in Sha256::digest(bytes) {
      let _ = write!(out, "{byte:02x}");
   }
   out
}

fn load_prebuilt_pilots(
   prebuilt_dir: &Path,
   expected_ids: &[&str],
) -> Result<(PathBuf, BTreeMap<String, Vec<u8>>), String> {
   let meta = fs::metadata(prebuilt_dir).map_err(|err| {
      let cwd = std::env::current_dir()
         .map(|p| p.display().to_string())
         .unwrap_or_else(|_| "<unknown>".to_owned());
      format!(
         "{PREBUILT_DIR_ENV} `{}` is inaccessible (cwd `{cwd}`): {err}",
         prebuilt_dir.display()
      )
   })?;
   if !meta.is_dir() {
      return Err(format!(
         "{PREBUILT_DIR_ENV} `{}` is not a directory",
         prebuilt_dir.display()
      ));
   }

   let manifest_path = prebuilt_dir.join(PLUGINS_MANIFEST_FILENAME);
   let manifest_meta = fs::symlink_metadata(&manifest_path).map_err(|err| {
      format!(
         "{PREBUILT_DIR_ENV} missing `{PLUGINS_MANIFEST_FILENAME}` at `{}`: {err}",
         manifest_path.display()
      )
   })?;
   if !manifest_meta.file_type().is_file() {
      return Err(format!(
         "{PREBUILT_DIR_ENV} `{}` must be a regular file",
         manifest_path.display()
      ));
   }
   let manifest_raw = fs::read_to_string(&manifest_path).map_err(|err| {
      format!(
         "{PREBUILT_DIR_ENV} failed to read `{}`: {err}",
         manifest_path.display()
      )
   })?;
   let manifest: BundleManifest = serde_json::from_str(&manifest_raw).map_err(|err| {
      format!(
         "{PREBUILT_DIR_ENV} failed to parse `{}`: {err}",
         manifest_path.display()
      )
   })?;
   if manifest.schema_version != BUNDLE_SCHEMA_VERSION {
      return Err(format!(
         "{PREBUILT_DIR_ENV} unexpected schema_version {} (expected {BUNDLE_SCHEMA_VERSION})",
         manifest.schema_version
      ));
   }
   if manifest.plugins.len() != expected_ids.len() {
      return Err(format!(
         "{PREBUILT_DIR_ENV} manifest lists {} plugins, expected {}",
         manifest.plugins.len(),
         expected_ids.len()
      ));
   }

   let mut disk_wasm_files = BTreeSet::new();
   let entries = fs::read_dir(prebuilt_dir).map_err(|err| {
      format!(
         "{PREBUILT_DIR_ENV} failed to read dir `{}`: {err}",
         prebuilt_dir.display()
      )
   })?;
   for entry in entries {
      let entry = entry.map_err(|err| format!("{PREBUILT_DIR_ENV} dir entry error: {err}"))?;
      let name = entry.file_name();
      let Some(name_str) = name.to_str() else {
         continue;
      };
      if Path::new(name_str)
         .extension()
         .is_some_and(|ext| ext.eq_ignore_ascii_case("wasm"))
      {
         let ftype = entry
            .file_type()
            .map_err(|err| format!("{PREBUILT_DIR_ENV} failed to inspect `{name_str}`: {err}"))?;
         if !ftype.is_file() {
            return Err(format!(
               "{PREBUILT_DIR_ENV} entry `{name_str}` must be a regular file"
            ));
         }
         disk_wasm_files.insert(name_str.to_owned());
      }
   }

   let expected: BTreeSet<&str> = expected_ids.iter().copied().collect();
   let mut listed_files = BTreeSet::new();
   let mut listed_files_ci = BTreeSet::new();
   let mut pilots = BTreeMap::new();

   for entry in manifest.plugins {
      if !is_valid_artifact_name(&entry.file) || !entry.file.ends_with(".wasm") {
         return Err(format!(
            "{PREBUILT_DIR_ENV} invalid plugin filename `{}`",
            entry.file
         ));
      }
      if !listed_files_ci.insert(entry.file.to_ascii_lowercase()) {
         return Err(format!(
            "{PREBUILT_DIR_ENV} duplicate plugin filename `{}`",
            entry.file
         ));
      }
      if !expected.contains(entry.id.as_str()) {
         return Err(format!(
            "{PREBUILT_DIR_ENV} unexpected plugin id `{}`",
            entry.id
         ));
      }
      if pilots.contains_key(&entry.id) {
         return Err(format!(
            "{PREBUILT_DIR_ENV} duplicate plugin id `{}`",
            entry.id
         ));
      }
      let file_path = prebuilt_dir.join(&entry.file);
      let file_meta = fs::symlink_metadata(&file_path).map_err(|err| {
         format!(
            "{PREBUILT_DIR_ENV} missing plugin artifact `{}`: {err}",
            file_path.display()
         )
      })?;
      if !file_meta.file_type().is_file() {
         return Err(format!(
            "{PREBUILT_DIR_ENV} plugin artifact `{}` must be a regular file",
            file_path.display()
         ));
      }
      let bytes = fs::read(&file_path).map_err(|err| {
         format!(
            "{PREBUILT_DIR_ENV} failed to read `{}`: {err}",
            file_path.display()
         )
      })?;
      if bytes.len() as u64 != entry.size {
         return Err(format!(
            "{PREBUILT_DIR_ENV} size mismatch for `{}`: disk={} manifest={}",
            entry.file,
            bytes.len(),
            entry.size
         ));
      }
      if !bytes.starts_with(&WASM_COMPONENT_MAGIC) {
         return Err(format!(
            "{PREBUILT_DIR_ENV} `{}` is missing WebAssembly Component magic",
            entry.file
         ));
      }
      let actual_sha = sha256_hex(&bytes);
      if entry.sha256.len() != 64 || !actual_sha.eq_ignore_ascii_case(&entry.sha256) {
         return Err(format!(
            "{PREBUILT_DIR_ENV} sha256 mismatch for `{}`: disk={actual_sha} manifest={}",
            entry.file, entry.sha256
         ));
      }
      listed_files.insert(entry.file);
      pilots.insert(entry.id, bytes);
   }

   if disk_wasm_files != listed_files {
      let extra: Vec<&String> = disk_wasm_files.difference(&listed_files).collect();
      let missing: Vec<&String> = listed_files.difference(&disk_wasm_files).collect();
      return Err(format!(
         "{PREBUILT_DIR_ENV} disk/manifest mismatch (extra={extra:?}, missing={missing:?})"
      ));
   }

   let missing_ids: Vec<&str> = expected
      .iter()
      .copied()
      .filter(|id| !pilots.contains_key(*id))
      .collect();
   if !missing_ids.is_empty() {
      return Err(format!(
         "{PREBUILT_DIR_ENV} missing expected plugin id(s): {missing_ids:?}"
      ));
   }

   Ok((prebuilt_dir.to_path_buf(), pilots))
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

   let prebuilt_dir = std::env::var_os(PREBUILT_DIR_ENV)
      .filter(|v| !v.is_empty())
      .map(PathBuf::from);
   let (pilots_dir, pilots) = if let Some(dir) = prebuilt_dir {
      let loaded = load_prebuilt_pilots(&dir, EXPECTED_PILOT_IDS)
         .unwrap_or_else(|err| panic!("invalid prebuilt plugin directory: {err}"));
      println!(
         "=== Reusing {} Prebuilt WASM Components from {} ===",
         loaded.1.len(),
         loaded.0.display()
      );
      loaded
   } else {
      // Remove stale top-level .wasm files so scan_dir tests see only the 145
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
         .expect("build all 145 wasm components");
      assert_eq!(
         built_pilots.len(),
         EXPECTED_PILOT_IDS.len(),
         "expected exactly 145 compiled plugins"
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
      (out_dir, pilots)
   };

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
      pilots_dir,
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

/// Hands plugin `id` the answer to one of its requests.
pub fn answer(plugins: &LivePlugins, id: &str, answer: Answer) {
   if plugins.queue_answer(id, answer) {
      plugins.run_waiting_events(1);
   }
}

#[cfg(test)]
mod prebuilt_tests {
   use phencord_wasm_build::BundlePluginEntry;

   use super::*;

   fn temp_dir(label: &str) -> PathBuf {
      let dir = std::env::temp_dir().join(format!(
         "phencord-wasm-e2e-prebuilt-{label}-{}",
         std::process::id()
      ));
      let _ = fs::remove_dir_all(&dir);
      fs::create_dir_all(&dir).expect("create temp prebuilt dir");
      dir
   }

   fn write_valid_bundle(dir: &Path, id: &str, file: &str, bytes: &[u8]) {
      fs::write(dir.join(file), bytes).expect("write wasm");
      let manifest = BundleManifest {
         schema_version:   BUNDLE_SCHEMA_VERSION,
         phencord_version: Some("0.3.1".to_owned()),
         plugins:          vec![BundlePluginEntry {
            id:          id.to_owned(),
            file:        file.to_owned(),
            version:     "0.1.0".to_owned(),
            wit_version: "0.1.0".to_owned(),
            size:        bytes.len() as u64,
            sha256:      sha256_hex(bytes),
            grants:      Vec::new(),
         }],
      };
      fs::write(
         dir.join(PLUGINS_MANIFEST_FILENAME),
         serde_json::to_vec(&manifest).expect("serialize manifest"),
      )
      .expect("write manifest");
   }

   #[test]
   fn prebuilt_loader_accepts_valid_dir_and_rejects_incomplete_or_tampered_dirs() {
      let missing = std::env::temp_dir().join(format!(
         "phencord-wasm-e2e-prebuilt-missing-{}",
         std::process::id()
      ));
      let _ = fs::remove_dir_all(&missing);
      assert!(load_prebuilt_pilots(&missing, &["callTimer"]).is_err());

      let empty = temp_dir("empty");
      assert!(
         load_prebuilt_pilots(&empty, &["callTimer"])
            .unwrap_err()
            .contains(PLUGINS_MANIFEST_FILENAME)
      );
      let _ = fs::remove_dir_all(&empty);

      let valid = temp_dir("valid");
      let component = [WASM_COMPONENT_MAGIC.as_slice(), b"test"].concat();
      write_valid_bundle(&valid, "callTimer", "call-timer.wasm", &component);
      let (loaded_dir, loaded) =
         load_prebuilt_pilots(&valid, &["callTimer"]).expect("valid prebuilt dir must pass");
      assert_eq!(loaded_dir, valid);
      assert_eq!(loaded.get("callTimer"), Some(&component));

      // Mismatched expected plugin id fails loudly.
      assert!(
         load_prebuilt_pilots(&valid, &["otherPlugin"])
            .unwrap_err()
            .contains("unexpected plugin id")
      );

      // Extra unlisted .wasm file fails loudly.
      fs::write(valid.join("extra.wasm"), &component).expect("write extra wasm");
      assert!(
         load_prebuilt_pilots(&valid, &["callTimer"])
            .unwrap_err()
            .contains("disk/manifest mismatch")
      );
      fs::remove_file(valid.join("extra.wasm")).expect("remove extra wasm");

      // Tampered bytes fail SHA-256 verification.
      let tampered = [WASM_COMPONENT_MAGIC.as_slice(), b"evil"].concat();
      fs::write(valid.join("call-timer.wasm"), &tampered).expect("overwrite wasm");
      assert!(
         load_prebuilt_pilots(&valid, &["callTimer"])
            .unwrap_err()
            .contains("sha256 mismatch")
      );

      // Invalid component magic fails loudly.
      write_valid_bundle(
         &valid,
         "callTimer",
         "call-timer.wasm",
         b"\x00asm\x01\x00\x00\x00",
      );
      assert!(
         load_prebuilt_pilots(&valid, &["callTimer"])
            .unwrap_err()
            .contains("WebAssembly Component magic")
      );

      let _ = fs::remove_dir_all(&valid);
   }
}
