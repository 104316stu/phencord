use std::sync::{
   Mutex,
   atomic::AtomicUsize,
};

use phencord_backdrop::DecodedImage;
use phencord_themes::{
   Color,
   built_in::NEW_YEAR,
   css::ModeSheet,
};

use super::{
   own::DEFAULT,
   *,
};

static GALLERY_TEST_LOCK: Mutex<()> = Mutex::new(());
static FOLDER_SEQ: AtomicU64 = AtomicU64::new(0);

/// A folder that is gone after the test.
struct Folder(PathBuf);

impl Folder {
   fn new(name: &str) -> Self {
      let seq = FOLDER_SEQ.fetch_add(1, Ordering::Relaxed);
      let path = std::env::temp_dir().join(format!("phencord-{name}-{}-{seq}", std::process::id()));
      let _ = fs::remove_dir_all(&path);
      fs::create_dir_all(&path).expect("folder");
      Self(path)
   }

   fn paths(&self) -> PhencordPaths {
      let paths = PhencordPaths::from_root(self.0.clone());
      paths.ensure_dirs().expect("dirs");
      paths
   }
}

impl Drop for Folder {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
   }
}

fn png_bytes(_width: u32, _height: u32, rgb: [u8; 3]) -> Vec<u8> {
   phencord_backdrop::card::draw_free_nail(rgb).expect("png")
}

fn solid_decoded(width: u32, height: u32, rgb: [u8; 3]) -> DecodedImage {
   let mut rgba = Vec::with_capacity((width * height * 4) as usize);
   for _ in 0..(width * height) {
      rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
   }
   DecodedImage {
      width,
      height,
      rgba,
   }
}

fn noise_decoded(width: u32, height: u32) -> DecodedImage {
   let mut state = 0x1234_5678_9ABC_DEF0_u64;
   let mut next_u8 = || {
      state = state
         .wrapping_mul(6_364_136_223_846_793_005)
         .wrapping_add(1_442_695_040_888_963_407);
      (state >> 56) as u8
   };
   let mut rgba = Vec::with_capacity((width * height * 4) as usize);
   for _ in 0..(width * height) {
      rgba.extend_from_slice(&[next_u8(), next_u8(), next_u8(), 255]);
   }
   DecodedImage {
      width,
      height,
      rgba,
   }
}

#[test]
fn default_hangs_first_and_new_year_follows_only_in_the_holidays() {
   let files = |holidays| -> Vec<String> {
      own_entries(true, holidays)
         .into_iter()
         .map(|entry| entry.file)
         .collect()
   };
   let (usual, in_holidays) = (files(false), files(true));
   assert_eq!(usual[0], DEFAULT);
   assert_eq!(in_holidays[0], DEFAULT);
   assert!(
      usual[1..]
         .iter()
         .eq(BUILT_IN.iter().map(|theme| theme.file))
   );
   assert_eq!(in_holidays[1], NEW_YEAR);
   assert_ne!(usual[1], NEW_YEAR);
   assert!(
      in_holidays[2..]
         .iter()
         .eq(usual[1..].iter().filter(|file| *file != NEW_YEAR))
   );
}

/// Its card shows Discord's own colors in both modes, with and without
/// wallpapers, and whatever theme files the user has.
#[test]
fn default_is_drawn_in_the_colors_of_discord_and_stands_in_the_first_group() {
   let folder = Folder::new("gallery-default");
   let paths = folder.paths();
   fs::write(
      paths.themes_dir.join("default.theme.css"),
      ":root { --background-primary: #ff0000; }",
   )
   .unwrap();
   for (supports_wallpaper, first) in [(true, Group::Wallpapers), (false, Group::Colors)] {
      let list = list_for(&paths, supports_wallpaper);
      let defaults: Vec<_> = list
         .iter()
         .filter(|entry| entry.kind == Kind::Default)
         .collect();
      assert_eq!(defaults, [&list[0]]);
      assert_eq!(list[0].name, "Default");
      assert_eq!(list[0].group, first);
      let own = list
         .iter()
         .find(|entry| entry.file == "default.theme.css")
         .expect("the user's file keeps its own card");
      assert_eq!((own.kind, own.group), (Kind::Theme, Group::Yours));

      let card = |mode| plan_for(&paths, &list[0], mode, supports_wallpaper).unwrap();
      for mode in [ThemeMode::Dark, ThemeMode::Light] {
         let plan = card(mode);
         assert_eq!(plan.look, look::of_discord(mode));
         assert_eq!((plan.look.cover, plan.look.dim), (1.0, 0.0));
         assert!(plan.wallpaper.is_none());
      }
      assert_ne!(card(ThemeMode::Dark).key, card(ThemeMode::Light).key);
   }
}

#[test]
fn a_name_that_is_taken_gets_a_number() {
   let folder = Folder::new("free-name");
   assert_eq!(free_name(&folder.0, "sea.theme.css"), "sea.theme.css");
   fs::write(folder.0.join("sea.theme.css"), "").expect("file");
   assert_eq!(free_name(&folder.0, "sea.theme.css"), "sea-2.theme.css");
   fs::write(folder.0.join("sea-2.theme.css"), "").expect("file");
   assert_eq!(free_name(&folder.0, "sea.theme.css"), "sea-3.theme.css");
   // A theme of the user never hides one of Phencord.
   assert_eq!(
      free_name(&folder.0, "blue-hour.theme.css"),
      "blue-hour-2.theme.css"
   );
   // Names without dots also increment cleanly.
   fs::write(folder.0.join("plain"), "").expect("file");
   assert_eq!(free_name(&folder.0, "plain"), "plain-2");
   // In `backgrounds`, built-in theme names are not reserved.
   let bg = folder.0.join("backgrounds");
   fs::create_dir_all(&bg).expect("bg");
   assert_eq!(free_name(&bg, "blue-hour.theme.css"), "blue-hour.theme.css");
}

