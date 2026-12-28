use std::time::{
   Duration,
   Instant,
};

use super::{
   HERE,
   NUMBER,
   OTHER,
   install,
   snapshot,
};
use crate::{
   actions::{
      DetectedInstall,
      EnvSnapshot,
      InstalledBuild,
      UpdateSummary,
   },
   model::{
      Act,
      Asking,
      Model,
      Sheet,
   },
   screens::Button,
   work::{
      Command,
      Done,
      Failure,
      News,
      Progress,
      Step,
   },
};

const DETAIL: &str = "settings: missing";

fn hear(model: &mut Model, news: News) {
   model.hear(news, Instant::now());
}

fn told(snapshot: EnvSnapshot) -> Model {
   let mut model = Model::default();
   hear(&mut model, News::Snapshot(snapshot));
   model
}

fn with(installs: Vec<DetectedInstall>) -> Model {
   told(snapshot(installs))
}

fn one(phencord: InstalledBuild) -> Model {
   with(vec![install(HERE, phencord)])
}

fn damaged(trouble: &str) -> Model {
   with(vec![DetectedInstall {
      trouble: Some(trouble.to_owned()),
      ..install(HERE, InstalledBuild::Current)
   }])
}

fn knows(known: bool, starts: bool) -> News {
   News::Knows {
      number: NUMBER,
      known,
      starts,
      detail: DETAIL.to_owned(),
   }
}

/// Phencord went into the usual Discord before v0.3.6.
fn misplaced() -> Model {
   with(vec![DetectedInstall {
      phencord_version: None,
      is_usual: true,
      ..install(HERE, InstalledBuild::Older)
   }])
}

/// Phencord does not work in Discord Development any more.
fn left_behind(phencord: InstalledBuild) -> Model {
   with(vec![DetectedInstall {
      old_build: Some("Development".to_owned()),
      ..install(HERE, phencord)
   }])
}

/// It came out again, and `next` is what the computer has besides.
fn came_out(next: Vec<DetectedInstall>) -> Model {
   let mut model = misplaced();
   model.act(Act::Uninstall);
   hear(&mut model, News::Snapshot(snapshot(next)));
   hear(&mut model, News::Finished(Done::Removed));
   hear(&mut model, News::Idle);
   model
}

fn update(can_self_update: bool) -> News {
   News::Update(UpdateSummary {
      latest: "0.3.7".to_owned(),
      has_update: true,
      url: "https://page".to_owned(),
      can_self_update,
   })
}

fn unknown() -> Model {
   let mut model = one(InstalledBuild::Current);
   hear(&mut model, knows(false, true));
   model
}

fn refused() -> Model {
   let mut model = one(InstalledBuild::Current);
   hear(&mut model, knows(true, false));
   model
}

fn fails(model: &mut Model) {
   fails_with(model, false);
}

fn fails_with(model: &mut Model, offer_release: bool) {
   let failure = Failure {
      title: "It did not work".to_owned(),
      text: "Try again.".to_owned(),
      detail: DETAIL.to_owned(),
      offer_release,
   };
   hear(model, News::Failed(failure));
   hear(model, News::Idle);
}

/// Every state in which nothing runs.
fn all_states() -> Vec<(&'static str, Model)> {
   let after = |act, news: Option<Done>| {
      let mut model = one(InstalledBuild::Current);
      model.act(act);
      match news {
         Some(done) => hear(&mut model, News::Finished(done)),
         None => fails(&mut model),
      }
      hear(&mut model, News::Idle);
      model
   };
   let mut outdated = unknown();
   hear(&mut outdated, update(true));
   let mut failed_setup = with(vec![]);
   failed_setup.act(Act::Setup);
   fails(&mut failed_setup);
   vec![
      ("no Discord", with(vec![])),
      ("without Phencord", one(InstalledBuild::None)),
      ("older", one(InstalledBuild::Older)),
      ("newer", one(InstalledBuild::Newer)),
      ("current", one(InstalledBuild::Current)),
      (
         "damaged",
         damaged("2 of 141 plugin files are missing or damaged."),
      ),
      ("refused", refused()),
      ("unknown", unknown()),
      ("unknown and outdated", outdated),
      ("started", after(Act::Start, Some(Done::Started))),
      ("removed", after(Act::Uninstall, Some(Done::Removed))),
      ("misplaced", misplaced()),
      ("left behind", left_behind(InstalledBuild::Older)),
      (
         "left behind without Phencord",
         left_behind(InstalledBuild::None),
      ),
      ("came out", came_out(vec![])),
      ("failed", after(Act::Repair, None)),
      ("failed setup", failed_setup),
      (
         "two of them",
         with(vec![
            install(HERE, InstalledBuild::Current),
            install(OTHER, InstalledBuild::None),
         ]),
      ),
   ]
}

