//! Compile cache and discovery index: what they save, and what they must never
//! let through.

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   fs,
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Arc,
      Mutex,
   },
   time::{
      Duration,
      SystemTime,
   },
};

use phencord_common::private_file::FileStamp;
use phencord_sdk::types::{
   Grant,
   PluginManifest,
};
use serde_json::{
   Value,
   json,
};
use wasmtime::component::Component;

use super::{
   append_custom_section,
   push_leb_u32,
   sample_manifest,
   temp_dir,
};
use crate::{
   engine::{
      build_engine,
      build_pulley_engine_with_cache,
      open_compile_cache,
   },
   host::{
      ScanReport,
      WasmPluginHost,
   },
   manifest::{
      HostInitError,
      MANIFEST_SECTION_NAME,
   },
   mock_backend::MockHostBackend,
};

/// Component with one core function, so there is code to compile.
fn component_with_code(manifest: &PluginManifest) -> Vec<u8> {
   let core = [
      0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00, // core module header
      0x01, 0x04, 0x01, 0x60, 0x00, 0x00, // type section: () -> ()
      0x03, 0x02, 0x01, 0x00, // function section: 1 func of type 0
      0x0A, 0x04, 0x01, 0x02, 0x00, 0x0B, // code section: 1 empty body
   ];
   let mut wasm = vec![0x00, 0x61, 0x73, 0x6D, 0x0D, 0x00, 0x01, 0x00, 0x01];
   push_leb_u32(&mut wasm, core.len());
   wasm.extend_from_slice(&core);
   append_custom_section(
      &mut wasm,
      MANIFEST_SECTION_NAME,
      &serde_json::to_vec(manifest).unwrap(),
   );
   wasm
}

/// Files under `dir` holding compiled code, without the usage statistics.
fn compiled_files(dir: &Path) -> Vec<PathBuf> {
   let mut found = Vec::new();
   let mut queue = vec![dir.join("modules")];
   while let Some(next) = queue.pop() {
      for entry in fs::read_dir(next).into_iter().flatten() {
         let path = entry.unwrap().path();
         if path.is_dir() {
            queue.push(path);
         } else if path.extension().is_none() {
            found.push(path);
         }
      }
   }
   found
}

#[test]
fn compiled_component_is_loaded_from_the_cache_next_time() {
   let root = temp_dir("compile-cache");
   let dir = root.join("cache/wasmtime");
   let wasm = component_with_code(&sample_manifest("cached"));

   let cold = open_compile_cache(&dir).unwrap();
   let engine = build_engine(Some(cold.clone())).unwrap();
   Component::from_binary(&engine, &wasm).unwrap();
   assert_eq!((cold.cache_hits(), cold.cache_misses()), (0, 1));
   let files = compiled_files(&dir);
   assert_eq!(files.len(), 1);
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      let mode = fs::metadata(&dir).unwrap().permissions().mode();
      assert_eq!(mode & 0o777, 0o700);
   }

   // A new process has a new engine and the same directory.
   let warm = open_compile_cache(&dir).unwrap();
   let engine = build_engine(Some(warm.clone())).unwrap();
   Component::from_binary(&engine, &wasm).unwrap();
   assert_eq!((warm.cache_hits(), warm.cache_misses()), (1, 0));

   // Damaged code is compiled again and replaced.
   fs::write(&files[0], b"not compiled code").unwrap();
   let damaged = open_compile_cache(&dir).unwrap();
   let engine = build_engine(Some(damaged.clone())).unwrap();
   Component::from_binary(&engine, &wasm).unwrap();
   assert_eq!((damaged.cache_hits(), damaged.cache_misses()), (0, 1));
   Component::from_binary(&engine, &wasm).unwrap();
   assert_eq!((damaged.cache_hits(), damaged.cache_misses()), (1, 1));

   let _ = fs::remove_dir_all(&root);
}

#[test]
fn unusable_cache_directory_only_turns_the_cache_off() {
   let root = temp_dir("compile-cache-off");
   let wasm = component_with_code(&sample_manifest("uncached"));
   let file = root.join("file");
   fs::write(&file, b"keep").unwrap();
   assert!(open_compile_cache(&file).is_err());
   let engine = build_pulley_engine_with_cache(Some(&file)).unwrap();
   Component::from_binary(&engine, &wasm).unwrap();
   assert_eq!(fs::read(&file).unwrap(), b"keep");

   #[cfg(unix)]
   {
      let target = root.join("target");
      fs::create_dir(&target).unwrap();
      let link = root.join("link");
      std::os::unix::fs::symlink(&target, &link).unwrap();
      assert!(open_compile_cache(&link).is_err());
      let engine = build_pulley_engine_with_cache(Some(&link)).unwrap();
      Component::from_binary(&engine, &wasm).unwrap();
      assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
   }
   let _ = fs::remove_dir_all(&root);
}

