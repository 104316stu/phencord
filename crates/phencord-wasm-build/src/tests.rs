//! Unit and end-to-end packaging smoke tests for `phencord-wasm-build`.

use std::{
   collections::hash_map::RandomState,
   fs,
   hash::{
      BuildHasher,
      Hasher,
   },
   path::{
      Path,
      PathBuf,
   },
   process::Command,
   thread,
};

use phencord_sdk::{
   ABI_VERSION,
   Grant,
   NumberRange,
   PluginManifest,
   SelectChoice,
   SelectSpec,
   SettingDef,
   SettingKind,
   StringSpec,
};
use wasm_encoder::{
   CustomSection,
   RawSection,
   Section,
};
use wasmtime::{
   Config,
   Engine,
   component::Component,
};

use crate::{
   MANIFEST_SECTION_NAME,
   build_all_pilots,
   build_crate_to_component,
   embed_manifest_section,
   extract_manifest,
   is_valid_artifact_name,
   is_valid_plugin_id,
   manifest_extract::build_manifest_engine,
   package::{
      parse_lib_name,
      parse_package_name,
      resolve_parent,
   },
   validate::{
      MAX_WASM_BYTES,
      count_top_level_custom_sections,
   },
   validate_artifact_name,
   validate_manifest,
   write_atomic,
};

const COMPONENT_HEADER: [u8; 8] = [0x00, b'a', b's', b'm', 0x0D, 0x00, 0x01, 0x00];
const CORE_MODULE_HEADER: [u8; 8] = [0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00];

fn sample_manifest() -> PluginManifest {
   PluginManifest {
      abi_version:      ABI_VERSION,
      id:               "samplePlugin".to_owned(),
      name:             "SamplePlugin".to_owned(),
      version:          "0.1.0".to_owned(),
      description:      "Test manifest".to_owned(),
      authors:          vec!["tester".to_owned()],
      tags:             vec!["Utility".to_owned()],
      default_enabled:  false,
      requires_restart: false,
      dependencies:     vec![],
      needs:            vec![Grant::Gateway],
      settings:         vec![],
   }
}

fn temp_test_dir(label: &str) -> PathBuf {
   let nonce = RandomState::new().build_hasher().finish();
   let dir = std::env::temp_dir().join(format!(
      "phencord-wasm-build-{label}-{}-{nonce:016x}",
      std::process::id()
   ));
   fs::create_dir_all(&dir).expect("create temp test dir");
   dir
}

fn append_custom_section(out: &mut Vec<u8>, name: &str, data: &[u8]) {
   CustomSection {
      name: std::borrow::Cow::Borrowed(name),
      data: std::borrow::Cow::Borrowed(data),
   }
   .append_to(out);
}

fn read_leb_u32(bytes: &[u8], pos: &mut usize) -> Option<u32> {
   let mut result = 0u32;
   let mut shift = 0u32;
   loop {
      let byte = *bytes.get(*pos)?;
      *pos += 1;
      result |= u32::from(byte & 0x7F) << shift;
      if (byte & 0x80) == 0 {
         return Some(result);
      }
      shift += 7;
      if shift >= 35 {
         return None;
      }
   }
}

fn find_custom_sections<'a>(bytes: &'a [u8], wanted_name: &str) -> Vec<&'a [u8]> {
   let mut found = Vec::new();
   if bytes.len() < 8 || &bytes[0..4] != b"\0asm" {
      return found;
   }
   let mut pos = 8;
   while pos < bytes.len() {
      let id = bytes[pos];
      pos += 1;
      let Some(len) = read_leb_u32(bytes, &mut pos) else {
         break;
      };
      let Some(end) = pos.checked_add(len as usize) else {
         break;
      };
      if end > bytes.len() {
         break;
      }
      if id == 0 {
         let mut sec_pos = pos;
         if let Some(name_len) = read_leb_u32(bytes, &mut sec_pos) {
            if let Some(name_end) = sec_pos.checked_add(name_len as usize) {
               if name_end <= end && &bytes[sec_pos..name_end] == wanted_name.as_bytes() {
                  found.push(&bytes[name_end..end]);
               }
            }
         }
      }
      pos = end;
   }
   found
}