#[test]
fn list_groups_builtin_user_themes_and_unused_pictures_and_caps_at_60() {
   let folder = Folder::new("gallery-list");
   let paths = folder.paths();

   // User theme with `@name`, user theme without `@name`, non-theme file,
   // subdirectory, and unpacked copy of a built-in theme (must not duplicate).
   fs::write(
      paths.themes_dir.join("custom.theme.css"),
      "/**\n * @name Sunset Glass\n */\n.theme-dark { --phencord-bg-image: \"backgrounds/taken.png\"; }\n",
   )
   .unwrap();
   fs::write(
      paths.themes_dir.join("plain.theme.css"),
      ":root { --accent: #ff5500; }\n",
   )
   .unwrap();
   fs::write(paths.themes_dir.join("notes.txt"), "ignore me").unwrap();
   fs::create_dir_all(paths.themes_dir.join("subdir.theme.css")).unwrap();
   unpack(&paths, "blue-hour.theme.css").unwrap();

   // Pictures: one used by `custom.theme.css`, one used by built-in
   // `blue-hour.theme.css`, one unused, one dotfile, one non-picture.
   let img = png_bytes(8, 8, [40, 120, 200]);
   fs::write(paths.backgrounds_dir.join("taken.png"), &img).unwrap();
   fs::write(paths.backgrounds_dir.join("unused_photo.PNG"), &img).unwrap();
   fs::write(paths.backgrounds_dir.join(".hidden.png"), &img).unwrap();
   fs::write(paths.backgrounds_dir.join("readme.txt"), "not a picture").unwrap();

   let entries = list_for(&paths, true);

   // Every built-in appears once in its proper group.
   let builtin_wall = BUILT_IN.iter().filter(|t| t.wallpaper.is_some()).count();
   let builtin_col = BUILT_IN.iter().filter(|t| t.wallpaper.is_none()).count();
   assert_eq!(
      entries
         .iter()
         .filter(|e| e.group == Group::Wallpapers && e.kind == Kind::Theme)
         .count(),
      builtin_wall
   );
   assert_eq!(
      entries
         .iter()
         .filter(|e| e.group == Group::Colors && e.kind == Kind::Theme)
         .count(),
      builtin_col
   );
   // Unpacked built-in does not appear again under Yours.
   assert_eq!(
      entries
         .iter()
         .filter(|e| e.file == "blue-hour.theme.css")
         .count(),
      1
   );

   let yours: Vec<&Entry> = entries.iter().filter(|e| e.group == Group::Yours).collect();
   assert_eq!(yours.len(), 3, "yours={yours:?}");
   assert!(yours.iter().any(|e| {
      e.file == "custom.theme.css" && e.name == "Sunset Glass" && e.kind == Kind::Theme
   }));
   assert!(
      yours
         .iter()
         .any(|e| { e.file == "plain.theme.css" && e.name == "plain" && e.kind == Kind::Theme })
   );
   assert!(yours.iter().any(|e| {
      e.file == "unused_photo.PNG" && e.name == "Unused photo" && e.kind == Kind::Picture
   }));
   assert!(!yours.iter().any(|e| e.file == "taken.png"));
   assert!(!yours.iter().any(|e| e.file == "blue-hour.webp"));
   assert!(!yours.iter().any(|e| e.file == ".hidden.png"));

   // Once a theme claims `unused_photo.PNG` (even in light mode only), it
   // disappears from pictures in `list`.
   fs::write(
      paths.themes_dir.join("claim-light.theme.css"),
      ".theme-light { --phencord-bg-image: \"backgrounds/unused_photo.PNG\"; }\n",
   )
   .unwrap();
   let after_claim = list_for(&paths, true);
   assert!(
      !after_claim
         .iter()
         .any(|e| e.file == "unused_photo.PNG" && e.kind == Kind::Picture)
   );

   // Cap of 60 files per folder.
   let big = Folder::new("gallery-cap");
   let big_paths = big.paths();
   for i in 0..70usize {
      fs::write(
         big_paths.themes_dir.join(format!("t{i:02}.theme.css")),
         ":root { --accent: #112233; }\n",
      )
      .unwrap();
      fs::write(big_paths.backgrounds_dir.join(format!("p{i:02}.png")), &img).unwrap();
   }
   let capped = list_for(&big_paths, true);
   let user_themes: Vec<&Entry> = capped
      .iter()
      .filter(|e| e.group == Group::Yours && e.kind == Kind::Theme)
      .collect();
   let user_pics: Vec<&Entry> = capped
      .iter()
      .filter(|e| e.group == Group::Yours && e.kind == Kind::Picture)
      .collect();
   assert_eq!(user_themes.len(), MAX_FILES);
   assert_eq!(user_pics.len(), MAX_FILES);
   assert_eq!(user_themes.first().unwrap().file, "t00.theme.css");
   assert_eq!(user_themes.last().unwrap().file, "t59.theme.css");
   assert_eq!(user_pics.first().unwrap().file, "p00.png");
   assert_eq!(user_pics.last().unwrap().file, "p59.png");
}

