use std::sync::Mutex;

use gpui::{
   Bounds,
   Pixels,
   point,
   px,
   size,
};

use crate::{
   MIN_WINDOW_SIZE,
   TITLE_BAR,
   WINDOW_SIZE,
   actions::{
      DetectedInstall,
      EnvSnapshot,
      InstalledBuild,
   },
   opening_bounds,
};

mod model;
mod new_year;
mod picture;
mod window;
mod work;

/// The guard is one for the whole program. Tests that take it or look at it
/// hold this.
static GUARD: Mutex<()> = Mutex::new(());

const HERE: &str = "/here";
const OTHER: &str = "/other";
/// Of the snapshots here, and of the findings about them.
const NUMBER: u64 = 7;

fn install(path: &str, phencord: InstalledBuild) -> DetectedInstall {
   DetectedInstall {
      label: "Discord Development".to_owned(),
      path: path.to_owned(),
      phencord,
      phencord_version: match phencord {
         InstalledBuild::None => None,
         InstalledBuild::Older => Some("0.3.4".to_owned()),
         InstalledBuild::Current => Some("0.3.6".to_owned()),
         InstalledBuild::Newer => Some("0.4.0".to_owned()),
      },
      is_usual: false,
      old_build: None,
      trouble: None,
   }
}

/// The first one is chosen.
fn snapshot(installs: Vec<DetectedInstall>) -> EnvSnapshot {
   EnvSnapshot {
      number: NUMBER,
      version: "0.3.6".to_owned(),
      os: "windows".to_owned(),
      arch: "x86_64".to_owned(),
      was_here: false,
      chosen: installs.first().map(|install| install.path.clone()),
      installs,
   }
}

fn screen(width: f32, height: f32) -> Bounds<Pixels> {
   Bounds::new(point(px(0.0), px(0.0)), size(px(width), px(height)))
}

#[test]
fn the_window_opens_smaller_on_a_small_screen_and_keeps_its_shape() {
   let on = |width, height| opening_bounds(screen(width, height)).size;
   // Without the taskbar.
   assert_eq!(on(1920.0, 1032.0), WINDOW_SIZE);
   assert_eq!(on(1366.0, 720.0), WINDOW_SIZE);
   // 1366x768 at 125 percent.
   let small = on(1093.0, 566.0);
   assert_eq!(small, size(px(719.0), px(518.0)));
   let shape = |size: gpui::Size<Pixels>| size.width / size.height;
   assert!((shape(small) - shape(WINDOW_SIZE)).abs() < 0.01);
   // A monitor that stands upright.
   assert_eq!(on(768.0, 1318.0), size(px(768.0), px(554.0)));
   // The words could not be read in a smaller one.
   assert_eq!(on(800.0, 432.0), MIN_WINDOW_SIZE);
}

#[test]
fn the_whole_window_is_on_the_screen() {
   for (left, top, width, height) in [
      (0.0, 0.0, 1024.0, 720.0),
      (0.0, 0.0, 1093.0, 566.0),
      (0.0, 25.0, 1470.0, 831.0),
      // A second screen on the left, its taskbar is at the top.
      (-1920.0, 48.0, 1920.0, 1032.0),
   ] {
      let free = Bounds::new(point(px(left), px(top)), size(px(width), px(height)));
      let window = opening_bounds(free);
      let (left, right) = (window.left() - free.left(), free.right() - window.right());
      assert!((left - right).abs() < px(1.0), "{free:?}: {window:?}");
      assert!(left >= px(0.0), "{free:?}: {window:?}");
      // The bounds are the ones below the title bar.
      assert!(
         window.top() >= free.top() + TITLE_BAR,
         "{free:?}: {window:?}"
      );
      assert!(window.bottom() <= free.bottom(), "{free:?}: {window:?}");
   }
   // Too small for the window, its title bar stays in sight.
   let tiny = opening_bounds(screen(640.0, 432.0));
   assert_eq!(tiny.origin, point(px(0.0), TITLE_BAR));
}