fn labels(buttons: &[Button]) -> Vec<&str> {
   buttons.iter().map(|button| button.label.as_str()).collect()
}

fn acts(model: &Model) -> Vec<Act> {
   let screen = model.screen();
   let buttons = screen.main.iter().chain(&screen.more);
   buttons.map(|button| button.act).collect()
}

/// Presses the main button.
fn press(model: &mut Model) -> (String, Option<Command>) {
   let main = model.screen().main.unwrap();
   (main.label, model.act(main.act))
}

fn installs(repair: bool) -> Command {
   Command::Install {
      path: HERE.into(),
      repair,
   }
}

fn starts(safe: bool) -> Command {
   Command::Launch {
      path: HERE.into(),
      safe,
   }
}

#[test]
fn the_main_button_does_what_is_needed_next() {
   let mut outdated = unknown();
   hear(&mut outdated, update(true));
   let mut on_a_page = unknown();
   hear(&mut on_a_page, update(false));
   let page = Command::OpenUrl("https://page".to_owned());
   for (mut model, title, label, command) in [
      (
         with(vec![]),
         "Discord Phoenix is not on this computer yet",
         "Download and install",
         Command::Setup,
      ),
      (
         one(InstalledBuild::None),
         "Discord Phoenix is here, but without Phencord",
         "Install Phencord",
         installs(false),
      ),
      (
         one(InstalledBuild::Older),
         "There is a newer Phencord",
         "Update to v0.3.6",
         installs(false),
      ),
      (
         with(vec![DetectedInstall {
            phencord_version: Some("0.3.6".to_owned()),
            ..install(HERE, InstalledBuild::Older)
         }]),
         "Another build of v0.3.6 is in Discord",
         "Update to v0.3.6",
         installs(false),
      ),
      (
         one(InstalledBuild::Newer),
         "Phencord is in Discord Phoenix",
         "Start Discord",
         starts(false),
      ),
      (
         one(InstalledBuild::Current),
         "Phencord is in Discord Phoenix",
         "Start Discord",
         starts(false),
      ),
      (
         left_behind(InstalledBuild::None),
         "Phencord has moved to Discord Stable",
         "Get Discord Stable",
         Command::Setup,
      ),
      (
         left_behind(InstalledBuild::Older),
         "Phencord has moved to Discord Stable",
         "Get Discord Stable",
         Command::Setup,
      ),
      (
         left_behind(InstalledBuild::Current),
         "Phencord has moved to Discord Stable",
         "Get Discord Stable",
         Command::Setup,
      ),
      (
         damaged("2 of 141 plugin files are missing or damaged."),
         "2 of 141 plugin files are missing or damaged",
         "Repair",
         installs(true),
      ),
      (
         refused(),
         "This Discord does not start",
         "Repair",
         installs(true),
      ),
      (
         unknown(),
         "This Discord is new to Phencord",
         "Start Discord",
         starts(false),
      ),
      (
         outdated,
         "This Discord is new to Phencord",
         "Get v0.3.7",
         Command::SelfUpdate,
      ),
      (
         on_a_page,
         "This Discord is new to Phencord",
         "Get v0.3.7",
         page,
      ),
   ] {
      assert_eq!(model.screen().title, title);
      assert_eq!(
         press(&mut model),
         (label.to_owned(), Some(command)),
         "{title}"
      );
   }
}

