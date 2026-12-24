//! What the host itself reads of a plugin: its saved entries, from memory, and
//! its settings.

#![forbid(unsafe_code)]

use std::{
   collections::BTreeMap,
   sync::{
      Arc,
      PoisonError,
      RwLock,
   },
};

use phencord_wasm_host::HostBackend;

use super::host_impl_core::LoaderHostBackend;

static BACKEND: RwLock<Option<Arc<LoaderHostBackend>>> = RwLock::new(None);

pub(super) fn set(backend: Option<Arc<LoaderHostBackend>>) {
   *BACKEND.write().unwrap_or_else(PoisonError::into_inner) = backend;
}

fn backend() -> Option<Arc<LoaderHostBackend>> {
   let guard = BACKEND.read().unwrap_or_else(PoisonError::into_inner);
   guard.clone()
}

/// Runs `f` on the entries of `plugin`, if they are loaded. `f` must be quick:
/// saving waits for it.
pub(crate) fn with_entries<R>(
   plugin: &str,
   f: impl FnOnce(&BTreeMap<String, String>) -> R,
) -> Option<R> {
   let backend = backend()?;
   let cache = backend
      .store_cache
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   cache.get(plugin)?.as_ref().ok().map(f)
}

/// Whom the user does not want logged, from the settings of a plugin.
#[derive(Debug, Default)]
pub(crate) struct Ignored {
   pub bots: bool,
   pub own:  bool,
   /// Comma-separated ids of people, channels and servers.
   pub ids:  [String; 3],
}

pub(crate) fn ignored(plugin: &str) -> Ignored {
   let Some(backend) = backend() else {
      return Ignored::default();
   };
   let is_on = |key| backend.get_setting_bool(plugin, key).unwrap_or(false);
   let ids = ["ignoreUsers", "ignoreChannels", "ignoreGuilds"];
   Ignored {
      bots: is_on("ignoreBots"),
      own:  is_on("ignoreSelf"),
      ids:  ids.map(|key| backend.get_setting_string(plugin, key).unwrap_or_default()),
   }
}

pub(crate) fn number_setting(plugin: &str, key: &str) -> Option<f64> {
   backend()?.get_setting_number(plugin, key)
}
