use std::{
   cell::{
      Cell,
      RefCell,
   },
   path::PathBuf,
   rc::Rc,
   sync::PoisonError,
};

use anyhow::anyhow;
use futures::channel::mpsc::{
   UnboundedSender,
   unbounded,
};
use gpui::{
   AnyWindowHandle,
   KeyDownEvent,
   KeyUpEvent,
   Keystroke,
   Modifiers,
   TestAppContext,
   VisualTestContext,
   WindowBounds,
   WindowOptions,
   point,
   px,
   size,
};

use super::{
   GUARD,
   HERE,
   NUMBER,
   OTHER,
   install,
   screen,
   snapshot,
};
use crate::{
   actions::{
      DetectedInstall,
      InstalledBuild,
      UpdateSummary,
   },
   fill_with_festive,
   model::{
      Asking,
      Sheet,
   },
   window::Installer,
   work::{
      Command,
      InFlightGuard,
      News,
   },
};

/// In the middle of each button, the window has the size of the drawing.
pub(super) const CARD: [f32; 2] = [628.0, 544.0];
pub(super) const TAG: [f32; 2] = [813.0, 544.0];
/// The left wing, and a place without anything.
const WING: [f32; 2] = [140.0, 200.0];
const NOWHERE: [f32; 2] = [400.0, 560.0];
/// On the paper of the sheet, below its last row.
const PAPER: [f32; 2] = [628.0, 495.0];

/// The real window on a screen that only exists in the test.
pub(super) struct Stage {
   pub(super) cx:     VisualTestContext,
   pub(super) window: AnyWindowHandle,
   commands:          Rc<RefCell<Vec<Command>>>,
   sender:            UnboundedSender<News>,
}

impl Stage {
   pub(super) fn new_with(is_festive: bool, calm: bool) -> Self {
      let cx = TestAppContext::single();
      let (sender, news) = unbounded();
      let commands = Rc::new(RefCell::new(Vec::new()));
      let run = {
         let commands = commands.clone();
         move |command| commands.borrow_mut().push(command)
      };
      let options = WindowOptions {
         window_bounds: Some(WindowBounds::Windowed(screen(860.0, 620.0))),
         ..WindowOptions::default()
      };
      cx.update(|cx| {
         cx.set_reduce_motion(calm);
         cx.open_window(options, move |window, cx| {
            fill_with_festive(window, run, news, is_festive, cx)
         })
         .detach()
      });
      cx.run_until_parked();
      let window = cx.windows()[0];
      Self {
         cx: VisualTestContext::from_window(window, &cx),
         window,
         commands,
         sender,
      }
   }

   fn new() -> Self {
      Self::new_with(false, false)
   }

   pub(super) fn with_mode(installs: Vec<DetectedInstall>, is_festive: bool, calm: bool) -> Self {
      let mut stage = Self::new_with(is_festive, calm);
      stage.tell(News::Snapshot(snapshot(installs)));
      stage.commands();
      stage
   }

   fn with(installs: Vec<DetectedInstall>) -> Self {
      Self::with_mode(installs, false, false)
   }

   pub(super) fn tell(&mut self, news: News) {
      self.sender.unbounded_send(news).unwrap();
      self.cx.run_until_parked();
   }

   /// What the window has asked for since the last time.
   pub(super) fn commands(&mut self) -> Vec<Command> {
      self.commands.borrow_mut().drain(..).collect()
   }

   pub(super) fn click(&mut self, [x, y]: [f32; 2]) -> Vec<Command> {
      let at = point(px(x), px(y));
      self.cx.simulate_mouse_move(at, None, Modifiers::default());
      self.cx.simulate_click(at, Modifiers::default());
      self.commands()
   }

   fn press(&mut self, keys: &'static str) -> Vec<Command> {
      for key in keys.split(' ') {
         let keystroke = Keystroke::parse(key).unwrap();
         self.cx.simulate_event(KeyDownEvent {
            keystroke:              keystroke.clone(),
            is_held:                false,
            prefer_character_input: false,
         });
         self.cx.simulate_event(KeyUpEvent { keystroke });
      }
      self.commands()
   }

