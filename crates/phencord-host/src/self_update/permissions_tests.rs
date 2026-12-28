//! Which permissions are forgotten, when, and when nothing may happen.

use std::{
   cell::{
      Cell,
      RefCell,
   },
   path::PathBuf,
};

use super::*;

const TEMPORARY: &str = r#"cdhash H"477afb5c4e49b90402cb3aa2775a2ca9e6c973d9""#;
const KEY: &str = r#"identifier "com.hnc.DiscordDevelopment" and certificate leaf = H"3886db2a466309b5428ba8fee5388eb7c0e343a2""#;

/// A macOS that notes what it is asked and told.
struct Fake {
   requirement: Option<&'static str>,
   working:     Vec<Permission>,
   refused:     Vec<Permission>,
   asked:       Cell<usize>,
   told:        RefCell<Vec<Permission>>,
}

impl Fake {
   fn new(requirement: &'static str, working: &[Permission]) -> Self {
      Self {
         requirement: Some(requirement),
         working:     working.to_vec(),
         refused:     Vec::new(),
         asked:       Cell::new(0),
         told:        RefCell::default(),
      }
   }
}

impl Macos for Fake {
   fn requirement(&self, app: &Path) -> Option<String> {
      assert_eq!(app.extension().and_then(|e| e.to_str()), Some("app"));
      self.asked.set(self.asked.get() + 1);
      self.requirement.map(str::to_owned)
   }

   fn works(&self, permission: Permission) -> bool {
      self.working.contains(&permission)
   }

   fn forget(&self, permission: Permission) -> bool {
      self.told.borrow_mut().push(permission);
      !self.refused.contains(&permission)
   }
}

struct Home {
   dir:   PathBuf,
   paths: PhencordPaths,
   exe:   PathBuf,
}

impl Home {
   fn new(label: &str) -> Self {
      let dir = std::env::temp_dir().join(format!(
         "phencord-permissions-{label}-{}",
         std::process::id()
      ));
      let _ = fs::remove_dir_all(&dir);
      let paths = PhencordPaths::from_root(dir.join("home"));
      paths.ensure_dirs().unwrap();
      let exe = dir.join("Discord.app/Contents/MacOS/Discord");
      fs::create_dir_all(exe.parent().unwrap()).unwrap();
      fs::write(&exe, "build 1").unwrap();
      Self { dir, paths, exe }
   }

   fn start(&self, macos: &Fake) -> Vec<Permission> {
      forget_dead(&self.paths, &self.exe, macos)
   }

   /// Another file in the same place, as an update leaves it. It has another
   /// size, because Windows writes down the same time for both.
   fn update(&self) {
      let new = self.exe.with_extension("new");
      fs::write(&new, "another build").unwrap();
      fs::rename(new, &self.exe).unwrap();
   }
}

impl Drop for Home {
   fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.dir);
   }
}

#[test]
fn only_what_does_not_work_is_forgotten_and_only_once() {
   let home = Home::new("once");
   let macos = Fake::new(KEY, &[Permission::ScreenRecording]);
   assert_eq!(home.start(&macos), [
      Permission::InputMonitoring,
      Permission::Accessibility
   ]);
   assert_eq!(home.start(&macos), []);
   assert_eq!(*macos.told.borrow(), [
      Permission::InputMonitoring,
      Permission::Accessibility
   ]);
   assert_eq!(
      macos.asked.get(),
      1,
      "a start without an update costs nothing"
   );
}

#[test]
fn an_update_with_the_same_signature_changes_nothing() {
   let home = Home::new("same");
   home.start(&Fake::new(KEY, &Permission::ALL));
   home.update();
   // Somebody has switched it off, and that has to stay so.
   let macos = Fake::new(KEY, &[]);
   assert_eq!(home.start(&macos), []);
   assert_eq!(home.start(&macos), []);
   assert_eq!(macos.asked.get(), 1, "the new file is remembered");
}

#[test]
fn another_signature_is_looked_at_again() {
   let home = Home::new("other");
   home.start(&Fake::new(TEMPORARY, &Permission::ALL));
   home.update();
   assert_eq!(home.start(&Fake::new(KEY, &[])), Permission::ALL);
}

#[test]
fn what_did_not_succeed_is_tried_at_the_next_start() {
   let home = Home::new("again");
   let nothing_known = Fake {
      requirement: None,
      ..Fake::new(KEY, &[])
   };
   assert_eq!(home.start(&nothing_known), []);
   assert!(nothing_known.told.borrow().is_empty());

   // One refusal does not keep the others from being forgotten.
   let refuses = Fake {
      refused: vec![Permission::ScreenRecording],
      ..Fake::new(KEY, &[])
   };
   assert_eq!(home.start(&refuses), [
      Permission::InputMonitoring,
      Permission::Accessibility
   ]);
   assert_eq!(home.start(&Fake::new(KEY, &[])), Permission::ALL);
}

#[test]
fn a_program_that_is_no_app_is_left_alone() {
   let home = Home::new("bare");
   let exe = home.dir.join("Discord");
   fs::write(&exe, "build 1").unwrap();
   let macos = Fake::new(KEY, &[]);
   assert_eq!(forget_dead(&home.paths, &exe, &macos), []);
   assert_eq!(macos.asked.get(), 0);
}

#[test]
fn the_signature_is_read_from_what_codesign_prints() {
   assert_eq!(designated(&format!("designated => {KEY}\n")), Some(KEY));
   assert_eq!(
      designated(&format!("# designated => {TEMPORARY}\n")),
      Some(TEMPORARY)
   );
   assert_eq!(
      designated(&format!("host => anchor apple\ndesignated => {KEY}\n")),
      Some(KEY)
   );
   for nothing in ["", "designated => \n", "code object is not signed at all\n"] {
      assert_eq!(designated(nothing), None, "{nothing:?}");
   }
}

#[test]
fn only_our_own_copy_that_macos_has_opened_counts() {
   assert!(is_opened_as_our_copy(
      "application.com.hnc.DiscordDevelopment.190607804.190607810"
   ));
   for other in [
      // The regular Discord, a terminal, a program that is no app at all.
      "application.com.hnc.Discord.190607804.190607810",
      "application.com.apple.Terminal.1.2",
      "application.com.hnc.DiscordDevelopmentTools.1.2",
      "com.hnc.DiscordDevelopment",
      "0",
      "",
   ] {
      assert!(!is_opened_as_our_copy(other), "{other:?}");
   }
}

#[test]
fn macos_is_told_the_names_it_knows() {
   assert_eq!(Permission::ALL.map(Permission::service), [
      "ScreenCapture",
      "ListenEvent",
      "Accessibility"
   ]);
}
