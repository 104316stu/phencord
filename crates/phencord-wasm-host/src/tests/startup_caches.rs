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
      Barrier,
      Mutex,
      atomic::Ordering,
   },
   thread,
   time::{
      Duration,
      SystemTime,
   },
};

use phencord_common::{
   paths::sha256_bytes,
   private_file::FileStamp,
};
use phencord_sdk::types::{
   Grant,
   PluginManifest,
};
use serde_json::{
   Value,
   json,
};
use wasmtime::{
   Config,
   Engine,
};

use super::{
   append_custom_section,
   push_leb_u32,
   sample_manifest,
   temp_dir,
};
use crate::{
   code_files::CodeFiles,
   engine::build_pulley_engine,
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
   component_with_data(manifest, 0)
}

/// The same with `len` bytes of data, which are part of the compiled plugin.
fn component_with_data(manifest: &PluginManifest, len: usize) -> Vec<u8> {
   let mut core = vec![
      0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00, // core module header
      0x01, 0x04, 0x01, 0x60, 0x00, 0x00, // type section: () -> ()
      0x03, 0x02, 0x01, 0x00, // function section: 1 func of type 0
      0x05, 0x03, 0x01, 0x00, 0x10, // memory section: 16 pages
      0x0A, 0x04, 0x01, 0x02, 0x00, 0x0B, // code section: 1 empty body
   ];
   let mut data = vec![0x01, 0x00, 0x41, 0x00, 0x0B]; // one segment at 0
   push_leb_u32(&mut data, len);
   data.extend((0..len).map(|i| i as u8));
   core.push(0x0B);
   push_leb_u32(&mut core, data.len());
   core.extend(data);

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

/// Compiled plugins in a directory of their own, as one process sees them.
struct Code {
   root:   PathBuf,
   files:  CodeFiles,
   engine: Engine,
}

impl Code {
   fn new(label: &str) -> Self {
      Self::of_a_process(temp_dir(label))
   }

   fn of_a_process(root: PathBuf) -> Self {
      Self {
         files: CodeFiles::open(&root.join("cache/plugin-code")).unwrap(),
         engine: build_pulley_engine().unwrap(),
         root,
      }
   }

   /// A new process has a new engine and the same directory.
   fn next_process(&self) -> Self {
      Self::of_a_process(self.root.clone())
   }

   /// Loads the plugin, and says how many were compiled until then.
   fn load(&self, wasm: &[u8]) -> usize {
      let loaded = self.files.load(&self.engine, wasm, &sha256_bytes(wasm));
      drop(loaded.unwrap());
      self.compiled()
   }

   /// The same without running it.
   fn prepare(&self, wasm: &[u8]) -> usize {
      let prepared = self.files.prepare(&self.engine, wasm, &sha256_bytes(wasm));
      prepared.unwrap();
      self.compiled()
   }

   fn compiled(&self) -> usize {
      self.files.compiled.load(Ordering::Relaxed)
   }

   fn path(&self, wasm: &[u8]) -> PathBuf {
      self.files.path(&self.engine, &sha256_bytes(wasm))
   }
}

fn number_of_files(dir: &Path) -> usize {
   fs::read_dir(dir).unwrap().count()
}

/// Makes `path` look as if it had been changed so long ago.
fn set_age(path: &Path, age: Duration) -> SystemTime {
   let changed = SystemTime::now() - age;
   let file = fs::File::options().write(true).open(path).unwrap();
   file.set_modified(changed).unwrap();
   fs::metadata(path).unwrap().modified().unwrap()
}

const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

#[test]
fn compiled_component_is_loaded_from_its_file_next_time() {
   let code = Code::new("compile-cache");
   let wasm = component_with_code(&sample_manifest("cached"));
   assert_eq!(code.load(&wasm), 1);
   assert_eq!(code.load(&wasm), 1);
   let path = code.path(&wasm);
   #[cfg(unix)]
   {
      use std::os::unix::fs::PermissionsExt;
      let mode = |path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
      assert_eq!(mode(path.parent().unwrap()), 0o700);
      assert_eq!(mode(&path), 0o600);
   }
   assert_eq!(number_of_files(path.parent().unwrap()), 1);

   let next = code.next_process();
   assert_eq!(next.load(&wasm), 0);
   // Another version of the plugin is another plugin.
   let manifest = PluginManifest {
      version: "9.9.9".to_owned(),
      ..sample_manifest("cached")
   };
   assert_eq!(next.load(&component_with_code(&manifest)), 1);
   assert_eq!(number_of_files(path.parent().unwrap()), 2);
   let _ = fs::remove_dir_all(&code.root);
}

/// macOS gives a program 256 open files, and Discord needs a hundred itself.
#[cfg(unix)]
#[test]
fn no_file_stays_open_while_its_plugin_runs() {
   use std::os::unix::fs::MetadataExt;
   let code = Code::new("compile-cache-open");
   let wasm = component_with_code(&sample_manifest("open"));
   let load = |code: &Code| {
      let loaded = code.files.load(&code.engine, &wasm, &sha256_bytes(&wasm));
      loaded.unwrap()
   };
   let path = code.path(&wasm);
   let times_open = || {
      let file = fs::metadata(&path).unwrap();
      let is_it = |entry: &fs::DirEntry| {
         let open = fs::metadata(entry.path());
         open.is_ok_and(|open| (open.ino(), open.len()) == (file.ino(), file.len()))
      };
      let open = fs::read_dir("/dev/fd").unwrap().flatten();
      open.filter(is_it).count()
   };
   let next = code.next_process();
   let _running = [load(&code), load(&next)];
   assert_eq!(times_open(), 0);
   let _open = fs::File::open(&path).unwrap();
   assert_eq!(times_open(), 1, "this is how it would look");
   let _ = fs::remove_dir_all(&code.root);
}

#[test]
fn damaged_code_is_compiled_again_and_replaced() {
   let code = Code::new("compile-cache-damaged");
   let wasm = component_with_data(&sample_manifest("damaged"), 200_000);
   assert_eq!(code.prepare(&wasm), 1);
   let path = code.path(&wasm);
   let good = fs::read(&path).unwrap();
   let len = good.len();
   let changed_at = |at: usize| {
      let mut bytes = good.clone();
      bytes[at] ^= 1;
      bytes
   };
   let damaged = [
      changed_at(0),
      changed_at(len / 2),
      changed_at(len - 33),
      changed_at(len - 1),
      good[..len - 1].to_vec(),
      good[..len / 2].to_vec(),
      good[..20].to_vec(),
      Vec::new(),
      [&good[..], b"more"].concat(),
   ];
   for (at, bytes) in damaged.iter().enumerate() {
      fs::write(&path, bytes).unwrap();
      assert_eq!(code.prepare(&wasm), 2 + at, "damage {at} is not seen");
      assert!(fs::read(&path).unwrap() == good, "damage {at} stays");
   }
   assert_eq!(code.prepare(&wasm), 10);
   fs::write(&path, &damaged[1]).unwrap();
   assert_eq!(code.load(&wasm), 11);
   assert_eq!(code.next_process().load(&wasm), 0);
   let _ = fs::remove_dir_all(&code.root);
}

#[test]
fn an_engine_with_other_settings_has_files_of_its_own() {
   let code = Code::new("compile-cache-settings");
   let mut other = code.next_process();
   let mut settings = Config::new();
   settings.target("pulley64").unwrap();
   other.engine = Engine::new(&settings).unwrap();
   let wasm = component_with_code(&sample_manifest("settings"));
   assert_eq!(other.prepare(&wasm), 1);
   assert_ne!(code.path(&wasm), other.path(&wasm));

   // Under the wrong name its code is whole, and still not run.
   fs::copy(other.path(&wasm), code.path(&wasm)).unwrap();
   assert_eq!(code.load(&wasm), 1);
   // Only Linux tells what is mapped. The refused file is not any more.
   #[cfg(target_os = "linux")]
   {
      let path = code.path(&wasm);
      let maps = fs::read_to_string("/proc/self/maps").unwrap();
      let is_ours = |line: &&str| line.contains(path.to_str().unwrap());
      let ours: Vec<&str> = maps.lines().filter(is_ours).collect();
      assert_eq!(ours.len(), 1, "{ours:?}");
   }
   assert_eq!(code.next_process().load(&wasm), 0, "it is replaced");
   let _ = fs::remove_dir_all(&code.root);
}

#[test]
fn two_threads_load_the_same_plugin() {
   let code = Code::new("compile-cache-race");
   let wasm = component_with_code(&sample_manifest("race"));
   let barrier = Barrier::new(2);
   thread::scope(|scope| {
      for _ in 0..2 {
         scope.spawn(|| {
            barrier.wait();
            code.load(&wasm);
         });
      }
   });
   assert_eq!(code.next_process().load(&wasm), 0);
   assert_eq!(number_of_files(code.path(&wasm).parent().unwrap()), 1);
   let _ = fs::remove_dir_all(&code.root);
}

#[test]
fn unused_code_goes_after_two_weeks_or_above_the_size_limit() {
   let code = Code::new("compile-cache-prune");
   let made = ["a", "b", "c", "d"].map(|id| {
      let wasm = component_with_code(&sample_manifest(id));
      code.prepare(&wasm);
      code.path(&wasm)
   });
   let ages = [15 * DAY, 13 * DAY, 2 * DAY, HOUR];
   for (path, age) in made.iter().zip(ages) {
      set_age(path, age);
   }
   let len = |path: &PathBuf| fs::metadata(path).unwrap().len();
   let limit = len(&made[2]) + len(&made[3]);
   let there_after = |limit| {
      code.files.prune(limit);
      made.each_ref().map(|path| path.exists())
   };
   assert_eq!(there_after(u64::MAX), [false, true, true, true]);
   assert_eq!(there_after(limit), [false, false, true, true]);
   assert_eq!(there_after(limit - 1), [false, false, false, true]);
   let _ = fs::remove_dir_all(&code.root);
}

/// Discord may be open for weeks.
#[test]
fn code_that_runs_keeps_its_file() {
   let code = Code::new("compile-cache-running");
   let [running, unused] =
      ["running", "unused"].map(|id| component_with_code(&sample_manifest(id)));
   code.load(&running);
   code.prepare(&unused);
   let [running, unused] = [running, unused].map(|wasm| code.path(&wasm));
   set_age(&running, 15 * DAY);
   set_age(&unused, 15 * DAY);
   code.files.prune(0);
   assert!(running.exists());
   assert!(!unused.exists());
   let _ = fs::remove_dir_all(&code.root);
}

#[test]
fn code_in_use_is_marked_once_a_day() {
   let code = Code::new("compile-cache-marked");
   let wasm = component_with_code(&sample_manifest("marked"));
   code.prepare(&wasm);
   let path = code.path(&wasm);
   let changed = || fs::metadata(&path).unwrap().modified().unwrap();

   let an_hour_ago = set_age(&path, HOUR);
   assert_eq!(code.next_process().load(&wasm), 0);
   assert_eq!(changed(), an_hour_ago);
   set_age(&path, 13 * DAY);
   assert_eq!(code.next_process().load(&wasm), 0);
   assert!(changed() > an_hour_ago);
   let _ = fs::remove_dir_all(&code.root);
}

#[test]
fn unusable_code_directory_only_turns_the_cache_off() {
   let root = temp_dir("compile-cache-off");
   let wasm = component_with_code(&sample_manifest("uncached"));
   let runs_with = |dir: &Path| {
      assert!(CodeFiles::open(dir).is_err());
      let mut host = WasmPluginHost::new(Arc::new(MockHostBackend::new()));
      host.set_cache_dir(dir.to_path_buf());
      host.register_wasm_bytes(wasm.clone()).unwrap();
      // It has no exports, so it is compiled and then fails to start.
      let started = host.enable_plugin("uncached");
      assert!(matches!(started, Err(HostInitError::Trap(_))));
   };
   let file = root.join("file");
   fs::write(&file, b"keep").unwrap();
   runs_with(&file);
   assert_eq!(fs::read(&file).unwrap(), b"keep");

   #[cfg(unix)]
   {
      let target = root.join("target");
      fs::create_dir(&target).unwrap();
      let link = root.join("link");
      std::os::unix::fs::symlink(&target, &link).unwrap();
      runs_with(&link);
      assert_eq!(number_of_files(&target), 0);
   }
   let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_file_that_cannot_be_written_leaves_the_code_in_memory() {
   let code = Code::new("compile-cache-unwritten");
   let wasm = component_with_code(&sample_manifest("unwritten"));
   let path = code.path(&wasm);
   fs::create_dir(&path).unwrap();
   assert_eq!(code.load(&wasm), 1, "once is enough");
   assert!(path.is_dir());

   #[cfg(unix)]
   {
      let outside = code.root.join("outside");
      fs::write(&outside, b"keep").unwrap();
      fs::remove_dir(&path).unwrap();
      std::os::unix::fs::symlink(&outside, &path).unwrap();
      assert_eq!(code.load(&wasm), 2);
      assert_eq!(fs::read(&outside).unwrap(), b"keep");
   }
   let _ = fs::remove_dir_all(&code.root);
}

/// What lies there is run, and a symlink may lead to a file that others change.
#[test]
fn a_symlink_to_whole_code_is_not_followed() {
   let code = Code::new("compile-cache-symlink");
   let wasm = component_with_code(&sample_manifest("symlink"));
   assert_eq!(code.prepare(&wasm), 1);
   let path = code.path(&wasm);
   let outside = code.root.join("outside");
   fs::rename(&path, &outside).unwrap();
   #[cfg(unix)]
   std::os::unix::fs::symlink(&outside, &path).unwrap();
   #[cfg(windows)]
   if std::os::windows::fs::symlink_file(&outside, &path).is_err() {
      // Not everybody may make one there.
      return;
   }
   assert_eq!(code.load(&wasm), 2);
   let _ = fs::remove_dir_all(&code.root);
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
   let cache = plugins.root.join("cache");
   plugins.write("a.wasm", &sample_manifest("alpha"));
   let (mut host, _) = plugins.start();
   host.set_cache_dir(cache.clone());
   assert!(
      !cache.exists(),
      "nothing is created before the first enable"
   );
   // The component has no exports, it compiles and then fails to instantiate.
   assert!(host.enable_plugin("alpha").is_err());
   assert_eq!(number_of_files(&cache), 1);
}

#[test]
fn unused_code_goes_once_all_plugins_have_started() {
   let plugins = Plugins::new("host-cache-prune");
   let cache = plugins.root.join("cache");
   for id in ["alpha", "beta"] {
      plugins.write(&format!("{id}.wasm"), &sample_manifest(id));
   }
   let (mut host, _) = plugins.start();
   host.set_cache_dir(cache.clone());
   host.choose(&BTreeSet::from(["alpha", "beta"].map(str::to_owned)));
   fs::create_dir(&cache).unwrap();
   let unused = cache.join("unused.cwasm");
   fs::write(&unused, b"code").unwrap();
   set_age(&unused, 30 * DAY);

   assert_eq!(host.start_chosen(1, || false), 1);
   assert!(unused.exists(), "it may be the file of the other one");
   assert_eq!(host.start_chosen(1, || true), 1);
   assert!(!unused.exists());
   assert_eq!(number_of_files(&cache), 2);

   // Other settings change all the time, and then there is nothing to tidy up.
   fs::write(&unused, b"code").unwrap();
   set_age(&unused, 30 * DAY);
   assert_eq!(host.start_chosen(1, || true), 0);
   assert!(unused.exists());
}

#[test]
fn precompiled_components_are_loaded_from_the_cache_next_time() {
   let plugins = Plugins::new("precompile");
   let cache = plugins.root.join("cache");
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
   assert_eq!(number_of_files(&cache), 3);
   let next_start = CodeFiles::open(&cache).unwrap();
   let engine = build_pulley_engine().unwrap();
   let updated = update("2.0.0");
   for id in ["alpha", "beta", "gamma"] {
      let bytes = &updated[id];
      next_start
         .load(&engine, bytes, &sha256_bytes(bytes))
         .unwrap();
   }
   assert_eq!(next_start.compiled.load(Ordering::Relaxed), 0);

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