   /// A key that stays down says so again and again.
   fn hold(&mut self, key: &'static str) -> Vec<Command> {
      self.cx.simulate_event(KeyDownEvent {
         keystroke:              Keystroke::parse(key).unwrap(),
         is_held:                true,
         prefer_character_input: false,
      });
      self.commands()
   }

   pub(super) fn read<R>(&mut self, read: impl FnOnce(&Installer) -> R) -> R {
      let window = self.window.downcast::<Installer>().unwrap();
      let cx: &TestAppContext = &self.cx;
      cx.read(|cx| read(window.read(cx).unwrap()))
   }

   /// Changes something, and the window is drawn again.
   pub(super) fn update(&mut self, change: impl FnOnce(&mut Installer)) {
      let window = self.window.downcast::<Installer>().unwrap();
      let change = |installer: &mut Installer, _: &mut _, cx: &mut gpui::Context<Installer>| {
         change(installer);
         cx.notify();
      };
      window.update(&mut *self.cx, change).unwrap();
      self.cx.run_until_parked();
   }

   fn sheet(&mut self) -> Sheet {
      self.read(|installer| installer.model.sheet)
   }

   fn asking(&mut self) -> Asking {
      self.read(|installer| installer.model.asking)
   }

   /// Whether the keys work on the card.
   fn has_card(&mut self) -> bool {
      let card = self.read(|installer| installer.focus.card.clone());
      self.cx.update(|window, _| card.is_focused(window))
   }

   /// Answers the dialog of the system, `None` closes it.
   fn show_place(&mut self, path: Option<&str>) -> Vec<Command> {
      assert!(self.cx.did_prompt_for_paths());
      let paths = path.map(|path| vec![PathBuf::from(path)]);
      self.cx.simulate_path_prompt_response(|options| {
         // An app of a Mac is a file for its dialog, elsewhere it is a folder.
         assert!(options.directories && !options.multiple);
         paths
      });
      self.cx.run_until_parked();
      self.commands()
   }

   /// Not every Linux has such a dialog. Returns what the window says then.
   fn cannot_ask(&mut self) -> String {
      let installer = self.window.downcast::<Installer>().unwrap();
      let error = Err(anyhow!("no portal"));
      let said = installer.update(&mut *self.cx, |installer, _, cx| {
         installer.choose_place(error, cx);
         installer.screen.title.clone()
      });
      said.unwrap()
   }
}

fn fine() -> Stage {
   Stage::with(vec![install(HERE, InstalledBuild::Current)])
}

pub(super) fn starts() -> Vec<Command> {
   vec![Command::Launch {
      path: HERE.into(),
      safe: false,
   }]
}

fn looks_at(path: &str) -> Vec<Command> {
   vec![Command::Look(Some(path.into()))]
}

#[test]
fn it_looks_at_the_computer_and_for_an_update_first() {
   let mut stage = Stage::new();
   assert_eq!(stage.commands(), [
      Command::Look(None),
      Command::CheckUpdate
   ]);
   // Before the answer there is nothing to press.
   assert_eq!(stage.click(CARD), []);
   assert_eq!(stage.press("enter"), []);
}

#[test]
fn a_click_on_the_card_does_what_it_says_and_only_once() {
   let mut stage = Stage::with(vec![install(HERE, InstalledBuild::None)]);
   let install = Command::Install {
      path:   HERE.into(),
      repair: false,
   };
   assert_eq!(stage.click(CARD), std::slice::from_ref(&install));
   assert_eq!(stage.click(CARD), []);
   assert_eq!(stage.press("enter"), []);
   assert_eq!(stage.click(TAG), []);
   assert_eq!(stage.sheet(), Sheet::None);

   stage.tell(News::Idle);
   assert_eq!(stage.click(CARD), [install]);
}

#[test]
fn everything_can_be_done_with_the_keys() {
   let mut stage = fine();
   // Still down from the window before this one.
   assert_eq!(stage.hold("enter"), []);
   assert_eq!(stage.press("enter"), starts());
   stage.tell(News::Idle);

   // Past the card to the tag, and to the last row of its sheet.
   stage.press("tab tab enter");
   assert_eq!(stage.sheet(), Sheet::More);
   assert_eq!(stage.press("up enter"), []);
   assert_eq!(stage.asking(), Asking::Uninstall);

   // A question wants a real answer.
   let mut stage = asked_for_removal();
   assert_eq!(stage.press("enter"), []);
   assert_eq!(stage.press("tab enter"), [Command::Uninstall(HERE.into())]);

   let mut stage = asked_for_removal();
   stage.press("escape");
   assert_eq!(stage.asking(), Asking::Nothing);

   let mut stage = fine();
   stage.click(TAG);
   assert_eq!(stage.press("escape"), []);
   assert_eq!(stage.sheet(), Sheet::None);
}

