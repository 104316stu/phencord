use std::time::SystemTime;

use super::*;

/// A folder of its own for every test.
struct Home {
   root:  PathBuf,
   paths: PhencordPaths,
}

impl Home {
   fn new(name: &str) -> Self {
      let root = std::env::temp_dir().join(format!("phencord-snow-{name}-{}", std::process::id()));
      let _ = fs::remove_dir_all(&root);
      let paths = PhencordPaths::from_root(root.join("home"));
      paths.ensure_dirs().unwrap();
      Self { root, paths }
   }

   /// A picture of the New Year theme.
   fn picture(&self, name: &str) -> PathBuf {
      let theme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../themes/decorations/new-year");
      let path = self.root.join(name);
      fs::copy(theme.join(name), &path).unwrap();
      path
   }

   fn sheet(&self, picture: &Path, size: Size) -> Sheet {
      sheet_of(&self.paths, picture, size).unwrap()
   }
}

impl Drop for Home {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.root);
   }
}

const ICON: &str = "snow-icon-a.webp";
const ICON_SIZE: Size = [22.0, 10.0];
const BAR: &str = "snow-bar.webp";
const BAR_SIZE: Size = [33.0, 18.0];

fn long_ago(days: u64) -> SystemTime {
   SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60)
}

fn make_old(path: &Path, days: u64) {
   let file = fs::File::options().write(true).open(path).unwrap();
   file.set_modified(long_ago(days)).unwrap();
}

fn age_in_days(path: &Path) -> u64 {
   let modified = fs::metadata(path).unwrap().modified().unwrap();
   modified.elapsed().unwrap().as_secs() / (24 * 60 * 60)
}

/// The rows of a picture, they are given in points.
fn rows(picture: &picture::DecodedImage, from: f32, height: f32) -> &[u8] {
   let line = picture.width as usize * 4;
   let at = |points: f32| (points * TEXELS).round() as usize * line;
   &picture.rgba[at(from)..at(from + height)]
}

#[test]
fn every_part_of_every_picture_lies_where_the_sheet_says() {
   let home = Home::new("parts");
   for (name, size, parts) in [(ICON, ICON_SIZE, 1), (BAR, BAR_SIZE, 2)] {
      let picture = home.picture(name);
      let sheet = home.sheet(&picture, size);
      let drawn = picture::load_picture(Path::new(&sheet.path)).unwrap();
      let full = picture::load_picture(&picture).unwrap();
      let snow = Snow::of(&full.rgba, [full.width, full.height], size).unwrap();
      let count = sheet.series.count();
      assert_eq!(drawn.width as usize, snow.width(), "{name}");
      assert_eq!(
         drawn.height as f32,
         count as f32 * sheet.pitch * TEXELS,
         "{name}"
      );
      assert_eq!(
         (sheet.parts.len(), snow.parts.len()),
         (parts, parts),
         "{name}"
      );
      // Whole pixels with nearly every zoom.
      assert_eq!(sheet.pitch % GRID, 0.0, "{name}");
      let (line, wanted) = (snow.width() * 4, snow.parts.clone());
      for (number, picture) in snow.draw().iter().enumerate() {
         for (i, texels) in picture.iter().enumerate() {
            let (part, shown) = (sheet.parts[i], &wanted[i]);
            assert_eq!((part.top, part.height), (shown.top, shown.height), "{name}");
            assert_eq!((part.from - shown.hidden()) % GRID, 0.0, "{name}");
            let hidden = (shown.hidden() * TEXELS) as usize * line;
            let seen = (shown.height * TEXELS) as usize * line;
            let from = number as f32 * sheet.pitch + part.from;
            assert!(
               rows(&drawn, from, part.height) == &texels[hidden..hidden + seen],
               "{name}, picture {number}"
            );
         }
      }
   }
}

#[test]
fn the_stages_are_drawn_once_for_a_picture_and_a_size() {
   let home = Home::new("once");
   let picture = home.picture(ICON);
   let sheet = home.sheet(&picture, ICON_SIZE);
   let file = Path::new(&sheet.path);
   assert!(file.starts_with(folder(&home.paths).unwrap()));
   make_old(file, 3);
   assert_eq!(home.sheet(&picture, ICON_SIZE), sheet);
   assert_eq!(age_in_days(file), 3, "it was drawn again");

   // Shown in another size, and after somebody changed the picture.
   let larger = home.sheet(&picture, [24.0, 11.0]);
   assert_ne!(larger.path, sheet.path);
   make_old(&picture, 5);
   assert_ne!(home.sheet(&picture, ICON_SIZE).path, sheet.path);

   // A file that was only half written, and one that is something else.
   let sheet = home.sheet(&picture, ICON_SIZE);
   let whole = fs::read(&sheet.path).unwrap();
   for broken in [&whole[..20], fs::read(&picture).unwrap().as_slice()] {
      fs::write(&sheet.path, broken).unwrap();
      assert_eq!(home.sheet(&picture, ICON_SIZE), sheet);
      assert!(fs::read(&sheet.path).unwrap() == whole);
   }
}

