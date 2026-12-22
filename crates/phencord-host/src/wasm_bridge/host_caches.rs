//! Places under `cache/` where the WASM host keeps work between starts.

#![forbid(unsafe_code)]

use phencord_common::PhencordPaths;
use phencord_wasm_host::WasmPluginHost;

const COMPILED_DIR: &str = "wasmtime";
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
