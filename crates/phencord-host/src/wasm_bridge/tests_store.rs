//! Unit tests for collision-free, symlink-safe, RAM-cached WASM plugin KV
//! storage.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   fs,
   path::PathBuf,
   sync::{
      Arc,
      RwLock,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
};

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};
use phencord_sdk::types::HostError;
use phencord_wasm_host::{
   HostBackend,
   MAX_PLUGIN_ID_LEN,
   MAX_STORE_KEYS,
   MAX_STORE_VALUE_BYTES,
};
use serde_json::json;

use super::{
   host_impl::LoaderHostBackend,
   reset_for_tests,
   store::{
      encode_store_filename,
      load_store_file_from,
      write_store_file_to,
   },
};

static STORE_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempHome(PathBuf);

impl TempHome {
   fn new(label: &str) -> Self {
      let seq = STORE_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
      let dir = std::env::temp_dir().join(format!(
         "phencord-wasm-store-{label}-{}-{seq}",
         std::process::id()
      ));
      let _ = fs::remove_dir_all(&dir);
      fs::create_dir_all(dir.join("plugins")).expect("create plugins dir");
      Self(dir)
   }

   fn paths(&self) -> PhencordPaths {
      PhencordPaths::from_root(self.0.clone())
   }
}

impl Drop for TempHome {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
   }
}

#[test]
fn store_filename_encoding_is_bijective_and_bounded() {
   let a = encode_store_filename("foo.bar").unwrap();
   let b = encode_store_filename("foo/bar").unwrap();
   let c = encode_store_filename("foo_bar").unwrap();
   let d = encode_store_filename("Foo").unwrap();
   let e = encode_store_filename("foo").unwrap();
   assert_ne!(a, b);
   assert_ne!(b, c);
   assert_ne!(a, c);
   assert_ne!(d, e);
   assert!(a.ends_with(".json"));
   assert!(
      a.bytes()
         .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == b'.')
   );

   let max_id = ".".repeat(MAX_PLUGIN_ID_LEN);
   let max_name = encode_store_filename(&max_id).unwrap();
   assert!(
      max_name.len() <= 210,
      "encoded length {} exceeds safe FS limit",
      max_name.len()
   );
   assert_eq!(encode_store_filename(""), Err(HostError::InvalidArgument));
   assert_eq!(
      encode_store_filename(&"a".repeat(MAX_PLUGIN_ID_LEN + 1)),
      Err(HostError::InvalidArgument)
   );
}