#[test]
fn what_is_no_snow_has_no_stages() {
   let home = Home::new("none");
   let picture = home.root.join("empty.png");
   fs::write(
      &picture,
      picture::png_of(&[0; 40 * 20 * 4], [40, 20]).unwrap(),
   )
   .unwrap();
   assert!(sheet_of(&home.paths, &picture, ICON_SIZE).is_err());
   fs::write(&picture, "no picture").unwrap();
   assert!(sheet_of(&home.paths, &picture, ICON_SIZE).is_err());
   assert!(sheet_of(&home.paths, &home.root.join("gone.png"), ICON_SIZE).is_err());
   let left = fs::read_dir(home.paths.cache_dir.join(FOLDER));
   assert_eq!(left.map_or(0, Iterator::count), 0);
}

#[test]
fn snow_that_no_graphics_card_can_hold_has_no_stages() {
   let home = Home::new("high");
   let picture = home.root.join("white.png");
   fs::write(
      &picture,
      picture::png_of(&[255; 40 * 20 * 4], [40, 20]).unwrap(),
   )
   .unwrap();
   assert!(sheet_of(&home.paths, &picture, [40.0, 20.0]).is_ok());
   for high in [80.0, 5000.0, 1.0e9, f32::MAX, f32::INFINITY] {
      let sheet = sheet_of(&home.paths, &picture, [high, high / 2.0]);
      assert!(sheet.is_err(), "{high}: {sheet:?}");
   }
   let files = fs::read_dir(home.paths.cache_dir.join(FOLDER)).unwrap();
   assert_eq!(files.count(), 1);
}

#[test]
fn a_picture_that_was_broken_gets_another_chance() {
   let broken = "backgrounds/broken-snow.webp";
   DESK.lock().unwrap().known.push(Known {
      picture: broken.to_owned(),
      size:    ICON_SIZE,
      stages:  Stages::Never,
   });
   assert_eq!(stages(broken, ICON_SIZE), Stages::Never);
   look_again();
   assert!(DESK.lock().unwrap().find(broken, ICON_SIZE).is_none());
}

#[test]
fn the_thread_ends_only_when_nobody_waits() {
   let mut desk = Desk {
      known:      Vec::new(),
      changes:    0,
      parts:      Some(Parts::Here("parts.webp".into())),
      is_drawing: true,
   };
   let wait_for = |desk: &mut Desk, picture: &str| {
      desk.known.push(Known {
         picture: picture.to_owned(),
         size:    ICON_SIZE,
         stages:  Stages::Soon,
      });
   };
   let shown = vec![PathBuf::from("parts.webp")];
   assert_eq!(desk.next_job(false), Some(Job::TidyUp(shown)));
   // While it is tidying up it is still at work, so nobody starts another one,
   // and who comes in that moment is not forgotten.
   assert!(desk.is_drawing);
   wait_for(&mut desk, "late.webp");
   let late = |changes| {
      Some(Job::Draw {
         picture: "late.webp".to_owned(),
         size: ICON_SIZE,
         changes,
      })
   };
   assert_eq!(desk.next_job(true), late(0));
   // While it is drawn the file changes, and somebody asks for it again.
   desk.known.clear();
   desk.changes += 1;
   wait_for(&mut desk, "late.webp");
   desk.done("late.webp", ICON_SIZE, 0, Stages::Never);
   assert_eq!(desk.next_job(true), late(1), "it shows the old picture");
   desk.done("late.webp", ICON_SIZE, 1, Stages::Never);
   assert_eq!(desk.known[0].stages, Stages::Never);
   desk.parts = Some(Parts::Soon);
   assert_eq!(desk.next_job(true), Some(Job::WriteParts));
   desk.parts = Some(Parts::Never);
   assert_eq!(desk.next_job(true), None);
   assert!(!desk.is_drawing);
}

#[test]
fn the_parts_of_the_snowman_are_written_once_and_repaired() {
   let home = Home::new("man");
   let path = parts_of(&home.paths).unwrap();
   let file = Path::new(&*path);
   assert!(fs::read(file).unwrap() == SNOWMAN);
   make_old(file, 3);
   assert_eq!(parts_of(&home.paths).unwrap(), path);
   assert_eq!(age_in_days(file), 3, "it was written again");
   fs::write(file, "broken").unwrap();
   assert_eq!(parts_of(&home.paths).unwrap(), path);
   assert!(fs::read(file).unwrap() == SNOWMAN);
}

#[test]
fn only_old_files_that_nobody_shows_are_removed() {
   let home = Home::new("tidy");
   tidy_up(&home.paths, &[]);
   let folder = folder(&home.paths).unwrap();
   let files = ["shown.png", "old.png", "young.png"].map(|name| folder.join(name));
   for file in &files {
      fs::write(file, "snow").unwrap();
   }
   make_old(&files[0], 9);
   make_old(&files[1], 2);
   tidy_up(&home.paths, &files[..1]);
   assert_eq!(files.each_ref().map(|file| file.exists()), [
      true, false, true
   ]);
}
