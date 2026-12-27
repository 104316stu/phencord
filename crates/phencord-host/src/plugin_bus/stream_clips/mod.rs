//! `streamClips`: keeps the last minutes of the screen shares the user
//! watches and saves them as clips, on Windows `x86_64` only.
//!
//! Discord's own clips don't record the picture of somebody else's stream.
//! Each picture it is about to draw comes by here first, is encoded on the
//! graphics card and stays in memory. A shortcut writes a file that Discord's
//! clips page can show. Cameras are left out, and there is no sound: Discord
//! lets people say whether their voice may be in clips.

use std::sync::atomic::{
   AtomicBool,
   AtomicU32,
   Ordering,
};

use serde::Deserialize;

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod details;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod encoder;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub(super) mod hooks;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod kept;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod keys;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod mp4;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod preview;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod recorder;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod save;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod streams;

pub(crate) const STREAM_CLIPS_PLUGIN_ID: &str = "streamClips";
pub(crate) const STREAM_CLIPS_PANEL_ID: &str = "streamClipsState";

const MIN_SECONDS: u32 = 15;
const MAX_SECONDS: u32 = 300;

#[derive(Deserialize)]
struct Snapshot {
   seconds:  u32,
   /// Which of the shortcuts in `keys`.
   shortcut: u32,
}

/// The plugin is on.
static WANTED: AtomicBool = AtomicBool::new(false);
static SECONDS: AtomicU32 = AtomicU32::new(0);
static SHORTCUT: AtomicU32 = AtomicU32::new(0);

/// Takes over what the plugin says. `true` if the hooks may be missing.
pub(crate) fn set_stream_clips(json: &str) -> bool {
   let Ok(told) = serde_json::from_str::<Snapshot>(json) else {
      return false;
   };
   SECONDS.store(
      told.seconds.clamp(MIN_SECONDS, MAX_SECONDS),
      Ordering::Relaxed,
   );
   SHORTCUT.store(told.shortcut, Ordering::Relaxed);
   !WANTED.swap(true, Ordering::AcqRel)
}

pub(crate) fn clear_stream_clips() {
   if WANTED.swap(false, Ordering::AcqRel) {
      #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
      streams::end_all();
   }
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
fn is_wanted() -> bool {
   WANTED.load(Ordering::Acquire)
}