#[test]
fn parses_package_name_only_from_package_table() {
   let sample = r#"
# comment
[workspace]

[dependencies]
name = "wrong"

[package] # inline comment
version = "0.1.0"
name = "faulty-plugin" # inline comment

[lib] # inline comment
name = "custom_lib_name"
"#;
   assert_eq!(parse_package_name(sample).as_deref(), Some("faulty-plugin"));
   assert_eq!(parse_lib_name(sample).as_deref(), Some("custom_lib_name"));
   assert_eq!(parse_package_name("[dependencies]\nname = \"x\""), None);
   assert_eq!(parse_package_name("[package]\nname = \"../../evil\""), None);
   assert_eq!(parse_lib_name("[lib]\nname = \"../evil\""), None);
}

#[test]
fn rejects_path_traversal_artifact_names_and_plugin_ids() {
   for good in ["faulty-plugin", "my_plugin", "my.plugin", "Plugin123"] {
      assert!(is_valid_artifact_name(good), "expected valid: {good}");
      assert!(validate_artifact_name(good, "slug").is_ok());
   }
   for bad in [
      "",
      ".",
      "..",
      "../escape",
      "../../escape",
      "a/b",
      "a\\b",
      ".hidden",
      "trailing.",
      "bad name",
      "a\0b",
   ] {
      assert!(!is_valid_artifact_name(bad), "expected invalid: {bad:?}");
      assert!(validate_artifact_name(bad, "slug").is_err());
   }

   assert!(is_valid_plugin_id("voice/callTimer"));
   for bad_id in ["", ".", "..", "a/./b", "a//b", "/lead", "trail/", "a/../b"] {
      assert!(
         !is_valid_plugin_id(bad_id),
         "expected invalid id: {bad_id:?}"
      );
   }
}

#[test]
fn build_all_pilots_rejects_traversal_slug() {
   let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
      .join("..")
      .join("..");
   let tmp = temp_test_dir("traversal-slug");
   let err = build_all_pilots(&workspace_root, &tmp, &tmp, Some("../../escape"))
      .expect_err("traversal slug must fail");
   let _ = fs::remove_dir_all(&tmp);
   assert!(
      err.to_string().contains("invalid plugin slug"),
      "got: {err}"
   );
}

#[test]
fn read_lib_name_rejects_traversal_in_cargo_toml() {
   let dir = temp_test_dir("bad-lib-name");
   let manifest_path = dir.join("Cargo.toml");
   fs::write(
      &manifest_path,
      "[package]\nname = \"ok-pkg\"\n[lib]\nname = \"../../escape\"\n",
   )
   .expect("write Cargo.toml");
   let err = build_crate_to_component(&manifest_path, "ok-pkg", &dir)
      .expect_err("traversal [lib] name must fail");
   let _ = fs::remove_dir_all(&dir);
   assert!(
      err.to_string().contains("invalid `[lib] name`"),
      "got: {err}"
   );
}

#[test]
fn rejects_non_component_and_duplicate_manifest_sections() {
   let manifest = sample_manifest();
   let json = serde_json::to_vec(&manifest).expect("serialize manifest");

   // Raw core module header must be rejected by both embed and extract.
   let err = embed_manifest_section(&CORE_MODULE_HEADER, &manifest)
      .expect_err("core module must be rejected by embed");
   assert!(
      err.to_string().contains("Encoding::Component"),
      "got: {err}"
   );
   let err =
      extract_manifest(&CORE_MODULE_HEADER).expect_err("core module must be rejected by extract");
   assert!(
      err.to_string().contains("Encoding::Component"),
      "got: {err}"
   );

   // Clean component accepts embedding once, then rejects embedding a second
   // time.
   let once = embed_manifest_section(&COMPONENT_HEADER, &manifest)
      .expect("single embed onto clean component header");
   assert_eq!(
      count_top_level_custom_sections(&once, MANIFEST_SECTION_NAME).expect("count"),
      1
   );
   let err =
      embed_manifest_section(&once, &manifest).expect_err("duplicate embed must be rejected");
   assert!(err.to_string().contains("already contains"), "got: {err}");

   // Duplicate top-level sections are rejected before Wasmtime instantiation.
   let mut dup = COMPONENT_HEADER.to_vec();
   append_custom_section(&mut dup, MANIFEST_SECTION_NAME, &json);
   append_custom_section(&mut dup, MANIFEST_SECTION_NAME, &json);
   let err = extract_manifest(&dup).expect_err("duplicate section must fail extract");
   assert!(err.to_string().contains("2 top-level"), "got: {err}");

   // Nested core-module section containing the manifest name must not count as
   // top-level.
   let mut inner_module = CORE_MODULE_HEADER.to_vec();
   append_custom_section(&mut inner_module, MANIFEST_SECTION_NAME, &json);
   let mut outer = COMPONENT_HEADER.to_vec();
   RawSection {
      id:   1, // component module section
      data: &inner_module,
   }
   .append_to(&mut outer);
   assert_eq!(
      count_top_level_custom_sections(&outer, MANIFEST_SECTION_NAME).expect("nested count"),
      0
   );

   // Oversized component binary must be rejected before allocating or
   // compiling.
   let oversized = vec![0u8; MAX_WASM_BYTES + 1];
   assert!(embed_manifest_section(&oversized, &manifest).is_err());
   assert!(extract_manifest(&oversized).is_err());

   // Truncated LEB128 section length must fail cleanly.
   let mut truncated = COMPONENT_HEADER.to_vec();
   truncated.extend_from_slice(&[0x00, 0x80]);
   assert!(count_top_level_custom_sections(&truncated, MANIFEST_SECTION_NAME).is_err());
}