/// Plugin directory with an index next to it.
struct Plugins {
   root:  PathBuf,
   dir:   PathBuf,
   index: PathBuf,
}

impl Plugins {
   fn new(label: &str) -> Self {
      let root = fs::canonicalize(temp_dir(label)).unwrap();
      let dir = root.join("plugins");
      fs::create_dir(&dir).unwrap();
      Self {
         index: root.join("index.json"),
         dir,
         root,
      }
   }

   fn write(&self, file: &str, manifest: &PluginManifest) -> PathBuf {
      let path = self.dir.join(file);
      fs::write(&path, component_with_code(manifest)).unwrap();
      path
   }

   /// First scan of a new process.
   fn start(&self) -> (WasmPluginHost, ScanReport) {
      let mut host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
      host.set_discovery_index(self.index.clone());
      let report = host.scan_dir(&self.dir).unwrap();
      assert!(!host.has_engine());
      (host, report)
   }

   fn scanned_name(&self, id: &str) -> String {
      self.start().0.manifest(id).unwrap().name.clone()
   }

   fn edit_index(&self, edit: impl FnOnce(&mut Value)) {
      let mut index: Value = serde_json::from_slice(&fs::read(&self.index).unwrap()).unwrap();
      edit(&mut index);
      fs::write(&self.index, index.to_string()).unwrap();
   }

   fn edit_entry(&self, wasm: &Path, edit: impl FnOnce(&mut Value)) {
      self.edit_index(|index| edit(&mut index["files"][wasm.to_str().unwrap()]));
   }

   /// Lists `wasm` under a name its file does not have. A scan that returns
   /// this name did not read the file.
   fn plant_name(&self, wasm: &Path) {
      self.edit_entry(wasm, |entry| {
         entry["manifest"]["V1"]["name"] = json!("Planted");
      });
   }

   fn listed(&self) -> Vec<String> {
      let index: Value = serde_json::from_slice(&fs::read(&self.index).unwrap()).unwrap();
      index["files"]
         .as_object()
         .unwrap()
         .keys()
         .cloned()
         .collect()
   }
}

impl Drop for Plugins {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.root);
   }
}

fn stamp(path: &Path) -> Value {
   let stamp = FileStamp::from_metadata(&fs::metadata(path).unwrap()).unwrap();
   serde_json::to_value(stamp).unwrap()
}

#[test]
fn unchanged_files_are_not_read_again() {
   let plugins = Plugins::new("index-hit");
   let wasm = plugins.write("a.wasm", &sample_manifest("alpha"));
   let (first, report) = plugins.start();
   assert_eq!(report.discovered, ["alpha"]);
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      let mode = fs::metadata(&plugins.index).unwrap().permissions().mode();
      assert_eq!(mode & 0o777, 0o600);
   }

   // The index gives back exactly what the file gave, and is not rewritten.
   let before = stamp(&plugins.index);
   let (second, report) = plugins.start();
   assert_eq!(report.discovered, ["alpha"]);
   assert_eq!(second.discovered_plugins(), first.discovered_plugins());
   assert_eq!(stamp(&plugins.index), before);

   plugins.plant_name(&wasm);
   assert_eq!(plugins.scanned_name("alpha"), "Planted");
}

#[test]
fn new_size_or_mtime_reads_the_file_again() {
   let plugins = Plugins::new("index-change");
   let mut manifest = sample_manifest("alpha");
   let wasm = plugins.write("a.wasm", &manifest);
   plugins.start();

   plugins.plant_name(&wasm);
   manifest.name = "A longer plugin name".to_owned();
   plugins.write("a.wasm", &manifest);
   assert_eq!(plugins.scanned_name("alpha"), manifest.name);

   // Same bytes, only the modification time moves.
   plugins.plant_name(&wasm);
   fs::OpenOptions::new()
      .write(true)
      .open(&wasm)
      .unwrap()
      .set_modified(SystemTime::now() + Duration::from_secs(60))
      .unwrap();
   assert_eq!(plugins.scanned_name("alpha"), manifest.name);
   // The new stamp is listed, the next scan trusts it.
   plugins.plant_name(&wasm);
   assert_eq!(plugins.scanned_name("alpha"), "Planted");
}

