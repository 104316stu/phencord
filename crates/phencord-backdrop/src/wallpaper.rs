//! The wallpaper as long as it is shown. Its pixels take as much memory as a
//! whole window of Discord, and once it is drawn nobody needs them. So they go
//! after a while, and come from the file again when the window gets another
//! size.

use std::{
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Arc,
      Mutex,
      MutexGuard,
      PoisonError,
   },
   time::{
      Duration,
      Instant,
   },
};

use anyhow::Result;
#[cfg(any(target_os = "macos", test))]
use phencord_common::BackdropFit;

use crate::picture::{
   DecodedImage,
   load_picture,
};

/// Whoever pulls at a window needs the pixels again and again, after that they
/// stay for so long.
pub(crate) const KEPT_FOR: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub struct Wallpaper {
   path:   PathBuf,
   /// How many pixels the file has, width first.
   #[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
   size:   [u32; 2],
   pixels: Mutex<Pixels>,
}

#[derive(Debug)]
enum Pixels {
   Here {
      picture: Arc<DecodedImage>,
      used:    Instant,
   },
   /// Only the file has them.
   Away,
   /// A thread reads them.
   #[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
   OnTheirWay,
   /// And the file cannot be read any more. That is not tried again, a window
   /// changes its size many times.
   Lost,
}

impl Wallpaper {
   pub fn load(path: &Path) -> Result<Self> {
      let picture = load_picture(path)?;
      log::info!(
         "backdrop: decoded {} ({}x{}, {:.1} MiB RGBA)",
         path.display(),
         picture.width,
         picture.height,
         picture.rgba.len() as f64 / (1024.0 * 1024.0)
      );
      Ok(Self {
         path:   path.to_path_buf(),
         size:   [picture.width, picture.height],
         pixels: Mutex::new(Pixels::here(picture)),
      })
   }

   /// How many pixels it is worth drawing for a window that has so many. With
   /// more than are in the file it would only be larger in memory and not
   /// sharper, so macOS enlarges it instead, as the graphics card would.
   #[cfg(any(target_os = "macos", test))]
   pub(crate) fn pixels_for(&self, window: [u32; 2], fit: BackdropFit) -> [u32; 2] {
      let [across, down] = [0, 1].map(|i| window[i] as f32 / self.size[i].max(1) as f32);
      let larger = match fit {
         BackdropFit::Cover => [across.max(down); 2],
         BackdropFit::Stretch => [across, down],
         // The bars beside it have sharp edges.
         BackdropFit::Contain => [1.0; 2],
      };
      [0, 1].map(|i| (window[i] as f32 / larger[i].max(1.0)).round().max(1.0) as u32)
   }

   /// Its pixels, from the file if they are away. `None` when that is gone.
   #[cfg_attr(
      not(any(target_os = "macos", target_os = "windows", test)),
      allow(dead_code)
   )]
   pub(crate) fn picture(&self) -> Option<Arc<DecodedImage>> {
      // No `if let`, that would keep the lock while it reads.
      if matches!(*self.pixels(), Pixels::Away | Pixels::OnTheirWay) {
         self.read();
      }
      self.pixels().take_for_use()
   }

   /// The same for whoever cannot wait. While they are away he gets `None`, a
   /// thread reads them and then calls `back`.
   #[cfg(any(target_os = "windows", test))]
   pub(crate) fn picture_at_once(self: &Arc<Self>, back: fn()) -> Option<Arc<DecodedImage>> {
      let mut pixels = self.pixels();
      if let Pixels::Away = *pixels {
         let wallpaper = Arc::clone(self);
         let reader = std::thread::Builder::new()
            .name("phencord-wallpaper".to_owned())
            .spawn(move || {
               wallpaper.read();
               back();
            });
         match reader {
            Ok(_) => *pixels = Pixels::OnTheirWay,
            Err(e) => log::warn!("backdrop: the wallpaper cannot be read again: {e}"),
         }
      }
      pixels.take_for_use()
   }

   /// Lets the pixels go when nobody has used them for a while.
   #[cfg_attr(
      not(any(target_os = "macos", target_os = "windows", test)),
      allow(dead_code)
   )]
   pub(crate) fn rest(&self, now: Instant) {
      let mut pixels = self.pixels();
      if let Pixels::Here { used, .. } = *pixels {
         if now.saturating_duration_since(used) >= KEPT_FOR {
            *pixels = Pixels::Away;
         }
      }
   }

   fn read(&self) {
      // Without the lock, it takes a tenth of a second.
      let read = load_picture(&self.path);
      *self.pixels() = read.map_or_else(
         |e| {
            log::warn!("backdrop: the wallpaper stays as it is drawn: {e:#}");
            Pixels::Lost
         },
         Pixels::here,
      );
   }

   fn pixels(&self) -> MutexGuard<'_, Pixels> {
      self.pixels.lock().unwrap_or_else(PoisonError::into_inner)
   }
}

impl Pixels {
   fn here(picture: DecodedImage) -> Self {
      Self::Here {
         picture: Arc::new(picture),
         used:    Instant::now(),
      }
   }

