//! What the commands need from this computer. The tests have one of their own
//! that only remembers what it was asked for.

use std::{
   fs::File,
   path::{
      Path,
      PathBuf,
   },
};

use anyhow::Result;
use phencord_common::PhencordPaths;
use phencord_sigscan::patcher;

use crate::actions::{
   self,
   EnvSnapshot,
   ScanSummary,
   UpdateSummary,
   ValidatedPhoenixTarget,
};

pub(crate) trait Computer: Send + 'static {
   /// A Discord Phoenix that may be changed and started.
   type Discord;

   /// Keeps other installers out until the file is dropped. `None` where files
   /// cannot be locked.
   fn lock(&self) -> Result<Option<File>>;
   fn snapshot(&self, chosen: Option<&Path>) -> Result<EnvSnapshot>;
   fn scan(&self, path: &Path) -> Result<ScanSummary>;

   fn check(&self, path: &Path) -> Result<Self::Discord>;
   fn every_discord(&self) -> Vec<Self::Discord>;
   /// Says whether it was open, `on_open` is called before the closing.
   fn close(&self, discord: &Self::Discord, on_open: impl FnOnce()) -> Result<bool>;
   /// The system does not refuse to start it.
   fn is_startable(&self, discord: &Self::Discord) -> bool;
   fn start(&self, discord: &Self::Discord, safe: bool) -> Result<()>;

   /// See [`actions::download_official_phoenix`].
   fn download(
      &self,
      on_progress: impl FnMut(&str, u64, Option<u64>),
      before_swap: impl FnOnce() -> Result<()>,
   ) -> Result<PathBuf>;
   fn install(&self, path: &Path, repair: bool) -> Result<String>;
   /// The new copy has Phencord, so the one it comes instead of can go.
   fn remove_replaced(&self, new: &Path);
   fn uninstall(&self, path: &Path) -> Result<String>;

   fn check_update(&self) -> Result<UpdateSummary>;
   fn update_itself(&self) -> Result<()>;
   fn open_url(&self, url: &str) -> Result<()>;
}

pub(crate) struct ThisComputer;

impl Computer for ThisComputer {
   type Discord = ValidatedPhoenixTarget;

   fn lock(&self) -> Result<Option<File>> {
      PhencordPaths::resolve()?.lock_for_changes()
   }

   fn snapshot(&self, chosen: Option<&Path>) -> Result<EnvSnapshot> {
      actions::collect_snapshot(chosen)
   }

   fn scan(&self, path: &Path) -> Result<ScanSummary> {
      actions::scan_phoenix_binary(path)
   }

   fn check(&self, path: &Path) -> Result<ValidatedPhoenixTarget> {
      actions::validate_phoenix_target(path)
   }

   fn every_discord(&self) -> Vec<ValidatedPhoenixTarget> {
      actions::every_discord()
   }

   fn close(&self, discord: &ValidatedPhoenixTarget, on_open: impl FnOnce()) -> Result<bool> {
      phencord_processes::close_discord(&discord.canon_exe, on_open)
   }

   fn is_startable(&self, discord: &ValidatedPhoenixTarget) -> bool {
      patcher::is_startable(&discord.canon_exe)
   }

   fn start(&self, discord: &ValidatedPhoenixTarget, safe: bool) -> Result<()> {
      actions::launch_phencord(discord, safe)
   }

   fn download(
      &self,
      on_progress: impl FnMut(&str, u64, Option<u64>),
      before_swap: impl FnOnce() -> Result<()>,
   ) -> Result<PathBuf> {
      actions::download_official_phoenix(on_progress, before_swap)
   }

   fn install(&self, path: &Path, repair: bool) -> Result<String> {
      actions::install_phencord(path, repair)
   }

   fn remove_replaced(&self, new: &Path) {
      actions::remove_replaced(new);
   }

   fn uninstall(&self, path: &Path) -> Result<String> {
      actions::uninstall_phencord(path)
   }

   fn check_update(&self) -> Result<UpdateSummary> {
      actions::check_updates_summary()
   }

   fn update_itself(&self) -> Result<()> {
      actions::self_update_installer()
   }

   fn open_url(&self, url: &str) -> Result<()> {
      actions::open_external_url(url)
   }
}