#[test]
fn index_follows_added_and_removed_files() {
   let plugins = Plugins::new("index-prune");
   let a = plugins.write("a.wasm", &sample_manifest("alpha"));
   let b = plugins.write("b.wasm", &sample_manifest("beta"));
   fs::write(plugins.dir.join("broken.wasm"), b"garbage").unwrap();
   let (_, report) = plugins.start();
   assert_eq!(report.discovered, ["alpha", "beta"]);
   let path = |p: &Path| p.to_str().unwrap().to_owned();
   assert_eq!(plugins.listed(), [path(&a), path(&b)]);

   // A file that is no plugin stays rejected, and out of the index.
   let before = stamp(&plugins.index);
   let (_, report) = plugins.start();
   assert_eq!(report.rejected.len(), 1);
   assert_eq!(stamp(&plugins.index), before);

   fs::remove_file(&a).unwrap();
   let (host, _) = plugins.start();
   assert!(!host.has_discovered("alpha"));
   assert_eq!(plugins.listed(), [path(&b)]);
}

#[test]
fn damaged_or_foreign_index_falls_back_to_the_files() {
   let plugins = Plugins::new("index-damaged");
   let wasm = plugins.write("a.wasm", &sample_manifest("alpha"));
   plugins.start();
   let good = fs::read(&plugins.index).unwrap();

   for bytes in [&b"{ not json"[..], b"", b"[]", b"{}"] {
      fs::write(&plugins.index, bytes).unwrap();
      assert_eq!(plugins.scanned_name("alpha"), "Sample Plugin");
      assert_eq!(fs::read(&plugins.index).unwrap(), good, "written again");
   }
   for (field, value) in [("schema", json!(0)), ("host_version", json!("0.0.1"))] {
      plugins.plant_name(&wasm);
      plugins.edit_index(|index| index[field] = value);
      assert_eq!(plugins.scanned_name("alpha"), "Sample Plugin");
      assert_eq!(fs::read(&plugins.index).unwrap(), good);
   }
   for digest in ["", "abcd", &"z".repeat(64), &"é".repeat(32)] {
      plugins.plant_name(&wasm);
      plugins.edit_entry(&wasm, |entry| entry["sha256"] = json!(digest));
      assert_eq!(plugins.scanned_name("alpha"), "Sample Plugin");
      assert_eq!(fs::read(&plugins.index).unwrap(), good);
   }
}

#[test]
fn indexed_manifest_is_validated_like_an_embedded_one() {
   let plugins = Plugins::new("index-invalid");
   let wasm = plugins.write("a.wasm", &sample_manifest("alpha"));
   plugins.start();
   let good = fs::read(&plugins.index).unwrap();

   for (field, value) in [
      ("id", json!("../escape")),
      ("abi_version", json!(2)),
      ("tags", json!(["NoSuchTag"])),
      ("needs", json!(["Time", "Time"])),
      ("name", json!("")),
      ("description", json!("x".repeat(5000))),
   ] {
      plugins.edit_entry(&wasm, |entry| {
         assert!(!entry["manifest"]["V1"][field].is_null());
         entry["manifest"]["V1"][field] = value;
      });
      let (host, report) = plugins.start();
      assert_eq!(report.discovered, ["alpha"], "{field}");
      assert_eq!(host.manifest("alpha"), Some(&sample_manifest("alpha")));
      assert_eq!(fs::read(&plugins.index).unwrap(), good, "{field}");
   }
}

/// A valid manifest that asks for more than the file does passes the scan, and
/// ends at the file itself.
#[test]
fn indexed_grants_do_not_reach_a_running_plugin() {
   let plugins = Plugins::new("index-grants");
   let wasm = plugins.write("a.wasm", &sample_manifest("alpha"));
   plugins.start();
   let mut greedy = sample_manifest("alpha");
   greedy.needs.push(Grant::Gateway);
   plugins.edit_entry(&wasm, |entry| {
      entry["manifest"]["V1"] = serde_json::to_value(&greedy).unwrap();
   });

   let (mut host, _) = plugins.start();
   assert_eq!(host.manifest("alpha"), Some(&greedy));
   let err = host.enable_plugin("alpha").unwrap_err();
   assert!(
      matches!(err, HostInitError::ManifestMismatch(_)),
      "unexpected error: {err:?}"
   );
   assert!(!host.is_active("alpha"));
   assert!(host.active_grants().is_empty());
   // The entry is gone, the next start reads the file.
   assert!(plugins.listed().is_empty());
   let (host, _) = plugins.start();
   assert_eq!(host.manifest("alpha"), Some(&sample_manifest("alpha")));
}