fn asked_for_removal() -> Stage {
   let mut stage = fine();
   stage.click(TAG);
   stage.press("up enter");
   assert_eq!(stage.asking(), Asking::Uninstall);
   stage
}

#[test]
fn a_question_can_be_answered_with_the_mouse() {
   let mut stage = asked_for_removal();
   assert_eq!(stage.click(TAG), []);
   assert_eq!(stage.asking(), Asking::Nothing);
   let mut stage = asked_for_removal();
   assert_eq!(stage.click(CARD), [Command::Uninstall(HERE.into())]);
}

#[test]
fn a_click_beside_the_sheet_closes_it() {
   let mut stage = fine();
   // The sheet is in its place at once.
   stage.cx.update(|_, cx| cx.set_reduce_motion(true));
   stage.click(TAG);
   assert_eq!(stage.sheet(), Sheet::More);
   assert_eq!(stage.click(PAPER), []);
   assert_eq!(stage.sheet(), Sheet::More);
   assert_eq!(stage.click(WING), []);
   assert_eq!(stage.sheet(), Sheet::None);
   let has_dyed = stage.read(|installer| installer.model.has_dyed);
   assert!(!has_dyed, "that click was for the sheet");
}

#[test]
fn only_the_bird_takes_other_colors() {
   let own = |stage: &mut Stage| stage.read(|installer| installer.motion.scene.own);
   let mut stage = fine();
   let first = own(&mut stage);
   stage.click(NOWHERE);
   assert_eq!(own(&mut stage), first);
   stage.click(WING);
   assert_ne!(own(&mut stage), first);

   // Without Phencord it has none.
   let mut stage = Stage::with(vec![install(HERE, InstalledBuild::None)]);
   stage.click(WING);
   assert_eq!(own(&mut stage), first);
}

#[test]
fn the_window_stays_open_until_discord_is_whole_again() {
   let _alone = GUARD.lock().unwrap_or_else(PoisonError::into_inner);
   let mut stage = Stage::with(vec![install(HERE, InstalledBuild::None)]);
   stage.click(CARD);
   let work = InFlightGuard::try_acquire().unwrap();
   assert!(!stage.cx.simulate_close());
   let text = stage.read(|installer| installer.screen.text.clone());
   assert!(text.starts_with("Please wait"), "{text}");
   drop(work);
   assert!(stage.cx.simulate_close());
}

#[test]
fn another_place_is_asked_for_in_the_dialog_of_the_system() {
   // "I have Discord Phoenix already" is the only row.
   let mut stage = Stage::with(vec![]);
   stage.click(TAG);
   assert_eq!(stage.press("down enter"), []);
   assert_eq!(stage.show_place(Some(OTHER)), looks_at(OTHER));

   let mut stage = Stage::with(vec![]);
   stage.click(TAG);
   stage.press("down enter");
   assert_eq!(stage.show_place(None), []);
   assert_eq!(
      stage.cannot_ask(),
      "The system cannot show a window for this"
   );
   assert_eq!(stage.click(CARD), [Command::Setup]);
}

#[test]
fn the_list_of_discords_waits_for_the_dialog() {
   let asked = || {
      let mut stage = Stage::with(vec![
         install(HERE, InstalledBuild::None),
         install(OTHER, InstalledBuild::None),
      ]);
      stage.click(TAG);
      stage.press("down enter");
      // "Another place"
      assert_eq!(stage.click(CARD), []);
      stage
   };
   // Somebody closes the dialog and takes one from the list after all.
   let mut stage = asked();
   assert_eq!(stage.show_place(None), []);
   assert_eq!(stage.sheet(), Sheet::Chooser);
   assert_eq!(stage.press("down enter"), looks_at(OTHER));

   let mut stage = asked();
   assert_eq!(stage.show_place(Some("/new")), looks_at("/new"));
   assert_eq!(
      (stage.asking(), stage.sheet()),
      (Asking::Nothing, Sheet::None)
   );

   let mut stage = asked();
   assert_eq!(
      stage.cannot_ask(),
      "The system cannot show a window for this"
   );
   assert_eq!(
      (stage.asking(), stage.sheet()),
      (Asking::Nothing, Sheet::None)
   );
   assert_eq!(stage.press("enter").len(), 1, "the main button works again");
}