#[test]
fn unpack_writes_missing_files_preserves_user_edits_and_stays_in_root() {
   let folder = Folder::new("gallery-unpack");
   let paths = folder.paths();

   // Non-built-in is a safe no-op.
   unpack(&paths, "not-a-builtin.theme.css").unwrap();
   unpack(&paths, "../escape.theme.css").unwrap();
   assert!(!paths.themes_dir.join("not-a-builtin.theme.css").exists());

   // Unpacks both theme CSS and wallpaper for a built-in theme.
   unpack(&paths, "blue-hour.theme.css").unwrap();
   let theme_file = paths.themes_dir.join("blue-hour.theme.css");
   let wall_file = paths.backgrounds_dir.join("blue-hour.webp");
   assert!(theme_file.is_file());
   assert!(wall_file.is_file());

   // Does not overwrite user edits to either the CSS or the wallpaper.
   fs::write(&theme_file, "/* user edit */").unwrap();
   fs::write(&wall_file, b"custom-wall").unwrap();
   unpack(&paths, "blue-hour.theme.css").unwrap();
   assert_eq!(fs::read_to_string(&theme_file).unwrap(), "/* user edit */");
   assert_eq!(fs::read(&wall_file).unwrap(), b"custom-wall");

   // Refuses to write outside Phencord root when `themes/` is a symlink out.
   #[cfg(unix)]
   {
      let escape = Folder::new("gallery-unpack-escape");
      let outside = Folder::new("gallery-unpack-outside");
      let esc_paths = PhencordPaths::from_root(escape.0.clone());
      std::os::unix::fs::symlink(&outside.0, &esc_paths.themes_dir).unwrap();
      assert!(unpack(&esc_paths, "blue-hour.theme.css").is_err());
      assert!(!outside.0.join("blue-hour.theme.css").exists());
   }
}

#[test]
fn unpack_writes_theme_decorations_preserves_edits_and_list_hides_theme_subdirs() {
   use phencord_themes::built_in::BuiltInAsset;

   const TINY_PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake-test-decor";
   static DECOR: [BuiltInAsset; 1] = [BuiltInAsset {
      path:  "backgrounds/test-holiday/flake.png",
      bytes: TINY_PNG,
   }];
   let theme = BuiltInTheme {
      file:        "test-holiday.theme.css",
      css:         "/**\n * @name Test Holiday\n */\n#user-panels-card::before { content: url(\"backgrounds/test-holiday/flake.png\"); }\n",
      wallpaper:   None,
      decorations: &DECOR,
   };

   let folder = Folder::new("gallery-decor-unpack");
   let paths = folder.paths();

   unpack_theme(&paths, &theme, SHIPPED).unwrap();
   let dec_file = paths.backgrounds_dir.join("test-holiday").join("flake.png");
   assert!(dec_file.is_file());
   assert_eq!(fs::read(&dec_file).unwrap(), TINY_PNG);

   // Existing user file with the same name is never overwritten.
   fs::write(&dec_file, b"user-custom-flake").unwrap();
   unpack_theme(&paths, &theme, SHIPPED).unwrap();
   assert_eq!(fs::read(&dec_file).unwrap(), b"user-custom-flake");

   // Files inside `backgrounds/<theme>/` NEVER appear under "My pictures".
   let img = png_bytes(8, 8, [40, 120, 200]);
   fs::write(&dec_file, &img).unwrap();
   fs::write(paths.backgrounds_dir.join("top-pic.png"), &img).unwrap();
   let entries = list_for(&paths, true);
   let pics: Vec<&str> = entries
      .iter()
      .filter(|e| e.group == Group::Yours && e.kind == Kind::Picture)
      .map(|e| e.file.as_str())
      .collect();
   assert_eq!(pics, vec!["top-pic.png"]);

   // Refuses decoration path escaping out of Phencord root via symlink.
   #[cfg(unix)]
   {
      let escape = Folder::new("gallery-decor-escape");
      let outside = Folder::new("gallery-decor-outside");
      let esc_paths = PhencordPaths::from_root(escape.0.clone());
      fs::create_dir_all(&esc_paths.themes_dir).unwrap();
      fs::create_dir_all(&esc_paths.backgrounds_dir).unwrap();
      std::os::unix::fs::symlink(&outside.0, esc_paths.backgrounds_dir.join("test-holiday"))
         .unwrap();
      assert!(unpack_theme(&esc_paths, &theme, SHIPPED).is_err());
      assert!(!outside.0.join("flake.png").exists());
   }
}

const TEST_CSS: &str = "themes/test.theme.css";
const TEST_HAT: &str = "backgrounds/test/hat.webp";
const FIRST_CSS: &str = "/**\n * @name Test\n */\n:root { --v: 1; }\n";
const SECOND_CSS: &str = "/**\n * @name Test\n */\n:root { --v: 2; }\n";

