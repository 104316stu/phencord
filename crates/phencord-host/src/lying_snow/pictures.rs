//! The pictures of growing snow and of the snowman. A theme has one picture, of
//! a full pile. A thread draws all stages of it once and keeps them in
//! `cache/snow`. The parts of the snowman come with Phencord.
#![forbid(unsafe_code)]

use std::{
   collections::hash_map::DefaultHasher,
   fs,
   hash::{
      Hash,
      Hasher,
   },
   panic::catch_unwind,
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Arc,
      Mutex,
      PoisonError,
   },
   time::Duration,
};

use anyhow::{
   Context,
   Result,
   anyhow,
   ensure,
};
use phencord_backdrop::{
   picture,
   snow_stages::{
      Series,
      Snow,
      TEXELS,
   },
};
use phencord_common::{
   PhencordPaths,
   private_file::{
      FileStamp,
      write_private_atomic,
   },
};

/// Goes up when the stages look different, Discord remembers a picture by its
/// path.
const VERSION: u32 = 6;
const FOLDER: &str = "snow";
/// Pictures lie one below the other, and every one begins at a multiple of so
/// many points. Those are whole pixels on nearly every screen and with nearly
/// every zoom, so Discord does not move one of them by a part of a pixel.
const GRID: f32 = 20.0;
const SNOWMAN: &[u8] = include_bytes!("../../../../assets/snowman-parts.webp");
/// No theme has more pictures of snow. The rest is stretched.
const MOST_PICTURES: usize = 64;
/// Another Discord may still show files that are younger.
const KEPT_FOR: Duration = Duration::from_secs(24 * 60 * 60);

/// A file with all pictures of a pile, see [`snow_stages`]. Lengths are points.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sheet {
   pub(crate) path:   String,
   pub(crate) series: Series,
   pub(crate) parts:  Vec<SheetPart>,
   /// From one picture to the next.
   pub(crate) pitch:  f32,
}

/// A part of every picture, they are shown one below the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SheetPart {
   /// Where it begins in the element, and how high it is.
   pub(crate) top:    f32,
   pub(crate) height: f32,
   /// Where it begins in the first picture of the file.
   pub(crate) from:   f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Stages {
   /// They are drawn right now, a new frame follows.
   Soon,
   /// There are none, the picture has to be stretched.
   Never,
   Here(Arc<Sheet>),
}

/// A picture somebody asked for.
struct Known {
   picture: String,
   size:    Size,
   stages:  Stages,
}

/// How many points high a picture is shown, and how far below its upper side
/// the edge is that the snow lies on.
pub(crate) type Size = [f32; 2];

/// The file with the parts of the snowman.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Parts {
   Soon,
   Never,
   Here(Arc<str>),
}

struct Desk {
   known:      Vec<Known>,
   /// How often theme files have changed.
   changes:    u64,
   /// `None` until somebody asks for them.
   parts:      Option<Parts>,
   is_drawing: bool,
}

/// What the thread does next.
#[derive(Debug, PartialEq)]
enum Job {
   WriteParts,
   Draw {
      picture: String,
      size:    Size,
      /// [`Desk::changes`] when somebody asked for it.
      changes: u64,
   },
   /// These files stay, old ones that are not here go.
   TidyUp(Vec<PathBuf>),
}

static DESK: Mutex<Desk> = Mutex::new(Desk {
   known:      Vec::new(),
   changes:    0,
   parts:      None,
   is_drawing: false,
});

/// The stages of a picture. Never waits for the disk.
pub(crate) fn stages(picture: &str, size: Size) -> Stages {
   let mut desk = DESK.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(known) = desk.find(picture, size) {
      return known.stages.clone();
   }
   if desk.known.len() >= MOST_PICTURES {
      return Stages::Never;
   }
   desk.known.push(Known {
      picture: picture.to_owned(),
      size,
      stages: Stages::Soon,
   });
   if !desk.start() {
      desk.known.last_mut().expect("just pushed").stages = Stages::Never;
      return Stages::Never;
   }
   Stages::Soon
}

/// Theme files have changed, so a picture may be another one now. The files of
/// the others are still there.
pub(crate) fn look_again() {
   let mut desk = DESK.lock().unwrap_or_else(PoisonError::into_inner);
   desk.known.clear();
   desk.changes += 1;
}

