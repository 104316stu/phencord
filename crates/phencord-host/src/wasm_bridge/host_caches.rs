//! Places under `cache/` where the WASM host keeps work between starts.

#![forbid(unsafe_code)]

use std::fs;

use phencord_common::{
   PhencordPaths,
   private_file::is_symlink,
};
use phencord_wasm_host::WasmPluginHost;

const COMPILED_DIR: &str = "plugin-code";
const OLD_COMPILED_DIR: &str = "wasmtime";
const DISCOVERY_INDEX: &str = "wasm-discovery-index.json";

/// Points `host` at the compiled plugins and the discovery index of `paths`. An
/// entry that is a symlink, or leads out of the Phencord root, stays unused.
pub(super) fn attach(host: &mut WasmPluginHost, paths: &PhencordPaths) {
   if let Some(dir) = paths.contained_cache_path(COMPILED_DIR) {
      host.set_cache_dir(dir);
   }
   if let Some(index) = paths.contained_cache_path(DISCOVERY_INDEX) {
      host.set_discovery_index(index);
   }
}

/// Up to 0.3.11 the compiled plugins were kept in another place.
pub(crate) fn remove_old_compile_cache(paths: &PhencordPaths) {
   let Some(old) = paths.contained_cache_path(OLD_COMPILED_DIR) else {
      return;
   };
   let is_dir = fs::symlink_metadata(&old).is_ok_and(|meta| meta.is_dir());
   if is_symlink(&paths.cache_dir) || !is_dir {
      return;
   }
   if let Err(err) = fs::remove_dir_all(&old) {
      log::warn!("wasm_plugins: {} is still there: {err}", old.display());
   }
}