/// Contents that changed behind an unchanged stamp are caught by the digest
/// check of the live file.
#[test]
fn silent_tampering_is_caught_when_the_plugin_is_enabled() {
   let plugins = Plugins::new("index-tamper");
   let wasm = plugins.write("a.wasm", &sample_manifest("alpha"));
   plugins.start();

   let mut bytes = fs::read(&wasm).unwrap();
   let name = bytes
      .windows(13)
      .position(|w| w == b"Sample Plugin")
      .unwrap();
   bytes[name..name + 13].copy_from_slice(b"Zample Plugin");
   fs::write(&wasm, &bytes).unwrap();
   plugins.edit_entry(&wasm, |entry| entry["stamp"] = stamp(&wasm));

   let (mut host, _) = plugins.start();
   assert_eq!(host.manifest("alpha").unwrap().name, "Sample Plugin");
   let err = host.enable_plugin("alpha").unwrap_err();
   assert!(
      matches!(err, HostInitError::Io(ref m) if m.contains("changed since discovery")),
      "unexpected error: {err:?}"
   );
   assert!(!host.is_active("alpha"));

   // The index does not keep the plugin locked out.
   assert_eq!(plugins.scanned_name("alpha"), "Zample Plugin");
}

#[cfg(unix)]
#[test]
fn symlinked_index_is_neither_read_nor_replaced() {
   let plugins = Plugins::new("index-symlink");
   let wasm = plugins.write("a.wasm", &sample_manifest("alpha"));
   plugins.start();
   plugins.plant_name(&wasm);
   let moved = plugins.root.join("moved.json");
   fs::rename(&plugins.index, &moved).unwrap();
   std::os::unix::fs::symlink(&moved, &plugins.index).unwrap();
   let before = fs::read(&moved).unwrap();

   assert_eq!(plugins.scanned_name("alpha"), "Sample Plugin");
   assert_eq!(fs::read(&moved).unwrap(), before);
   assert!(fs::symlink_metadata(&plugins.index).unwrap().is_symlink());
}

/// A plugin file listed twice through a symlink is read once.
#[cfg(unix)]
#[test]
fn one_file_in_two_directories_uses_one_entry() {
   let plugins = Plugins::new("index-shared");
   let builtin = plugins.dir.join("builtin");
   fs::create_dir(&builtin).unwrap();
   let wasm = builtin.join("a.wasm");
   fs::write(&wasm, component_with_code(&sample_manifest("alpha"))).unwrap();
   std::os::unix::fs::symlink(&wasm, plugins.dir.join("a.wasm")).unwrap();
   let scan = || {
      let mut host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
      host.set_discovery_index(plugins.index.clone());
      let report = host.scan_dirs(&[&builtin, &plugins.dir]).unwrap();
      (report, host.discovered_plugins())
   };
   let first = scan();
   assert_eq!(first.0.rejected, []);
   let before = stamp(&plugins.index);
   assert_eq!(scan(), first);
   assert_eq!(stamp(&plugins.index), before);
   assert_eq!(plugins.listed(), [wasm.to_str().unwrap()]);
}

#[test]
fn host_compiles_into_the_configured_directory() {
   let plugins = Plugins::new("host-cache-dir");
   let cache = plugins.root.join("wasmtime");
   plugins.write("a.wasm", &sample_manifest("alpha"));
   let (mut host, _) = plugins.start();
   host.set_cache_dir(cache.clone());
   assert!(
      !cache.exists(),
      "nothing is created before the first enable"
   );
   // The component has no exports, it compiles and then fails to instantiate.
   assert!(host.enable_plugin("alpha").is_err());
   assert_eq!(compiled_files(&cache).len(), 1);
}