   fn take_for_use(&mut self) -> Option<Arc<DecodedImage>> {
      let Self::Here { picture, used } = self else {
         return None;
      };
      *used = Instant::now();
      Some(Arc::clone(picture))
   }
}

#[cfg(test)]
mod tests {
   use std::{
      fs,
      sync::atomic::{
         AtomicUsize,
         Ordering,
      },
   };

   use super::*;
   use crate::picture::png_of;

   /// A wallpaper in a file of its own.
   fn wallpaper(name: &str) -> (PathBuf, Arc<Wallpaper>) {
      let name = format!("phencord-wallpaper-{name}-{}.png", std::process::id());
      let path = std::env::temp_dir().join(name);
      let rgba = [10, 20, 30, 255].repeat(4 * 3);
      fs::write(&path, png_of(&rgba, [4, 3]).unwrap()).unwrap();
      let wallpaper = Wallpaper::load(&path).unwrap();
      (path, Arc::new(wallpaper))
   }

   fn is_here(wallpaper: &Wallpaper) -> bool {
      matches!(*wallpaper.pixels(), Pixels::Here { .. })
   }

   fn later(than: Duration) -> Instant {
      Instant::now() + than
   }

   #[test]
   fn pixels_go_after_a_while_and_come_from_the_file_again() {
      let (path, wallpaper) = wallpaper("again");
      let first = wallpaper.picture().unwrap();
      wallpaper.rest(Instant::now());
      assert!(is_here(&wallpaper), "somebody pulls at the window");
      let weak = Arc::downgrade(&first);
      drop(first);
      wallpaper.rest(later(KEPT_FOR));
      assert!(weak.upgrade().is_none(), "nobody needs them");

      let again = wallpaper.picture().unwrap();
      assert_eq!((again.width, again.height), (4, 3));
      assert_eq!(again.rgba, [10, 20, 30, 255].repeat(12));
      assert!(is_here(&wallpaper));
      let _ = fs::remove_file(path);
   }

   #[test]
   fn who_cannot_wait_is_told_when_the_pixels_are_back() {
      static TOLD: AtomicUsize = AtomicUsize::new(0);
      fn back() {
         TOLD.fetch_add(1, Ordering::SeqCst);
      }
      let (path, wallpaper) = wallpaper("told");
      assert!(wallpaper.picture_at_once(back).is_some());
      wallpaper.rest(later(KEPT_FOR));
      let mut asked = 0;
      let deadline = later(Duration::from_secs(20));
      while wallpaper.picture_at_once(back).is_none() || TOLD.load(Ordering::SeqCst) == 0 {
         asked += 1;
         assert!(Instant::now() < deadline, "they never came");
         std::thread::yield_now();
      }
      assert!(asked > 0, "it has waited for the file");
      assert_eq!(TOLD.load(Ordering::SeqCst), 1, "one thread is enough");
      let _ = fs::remove_file(path);
   }

   #[test]
   fn a_window_gets_no_more_pixels_than_the_file_has() {
      let of = |size: [u32; 2], window: [u32; 2], fit: BackdropFit| {
         let wallpaper = Wallpaper {
            path: PathBuf::new(),
            size,
            pixels: Mutex::new(Pixels::Away),
         };
         wallpaper.pixels_for(window, fit)
      };
      let file = [2560, 1440];
      // A small window is drawn as sharp as it is.
      assert_eq!(of(file, [2000, 1300], BackdropFit::Cover), [2000, 1300]);
      // The whole height of the file, and as much of its width as is seen.
      assert_eq!(of(file, [2560, 1600], BackdropFit::Cover), [2304, 1440]);
      assert_eq!(of(file, [5120, 2880], BackdropFit::Cover), file);
      assert_eq!(of(file, [5120, 1440], BackdropFit::Cover), [2560, 720]);
      assert_eq!(of(file, [1000, 2880], BackdropFit::Cover), [500, 1440]);
      assert_eq!(of(file, [5120, 1000], BackdropFit::Stretch), [2560, 1000]);
      assert_eq!(of(file, [5120, 2880], BackdropFit::Contain), [5120, 2880]);
      assert_eq!(of([1, 1], [900, 700], BackdropFit::Cover), [1, 1]);
      assert_eq!(of(file, [1, 1], BackdropFit::Stretch), [1, 1]);
   }

   #[test]
   fn a_file_that_is_gone_is_looked_for_once() {
      fn never() {
         panic!("there is nothing to tell");
      }
      let (path, wallpaper) = wallpaper("gone");
      fs::remove_file(&path).unwrap();
      assert!(wallpaper.picture().is_some(), "it still has them");
      wallpaper.rest(later(KEPT_FOR));
      assert!(wallpaper.picture().is_none());

      // Also when there is a file again: a new wallpaper has gone up by then.
      fs::write(&path, png_of(&[0; 4], [1, 1]).unwrap()).unwrap();
      assert!(wallpaper.picture().is_none());
      assert!(wallpaper.picture_at_once(never).is_none());
      let _ = fs::remove_file(path);
   }
}