/// The parts of the snowman. Never waits for the disk.
pub(crate) fn snowman() -> Parts {
   let mut desk = DESK.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(parts) = &desk.parts {
      return parts.clone();
   }
   desk.parts = Some(Parts::Soon);
   if !desk.start() {
      desk.parts = Some(Parts::Never);
      return Parts::Never;
   }
   Parts::Soon
}

impl Desk {
   fn find(&mut self, picture: &str, size: Size) -> Option<&mut Known> {
      self
         .known
         .iter_mut()
         .find(|known| known.size == size && known.picture == picture)
   }

   /// The files that are shown.
   fn used(&self) -> Vec<PathBuf> {
      let sheets = self.known.iter().filter_map(|known| {
         match &known.stages {
            Stages::Here(sheet) => Some(PathBuf::from(&sheet.path)),
            _ => None,
         }
      });
      let parts = match &self.parts {
         Some(Parts::Here(path)) => Some(PathBuf::from(&**path)),
         _ => None,
      };
      sheets.chain(parts).collect()
   }

   /// `None` when nothing is left to do, then nobody draws any more.
   fn next_job(&mut self, is_tidy: bool) -> Option<Job> {
      if self.parts == Some(Parts::Soon) {
         return Some(Job::WriteParts);
      }
      let mut waiting = self
         .known
         .iter()
         .filter(|known| known.stages == Stages::Soon);
      if let Some(known) = waiting.next() {
         return Some(Job::Draw {
            picture: known.picture.clone(),
            size:    known.size,
            changes: self.changes,
         });
      }
      // Whoever asks meanwhile waits, or he might get a file that is about to
      // go.
      if !is_tidy {
         return Some(Job::TidyUp(self.used()));
      }
      self.is_drawing = false;
      None
   }

   /// Puts away what was drawn. When theme files have changed meanwhile it may
   /// show the old picture, and whoever asks for the new one still waits.
   fn done(&mut self, picture: &str, size: Size, changes: u64, stages: Stages) {
      if self.changes != changes {
         return;
      }
      if let Some(known) = self.find(picture, size) {
         known.stages = stages;
      }
   }

   /// Whether somebody draws now.
   fn start(&mut self) -> bool {
      if !self.is_drawing {
         let thread = std::thread::Builder::new().name("phencord-snow".to_owned());
         match thread.spawn(draw_all) {
            Ok(_) => self.is_drawing = true,
            Err(e) => log::warn!("snow: it does not grow smoothly: {e}"),
         }
      }
      self.is_drawing
   }
}

/// Draws until nobody waits any more.
fn draw_all() {
   let paths = PhencordPaths::resolve();
   let desk = || DESK.lock().unwrap_or_else(PoisonError::into_inner);
   let mut is_tidy = false;
   loop {
      let Some(job) = desk().next_job(is_tidy) else {
         return;
      };
      let paths = paths.as_ref().map_err(|e| anyhow!("no folder: {e:#}"));
      match job {
         Job::WriteParts => {
            let parts = match paths.and_then(parts_of) {
               Ok(path) => Parts::Here(path),
               Err(e) => {
                  log::warn!("snow: the snowman does not move: {e:#}");
                  Parts::Never
               },
            };
            desk().parts = Some(parts);
         },
         Job::Draw {
            picture,
            size,
            changes,
         } => {
            // Without a sheet the snow is still there, without a thread it
            // would wait for good.
            let draw = |paths| {
               catch_unwind(|| sheet_of(paths, Path::new(&picture), size))
                  .unwrap_or_else(|_| Err(anyhow!("it cannot be drawn")))
            };
            let stages = match paths.and_then(draw) {
               Ok(sheet) => Stages::Here(Arc::new(sheet)),
               Err(e) => {
                  log::warn!("snow: {picture} does not grow smoothly: {e:#}");
                  Stages::Never
               },
            };
            desk().done(&picture, size, changes, stages);
         },
         Job::TidyUp(used) => {
            if let Ok(paths) = paths {
               tidy_up(paths, &used);
            }
            is_tidy = true;
            continue;
         },
      }
      crate::ui_tap::request_theme_repaint();
   }
}