/// Unpacks the second version of a theme into a folder. Only the first one has
/// been in a release.
fn unpack_second(paths: &PhencordPaths) {
   use phencord_themes::{
      built_in::BuiltInAsset,
      shipped::fingerprint,
   };

   let theme = BuiltInTheme {
      file:        "test.theme.css",
      css:         SECOND_CSS,
      wallpaper:   None,
      decorations: &[BuiltInAsset {
         path:  TEST_HAT,
         bytes: b"hat 2",
      }],
   };
   let css = fingerprint(TEST_CSS, FIRST_CSS.as_bytes());
   let hat = fingerprint(TEST_HAT, b"hat 1");
   let shipped: Versions<'_> = &[(TEST_CSS, &[&css]), (TEST_HAT, &[&hat])];
   unpack_theme(paths, &theme, shipped).unwrap();
}

#[test]
fn unpack_replaces_files_from_an_older_phencord_and_no_others() {
   let folder = Folder::new("gallery-versions");
   let paths = folder.paths();
   let [css, hat] = [TEST_CSS, TEST_HAT].map(|path| paths.root.join(path));
   let windows = |css: &str| css.replace('\n', "\r\n");
   fs::create_dir_all(hat.parent().unwrap()).unwrap();

   for older in [FIRST_CSS.to_owned(), windows(FIRST_CSS)] {
      fs::write(&css, older).unwrap();
      fs::write(&hat, "hat 1").unwrap();
      unpack_second(&paths);
      assert_eq!(fs::read_to_string(&css).unwrap(), SECOND_CSS);
      assert_eq!(fs::read_to_string(&hat).unwrap(), "hat 2");
   }

   for kept in [windows(SECOND_CSS), FIRST_CSS.replace("--v: 1", "--v: 3")] {
      fs::write(&css, &kept).unwrap();
      fs::write(&hat, "a hat of my own").unwrap();
      unpack_second(&paths);
      assert_eq!(fs::read_to_string(&css).unwrap(), kept);
      assert_eq!(fs::read_to_string(&hat).unwrap(), "a hat of my own");
   }
}

#[cfg(unix)]
#[test]
fn unpack_leaves_links_and_what_lies_behind_them_alone() {
   use std::os::unix::fs::symlink;

   let folder = Folder::new("gallery-link");
   let paths = folder.paths();
   // One in place of a file, and one in place of a folder.
   let own = paths.themes_dir.join("my-test.theme.css");
   let own_folder = paths.backgrounds_dir.join("my-test");
   let link = paths.root.join(TEST_CSS);
   let folder_link = paths.backgrounds_dir.join("test");
   fs::write(&own, FIRST_CSS).unwrap();
   fs::create_dir(&own_folder).unwrap();
   fs::write(own_folder.join("hat.webp"), "hat 1").unwrap();
   symlink(&own, &link).unwrap();
   symlink(&own_folder, &folder_link).unwrap();

   unpack_second(&paths);
   for link in [link, folder_link] {
      assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
   }
   assert_eq!(fs::read_to_string(&own).unwrap(), FIRST_CSS);
   let hat = fs::read_to_string(own_folder.join("hat.webp")).unwrap();
   assert_eq!(hat, "hat 1");
}

#[test]
fn add_picture_and_wear_picture_deduplicate_rename_clean_and_reject_bad_inputs() {
   let folder = Folder::new("gallery-pictures");
   let paths = folder.paths();
   let src_dir = Folder::new("gallery-src");

   let img_a = png_bytes(16, 16, [20, 90, 210]);
   let img_b = png_bytes(16, 16, [220, 60, 40]);

   // Adding a picture copies it and creates a matching theme.
   let src_a = src_dir.0.join("sunset.png");
   fs::write(&src_a, &img_a).unwrap();
   let theme1 = add_picture(&paths, &src_a).unwrap();
   assert_eq!(theme1, "sunset.theme.css");
   assert!(paths.backgrounds_dir.join("sunset.png").is_file());
   assert!(paths.themes_dir.join(&theme1).is_file());

   // Adding the exact same file (or another file with identical bytes) does
   // not create a second picture copy in `backgrounds/`.
   let src_a_copy = src_dir.0.join("sunset.png");
   let theme2 = add_picture(&paths, &src_a_copy).unwrap();
   assert_eq!(theme2, "sunset-2.theme.css");
   let bg_files = files_in(&paths.backgrounds_dir, |_| true);
   assert_eq!(bg_files, vec!["sunset.png".to_owned()]);

   // Adding a DIFFERENT image with a taken name allocates `sunset-2.png`
   // without overwriting `sunset.png`, and its generated theme points to it.
   let src_b_dir = Folder::new("gallery-src-b");
   let src_b = src_b_dir.0.join("sunset.png");
   fs::write(&src_b, &img_b).unwrap();
   let theme_b = add_picture(&paths, &src_b).unwrap();
   assert!(paths.themes_dir.join(&theme_b).is_file());
   assert!(
      fs::read_to_string(paths.themes_dir.join(&theme_b))
         .unwrap()
         .contains("\"backgrounds/sunset-2.png\"")
   );
   assert_eq!(
      fs::read(paths.backgrounds_dir.join("sunset.png")).unwrap(),
      img_a
   );
   assert_eq!(
      fs::read(paths.backgrounds_dir.join("sunset-2.png")).unwrap(),
      img_b
   );

   // Dirty filename is sanitized safely.
   let weird = src_dir.0.join("my !! weird (photo).PNG");
   fs::write(&weird, &img_a).unwrap();
   let weird_theme = add_picture(&paths, &weird).unwrap();
   assert_eq!(weird_theme, "my-weird-photo.theme.css");
   assert!(paths.backgrounds_dir.join("my-weird-photo.png").is_file());

   // Trailing-dot filename gets a valid `.png` extension rather than `dot.`.
   let trailing_dot = src_dir.0.join("dot.");
   fs::write(&trailing_dot, &img_a).unwrap();
   let dot_theme = add_picture(&paths, &trailing_dot).unwrap();
   assert_eq!(dot_theme, "dot.theme.css");
   assert!(paths.backgrounds_dir.join("dot.png").is_file());

   // Not a picture fails and leaves folders untouched.
   let fake = src_dir.0.join("not-image.png");
   fs::write(&fake, b"this is plain text").unwrap();
   assert!(add_picture(&paths, &fake).is_err());
   assert!(!paths.backgrounds_dir.join("not-image.png").exists());
   assert!(!paths.themes_dir.join("not-image.theme.css").exists());

   // `wear_picture`: clean picture in `backgrounds/` creates theme without
   // duplicating the image; dirty filename cleans it; traversal and non-image
   // fail.
   fs::write(paths.backgrounds_dir.join("ocean.png"), &img_a).unwrap();
   let ocean_theme = wear_picture(&paths, "ocean.png").unwrap();
   assert_eq!(ocean_theme, "ocean.theme.css");
   assert!(!paths.backgrounds_dir.join("ocean-2.png").exists());

   fs::write(paths.backgrounds_dir.join("bad name!.png"), &img_b).unwrap();
   let cleaned_theme = wear_picture(&paths, "bad name!.png").unwrap();
   assert_eq!(cleaned_theme, "bad-name.theme.css");
   assert!(paths.backgrounds_dir.join("bad-name.png").is_file());

   assert!(wear_picture(&paths, "../escape.png").is_err());
   fs::write(paths.backgrounds_dir.join("broken.png"), b"nope").unwrap();
   assert!(wear_picture(&paths, "broken.png").is_err());
}