#[test]
fn every_button_leads_somewhere_and_none_of_them_during_the_work() {
   for (state, model) in all_states() {
      let buttons = acts(&model);
      assert!(!buttons.is_empty(), "{state}");
      for act in buttons {
         let mut model = all_states()
            .into_iter()
            .find(|(name, _)| *name == state)
            .unwrap()
            .1;
         let command = model.act(act);
         match act {
            // The window does these.
            Act::ChoosePlace | Act::Close => assert_eq!(command, None),
            Act::AskUninstall => assert_eq!(model.asking, Asking::Uninstall),
            Act::AskChoose => assert_eq!(model.asking, Asking::Choose),
            _ => {
               assert!(command.is_some(), "{state}: {act:?}");
               assert_eq!(
                  command.unwrap().requires_in_flight_guard(),
                  model.running.is_some()
               );
            },
         }
         if model.running.is_some() {
            let screen = model.screen();
            assert!(
               screen.main.is_none() && screen.rows().is_empty(),
               "{state}: {act:?}"
            );
            assert_eq!(model.act(Act::Start), None);
            assert_eq!(model.act(Act::Setup), None);
            assert_eq!(model.choose_place(OTHER.into()), None);
         }
      }
   }
}

#[test]
fn a_newer_phencord_is_never_replaced() {
   let is_change = |act: &Act| matches!(act, Act::Install | Act::Repair | Act::Setup);
   let newer = one(InstalledBuild::Newer);
   assert!(!acts(&newer).iter().any(is_change));
   assert!(newer.screen().text.contains("v0.4.0"));

   // All Discords share the plugins, so a second copy would bring the old ones.
   for phencord in [
      InstalledBuild::None,
      InstalledBuild::Older,
      InstalledBuild::Current,
   ] {
      let two = with(vec![
         install(HERE, phencord),
         install(OTHER, InstalledBuild::Newer),
      ]);
      assert!(!acts(&two).contains(&Act::Setup), "{phencord:?}");
      assert!(acts(&one(phencord)).contains(&Act::Setup), "{phencord:?}");
   }
}

#[test]
fn try_again_repeats_what_has_failed() {
   let mut setup = with(vec![]);
   setup.act(Act::Setup);
   fails(&mut setup);
   assert_eq!(
      press(&mut setup),
      ("Try again".to_owned(), Some(Command::Setup))
   );

   for (state, act, command) in [
      (InstalledBuild::None, Act::Install, installs(false)),
      (InstalledBuild::Older, Act::Install, installs(false)),
      (InstalledBuild::Current, Act::Start, starts(false)),
      (InstalledBuild::Current, Act::StartSafe, starts(true)),
   ] {
      let mut model = one(state);
      assert_eq!(model.act(act), Some(command.clone()));
      fails(&mut model);
      let screen = model.screen();
      assert_eq!(screen.title, "It did not work");
      assert_eq!(labels(&screen.rows())[0], "Technical text");
      assert_eq!(press(&mut model), ("Try again".to_owned(), Some(command)));
      // Pressed again, the old trouble is not told any more.
      assert!(model.failure.is_none());
   }

   // The key was denied: Phencord is there, but macOS refuses Discord now.
   let mut denied = one(InstalledBuild::None);
   denied.act(Act::Install);
   hear(
      &mut denied,
      News::Snapshot(snapshot(vec![install(HERE, InstalledBuild::Current)])),
   );
   hear(&mut denied, knows(true, false));
   fails(&mut denied);
   assert_eq!(
      press(&mut denied),
      ("Try again".to_owned(), Some(installs(true)))
   );

   // A download that breaks off leaves the bird as far as it was.
   let mut setup = with(vec![]);
   setup.act(Act::Setup);
   fails(&mut setup);
   assert_eq!(setup.screen().look.laid, None);

   // Something else is needed next.
   let mut removal = one(InstalledBuild::Current);
   removal.act(Act::Uninstall);
   fails(&mut removal);
   assert_eq!(
      press(&mut removal),
      ("Start Discord".to_owned(), Some(starts(false)))
   );
}

#[test]
fn a_removal_is_asked_for_first() {
   let mut model = one(InstalledBuild::Current);
   let before = model.screen();
   assert!(labels(&before.rows()).contains(&"Uninstall"));
   assert_eq!(model.act(Act::AskUninstall), None);
   let question = model.screen();
   assert!(question.is_back && question.rows().is_empty());
   assert_eq!(question.title, "Take Phencord out of this Discord?");
   model.act(Act::Back);
   assert_eq!(model.screen().title, before.title);

   model.act(Act::AskUninstall);
   let command = Command::Uninstall(HERE.into());
   assert_eq!(press(&mut model), ("Uninstall".to_owned(), Some(command)));
   hear(
      &mut model,
      News::Snapshot(snapshot(vec![install(HERE, InstalledBuild::None)])),
   );
   hear(&mut model, News::Finished(Done::Removed));
   hear(&mut model, News::Idle);
   assert_eq!(model.screen().title, "Phencord is gone");
   assert_eq!(
      press(&mut model),
      ("Install again".to_owned(), Some(installs(false)))
   );
}