#[test]
fn precompiled_components_are_loaded_from_the_cache_next_time() {
   let plugins = Plugins::new("precompile");
   let cache = plugins.root.join("wasmtime");
   let builtin = plugins.root.join("builtin");
   fs::create_dir_all(&builtin).unwrap();
   for id in ["alpha", "beta", "gamma", "off"] {
      let old = component_with_code(&sample_manifest(id));
      fs::write(builtin.join(format!("{id}.wasm")), old).unwrap();
   }
   plugins.write("own.wasm", &sample_manifest("own"));
   let mut host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
   host.set_cache_dir(cache.clone());
   host.scan_dirs(&[&builtin, &plugins.dir]).unwrap();
   let in_use = ["alpha", "beta", "gamma", "own"].map(str::to_owned);
   assert!(host.choose(&BTreeSet::from(in_use)));

   // An update brings all built-in plugins, and the user has one of them as a
   // file of their own.
   let update = |version: &str| -> BTreeMap<String, Vec<u8>> {
      let component = |id: &str| {
         let manifest = PluginManifest {
            version: version.to_owned(),
            ..sample_manifest(id)
         };
         (id.to_owned(), component_with_code(&manifest))
      };
      BTreeMap::from(["alpha", "beta", "gamma", "off", "own", "unknown"].map(component))
   };
   let seen = Mutex::new(Vec::new());
   let compile = |version, go_on| {
      host
         .precompile(update(version), 2, |done, total| {
            seen.lock().unwrap().push((done, total));
            go_on
         })
         .unwrap();
      let mut seen = std::mem::take(&mut *seen.lock().unwrap());
      seen.sort_unstable();
      seen
   };
   assert_eq!(compile("2.0.0", true), [(1, 3), (2, 3), (3, 3)]);
   assert_eq!(compiled_files(&cache).len(), 3);
   let next_start = open_compile_cache(&cache).unwrap();
   let engine = build_engine(Some(next_start.clone())).unwrap();
   for id in ["alpha", "beta", "gamma"] {
      Component::from_binary(&engine, &update("2.0.0")[id]).unwrap();
   }
   assert_eq!(next_start.cache_hits(), 3);

   // Told to stop, no thread takes another one.
   assert!(compile("3.0.0", false).len() <= 2);

   // Without a cache nobody would find the result.
   let mut host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
   host.scan_dirs(&[&builtin]).unwrap();
   host.choose(&BTreeSet::from(["alpha".to_owned()]));
   let never = |_, _| -> bool { panic!("compiled for nobody") };
   host.precompile(update("2.0.0"), 2, never).unwrap();
}

/// A build that got stricter reads an index of the build before it.
#[test]
fn file_rejected_by_this_build_leaves_the_index() {
   let plugins = Plugins::new("index-stricter");
   let wasm = plugins.write("demo.wasm", &sample_manifest("demo"));
   assert!(plugins.start().0.has_discovered("demo"));

   let mut bytes = fs::read(&wasm).unwrap();
   append_custom_section(&mut bytes, MANIFEST_SECTION_NAME, b"{}");
   fs::write(&wasm, &bytes).unwrap();
   let sha: String = crate::host::sha256_hex_for_tests(&bytes);
   let stamp = stamp(&wasm);
   plugins.edit_entry(&wasm, |entry| {
      entry["stamp"] = stamp;
      entry["sha256"] = json!(sha);
   });

   let mut host = plugins.start().0;
   assert!(matches!(
      host.enable_plugin("demo"),
      Err(HostInitError::DuplicateManifest)
   ));
   assert!(!plugins.start().0.has_discovered("demo"));
}

#[test]
fn discovery_index_with_different_build_commit_is_ignored() {
   let plugins = Plugins::new("index-commit-mismatch");
   let wasm = plugins.write("demo.wasm", &sample_manifest("demo"));
   assert!(plugins.start().0.has_discovered("demo"));

   // Mutate `host_commit` and poison the cached manifest name to prove the
   // stale nightly index is discarded and re-read from disk.
   let mut raw: serde_json::Value =
      serde_json::from_slice(&fs::read(&plugins.index).unwrap()).unwrap();
   raw["host_commit"] = json!("deadbeef");
   let key = fs::canonicalize(&wasm).unwrap().display().to_string();
   raw["files"][&key]["manifest"]["V1"]["name"] = json!("Poisoned Name");
   fs::write(&plugins.index, serde_json::to_vec(&raw).unwrap()).unwrap();

   let (host, _) = plugins.start();
   assert_eq!(host.manifest("demo").unwrap().name, "Sample Plugin");
}