#[test]
fn a_picture_with_an_unusual_name_hangs_once_after_it_was_chosen() {
   let folder = Folder::new("gallery-copies");
   let paths = folder.paths();
   let photo = png_bytes(16, 16, [20, 90, 210]);
   let other = png_bytes(16, 16, [220, 60, 40]);
   fs::write(paths.backgrounds_dir.join("My Photo.png"), &photo).unwrap();
   fs::write(paths.backgrounds_dir.join("Sunset.PNG"), &other).unwrap();
   let yours = || -> Vec<(String, Kind)> {
      list_for(&paths, true)
         .into_iter()
         .filter(|entry| entry.group == Group::Yours)
         .map(|entry| (entry.file, entry.kind))
         .collect()
   };
   let theme = |file: &str| (file.to_owned(), Kind::Theme);
   let picture = |file: &str| (file.to_owned(), Kind::Picture);
   assert_eq!(yours(), [picture("My Photo.png"), picture("Sunset.PNG")]);

   // The theme takes the place of its picture, also when both names are one
   // file for the system.
   assert_eq!(
      wear_picture(&paths, "My Photo.png").unwrap(),
      "My-Photo.theme.css"
   );
   assert_eq!(
      wear_picture(&paths, "Sunset.PNG").unwrap(),
      "Sunset.theme.css"
   );
   assert_eq!(yours(), [
      theme("My-Photo.theme.css"),
      theme("Sunset.theme.css")
   ]);
   assert_eq!(
      fs::read(paths.backgrounds_dir.join("My Photo.png")).unwrap(),
      photo,
      "the user's own file stays"
   );

   // Without the theme one of the two pictures is enough.
   fs::remove_file(paths.themes_dir.join("My-Photo.theme.css")).unwrap();
   assert_eq!(yours(), [
      theme("Sunset.theme.css"),
      picture("My-Photo.png")
   ]);

   // Another picture under the clean name is not a copy, the one after it is.
   fs::write(paths.backgrounds_dir.join("My-Photo.png"), &other).unwrap();
   assert_eq!(yours(), [
      theme("Sunset.theme.css"),
      picture("My Photo.png"),
      picture("My-Photo.png")
   ]);
   wear_picture(&paths, "My Photo.png").unwrap();
   assert!(paths.backgrounds_dir.join("My-Photo-2.png").is_file());
   assert_eq!(yours(), [
      theme("My-Photo-2.theme.css"),
      theme("Sunset.theme.css"),
      picture("My-Photo.png")
   ]);
}

#[test]
fn pictures_that_a_theme_picks_from_are_no_wallpapers() {
   let folder = Folder::new("gallery-picks");
   let paths = folder.paths();
   for name in ["one.png", "two.png", "three.png", "free.png"] {
      fs::write(paths.backgrounds_dir.join(name), png_bytes(8, 8, [9, 9, 9])).unwrap();
   }
   fs::write(
      paths.themes_dir.join("caps.theme.css"),
      "#a::after { content: url(\"backgrounds/one.png\"); -phencord-pick: url(\"backgrounds/two.png\"), url(\"backgrounds/three.png\"); }\n",
   )
   .unwrap();
   let pictures: Vec<String> = list_for(&paths, true)
      .into_iter()
      .filter(|entry| entry.kind == Kind::Picture)
      .map(|entry| entry.file)
      .collect();
   assert_eq!(pictures, ["free.png"]);
}