#[test]
fn another_discord_can_be_chosen() {
   // With nothing to choose from the system asks at once.
   let alone = one(InstalledBuild::Current);
   assert!(acts(&alone).contains(&Act::ChoosePlace));
   assert!(!acts(&alone).contains(&Act::AskChoose));

   let mut two = with(vec![
      install(HERE, InstalledBuild::Current),
      install(OTHER, InstalledBuild::None),
   ]);
   assert_eq!(two.act(Act::AskChoose), None);
   assert_eq!(two.sheet, Sheet::Chooser);
   let [choice] = two.choices().try_into().unwrap();
   assert_eq!(choice.hint, OTHER);
   let look = Command::Look(Some(OTHER.into()));
   assert_eq!(two.act(choice.act), Some(look.clone()));
   assert_eq!(two.sheet, Sheet::None);

   let mut place = one(InstalledBuild::Current);
   assert_eq!(place.choose_place(OTHER.into()), Some(look));
   assert!(place.running.is_some());
}

#[test]
fn a_success_is_not_told_again() {
   let mut model = one(InstalledBuild::Current);
   model.act(Act::Start);
   hear(&mut model, News::Finished(Done::Started));
   hear(&mut model, News::Idle);
   assert_eq!(model.screen().title, "Discord is starting");
   model.choose_place(OTHER.into());
   hear(&mut model, News::Idle);
   assert_eq!(model.screen().title, "Phencord is in Discord Phoenix");
}

#[test]
fn the_new_installer_can_be_got_from_its_page() {
   let page = "Open the release page";
   for offered in [false, true] {
      let mut model = one(InstalledBuild::Current);
      hear(&mut model, update(true));
      assert_eq!(model.act(Act::GetUpdate), Some(Command::SelfUpdate));
      fails_with(&mut model, offered);
      assert_eq!(labels(&model.screen().rows()).contains(&page), offered);
      let open = Command::OpenUrl("https://page".to_owned());
      assert_eq!(model.act(Act::OpenRelease), Some(open));
   }
}

#[test]
fn it_only_says_that_phencord_was_here_when_that_is_sure() {
   let was_here = |installs| {
      let snapshot = EnvSnapshot {
         was_here: true,
         ..snapshot(installs)
      };
      let screen = told(snapshot).screen();
      let is_said = screen.text.contains("in this Discord before");
      assert_eq!(is_said, screen.look.brass, "the hook tells the same");
      is_said
   };
   let without = || install(HERE, InstalledBuild::None);
   assert!(was_here(vec![without()]));
   assert!(!was_here(vec![
      without(),
      install(OTHER, InstalledBuild::Current)
   ]));
   assert_eq!(one(InstalledBuild::None).screen().look.card, 1.0);
}

#[test]
fn only_findings_about_the_last_look_count() {
   let look_again = |model: &mut Model| {
      let next = snapshot(vec![install(HERE, InstalledBuild::Current)]);
      hear(
         model,
         News::Snapshot(EnvSnapshot {
            number: NUMBER + 1,
            ..next
         }),
      );
   };
   // The first look takes longest, and by then Discord can have been changed.
   let mut model = one(InstalledBuild::Current);
   look_again(&mut model);
   hear(&mut model, knows(false, false));
   assert_eq!(model.screen().title, "Phencord is in Discord Phoenix");

   for mut model in [refused(), unknown()] {
      assert_ne!(model.screen().title, "Phencord is in Discord Phoenix");
      look_again(&mut model);
      assert_eq!(model.screen().title, "Phencord is in Discord Phoenix");
   }
}