#[test]
fn store_is_namespaced_enforces_limits_and_serves_from_ram_cache() {
   let _lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   reset_for_tests();

   let home = TempHome::new("ram");
   let paths = home.paths();

   let mut native_path = paths.root.join("plugin-data");
   fs::create_dir_all(&native_path).unwrap();
   native_path.push("foo_bar.json");
   fs::write(&native_path, r#"{"nested":{"keep":true}}"#).unwrap();

   let mut data_a = BTreeMap::new();
   data_a.insert("k".to_owned(), "from-dot".to_owned());
   let mut data_b = BTreeMap::new();
   data_b.insert("k".to_owned(), "from-slash".to_owned());

   write_store_file_to(&paths, "foo.bar", &data_a).expect("write dot");
   write_store_file_to(&paths, "foo/bar", &data_b).expect("write slash");

   assert_eq!(
      load_store_file_from(&paths, "foo.bar")
         .unwrap()
         .get("k")
         .map(String::as_str),
      Some("from-dot")
   );
   assert_eq!(
      load_store_file_from(&paths, "foo/bar")
         .unwrap()
         .get("k")
         .map(String::as_str),
      Some("from-slash")
   );
   assert_eq!(
      fs::read_to_string(&native_path).unwrap(),
      r#"{"nested":{"keep":true}}"#
   );

   let mut too_many = serde_json::Map::new();
   for i in 0..=MAX_STORE_KEYS {
      too_many.insert(format!("k{i}"), json!("v"));
   }
   let big_file = paths
      .root
      .join("plugin-data/wasm")
      .join(encode_store_filename("tooMany").unwrap());
   fs::write(&big_file, serde_json::to_string(&too_many).unwrap()).unwrap();
   assert_eq!(
      load_store_file_from(&paths, "tooMany"),
      Err(HostError::LimitExceeded)
   );

   // Un-preloaded store_load returns Unavailable (zero disk fallback on hot
   // hooks).
   let backend = LoaderHostBackend::new(Arc::new(RwLock::new(Arc::new(PhencordConfig::default()))));
   assert_eq!(backend.store_load("foo.bar"), Err(HostError::Unavailable));

   // Preloading caches in RAM so deleting the file on disk still serves cached
   // entries.
   backend.preload_store_for_tests(&paths, "foo.bar");
   let wasm_file = paths
      .root
      .join("plugin-data/wasm")
      .join(encode_store_filename("foo.bar").unwrap());
   fs::remove_file(&wasm_file).unwrap();
   assert_eq!(
      backend
         .store_load("foo.bar")
         .unwrap()
         .get("k")
         .map(String::as_str),
      Some("from-dot")
   );

   let mut oversized = BTreeMap::new();
   oversized.insert("big".to_owned(), "x".repeat(MAX_STORE_VALUE_BYTES + 1));
   assert_eq!(
      backend.store_save_async("foo.bar", oversized),
      Err(HostError::LimitExceeded)
   );

   reset_for_tests();
}

#[cfg(unix)]
#[test]
fn store_rejects_symlinks_on_read_and_write() {
   use std::os::unix::fs::symlink;

   let home = TempHome::new("symlink");
   let paths = home.paths();
   let wasm_dir = paths.root.join("plugin-data/wasm");
   fs::create_dir_all(&wasm_dir).unwrap();
   let outside = home.0.join("secret.json");
   fs::write(&outside, r#"{"secret":"nope"}"#).unwrap();

   let link_name = encode_store_filename("evilLink").unwrap();
   symlink(&outside, wasm_dir.join(&link_name)).unwrap();

   assert_eq!(
      load_store_file_from(&paths, "evilLink"),
      Err(HostError::PermissionDenied)
   );
   let mut entries = BTreeMap::new();
   entries.insert("a".to_owned(), "b".to_owned());
   assert_eq!(
      write_store_file_to(&paths, "evilLink", &entries),
      Err(HostError::PermissionDenied)
   );
}

#[cfg(unix)]
#[test]
fn store_tolerates_symlinked_root_while_rejecting_inner_symlink() {
   use std::os::unix::fs::symlink;

   let real_home = TempHome::new("symlink-root-target");
   let link_parent = TempHome::new("symlink-root-parent");
   let root_link = link_parent.0.join("linked-home");
   symlink(&real_home.0, &root_link).unwrap();
   let paths = PhencordPaths::from_root(root_link);

   let mut entries = BTreeMap::new();
   entries.insert("k".to_owned(), "ok".to_owned());
   write_store_file_to(&paths, "okPlugin", &entries).expect("symlinked root write should succeed");
   assert_eq!(
      load_store_file_from(&paths, "okPlugin")
         .unwrap()
         .get("k")
         .map(String::as_str),
      Some("ok")
   );

   let outside = link_parent.0.join("outside.json");
   fs::write(&outside, r#"{"secret":"nope"}"#).unwrap();
   let inner_link = real_home
      .0
      .join("plugin-data/wasm")
      .join(encode_store_filename("badInner").unwrap());
   symlink(&outside, &inner_link).unwrap();
   assert_eq!(
      write_store_file_to(&paths, "badInner", &entries),
      Err(HostError::PermissionDenied)
   );
}

#[cfg(unix)]
#[test]
fn store_rejects_intra_root_symlink_pointing_to_config_json() {
   use std::os::unix::fs::symlink;

   let home = TempHome::new("intra-root-symlink");
   let paths = home.paths();
   let wasm_dir = paths.root.join("plugin-data/wasm");
   fs::create_dir_all(&wasm_dir).unwrap();
   let intra_target = paths.root.join("config.json");
   fs::write(&intra_target, r#"{"token":"secret"}"#).unwrap();

   let link_name = encode_store_filename("intraEvil").unwrap();
   symlink(&intra_target, wasm_dir.join(&link_name)).unwrap();

   assert_eq!(
      load_store_file_from(&paths, "intraEvil"),
      Err(HostError::PermissionDenied)
   );
   let mut entries = BTreeMap::new();
   entries.insert("a".to_owned(), "b".to_owned());
   assert_eq!(
      write_store_file_to(&paths, "intraEvil", &entries),
      Err(HostError::PermissionDenied)
   );
   assert_eq!(
      fs::read_to_string(&intra_target).unwrap(),
      r#"{"token":"secret"}"#
   );
}