#[test]
fn validates_manifest_bounds_and_duplicates() {
   let mut bad_abi = sample_manifest();
   bad_abi.abi_version = ABI_VERSION + 1;
   assert!(validate_manifest(&bad_abi).is_err());

   let mut dup_grant = sample_manifest();
   dup_grant.needs = vec![Grant::Gateway, Grant::Gateway];
   assert!(validate_manifest(&dup_grant).is_err());

   let mut dup_tag = sample_manifest();
   dup_tag.tags = vec!["Utility".to_owned(), "Utility".to_owned()];
   assert!(validate_manifest(&dup_tag).is_err());

   let mut self_dep = sample_manifest();
   self_dep.dependencies = vec![self_dep.id.clone()];
   assert!(validate_manifest(&self_dep).is_err());

   let mut bad_num = sample_manifest();
   bad_num.settings.push(SettingDef {
      key:              "vol".to_owned(),
      label:            "Volume".to_owned(),
      description:      String::new(),
      kind:             SettingKind::Number(NumberRange {
         default_val: 2.0,
         min:         0.0,
         max:         1.0,
         step:        0.1,
         unit:        String::new(),
      }),
      requires_restart: false,
   });
   assert!(validate_manifest(&bad_num).is_err());

   let mut bad_select = sample_manifest();
   bad_select.settings.push(SettingDef {
      key:              "mode".to_owned(),
      label:            "Mode".to_owned(),
      description:      String::new(),
      kind:             SettingKind::Select(SelectSpec {
         default_val: "missing".to_owned(),
         options:     vec![SelectChoice {
            label: "A".to_owned(),
            value: "a".to_owned(),
         }],
      }),
      requires_restart: false,
   });
   assert!(validate_manifest(&bad_select).is_err());

   let mut ok_str = sample_manifest();
   ok_str.settings.push(SettingDef {
      key:              "msg".to_owned(),
      label:            "Msg".to_owned(),
      description:      String::new(),
      kind:             SettingKind::String(StringSpec {
         default_val: "hi".to_owned(),
         placeholder: String::new(),
      }),
      requires_restart: false,
   });
   assert!(validate_manifest(&ok_str).is_ok());
}

#[test]
fn hardened_manifest_engine_initializes() {
   let _engine = build_manifest_engine().expect("hardened Pulley64 engine must initialize");
}