#[test]
fn an_old_build_is_only_replaced() {
   let puts_it_in = |act: &Act| matches!(act, Act::Install | Act::Repair);
   for (phencord, is_in) in [
      (InstalledBuild::None, false),
      (InstalledBuild::Older, true),
      (InstalledBuild::Current, true),
   ] {
      let model = left_behind(phencord);
      assert!(model.screen().text.contains("Discord Development stops"));
      assert!(!acts(&model).iter().any(puts_it_in), "{phencord:?}");
      assert_eq!(acts(&model).contains(&Act::AskUninstall), is_in);
   }
   // This installer is older than what is in there and may not know better.
   let newer = left_behind(InstalledBuild::Newer);
   assert!(!acts(&newer).contains(&Act::Setup));
   assert_eq!(newer.screen().title, "Phencord is in Discord Phoenix");

   // It came out, and the way back is the stable build as well.
   let mut removed = left_behind(InstalledBuild::Current);
   removed.act(Act::AskUninstall);
   removed.act(Act::Uninstall);
   let after = left_behind(InstalledBuild::None).snapshot.unwrap();
   hear(&mut removed, News::Snapshot(after));
   hear(&mut removed, News::Finished(Done::Removed));
   hear(&mut removed, News::Idle);
   assert_eq!(removed.screen().title, "Phencord is gone");
   assert!(!acts(&removed).iter().any(puts_it_in));
   assert_eq!(press(&mut removed).1, Some(Command::Setup));
}

#[test]
fn an_old_build_is_not_replaced_next_to_a_newer_phencord() {
   for phencord in [InstalledBuild::None, InstalledBuild::Older] {
      let mut old = install(HERE, phencord);
      old.old_build = Some("Development".to_owned());
      let model = with(vec![old, install(OTHER, InstalledBuild::Newer)]);
      let is_change = |act: &Act| matches!(act, Act::Install | Act::Repair | Act::Setup);
      assert!(!acts(&model).iter().any(is_change), "{phencord:?}");
      assert!(model.screen().text.contains("newer Phencord"));
   }
}

#[test]
fn phencord_only_comes_out_of_the_usual_discord() {
   let mut model = misplaced();
   assert_eq!(model.screen().title, "Phencord is in your usual Discord");
   let puts_it_in = |act: &Act| matches!(act, Act::Install | Act::Repair);
   assert!(!acts(&model).iter().any(puts_it_in));
   assert_eq!(press(&mut model), ("Uninstall".to_owned(), None));
   assert_eq!(
      press(&mut model),
      (
         "Uninstall".to_owned(),
         Some(Command::Uninstall(HERE.into()))
      )
   );

   // The buttons are for the Phoenix that is there, or for a new one.
   for (next, text, label, command) in [
      (
         vec![],
         "Discord Phoenix is not on this computer yet. One click gets it",
         "Download and install",
         Command::Setup,
      ),
      (
         vec![install(OTHER, InstalledBuild::None)],
         "Discord Phoenix is here, but without Phencord. ",
         "Install Phencord",
         Command::Install {
            path:   OTHER.into(),
            repair: false,
         },
      ),
      (
         vec![install(OTHER, InstalledBuild::Newer)],
         "Phencord is in Discord Phoenix. It is v0.4.0",
         "Start Discord",
         Command::Launch {
            path: OTHER.into(),
            safe: false,
         },
      ),
   ] {
      let mut model = came_out(next);
      let screen = model.screen();
      assert_eq!(screen.title, "Phencord is gone from your usual Discord");
      assert!(screen.text.starts_with(text), "{}", screen.text);
      assert_eq!(press(&mut model), (label.to_owned(), Some(command)));
   }
}

#[test]
fn nothing_covers_a_failure() {
   let mut model = with(vec![
      install(HERE, InstalledBuild::Current),
      install(OTHER, InstalledBuild::None),
   ]);
   model.act(Act::AskChoose);
   assert_eq!(model.sheet, Sheet::Chooser);
   fails(&mut model);
   assert_eq!(model.screen().title, "It did not work");
   assert_eq!((model.asking, model.sheet), (Asking::Nothing, Sheet::None));

   // The page did not open in the browser.
   let mut model = one(InstalledBuild::Current);
   hear(&mut model, update(false));
   model.act(Act::GetUpdate);
   fails(&mut model);
   assert_eq!(model.screen().note, "");
}

