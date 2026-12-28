#[cfg(unix)] use std::path::Path;
use std::{
   env,
   fs,
   path::PathBuf,
   sync::atomic::{
      AtomicU64,
      Ordering,
   },
};

use phencord_common::PhencordPaths;
use phencord_sigscan::{
   Arch,
   BinaryFormat,
   BinaryImage,
   ScanReport,
   locate_all,
   patcher,
};
use phencord_updater::{
   BUILD_STAMP,
   BuiltinPluginsCheck,
   CURRENT_VERSION,
   ReleaseInfo,
   UpdateChannel,
   github::expected_release_asset_pattern,
};

use super::{
   InstalledBuild,
   ops::{
      cleanup_managed_dirs,
      fits,
      prewarm_signatures,
      uninstall_with,
   },
   payload::materialize_payload_file,
   target::{
      collect_snapshot,
      collect_snapshot_in,
      compare_build,
      plugin_trouble,
      validate_phoenix_target,
   },
   update::{
      can_self_update_release,
      open_external_url,
      resolve_contained_cache_asset,
      validate_external_url,
      write_exclusive_temp,
   },
   wasm_payload::{
      resolve_wasm_bundle_in_dirs,
      sibling_search_dirs,
   },
};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
   let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
   let dir = env::temp_dir().join(format!(
      "phencord-installer-test-{label}-{}-{seq}",
      std::process::id()
   ));
   let _ = fs::remove_dir_all(&dir);
   fs::create_dir_all(&dir).unwrap();
   dir
}

#[test]
fn open_external_url_rejects_dangerous_schemes_and_metacharacters() {
   assert!(validate_external_url("https://github.com/phencord/phencord").is_ok());
   assert!(
      validate_external_url("https://github.com/phencord/phencord/releases/tag/v0.1.0").is_ok()
   );
   assert!(validate_external_url("https://discord.com:443/app").is_ok());

   let rejected = [
      "",
      "http://example.com",
      "http://127.0.0.1:37912",
      "file:///etc/passwd",
      "javascript:alert(1)",
      "data:text/html,<script>alert(1)</script>",
      "-a/Applications/Calculator.app",
      "--help",
      "https://example.com/a&calc.exe",
      "https://example.com/a|calc.exe",
      "https://example.com/a^calc.exe",
      "https://example.com/%COMSPEC%",
      "https://example.com/\"evil\"",
      "https://example.com/'evil'",
      "https://example.com/`whoami`",
      "https://example.com/a b",
      "https://example.com/a\nb",
      "https://example.com/a\r\nb",
      "https://example.com/a\0b",
      "https://user@example.com/",
      "https://example.com/a;rm",
      "https://example.com/a>out",
      "https://example.com/$HOME",
   ];

   for bad in rejected {
      assert!(
         open_external_url(bad).is_err(),
         "expected open_external_url({bad:?}) to be rejected"
      );
   }
}