#[test]
fn card_key_changes_with_theme_picture_and_mode_and_draw_all_cleans_and_stops_on_interrupt() {
   let _guard = GALLERY_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let folder = Folder::new("gallery-cards");
   let paths = folder.paths();

   let img1 = png_bytes(16, 16, [20, 80, 180]);
   let img2 = png_bytes(32, 32, [200, 50, 50]);
   fs::write(paths.backgrounds_dir.join("w.png"), &img1).unwrap();
   let css1 =
      ":root { --phencord-bg-image: \"backgrounds/w.png\"; }\n.theme-dark { --accent: #112233; }\n";
   fs::write(paths.themes_dir.join("my.theme.css"), css1).unwrap();

   let entry = Entry {
      file:  "my.theme.css".to_owned(),
      name:  "my".to_owned(),
      group: Group::Yours,
      kind:  Kind::Theme,
   };

   let k_dark = plan_for(&paths, &entry, ThemeMode::Dark, true).unwrap().key;
   let k_light = plan_for(&paths, &entry, ThemeMode::Light, true)
      .unwrap()
      .key;
   assert_ne!(k_dark, k_light, "card key must change with Dark/Light mode");

   // Changing theme CSS changes the key.
   let css2 =
      ":root { --phencord-bg-image: \"backgrounds/w.png\"; }\n.theme-dark { --accent: #445566; }\n";
   fs::write(paths.themes_dir.join("my.theme.css"), css2).unwrap();
   let k_css_changed = plan_for(&paths, &entry, ThemeMode::Dark, true).unwrap().key;
   assert_ne!(k_dark, k_css_changed, "card key must change with theme CSS");

   // Changing the wallpaper picture changes the key.
   fs::write(paths.backgrounds_dir.join("w.png"), &img2).unwrap();
   let k_pic_changed = plan_for(&paths, &entry, ThemeMode::Dark, true).unwrap().key;
   assert_ne!(
      k_css_changed, k_pic_changed,
      "card key must change with wallpaper picture"
   );

   // Seed a stale card file and verify `draw_all` deletes it while keeping the
   // freshly drawn card and free-nail PNG.
   let cards_dir = paths.contained_cache_path(CARDS_FOLDER).unwrap();
   fs::create_dir_all(&cards_dir).unwrap();
   let stale_file = cards_dir.join("deadbeef00000000.png");
   fs::write(&stale_file, b"stale").unwrap();

   static REFRESHES: AtomicUsize = AtomicUsize::new(0);
   fn bump_refresh() {
      REFRESHES.fetch_add(1, Ordering::Relaxed);
   }
   REFRESHES.store(0, Ordering::Relaxed);
   CARDS
      .write()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();

   draw_all_for(
      &paths,
      std::slice::from_ref(&entry),
      ThemeMode::Dark,
      true,
      &|| true,
      bump_refresh,
   )
   .unwrap();
   let dark_card = card("my.theme.css").expect("dark card recorded");
   assert!(dark_card.is_file());
   assert!(card(FREE_NAIL).is_some_and(|p| p.is_file()));
   assert!(!stale_file.exists(), "stale card PNG must be deleted");
   assert!(REFRESHES.load(Ordering::Relaxed) >= 1);

   // Switching to Light draws a new card and removes the old Dark card file.
   draw_all_for(
      &paths,
      std::slice::from_ref(&entry),
      ThemeMode::Light,
      true,
      &|| true,
      bump_refresh,
   )
   .unwrap();
   let light_card = card("my.theme.css").expect("light card recorded");
   assert_ne!(light_card, dark_card);
   assert!(light_card.is_file());
   assert!(!dark_card.exists(), "old mode card PNG must be deleted");

   // An interrupted drawing (`is_current == false`) must NOT overwrite the
   // newer `CARDS` map or delete the newer card file!
   let before_cards = CARDS.read().unwrap_or_else(PoisonError::into_inner).clone();
   let refreshes_before = REFRESHES.load(Ordering::Relaxed);
   draw_all_for(
      &paths,
      std::slice::from_ref(&entry),
      ThemeMode::Dark,
      true,
      &|| false,
      bump_refresh,
   )
   .unwrap();
   assert_eq!(
      *CARDS.read().unwrap_or_else(PoisonError::into_inner),
      before_cards,
      "interrupted draw_all must not overwrite newer CARDS"
   );
   assert!(
      light_card.is_file(),
      "interrupted draw_all must not delete newer card file"
   );
   assert_eq!(REFRESHES.load(Ordering::Relaxed), refreshes_before);

   // Also when interrupted mid-draw (first check true, later check false):
   // newer `CARDS` stays intact and the stale card is not inserted.
   let entry2 = Entry {
      file:  "blue-hour.theme.css".to_owned(),
      name:  "Blue Hour".to_owned(),
      group: Group::Wallpapers,
      kind:  Kind::Theme,
   };
   let calls = AtomicUsize::new(0);
   let interrupted_mid = || {
      let n = calls.fetch_add(1, Ordering::Relaxed);
      // Allow entry check (0), initial CARDS check (1), and loop-top check (2)
      // to pass, then interrupt before post-draw insert (3).
      n < 3
   };
   draw_all_for(
      &paths,
      &[entry2],
      ThemeMode::Dark,
      true,
      &interrupted_mid,
      bump_refresh,
   )
   .unwrap();
   assert!(
      card("blue-hour.theme.css").is_none(),
      "card drawn after interrupt must not be inserted into CARDS"
   );
   assert!(
      light_card.is_file(),
      "interrupted mid-draw must not sweep newer card files"
   );

   CARDS
      .write()
      .unwrap_or_else(PoisonError::into_inner)
      .clear();
}