#[test]
fn a_sheet_goes_when_it_has_nothing_to_show() {
   let mut model = unknown();
   model.act(Act::More);
   assert_eq!(model.sheet, Sheet::More);
   model.act(Act::More);
   assert_eq!(model.sheet, Sheet::None);

   model.act(Act::Details);
   hear(&mut model, update(true));
   assert_eq!(model.sheet, Sheet::Details);
   // The new answer has no technical text.
   hear(&mut model, knows(true, true));
   assert_eq!(model.sheet, Sheet::None);

   model.act(Act::More);
   model.act(Act::Start);
   assert_eq!(model.sheet, Sheet::None);
}

#[test]
fn an_update_in_the_browser_is_told_until_the_next_click() {
   let mut model = one(InstalledBuild::Current);
   hear(&mut model, update(false));
   assert!(matches!(
      model.act(Act::GetUpdate),
      Some(Command::OpenUrl(_))
   ));
   assert!(model.running.is_none(), "nobody waits for a browser");
   assert_eq!(model.screen().note, "It opens in your browser");
   model.act(Act::More);
   assert_ne!(model.screen().note, "It opens in your browser");
}

#[test]
fn the_picture_misses_as_many_pins_as_the_words_say() {
   for (trouble, lost) in [
      ("1 of 141 plugin files is missing or damaged.", 1),
      ("2 of 141 plugin files are missing or damaged.", 2),
      ("99 of 141 plugin files are missing or damaged.", 3),
      ("The plugin files are missing.", 3),
   ] {
      assert_eq!(damaged(trouble).screen().look.lost, lost, "{trouble}");
   }
   assert_eq!(one(InstalledBuild::Current).screen().look.lost, 0);
}

#[test]
fn pages_are_only_promised_where_there_are_some() {
   let text = |os: &str, arch: &str| {
      let installs = vec![install(HERE, InstalledBuild::Current)];
      let snapshot = EnvSnapshot {
         os: os.to_owned(),
         arch: arch.to_owned(),
         ..snapshot(installs)
      };
      told(snapshot).screen().text
   };
   for (os, arch) in [
      ("windows", "x86_64"),
      ("linux", "x86_64"),
      ("macos", "aarch64"),
   ] {
      assert!(
         text(os, arch).contains("look for Phencord Settings"),
         "{os} {arch}"
      );
   }
   for os in ["windows", "linux"] {
      assert!(
         text(os, "aarch64").contains("no settings pages yet"),
         "{os}"
      );
   }
}

fn downloads(done: u64) -> News {
   News::Work(Progress {
      step: Step::Phoenix,
      label: "Downloading".to_owned(),
      done: done * 1_000_000,
      total: Some(250_000_000),
      ..Progress::default()
   })
}

#[test]
fn a_download_says_how_long_it_takes_and_does_not_jump() {
   let mut model = with(vec![]);
   model.act(Act::Setup);
   let start = Instant::now();
   let mut at = |seconds: u64, done| {
      model.hear(downloads(done), start + Duration::from_secs(seconds));
      let screen = model.screen();
      (screen.busy, screen.note)
   };
   assert_eq!(at(0, 5), ("5 of 250 MB".to_owned(), String::new()));
   assert_eq!(at(2, 7).1, "", "too early to know");
   // One megabyte a second.
   assert_eq!(at(4, 9).1, "About 4 minutes left");
   for second in 5..60 {
      at(second, 5 + second);
   }
   assert_eq!(at(60, 65).1, "About 3 minutes left");
   // A third slower for a moment.
   assert_eq!(at(65, 67).1, "About 3 minutes left");
   // Really slower.
   assert_eq!(at(80, 68).1, "About 46 minutes left");
   // Much faster.
   assert_eq!(at(90, 160).1, "About 30 seconds left");
   assert_eq!(at(94, 249).1, "A few seconds left");

   // The next step has no numbers, but it may have something to say.
   let note = "macOS may ask for a key.";
   let next = Progress {
      step: Step::Phencord,
      note,
      ..Progress::default()
   };
   hear(&mut model, News::Work(next));
   let screen = model.screen();
   assert_eq!((screen.text.as_str(), screen.note.as_str()), (note, ""));
}

#[test]
fn somebody_who_wants_to_go_is_asked_to_wait() {
   let mut model = one(InstalledBuild::None);
   model.act(Act::Install);
   model.asked_to_go = true;
   assert!(model.screen().text.starts_with("Please wait"));
   fails(&mut model);
   model.act(Act::Install);
   assert!(!model.screen().text.starts_with("Please wait"));
}