/// Where the pictures are kept.
fn folder(paths: &PhencordPaths) -> Result<PathBuf> {
   let folder = paths
      .contained_cache_path(FOLDER)
      .context("the cache folder is somewhere else")?;
   fs::create_dir_all(&folder)?;
   Ok(folder)
}

/// The file with the parts of the snowman, written if it is not there yet.
fn parts_of(paths: &PhencordPaths) -> Result<Arc<str>> {
   let mut name = DefaultHasher::new();
   (VERSION, SNOWMAN).hash(&mut name);
   let path = folder(paths)?.join(format!("{:016x}.webp", name.finish()));
   if fs::read(&path).ok().as_deref() != Some(SNOWMAN) {
      write_private_atomic(&path, SNOWMAN)?;
   }
   Ok(path.to_str().context("it has a strange path")?.into())
}

/// The file with all stages of `picture`, drawn if it is not there yet.
fn sheet_of(paths: &PhencordPaths, picture: &Path, size: Size) -> Result<Sheet> {
   let stamp = FileStamp::from_metadata(&fs::metadata(picture)?).context("it has no date")?;
   let mut name = DefaultHasher::new();
   (VERSION, picture, size.map(f32::to_bits)).hash(&mut name);
   (stamp.len, stamp.mtime_secs, stamp.mtime_nanos).hash(&mut name);
   let path = folder(paths)?.join(format!("{:016x}.png", name.finish()));
   let full = picture::load_picture(picture)?;
   let snow = Snow::of(&full.rgba, [full.width, full.height], size)
      .context("there is no snow on it, or too much")?;
   // Every part begins on the grid, and so does the next picture.
   let mut pitch = 0.0;
   let mut starts = Vec::new();
   for part in &snow.parts {
      starts.push(pitch);
      pitch += (part.rows as f32 / TEXELS / GRID).ceil() * GRID;
   }
   let parts = std::iter::zip(&snow.parts, &starts).map(|(part, start)| {
      SheetPart {
         top:    part.top,
         height: part.height,
         from:   start + part.hidden(),
      }
   });
   let sheet = Sheet {
      path: path.to_str().context("it has a strange path")?.to_owned(),
      series: snow.series,
      parts: parts.collect(),
      pitch,
   };
   let line = snow.width() * 4;
   let texels = |points: f32| (points * TEXELS) as usize;
   let limits = (
      picture::MAX_DECORATION_FILE_BYTES,
      picture::MAX_DECORATION_DIMENSION,
   );
   // Larger ones do not fit into the memory of every graphics card.
   let rows = snow.series.count() as usize * texels(pitch);
   ensure!(rows <= limits.1 as usize, "it is too high");
   let whole = [snow.width() as u32, rows as u32];
   let is_there = picture::check_picture_header(&path, limits.0, limits.1)
      .is_ok_and(|(width, height)| [width, height] == whole);
   if !is_there {
      let mut rgba = vec![0; line * whole[1] as usize];
      let places = rgba.chunks_exact_mut(line * texels(pitch));
      for (picture, place) in std::iter::zip(snow.draw(), places) {
         for (part, &start) in std::iter::zip(picture, &starts) {
            place[line * texels(start)..][..part.len()].copy_from_slice(&part);
         }
      }
      let png = picture::png_of(&rgba, whole)?;
      ensure!(png.len() as u64 <= limits.0, "it is too large");
      write_private_atomic(&path, &png)?;
   }
   Ok(sheet)
}

/// Removes what other themes and older versions have left there.
fn tidy_up(paths: &PhencordPaths, used: &[PathBuf]) {
   let Some(folder) = paths.contained_cache_path(FOLDER) else {
      return;
   };
   for file in fs::read_dir(folder).into_iter().flatten().flatten() {
      let is_old = file
         .metadata()
         .and_then(|meta| meta.modified())
         .is_ok_and(|then| then.elapsed().is_ok_and(|age| age > KEPT_FOR));
      let path = file.path();
      if is_old && !used.contains(&path) {
         let _ = fs::remove_file(path);
      }
   }
}

#[cfg(test)]
#[path = "pictures_tests.rs"]
mod tests;