#[test]
fn from_picture_file_names_and_titles_handle_edge_cases() {
   assert!(from_picture::is_picture("a.png"));
   assert!(from_picture::is_picture("A.JPG"));
   assert!(from_picture::is_picture("b.jpeg"));
   assert!(from_picture::is_picture("c.WeBp"));
   assert!(!from_picture::is_picture(".hidden.png"));
   assert!(!from_picture::is_picture("notes.txt"));
   assert!(!from_picture::is_picture("vector.svg"));

   assert_eq!(from_picture::name_of("sunset_at-sea.png"), "Sunset at sea");
   assert_eq!(from_picture::name_of("---.png"), "My picture");
   assert_eq!(
      from_picture::name_of(&format!("{}.png", "a".repeat(60)))
         .chars()
         .count(),
      40
   );

   assert_eq!(
      from_picture::clean_file_name("My Photo (1).PNG"),
      "My-Photo-1.png"
   );
   assert_eq!(from_picture::clean_file_name("---.jpg"), "picture.jpg");
   assert_eq!(from_picture::clean_file_name("noext"), "noext.png");
   assert_eq!(from_picture::clean_file_name("trailing."), "trailing.png");
   assert_eq!(from_picture::clean_file_name("bad.!!!"), "bad.png");
}

#[test]
fn from_picture_produces_parseable_readable_themes_across_extreme_pictures() {
   let samples: [(&str, DecodedImage); 8] = [
      ("black", solid_decoded(16, 16, [0, 0, 0])),
      ("white", solid_decoded(16, 16, [255, 255, 255])),
      ("gray", solid_decoded(16, 16, [128, 128, 128])),
      ("acid_green", solid_decoded(16, 16, [0, 255, 0])),
      ("red", solid_decoded(16, 16, [255, 0, 0])),
      ("blue", solid_decoded(16, 16, [0, 0, 255])),
      ("yellow", solid_decoded(16, 16, [255, 255, 0])),
      ("noise", noise_decoded(48, 48)),
   ];

   let mut black_dim = 0.0f32;
   let mut white_dim = 0.0f32;

   for (label, img) in &samples {
      let css = from_picture::theme("sample.png", img);
      let sheet = parse_theme_sheet(&css, "sample.theme.css", None, &Default::default());
      assert_eq!(sheet.meta.name, "Sample", "{label}");
      assert!(sheet.meta.description.is_some(), "{label}");
      assert!(sheet.meta.author.is_some(), "{label}");

      if *label == "black" {
         black_dim = sheet.backdrop_for(ThemeMode::Dark).dim.unwrap_or(0.0);
      }
      if *label == "white" {
         white_dim = sheet.backdrop_for(ThemeMode::Dark).dim.unwrap_or(0.0);
      }

      for mode in [ThemeMode::Dark, ThemeMode::Light] {
         assert_eq!(
            sheet.backdrop_for(mode).image.as_deref(),
            Some("backgrounds/sample.png"),
            "{label} {mode:?}"
         );
         let colors = &sheet.for_mode(mode).semantic_colors;
         for surface in [
            "background-base-lowest",
            "background-base-lower",
            "chat-background-default",
            "background-floating",
         ] {
            let bg = colors
               .get(surface)
               .copied()
               .unwrap_or_else(|| panic!("{label} {mode:?} missing {surface}"));
            for (text, least) in [
               ("text-strong", 7.0),
               ("text-default", 7.0),
               ("text-muted", 4.5),
               ("text-link", 4.5),
            ] {
               let fg = colors
                  .get(text)
                  .copied()
                  .unwrap_or_else(|| panic!("{label} {mode:?} missing {text}"));
               let ratio = fg.contrast_ratio(bg);
               assert!(
                  ratio >= least,
                  "{label} {mode:?} {text} ({fg:?}) on {surface} ({bg:?}) has contrast {ratio:.2} < {least}"
               );
            }
         }
      }
   }

   assert!(
      white_dim > black_dim,
      "bright picture should get stronger dark-mode dim: white={white_dim}, black={black_dim}"
   );
}