#[test]
fn write_atomic_handles_empty_parent_symlinks_and_concurrency() {
   assert_eq!(resolve_parent(Path::new("plugin.wasm")), Path::new("."));
   assert_eq!(
      resolve_parent(Path::new("nested/plugin.wasm")),
      Path::new("nested")
   );

   if std::env::var_os("PHENCORD_EMPTY_PARENT_CHILD").is_some() {
      write_atomic(Path::new("bare-output.wasm"), b"empty-parent-ok")
         .expect("write_atomic with bare filename must succeed");
      return;
   }

   let dir = temp_test_dir("write-atomic");

   // Exercise bare filename in an isolated subprocess cwd so parallel tests are
   // unaffected.
   let status = Command::new(std::env::current_exe().expect("test binary path"))
      .current_dir(&dir)
      .env("PHENCORD_EMPTY_PARENT_CHILD", "1")
      .arg("--exact")
      .arg("tests::write_atomic_handles_empty_parent_symlinks_and_concurrency")
      .status()
      .expect("spawn empty-parent child test");
   assert!(status.success(), "empty-parent child test failed: {status}");
   assert_eq!(
      fs::read(dir.join("bare-output.wasm")).expect("read bare output"),
      b"empty-parent-ok"
   );

   // Reject directory target.
   let subdir = dir.join("is-dir.wasm");
   fs::create_dir(&subdir).expect("create dir target");
   assert!(write_atomic(&subdir, b"nope").is_err());

   // Reject symlink target without modifying the symlink destination.
   #[cfg(unix)]
   {
      let victim = dir.join("victim.txt");
      let link = dir.join("link.wasm");
      fs::write(&victim, b"original").expect("write victim");
      std::os::unix::fs::symlink(&victim, &link).expect("create symlink");
      let err = write_atomic(&link, b"overwritten").expect_err("symlink target must be rejected");
      assert!(err.to_string().contains("symlink"), "got: {err}");
      assert_eq!(fs::read(&victim).expect("read victim"), b"original");
   }

   // Concurrent writes to the same target leave valid content and zero temp
   // leftovers.
   let target = dir.join("concurrent.wasm");
   let mut handles = Vec::new();
   for i in 0..8usize {
      let path = target.clone();
      handles.push(thread::spawn(move || {
         let payload = vec![b'a' + (i as u8); 1024];
         write_atomic(&path, &payload).expect("concurrent write_atomic");
      }));
   }
   for handle in handles {
      handle.join().expect("thread join");
   }
   let final_bytes = fs::read(&target).expect("read final concurrent output");
   assert_eq!(final_bytes.len(), 1024);
   assert!(final_bytes.iter().all(|&b| b == final_bytes[0]));
   let leftover_tmp = fs::read_dir(&dir)
      .expect("read dir")
      .filter_map(|e| e.ok())
      .any(|e| e.file_name().to_string_lossy().ends_with(".tmp"));
   assert!(!leftover_tmp, "temp files leaked after write_atomic");

   let _ = fs::remove_dir_all(&dir);
}

#[test]
fn build_all_pilots_rejects_unknown_slug() {
   let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
      .join("..")
      .join("..");
   let tmp = std::env::temp_dir().join("phencord-wasm-build-unknown-slug-test");
   let err = build_all_pilots(&workspace_root, &tmp, &tmp, Some("does-not-exist"))
      .expect_err("unknown plugin slug must fail");
   assert!(err.to_string().contains("does-not-exist"), "got: {err}");
}

#[test]
fn packages_faulty_plugin_component_with_embedded_manifest() {
   let fixture_manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
      .join("..")
      .join("phencord-wasm-host")
      .join("test-fixtures")
      .join("faulty-plugin")
      .join("Cargo.toml");
   let target_dir = std::env::temp_dir().join("phencord-wasm-build-fixture-target");

   let (component_bytes, manifest) =
      build_crate_to_component(&fixture_manifest, "faulty-plugin", &target_dir)
         .expect("faulty-plugin should compile and package cleanly");

   println!(
      "faulty-plugin.wasm size: {} bytes ({:.1} KiB)",
      component_bytes.len(),
      component_bytes.len() as f64 / 1024.0
   );

   assert_eq!(manifest.abi_version, ABI_VERSION);
   assert_eq!(manifest.id, "faultyPlugin");
   assert_eq!(manifest.name, "FaultyPlugin");
   assert!(!manifest.default_enabled);
   assert_eq!(manifest.needs, vec![
      Grant::Gateway,
      Grant::DynamicTheme,
      Grant::OutgoingMessage,
      Grant::EditMessage
   ]);
   assert_eq!(manifest.settings.len(), 1);
   assert_eq!(manifest.settings[0].key, "mode");
   assert!(matches!(
       &manifest.settings[0].kind,
       SettingKind::String(spec) if spec.default_val == "ok"
   ));

   // Verify component parses cleanly with Wasmtime Pulley64 and manifest()
   // round-trips.
   let mut cfg = Config::new();
   cfg.target("pulley64").expect("pulley64 target");
   cfg.wasm_component_model(true);
   cfg.signals_based_traps(false);
   cfg.memory_guard_size(0);
   let engine = Engine::new(&cfg).expect("engine init");
   Component::from_binary(&engine, &component_bytes).expect("valid wasm component binary");

   let extracted = extract_manifest(&component_bytes).expect("re-extract manifest");
   assert_eq!(extracted, manifest);

   // Verify embedded custom section exists exactly once and holds matching
   // JSON.
   let sections = find_custom_sections(&component_bytes, MANIFEST_SECTION_NAME);
   assert_eq!(sections.len(), 1, "expected exactly one manifest section");
   let embedded: PluginManifest =
      serde_json::from_slice(sections[0]).expect("valid embedded manifest JSON");
   assert_eq!(embedded, manifest);
   assert!(
      embed_manifest_section(&component_bytes, &manifest).is_err(),
      "re-embedding manifest section must fail"
   );
}
