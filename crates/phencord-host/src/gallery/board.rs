//! The pictures of the board at the top of the Phencord page: the painted
//! board, and the bird that is strung on it. Discord reads pictures from files,
//! so they are written into the cache once.

use std::{
   fs,
   path::PathBuf,
   sync::{
      OnceLock,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use anyhow::{
   Context,
   Result,
};
use phencord_common::{
   PhencordPaths,
   private_file::write_private_atomic,
};

/// Goes up with every new drawing, Discord remembers a picture by its path.
const VERSION: u32 = 1;
const FOLDER: &str = "board";
const BOARD: &[u8] = include_bytes!("../../../../assets/settings/board.webp");
const BIRD: &[u8] = include_bytes!("../../../../assets/settings/bird.webp");
/// The same bird around New Year, in a knitted hat.
const BIRD_IN_HAT: &[u8] = include_bytes!("../../../../assets/settings/bird-hat.webp");

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Pictures {
   pub(crate) board: PathBuf,
   pub(crate) bird:  PathBuf,
}

static PICTURES: OnceLock<Pictures> = OnceLock::new();
static ASKED: AtomicBool = AtomicBool::new(false);

/// `None` until a thread has written them, then it calls `refresh`. Never waits
/// for the disk.
pub(crate) fn pictures(paths: &PhencordPaths, refresh: fn()) -> Option<&'static Pictures> {
   let ready = PICTURES.get();
   if ready.is_none() && !ASKED.swap(true, Ordering::AcqRel) {
      let paths = paths.clone();
      let work = move || {
         match unpack(&paths, crate::holiday::is_now()) {
            Ok(pictures) => {
               let _ = PICTURES.set(pictures);
               refresh();
            },
            Err(e) => log::warn!("settings: the board has no picture: {e:#}"),
         }
      };
      let thread = std::thread::Builder::new().name("phencord-board".to_owned());
      if let Err(e) = thread.spawn(work) {
         log::warn!("settings: the board has no picture: {e}");
      }
   }
   ready
}

fn unpack(paths: &PhencordPaths, holidays: bool) -> Result<Pictures> {
   let folder = paths
      .contained_cache_path(FOLDER)
      .context("the cache folder is somewhere else")?;
   fs::create_dir_all(&folder)?;
   let write = |name: &str, bytes: &[u8]| -> Result<PathBuf> {
      let path = folder.join(format!("{name}-{VERSION}.webp"));
      if !fs::read(&path).is_ok_and(|have| have == bytes) {
         write_private_atomic(&path, bytes)?;
      }
      Ok(path)
   };
   Ok(Pictures {
      board: write("board", BOARD)?,
      bird:  if holidays {
         write("bird-in-hat", BIRD_IN_HAT)?
      } else {
         write("bird", BIRD)?
      },
   })
}

#[cfg(test)]
#[path = "board_tests.rs"]
mod tests;