#[test]
fn look_reads_theme_colors_and_falls_back_to_discord_defaults() {
   // Empty sheet uses Discord defaults per mode.
   let empty = ModeSheet::default();
   let dark_def = look::of_sheet(&empty, ThemeMode::Dark);
   let light_def = look::of_sheet(&empty, ThemeMode::Light);
   assert_ne!(dark_def.window, light_def.window);
   assert_ne!(dark_def.text, light_def.text);
   assert!((dark_def.cover - 0.72 * 0.70).abs() < 1.0e-5);
   assert_eq!(dark_def.dim, 0.0);

   // Full sheet overrides every color and scales cover/dim.
   let mut full = ModeSheet::default();
   full.semantic_colors.insert(
      "background-base-lowest".to_owned(),
      Color::rgba(1, 2, 3, 255),
   );
   full.semantic_colors.insert(
      "background-base-lower".to_owned(),
      Color::rgba(4, 5, 6, 255),
   );
   full.semantic_colors.insert(
      "chat-background-default".to_owned(),
      Color::rgba(7, 8, 9, 255),
   );
   full
      .semantic_colors
      .insert("text-strong".to_owned(), Color::rgba(250, 240, 230, 255));
   full
      .semantic_colors
      .insert("text-default".to_owned(), Color::rgba(210, 200, 190, 255));
   full
      .semantic_colors
      .insert("text-muted".to_owned(), Color::rgba(140, 130, 120, 255));
   full.semantic_colors.insert(
      "background-brand".to_owned(),
      Color::rgba(255, 100, 20, 255),
   );
   full
      .semantic_colors
      .insert("text-link".to_owned(), Color::rgba(40, 160, 255, 255));
   full.backdrop.opacity = Some(0.80);
   full.backdrop.dim = Some(0.40);

   let got = look::of_sheet(&full, ThemeMode::Dark);
   assert_eq!(got.window, [1, 2, 3]);
   assert_eq!(got.chat, [4, 5, 6]);
   assert_eq!(got.message, [7, 8, 9]);
   assert_eq!(got.strong, [250, 240, 230]);
   assert_eq!(got.text, [210, 200, 190]);
   assert_eq!(got.muted, [140, 130, 120]);
   assert_eq!(got.accent, [255, 100, 20]);
   assert_eq!(got.link, [40, 160, 255]);
   assert!((got.cover - 0.80 * 0.70).abs() < 1.0e-5);
   assert!((got.dim - 0.40 * 0.50).abs() < 1.0e-5);

   // Fallback tokens: `background-base-low` for message, `text-brand` for
   // accent.
   let mut fallback = ModeSheet::default();
   fallback.semantic_colors.insert(
      "background-base-low".to_owned(),
      Color::rgba(11, 22, 33, 255),
   );
   fallback
      .semantic_colors
      .insert("text-brand".to_owned(), Color::rgba(99, 88, 77, 255));
   let got_fb = look::of_sheet(&fallback, ThemeMode::Light);
   assert_eq!(got_fb.message, [11, 22, 33]);
   assert_eq!(got_fb.accent, [99, 88, 77]);
   assert_eq!(got_fb.window, light_def.window);

   // `of_picture` uses mode defaults with fixed picture cover/dim.
   let pic_dark = look::of_picture(ThemeMode::Dark);
   let pic_light = look::of_picture(ThemeMode::Light);
   assert_eq!(pic_dark.window, dark_def.window);
   assert_eq!(pic_light.window, light_def.window);
   assert_eq!(pic_dark.cover, 0.42);
   assert_eq!(pic_dark.dim, 0.05);
}

#[test]
fn without_wallpaper_support_gallery_hides_pictures_and_draws_colors_only_cards() {
   let folder = Folder::new("gallery-no-wallpaper");
   let paths = folder.paths();
   let img = png_bytes(16, 16, [220, 40, 40]);
   fs::write(paths.backgrounds_dir.join("unused.png"), &img).unwrap();
   fs::write(
      paths.themes_dir.join("user.theme.css"),
      ":root { --phencord-bg-image: \"backgrounds/unused.png\"; --accent: #ff5500; }\n",
   )
   .unwrap();
   fs::write(paths.backgrounds_dir.join("extra.png"), &img).unwrap();

   // Without wallpaper support: every built-in theme moves into `Colors`,
   // zero `Wallpapers` entries, zero `Kind::Picture` entries, user `.theme.css`
   // stays in `Yours`.
   let entries = list_for(&paths, false);
   assert!(
      entries.iter().all(|e| e.group != Group::Wallpapers),
      "no Wallpapers group when backdrop is unsupported"
   );
   assert!(
      entries.iter().all(|e| e.kind != Kind::Picture),
      "no Kind::Picture entries when backdrop is unsupported"
   );
   assert_eq!(
      entries
         .iter()
         .filter(|e| e.kind == Kind::Theme && e.group == Group::Colors)
         .count(),
      BUILT_IN.len()
   );
   assert!(
      entries
         .iter()
         .any(|e| e.file == "user.theme.css" && e.group == Group::Yours)
   );

   // A wallpaper theme card draws colors only (`wallpaper == None`), with a
   // different cache key and different rendered pixels than with wallpaper.
   let ny = entries
      .iter()
      .find(|e| e.file == "new-year.theme.css")
      .unwrap();
   let no_wp = plan_for(&paths, ny, ThemeMode::Dark, false).unwrap();
   let with_wp = plan_for(&paths, ny, ThemeMode::Dark, true).unwrap();
   assert!(no_wp.wallpaper.is_none());
   assert!(with_wp.wallpaper.is_some());
   assert_ne!(no_wp.key, with_wp.key);
   assert_ne!(no_wp.draw().unwrap(), with_wp.draw().unwrap());

   // Every theme with a wallpaper shows it in both modes, also before its
   // files are in the user's folder.
   for theme in BUILT_IN.iter().filter(|theme| theme.wallpaper.is_some()) {
      let entry = entries.iter().find(|e| e.file == theme.file).unwrap();
      for mode in [ThemeMode::Dark, ThemeMode::Light] {
         let plan = plan_for(&paths, entry, mode, true).unwrap();
         assert!(
            matches!(plan.wallpaper, Some(Wallpaper::BuiltIn(_))),
            "{} {mode:?}",
            theme.file
         );
      }
   }

   // Picture entries return None from `plan_for(..., false)`.
   let pic_entry = Entry {
      file:  "extra.png".to_owned(),
      name:  "Extra".to_owned(),
      group: Group::Yours,
      kind:  Kind::Picture,
   };
   assert!(plan_for(&paths, &pic_entry, ThemeMode::Dark, false).is_none());
}