#[test]
fn validate_phoenix_target_rejects_arbitrary_binaries() {
   let root = temp_dir("validate-target");

   // Arbitrary shell script / binary must be rejected.
   let arbitrary = root.join("evil.sh");
   fs::write(&arbitrary, "#!/bin/sh\necho pwn\n").unwrap();
   assert!(validate_phoenix_target(&arbitrary).is_err());

   #[cfg(unix)]
   {
      assert!(validate_phoenix_target(Path::new("/bin/sh")).is_err());
   }

   // Fake bundle containing a shell script instead of native binary must be
   // rejected.
   #[cfg(target_os = "macos")]
   {
      let fake_app = root.join("Discord Development.app");
      let macos = fake_app.join("Contents/MacOS");
      fs::create_dir_all(&macos).unwrap();
      fs::write(fake_app.join("Contents/Info.plist"), "<plist/>").unwrap();
      fs::write(macos.join("Discord Development"), "#!/bin/sh\necho pwn\n").unwrap();
      assert!(validate_phoenix_target(&fake_app).is_err());

      // Symlink inside bundle pointing to /bin/sh must be rejected.
      fs::remove_file(macos.join("Discord Development")).unwrap();
      std::os::unix::fs::symlink("/bin/sh", macos.join("Discord Development")).unwrap();
      assert!(validate_phoenix_target(&fake_app).is_err());

      // Valid synthetic Mach-O 64 bundle passes validation.
      fs::remove_file(macos.join("Discord Development")).unwrap();
      let mut macho = vec![0u8; 64];
      macho[0..4].copy_from_slice(&0xFEED_FACFu32.to_le_bytes());
      fs::write(macos.join("Discord Development"), &macho).unwrap();
      let valid = validate_phoenix_target(&fake_app).unwrap();
      assert_eq!(valid.macos_bundle, fs::canonicalize(&fake_app).unwrap());

      // Non-Discord .app bundle with Mach-O binary must still be rejected.
      let calc_app = root.join("Calculator.app");
      let calc_macos = calc_app.join("Contents/MacOS");
      fs::create_dir_all(&calc_macos).unwrap();
      fs::write(calc_app.join("Contents/Info.plist"), "<plist/>").unwrap();
      fs::write(calc_macos.join("Discord"), &macho).unwrap();
      assert!(validate_phoenix_target(&calc_app).is_err());
   }

   #[cfg(all(unix, not(target_os = "macos")))]
   {
      let linux_app = root.join("discord-phoenix-101686");
      let bin_dir = linux_app.join("bin");
      fs::create_dir_all(&bin_dir).unwrap();
      let elf = bin_dir.join("discord-phoenix");
      let wrapper = linux_app.join("DiscordDevelopment");
      fs::write(&elf, b"\x7fELF\x02\x01\x01\x00").unwrap();
      fs::write(
         &wrapper,
         "#!/bin/sh\nexec \"$(dirname \"$0\")/bin/discord-phoenix\" \"$@\"\n",
      )
      .unwrap();
      let canon_elf = fs::canonicalize(&elf).unwrap();
      assert_eq!(
         validate_phoenix_target(&linux_app).unwrap().canon_exe,
         canon_elf
      );
      assert_eq!(
         validate_phoenix_target(&wrapper).unwrap().canon_exe,
         canon_elf
      );
      assert_eq!(validate_phoenix_target(&elf).unwrap().canon_exe, canon_elf);

      // Symlinked `bin/discord-phoenix` escaping the install root must be
      // rejected.
      let outside = root.join("outside-elf");
      fs::write(&outside, b"\x7fELF\x02\x01\x01\x00").unwrap();
      fs::remove_file(&elf).unwrap();
      std::os::unix::fs::symlink(&outside, &elf).unwrap();
      assert!(validate_phoenix_target(&linux_app).is_err());
      assert!(validate_phoenix_target(&wrapper).is_err());
   }

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn materialize_payload_file_is_atomic_idempotent_and_self_healing() {
   let root = temp_dir("payload");
   let bin_dir = root.join("bin");

   let v1 = b"phencord-test-payload-v1";
   let path = materialize_payload_file(&bin_dir, "phencord-test.bin", v1).unwrap();
   assert_eq!(fs::read(&path).unwrap(), v1);

   // Second call with identical payload succeeds and preserves content.
   let path2 = materialize_payload_file(&bin_dir, "phencord-test.bin", v1).unwrap();
   assert_eq!(path2, path);
   assert_eq!(fs::read(&path2).unwrap(), v1);

   // Updated payload atomically replaces the old file.
   let v2 = b"phencord-test-payload-v2-updated";
   let path3 = materialize_payload_file(&bin_dir, "phencord-test.bin", v2).unwrap();
   assert_eq!(fs::read(&path3).unwrap(), v2);

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn self_update_gate_blocks_archives_and_contained_cache_rejects_traversal_and_symlinks() {
   let pat = expected_release_asset_pattern();
   let standalone = {
      #[cfg(target_os = "macos")]
      {
         format!("PhencordInstaller-{pat}.dmg")
      }
      #[cfg(target_os = "windows")]
      {
         format!("PhencordInstaller-{pat}.exe")
      }
      #[cfg(all(unix, not(target_os = "macos")))]
      {
         format!("PhencordInstaller-{pat}")
      }
   };
   let archive = {
      #[cfg(target_os = "windows")]
      {
         format!("phencord-{pat}.zip")
      }
      #[cfg(not(target_os = "windows"))]
      {
         format!("phencord-{pat}.tar.gz")
      }
   };

   let mk_rel = |name: Option<String>| {
      ReleaseInfo {
         version:                   "1.0.2".to_owned(),
         tag_name:                  "v1.0.2".to_owned(),
         html_url:                  "https://github.com/phencord/phencord/releases/tag/v1.0.2"
            .to_owned(),
         body:                      String::new(),
         prerelease:                false,
         channel:                   UpdateChannel::Beta,
         commit:                    None,
         published_at:              None,
         platform_asset_name:       name,
         platform_asset_url:        Some(
            "https://github.com/phencord/phencord/releases/download/v1.0.2/asset".to_owned(),
         ),
         archive_asset_name:        None,
         archive_asset_url:         None,
         checksums_url:             Some(
            "https://github.com/phencord/phencord/releases/download/v1.0.2/checksums.sha256"
               .to_owned(),
         ),
         supported_phoenix_version: None,
      }
   };

   assert!(can_self_update_release(&mk_rel(Some(standalone.clone()))));
   assert!(!can_self_update_release(&mk_rel(Some(archive))));
   assert!(!can_self_update_release(&mk_rel(Some(format!(
      "../{standalone}"
   )))));
   assert!(!can_self_update_release(&mk_rel(None)));

   let root = temp_dir("self-update-cache");
   let paths = PhencordPaths::from_root(root.join("home"));
   paths.ensure_dirs().unwrap();

   let resolved = resolve_contained_cache_asset(&paths, &standalone).unwrap();
   assert_eq!(
      resolved.parent().unwrap(),
      fs::canonicalize(&paths.cache_dir).unwrap()
   );
   for bad in [
      "../escape.dmg",
      "/tmp/escape.dmg",
      "sub/file.dmg",
      "-flag.dmg",
      "..",
   ] {
      assert!(resolve_contained_cache_asset(&paths, bad).is_err());
   }

   #[cfg(unix)]
   {
      let outside = root.join("outside.txt");
      fs::write(&outside, "secret").unwrap();
      let sym_name = "symlinked.dmg";
      std::os::unix::fs::symlink(&outside, paths.cache_dir.join(sym_name)).unwrap();
      assert!(resolve_contained_cache_asset(&paths, sym_name).is_err());

      let intra_target = paths.root.join("config.json");
      fs::write(&intra_target, "{}").unwrap();
      let intra_sym = "intra-symlink.dmg";
      std::os::unix::fs::symlink(&intra_target, paths.cache_dir.join(intra_sym)).unwrap();
      assert!(resolve_contained_cache_asset(&paths, intra_sym).is_err());
   }

   let tmp =
      write_exclusive_temp(&paths.cache_dir, "phencord-test", ".tmp", b"hello", false).unwrap();
   assert_eq!(fs::read(&tmp).unwrap(), b"hello");
   let tmp2 =
      write_exclusive_temp(&paths.cache_dir, "phencord-test", ".tmp", b"world", false).unwrap();
   assert_ne!(tmp, tmp2);

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn find_all_installs_deduplicates_by_canonical_executable() {
   let root = temp_dir("dedup-canon-exe");
   let mut found = Vec::new();
   let mut seen = std::collections::HashSet::new();

   #[cfg(all(unix, not(target_os = "macos")))]
   {
      let bin_dir = root.join("bin");
      fs::create_dir_all(&bin_dir).unwrap();
      let elf = bin_dir.join("discord-phoenix");
      let wrapper = root.join("DiscordDevelopment");
      fs::write(&elf, b"\x7fELF\x02\x01\x01\x00").unwrap();
      fs::write(
         &wrapper,
         "#!/bin/sh\nexec \"$(dirname \"$0\")/bin/discord-phoenix\" \"$@\"\n",
      )
      .unwrap();
      super::target::push_install_if_unique(&mut found, &mut seen, "Discord Development", elf);
      super::target::push_install_if_unique(&mut found, &mut seen, "Discord Development", wrapper);
      super::target::push_install_if_unique(
         &mut found,
         &mut seen,
         "Discord Development",
         root.clone(),
      );
      assert_eq!(found.len(), 1);
   }

   #[cfg(target_os = "macos")]
   {
      let app = root.join("Discord Development.app");
      let exe = app.join("Contents/MacOS/Discord Development");
      fs::create_dir_all(exe.parent().unwrap()).unwrap();
      fs::write(app.join("Contents/Info.plist"), b"<plist/>").unwrap();
      // Minimal Mach-O 64-bit little-endian magic header (`MH_MAGIC_64`).
      fs::write(&exe, 0xFEED_FACFu32.to_le_bytes()).unwrap();
      super::target::push_install_if_unique(&mut found, &mut seen, "Discord Development", app);
      super::target::push_install_if_unique(&mut found, &mut seen, "Discord Development", exe);
      assert_eq!(found.len(), 1);
   }

   #[cfg(target_os = "windows")]
   {
      let exe = root.join("DiscordDevelopment.exe");
      fs::write(&exe, b"MZ\x90\x00").unwrap();
      super::target::push_install_if_unique(
         &mut found,
         &mut seen,
         "Discord Development",
         root.clone(),
      );
      super::target::push_install_if_unique(&mut found, &mut seen, "Discord Development", exe);
      assert_eq!(found.len(), 1);
   }

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn wasm_bundle_prefers_embedded_over_untrusted_siblings_and_rejects_symlink() {
   let root = temp_dir("wasm-precedence");
   let exe_dir = root.join("MacOS");
   let resources_dir = root.join("Resources");
   fs::create_dir_all(&exe_dir).unwrap();
   fs::create_dir_all(&resources_dir).unwrap();

   let dirs = vec![exe_dir.clone(), resources_dir.clone()];
   let embedded_bundle = b"\x1f\x8b-embedded";
   let embedded_manifest = b"{\"embedded\":true}";
   let embedded_sha = "a".repeat(64);
   let fb = Some((
      embedded_bundle.as_slice(),
      embedded_manifest.as_slice(),
      embedded_sha.as_str(),
   ));

   // Seed untrusted sibling bundles in both exe_dir and resources_dir.
   let res_bundle = b"\x1f\x8b-resources";
   let res_manifest = b"{\"resources\":true}";
   fs::write(
      resources_dir.join("phencord-plugins-wasm.tar.gz"),
      res_bundle,
   )
   .unwrap();
   fs::write(resources_dir.join("plugins-manifest.json"), res_manifest).unwrap();
   let exe_bundle = b"\x1f\x8b-exedir";
   fs::write(exe_dir.join("phencord-plugins-wasm.tar.gz"), exe_bundle).unwrap();

   // Embedded SHA-256-verified payload MUST strictly override untrusted
   // siblings.
   let from_embed = resolve_wasm_bundle_in_dirs(&dirs, fb).unwrap().unwrap();
   assert_eq!(from_embed.bundle.as_ref(), embedded_bundle);
   assert_eq!(
      from_embed.manifest.as_deref(),
      Some(embedded_manifest.as_slice())
   );
   assert_eq!(from_embed.expected_sha256, Some(embedded_sha.as_str()));

   // Without embedded payload, exe_dir takes priority over Resources.
   let from_exe = resolve_wasm_bundle_in_dirs(&dirs, None).unwrap().unwrap();
   assert_eq!(from_exe.bundle.as_ref(), exe_bundle);
   assert_eq!(from_exe.manifest, None);
   assert_eq!(from_exe.expected_sha256, None);

   // Removing exe_dir bundle falls back to Resources sibling.
   fs::remove_file(exe_dir.join("phencord-plugins-wasm.tar.gz")).unwrap();
   let from_res = resolve_wasm_bundle_in_dirs(&dirs, None).unwrap().unwrap();
   assert_eq!(from_res.bundle.as_ref(), res_bundle);
   assert_eq!(from_res.manifest.as_deref(), Some(res_manifest.as_slice()));
   assert_eq!(from_res.expected_sha256, None);

   // Rejects symlinked sibling bundle when not embedded, while embedded still
   // succeeds without touching the untrusted symlink.
   #[cfg(unix)]
   {
      let outside = root.join("outside.tar.gz");
      fs::write(&outside, b"\x1f\x8b-outside").unwrap();
      std::os::unix::fs::symlink(&outside, exe_dir.join("phencord-plugins-wasm.tar.gz")).unwrap();
      assert!(resolve_wasm_bundle_in_dirs(&dirs, None).is_err());
      let still_embed = resolve_wasm_bundle_in_dirs(&dirs, fb).unwrap().unwrap();
      assert_eq!(still_embed.bundle.as_ref(), embedded_bundle);
   }

   // `../Resources` is only searched for `.app/Contents/MacOS/` bundles on
   // macOS.
   let app_exe = std::path::Path::new(
      "/Applications/Phencord Installer.app/Contents/MacOS/phencord-installer",
   );
   let app_dirs = sibling_search_dirs(app_exe);
   #[cfg(target_os = "macos")]
   assert!(app_dirs.iter().any(|d| d.ends_with("MacOS/../Resources")));
   #[cfg(not(target_os = "macos"))]
   assert!(
      !app_dirs
         .iter()
         .any(|d| d.to_string_lossy().contains("Resources"))
   );

   for non_bundle in [
      std::path::Path::new("/Users/me/Downloads/phencord-installer"),
      std::path::Path::new("/Users/me/MacOS/phencord-installer"),
   ] {
      assert!(
         !sibling_search_dirs(non_bundle)
            .iter()
            .any(|d| d.to_string_lossy().contains("Resources")),
         "unexpected Resources probe for {}",
         non_bundle.display()
      );
   }

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn cleanup_managed_dirs_removes_builtin_preserves_user_data_and_blocks_symlink() {
   let root = temp_dir("cleanup-managed");
   let paths = PhencordPaths::from_root(root.join("home"));
   paths.ensure_dirs().unwrap();
   fs::create_dir_all(paths.builtin_plugins_dir()).unwrap();
   fs::write(paths.builtin_plugins_dir().join("builtin.wasm"), b"B").unwrap();
   fs::write(paths.plugins_dir.join("user.wasm"), b"U").unwrap();
   let pdata = paths.root.join("plugin-data");
   fs::create_dir_all(&pdata).unwrap();
   fs::write(pdata.join("user.json"), b"{\"ok\":true}").unwrap();
   fs::write(paths.shadow_dir.join("s"), b"S").unwrap();
   fs::write(paths.cache_dir.join("c"), b"C").unwrap();

   cleanup_managed_dirs(&paths).unwrap();
   assert!(!paths.builtin_plugins_dir().exists());
   assert!(!paths.shadow_dir.exists());
   assert!(!paths.cache_dir.exists());
   assert_eq!(fs::read(paths.plugins_dir.join("user.wasm")).unwrap(), b"U");
   assert_eq!(fs::read(pdata.join("user.json")).unwrap(), b"{\"ok\":true}");

   #[cfg(unix)]
   {
      let outside = root.join("outside");
      fs::create_dir_all(&outside).unwrap();
      fs::write(outside.join("keep.txt"), b"SAFE").unwrap();
      std::os::unix::fs::symlink(&outside, paths.builtin_plugins_dir()).unwrap();
      assert!(cleanup_managed_dirs(&paths).is_err());
      assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"SAFE");
   }

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn an_uninstall_takes_the_files_only_after_discord_is_clean() {
   let root = temp_dir("uninstall-order");
   let paths = PhencordPaths::from_root(root.join("home"));
   paths.ensure_dirs().unwrap();
   let plugin = paths.builtin_plugins_dir().join("builtin.wasm");
   let put_plugin = || {
      fs::create_dir_all(paths.builtin_plugins_dir()).unwrap();
      fs::write(&plugin, b"B").unwrap();
   };
   let clean = || Ok("Discord is clean.".to_owned());
   let clean_up = || cleanup_managed_dirs(&paths);

   // Discord cannot be changed, and Phencord in it goes on with its plugins.
   put_plugin();
   let failed = uninstall_with(|| Err(anyhow::anyhow!("locked")), || true, clean_up);
   assert_eq!(failed.unwrap_err().to_string(), "locked");
   assert!(plugin.exists() && paths.cache_dir.exists());

   // Another Discord goes on with the same plugins.
   let said = uninstall_with(clean, || false, clean_up);
   assert_eq!(said.unwrap(), "Discord is clean.");
   assert!(plugin.exists() && paths.cache_dir.exists());

   let said = uninstall_with(clean, || true, clean_up);
   assert_eq!(said.unwrap(), "Discord is clean.");
   assert!(!plugin.exists() && !paths.cache_dir.exists());

   // Something is in the way of the plugins. The rest goes all the same.
   fs::create_dir_all(&paths.cache_dir).unwrap();
   fs::write(paths.builtin_plugins_dir(), b"a file").unwrap();
   let said = uninstall_with(clean, || true, clean_up).unwrap();
   assert!(said.starts_with("Discord is clean. (some files"), "{said}");
   assert!(!paths.cache_dir.exists());
   fs::remove_file(paths.builtin_plugins_dir()).unwrap();
   fs::write(&paths.cache_dir, b"a file").unwrap();
   let said = uninstall_with(clean, || true, clean_up).unwrap();
   assert!(said.contains("failed to remove"), "{said}");

   let _ = fs::remove_dir_all(&root);
}

/// Smallest arm64 Mach-O the scanner parses, 64 bytes of code and no symbols.
fn tiny_macho() -> Vec<u8> {
   let mut buf = vec![0u8; 0x140];
   let mut put = |off: usize, bytes: &[u8]| buf[off..off + bytes.len()].copy_from_slice(bytes);
   for (off, v) in [
      (0, 0xFEED_FACFu32),
      (4, 0x0100_000C),
      (12, 2),
      (16, 1),   // one load command
      (20, 152), // of this size
      (32, 0x19),
      (36, 152),
      (92, 5),
      (96, 1),
      (104 + 48, 0x100),
      (104 + 64, 0x8000_0400),
   ] {
      put(off, &v.to_le_bytes());
   }
   put(40, b"__TEXT");
   put(104, b"__text");
   put(120, b"__TEXT");
   for (off, v) in [
      (56, 0x1_0000_0000u64),
      (64, 0x1000),
      (80, 0x140),
      (104 + 32, 0x1_0000_0100),
      (104 + 40, 0x40),
   ] {
      put(off, &v.to_le_bytes());
   }
   buf
}

#[test]
fn install_scans_once_and_leaves_the_report_for_the_first_start() {
   let root = temp_dir("prewarm");
   let paths = PhencordPaths::from_root(root.join("home"));
   let exe = root.join("Discord Development");
   let cached = || -> Vec<PathBuf> {
      fs::read_dir(&paths.cache_dir)
         .map(|dir| dir.map(|e| e.unwrap().path()).collect())
         .unwrap_or_default()
   };

   // Nothing to scan, nothing written, and no error for the install.
   assert!(!prewarm_signatures(&paths, &exe));
   fs::write(&exe, b"#!/bin/sh\n").unwrap();
   assert!(!prewarm_signatures(&paths, &exe));
   assert!(cached().is_empty());

   fs::write(&exe, tiny_macho()).unwrap();
   assert!(prewarm_signatures(&paths, &exe));
   let [report] = &cached()[..] else {
      panic!("one report expected, got {:?}", cached());
   };
   let name = report.file_name().unwrap().to_str().unwrap();
   assert!(name.starts_with("sigs-") && name.ends_with(".json"));

   // A report of this build is not scanned for again.
   let mut json = fs::read_to_string(report).unwrap();
   json.push('\n');
   fs::write(report, &json).unwrap();
   assert!(prewarm_signatures(&paths, &exe));
   assert_eq!(fs::read_to_string(report).unwrap(), json);
   // A damaged one is.
   fs::write(report, b"{").unwrap();
   assert!(prewarm_signatures(&paths, &exe));
   assert_eq!(fs::read_to_string(report).unwrap(), json.trim_end());

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn an_installer_offers_its_own_build_but_never_goes_back() {
   let state = |stamp: Option<&str>| compare_build(BUILD_STAMP, stamp).0;
   assert_eq!(
      compare_build(BUILD_STAMP, Some(BUILD_STAMP)),
      (InstalledBuild::Current, Some(CURRENT_VERSION.to_owned()))
   );
   // Libraries before v0.3.6 do not say what they are.
   assert_eq!(
      compare_build(BUILD_STAMP, None),
      (InstalledBuild::Older, None)
   );
   assert_eq!(
      state(Some("phencord-build[0.0.1 beta 0123abc]")),
      InstalledBuild::Older
   );
   assert_eq!(
      state(Some("phencord-build[999.0.0 beta 0123abc]")),
      InstalledBuild::Newer
   );
   let other_commit = format!("phencord-build[{CURRENT_VERSION} nightly 0000000]");
   assert_eq!(state(Some(&other_commit)), InstalledBuild::Older);
}

#[test]
fn a_nightly_build_is_between_two_releases_and_after_yesterday() {
   // From the oldest to the newest.
   let builds = [
      "phencord-build[0.3.6 beta 1111111]",
      "phencord-build[0.3.7-nightly.20261223.9 nightly 2222222]",
      "phencord-build[0.3.7-nightly.20261224.10 nightly 3333333]",
      "phencord-build[0.3.7-nightly.20261224.11 nightly 4444444]",
      "phencord-build[0.3.7 beta 5555555]",
      "phencord-build[0.3.8-nightly.20261225.12 nightly 6666666]",
   ];
   for (own_age, own) in builds.iter().enumerate() {
      for (there_age, there) in builds.iter().enumerate() {
         let expected = match there_age.cmp(&own_age) {
            std::cmp::Ordering::Less => InstalledBuild::Older,
            std::cmp::Ordering::Equal => InstalledBuild::Current,
            std::cmp::Ordering::Greater => InstalledBuild::Newer,
         };
         let (state, _) = compare_build(own, Some(there));
         assert_eq!(state, expected, "{own} finds {there}");
      }
   }
}

/// A Discord Phoenix without Phencord, as this system has it.
fn plain_phoenix(root: &std::path::Path) -> PathBuf {
   #[cfg(target_os = "macos")]
   {
      let app = root.join("Discord Development.app");
      let exe = app.join("Contents/MacOS/Discord Development");
      fs::create_dir_all(exe.parent().unwrap()).unwrap();
      fs::write(app.join("Contents/Info.plist"), b"<plist/>").unwrap();
      fs::write(&exe, 0xFEED_FACFu32.to_le_bytes()).unwrap();
      app
   }
   #[cfg(target_os = "windows")]
   {
      let exe = root.join("DiscordDevelopment.exe");
      fs::write(&exe, b"MZ\x90\x00").unwrap();
      exe
   }
   #[cfg(all(unix, not(target_os = "macos")))]
   {
      let exe = root.join("bin/discord-phoenix");
      fs::create_dir_all(exe.parent().unwrap()).unwrap();
      fs::write(&exe, b"\x7fELF\x02\x01\x01\x00").unwrap();
      exe
   }
}

#[test]
fn a_discord_named_by_the_user_is_on_the_list_and_chosen() {
   let root = temp_dir("chosen");
   let app = plain_phoenix(&root);

   let snap = collect_snapshot(Some(&app)).unwrap();
   let path = app.display().to_string();
   assert_eq!(snap.chosen.as_deref(), Some(path.as_str()));
   let install = snap.installs.iter().find(|i| i.path == path).unwrap();
   assert_eq!(install.label, "Chosen by you");
   assert_eq!(
      (install.phencord, install.phencord_version.as_deref()),
      (InstalledBuild::None, None)
   );
   assert!(!install.is_usual);

   // Without a word from the page it is one of the usual places, if any, and a
   // wrong path is an error.
   let before = snap.number;
   let snap = collect_snapshot(None).unwrap();
   assert!(snap.number > before);
   assert!(snap.installs.iter().all(|i| i.path != path));
   assert_eq!(snap.chosen.is_some(), !snap.installs.is_empty());
   assert!(collect_snapshot(Some(&root.join("nothing"))).is_err());

   let _ = fs::remove_dir_all(&root);
}

/// Scripts make the settings before Phencord is in Discord for the first time.
#[test]
fn phencord_was_here_when_it_has_run_in_discord() {
   let root = temp_dir("was-here");
   let paths = PhencordPaths::from_root(root.join("home"));
   let was_here = || collect_snapshot_in(&paths, None).unwrap().was_here;
   assert!(!was_here());
   paths.ensure_dirs().unwrap();
   fs::write(&paths.config_file, "{}").unwrap();
   assert!(!was_here());
   fs::write(&paths.log_file, "").unwrap();
   assert!(was_here());
   let _ = fs::remove_dir_all(&root);
}

#[test]
fn the_usual_discord_is_refused_until_it_has_phencord_from_before() {
   let root = temp_dir("usual");
   let app = plain_phoenix(&root);
   let exe = validate_phoenix_target(&app).unwrap().canon_exe;
   let resources = if cfg!(target_os = "macos") {
      "../Resources"
   } else {
      "resources"
   };
   let resources = exe.with_file_name(resources);
   fs::create_dir_all(&resources).unwrap();
   assert!(validate_phoenix_target(&app).is_ok());

   fs::write(resources.join("app.asar"), b"").unwrap();
   // Without a library to put in, so nothing is changed or signed here.
   let patch = || patcher::patch_install(&app, &root.join("no library"));
   for refused in [validate_phoenix_target(&app).map(drop), patch().map(drop)] {
      let said = refused.unwrap_err().to_string();
      assert!(said.starts_with("This is the usual Discord."), "{said}");
   }

   #[cfg(target_os = "macos")]
   {
      let mut program = tiny_macho();
      patcher::macho_inject_load_dylib(&mut program, patcher::MACOS_DYLIB_LOAD_PATH).unwrap();
      fs::write(&exe, program).unwrap();
      fs::write(exe.with_file_name("libphencord.dylib"), b"").unwrap();
      assert!(patcher::is_patched(&app));
      let snap = collect_snapshot(Some(&app)).unwrap();
      let mut installs = snap.installs.iter();
      let removable = installs.find(|i| Some(&i.path) == snap.chosen.as_ref());
      let removable = removable.unwrap();
      assert!(removable.is_usual && removable.phencord == InstalledBuild::Older);
      let said = patch().unwrap_err().to_string();
      assert!(said.starts_with("This is the usual Discord."), "{said}");
   }
   let _ = fs::remove_dir_all(&root);
}

#[test]
fn discord_for_arm_has_no_pages_to_look_for_except_on_a_mac() {
   let bytes = tiny_macho();
   let mut report = locate_all(&BinaryImage::from_bytes(&bytes).unwrap());
   assert!(!fits(&report));
   report.access_gate = Ok(Default::default());
   let fits_as = |format, arch| {
      fits(&ScanReport {
         format,
         arch,
         ..report.clone()
      })
   };
   assert!(fits_as(BinaryFormat::Pe, Arch::Arm64));
   assert!(fits_as(BinaryFormat::Elf, Arch::Arm64));
   assert!(!fits_as(BinaryFormat::MachO, Arch::Arm64));
   assert!(!fits_as(BinaryFormat::Pe, Arch::X64));

   report.settings = Ok(Default::default());
   assert!(!fits(&report));
   report.gpui = Ok(Default::default());
   assert!(fits(&report));
}

#[test]
fn damaged_plugins_are_told_in_numbers() {
   let tell = |bad, all| plugin_trouble(Some(BuiltinPluginsCheck { all, bad }));
   assert_eq!(tell(0, 140), None);
   assert_eq!(
      tell(3, 140).unwrap(),
      "3 of 140 plugin files are missing or damaged."
   );
   // Nothing left, or not even the list of them.
   assert_eq!(tell(140, 140).unwrap(), "The plugin files are missing.");
   assert_eq!(plugin_trouble(None), tell(140, 140));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_discovery_prefers_discord_phoenix_over_development_and_ignores_regular() {
   let root = temp_dir("macos-discover-order");
   let apps = root.join("Applications");
   let make_bundle = |name: &str, exe_name: &str, with_asar: bool| -> PathBuf {
      let app = apps.join(name);
      let exe = app.join("Contents/MacOS").join(exe_name);
      fs::create_dir_all(exe.parent().unwrap()).unwrap();
      fs::write(app.join("Contents/Info.plist"), b"<plist/>").unwrap();
      fs::write(&exe, 0xFEED_FACFu32.to_le_bytes()).unwrap();
      if with_asar {
         let res = app.join("Contents/Resources");
         fs::create_dir_all(&res).unwrap();
         fs::write(res.join("app.asar"), b"").unwrap();
      }
      app
   };

   let _regular = make_bundle("Discord.app", "Discord", true);
   let dev = make_bundle("Discord Development.app", "Discord Development", false);
   let phoenix = make_bundle("Discord Phoenix.app", "Discord", false);

   let found = super::target::find_macos_phoenix_installs_in(None, &[apps], None);
   assert_eq!(found.len(), 2);
   assert_eq!(found[0].label, "Discord Phoenix");
   assert_eq!(found[0].path, phoenix.display().to_string());
   assert_eq!(found[1].label, "Discord Development");
   assert_eq!(found[1].path, dev.display().to_string());

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_build_of_another_channel_is_called_by_its_name() {
   let root = temp_dir("old-build");
   let exe = root.join("Discord.exe");
   let old_build = || super::target::old_build(&exe);
   assert_eq!(old_build(), None, "nothing says that it is old");
   for (channel, told) in [
      ("stable", None),
      ("development", Some("Development")),
      ("ptb", Some("PTB")),
   ] {
      let packaging = format!(r#"{{"channel": "{channel}"}}"#);
      fs::write(root.join("discord-packaging.json"), packaging).unwrap();
      assert_eq!(old_build().as_deref(), told);
   }
   let _ = fs::remove_dir_all(&root);
}

#[cfg(target_os = "macos")]
#[test]
fn remove_replaced_dev_bundles_removes_only_patched_dev_copy() {
   let root = temp_dir("remove-replaced-dev");
   let apps = root.join("Applications");
   let user_apps = root.join("UserApplications");
   let settings_dir = root.join("Phencord");
   fs::create_dir_all(&settings_dir).unwrap();
   fs::write(settings_dir.join("config.json"), b"{\"keep\":true}").unwrap();

   let make_app = |dir: &Path, name: &str, exe_name: &str, patched: bool| -> PathBuf {
      let app = dir.join(name);
      let exe = app.join("Contents/MacOS").join(exe_name);
      fs::create_dir_all(exe.parent().unwrap()).unwrap();
      fs::write(app.join("Contents/Info.plist"), b"<plist/>").unwrap();
      let mut program = tiny_macho();
      if patched {
         patcher::macho_inject_load_dylib(&mut program, patcher::MACOS_DYLIB_LOAD_PATH).unwrap();
         fs::write(exe.with_file_name("libphencord.dylib"), b"dylib").unwrap();
      }
      fs::write(&exe, program).unwrap();
      app
   };

   let phoenix = make_app(&apps, "Discord Phoenix.app", "Discord", false);
   let regular = make_app(&apps, "Discord.app", "Discord", false);
   let patched_dev = make_app(
      &apps,
      "Discord Development.app",
      "Discord Development",
      true,
   );
   let stock_dev = make_app(
      &user_apps,
      "Discord Development.app",
      "Discord Development",
      false,
   );

   // Before v0.3.6 Phencord went into the regular Discord Development too.
   let more_apps = root.join("MoreApplications");
   let regular_dev = make_app(
      &more_apps,
      "Discord Development.app",
      "Discord Development",
      true,
   );
   fs::create_dir_all(regular_dev.join("Contents/Resources/app.asar")).unwrap();

   let dirs = [apps, user_apps, more_apps];
   let removed = super::ops::remove_replaced_dev_bundles(&phoenix, &dirs);
   assert_eq!(removed, vec![patched_dev.clone()]);
   assert!(regular_dev.exists(), "it is the regular Discord");
   assert!(!patched_dev.exists(), "old patched dev bundle must be gone");
   assert!(phoenix.exists(), "new Discord Phoenix.app must stay");
   assert!(regular.exists(), "regular Discord.app must stay");
   assert!(
      stock_dev.exists(),
      "unpatched Discord Development.app must not be deleted"
   );
   assert_eq!(
      fs::read(settings_dir.join("config.json")).unwrap(),
      b"{\"keep\":true}"
   );

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn hand_picked_regular_discord_phoenix_gives_plain_error_unless_already_patched() {
   let root = temp_dir("hand-picked-regular");

   #[cfg(target_os = "macos")]
   {
      let app = root.join("Library/Application Support/discord/phoenix-2.0.102170/Discord.app");
      let exe = app.join("Contents/MacOS/Discord");
      fs::create_dir_all(exe.parent().unwrap()).unwrap();
      fs::write(app.join("Contents/Info.plist"), b"<plist/>").unwrap();
      let mut program = tiny_macho();
      fs::write(&exe, &program).unwrap();

      let err = collect_snapshot(Some(&app)).unwrap_err().to_string();
      assert!(
         err.contains("regular Discord") && err.contains("own copy"),
         "{err}"
      );

      // If it was already patched before, it stays selectable for uninstall
      // only.
      patcher::macho_inject_load_dylib(&mut program, patcher::MACOS_DYLIB_LOAD_PATH).unwrap();
      fs::write(&exe, program).unwrap();
      fs::write(exe.with_file_name("libphencord.dylib"), b"").unwrap();
      let snap = collect_snapshot(Some(&app)).unwrap();
      let chosen = snap
         .installs
         .iter()
         .find(|i| Some(&i.path) == snap.chosen.as_ref())
         .unwrap();
      assert!(chosen.is_usual);
   }

   #[cfg(target_os = "windows")]
   {
      let reg = root.join("Discord");
      let starter = reg.join("Discord.exe");
      let phx = reg.join("phoenix-2.0.102170/Discord.exe");
      fs::create_dir_all(phx.parent().unwrap()).unwrap();
      fs::write(&starter, b"MZ\x90\x00").unwrap();
      fs::write(reg.join("Update.exe"), b"MZ\x90\x00").unwrap();
      fs::write(&phx, b"MZ\x90\x00").unwrap();
      for target in [&starter, &phx] {
         let err = collect_snapshot(Some(target)).unwrap_err().to_string();
         assert!(
            err.contains("regular Discord") && err.contains("own copy"),
            "{err}"
         );
      }

      // Standalone Stable Discord.exe without Update.exe passes validation.
      let ours = root.join("Phencord/phoenix/Discord.exe");
      fs::create_dir_all(ours.parent().unwrap()).unwrap();
      fs::write(&ours, b"MZ\x90\x00").unwrap();
      assert!(validate_phoenix_target(&ours).is_ok());
   }

   #[cfg(all(unix, not(target_os = "macos")))]
   {
      let ours = root.join("phoenix");
      let elf = ours.join("bin/discord-phoenix");
      let wrapper = ours.join("Discord");
      fs::create_dir_all(elf.parent().unwrap()).unwrap();
      fs::write(&elf, b"\x7fELF\x02\x01\x01\x00").unwrap();
      fs::write(
         &wrapper,
         "#!/bin/sh\nexec \"$(dirname \"$0\")/bin/discord-phoenix\" \"$@\"\n",
      )
      .unwrap();
      assert_eq!(
         validate_phoenix_target(&wrapper).unwrap().canon_exe,
         fs::canonicalize(&elf).unwrap()
      );
   }

   let _ = fs::remove_dir_all(&root);
}