#[test]
fn the_keys_only_reach_what_can_be_pressed() {
   let mut stage = fine();
   stage.press("tab");
   assert!(stage.has_card());
   assert_eq!(stage.press("enter"), starts());
   // It only says how far the work is.
   assert!(!stage.has_card());
   stage.press("tab");
   assert!(!stage.has_card());
   stage.tell(News::Idle);
   stage.press("tab");
   assert!(stage.has_card());
}

#[test]
fn a_long_version_does_not_run_out_of_the_window() {
   let mut stage = fine();
   stage.tell(News::Update(UpdateSummary {
      latest:          "0.3.7-nightly.20261224.512".to_owned(),
      has_update:      true,
      url:             "https://page".to_owned(),
      can_self_update: true,
   }));
   // Both are 232 wide here and share 310. The one on the right is whole.
   assert_eq!(stage.click([535.0, 601.0]), []);
   assert!(stage.read(|installer| installer.model.has_dyed));
   assert_eq!(stage.click([615.0, 601.0]), [Command::SelfUpdate]);
}

#[test]
fn a_pointer_that_meets_nothing_does_not_paint() {
   let mut stage = fine();
   let installer = stage.window.downcast::<Installer>().unwrap();
   let installer = stage.cx.read(|cx| installer.entity(cx).unwrap());
   let told = Rc::new(Cell::new(0));
   let count = told.clone();
   stage.cx.update(|_, cx| {
      cx.observe(&installer, move |_, _| count.set(count.get() + 1))
         .detach();
   });
   let mut go = |[x, y]: [f32; 2]| {
      let at = point(px(x), px(y));
      stage.cx.simulate_mouse_move(at, None, Modifiers::default());
      stage.cx.run_until_parked();
      told.replace(0)
   };
   go(NOWHERE);
   assert_eq!(go([NOWHERE[0] + 4.0, NOWHERE[1]]), 0);
   assert!(go(WING) > 0, "it is over the bird");
   assert!(go([WING[0], WING[1] + 60.0]) > 0, "and over its strings");
}

#[test]
fn one_of_several_discords_is_chosen_from_the_sheet() {
   let mut stage = Stage::with(vec![
      install(HERE, InstalledBuild::None),
      install(OTHER, InstalledBuild::None),
   ]);
   stage.click(TAG);
   stage.press("down enter");
   assert_eq!(stage.sheet(), Sheet::Chooser);
   // A question only goes with an answer.
   stage.click(NOWHERE);
   assert_eq!(stage.sheet(), Sheet::Chooser);
   assert_eq!(stage.press("down enter"), looks_at(OTHER));
}

#[test]
fn the_technical_text_can_be_copied() {
   let mut stage = fine();
   stage.tell(News::Knows {
      number: NUMBER,
      known:  false,
      starts: true,
      detail: "settings: missing".to_owned(),
   });
   stage.click(TAG);
   stage.press("down enter");
   assert_eq!(stage.sheet(), Sheet::Details);
   // The first row of the new sheet has the focus.
   stage.press("enter");
   let copied = stage.cx.read_from_clipboard().and_then(|item| item.text());
   assert_eq!(copied.as_deref(), Some("settings: missing"));
}

#[test]
fn the_window_can_have_any_size() {
   for is_festive in [false, true] {
      let mut stage = Stage::with_mode(
         vec![install(HERE, InstalledBuild::Current)],
         is_festive,
         false,
      );
      for (width, height) in [(0.0, 0.0), (1.0, 1.0), (700.0, 505.0), (2560.0, 1400.0)] {
         stage.cx.simulate_resize(size(px(width), px(height)));
         stage.cx.run_until_parked();
      }
      stage.cx.simulate_resize(size(px(860.0), px(620.0)));
      stage.cx.run_until_parked();
      assert_eq!(stage.click(CARD), starts(), "festive={is_festive}");
   }
}
