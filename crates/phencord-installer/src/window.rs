//! What the window remembers, how time goes on in it, and what the hands do.
//! How it looks is in `view`.

use std::{
   path::PathBuf,
   sync::Arc,
   time::Instant,
};

use anyhow::Result;
use futures::{
   StreamExt,
   channel::mpsc::UnboundedReceiver,
};
use gpui::{
   App,
   ClickEvent,
   ClipboardItem,
   Context,
   FocusHandle,
   KeyDownEvent,
   MouseMoveEvent,
   PathPromptOptions,
   RenderImage,
   Window,
   px,
};
use image::{
   Frame,
   RgbaImage,
};

use crate::{
   model::{
      Act,
      Asking,
      Model,
      Sheet,
   },
   picture::{
      bird::Point,
      layers::Image,
      motion::{
         CARD_BUTTON,
         Motion,
         TAG_BUTTON,
      },
      paper::Spot,
      scene::{
         BOARD,
         CORDS,
         LABEL,
         LIVE,
         MAIN,
         OUTFIT,
         SHADES,
         View,
      },
   },
   screens::Screen,
   winter::Winter,
   words::{
      Fit,
      Fonts,
      Texts,
   },
   work::{
      self,
      Command,
      News,
   },
};

/// How far a button goes down under a finger.
const PRESSED: f64 = -1.4;

/// What was painted last. GPUI holds a copy of each picture for the graphics
/// card, so an old one has to be given back.
#[derive(Default)]
pub(crate) struct Pictures {
   pub board:     Option<Arc<RenderImage>>,
   pub card:      Option<Arc<RenderImage>>,
   pub tag:       Option<Arc<RenderImage>>,
   pub sheet:     Option<Arc<RenderImage>>,
   /// With its place in pixels of the window.
   pub outfit:    Option<Arc<RenderImage>>,
   pub outfit_at: [f64; 2],
}

pub(crate) fn put(place: &mut Option<Arc<RenderImage>>, image: Image, window: &mut Window) {
   let Some(pixels) = RgbaImage::from_raw(image.width, image.height, image.pixels) else {
      return;
   };
   let new = Arc::new(RenderImage::new([Frame::new(pixels)]));
   if let Some(old) = place.replace(new) {
      let _ = window.drop_image(old);
   }
}

pub(crate) struct Focus {
   /// While no button has it. Keys only get to something with the focus.
   pub board: FocusHandle,
   pub card:  FocusHandle,
   pub tag:   FocusHandle,
   pub dye:   FocusHandle,
   pub link:  FocusHandle,
   pub rows:  Vec<FocusHandle>,
}

/// For the keys Tab and Enter. The number is the place in their order.
fn tab_stop(place: isize, cx: &App) -> FocusHandle {
   cx.focus_handle().tab_index(place).tab_stop(true)
}

pub(crate) struct Installer {
   pub model:        Model,
   pub screen:       Screen,
   pub motion:       Motion,
   pub fonts:        Fonts,
   pub fit:          Fit,
   pub pictures:     Pictures,
   pub focus:        Focus,
   /// Grows with every new title, so that it fades in.
   pub title_number: usize,
   /// The same for every new sheet.
   pub sheet_number: usize,
   pub is_over_bird: bool,
   pub is_copied:    bool,
   /// The size and the sharpness of the paper of the sheet.
   pub sheet_size:   Option<([f64; 2], f64)>,
   is_on_card:       bool,
   /// Where the pointer was last on the board.
   pointer:          Option<Point>,
   /// `None` while everything is still.
   moved_at:         Option<Instant>,
   /// The program has said what is installed.
   has_picture:      bool,
   pub winter:       Option<Winter>,
   pub sheet_at:     Option<Spot>,
   /// Does the commands. Tests only look at them.
   run:              Box<dyn Fn(Command)>,
}

impl Installer {
   pub fn with_festive(
      run: impl Fn(Command) + 'static,
      is_festive: bool,
      window: &mut Window,
      cx: &mut Context<Self>,
   ) -> Self {
      let model = Model::default();
      let board = cx.focus_handle();
      board.focus(window, cx);
      // The button that had it may be gone with its sheet.
      cx.on_focus_lost(window, |this, window, cx| {
         this.focus.board.focus(window, cx)
      })
      .detach();
      let calm = cx.reduce_motion();
      if is_festive && !calm {
         cx.observe_window_activation(window, |_, _, cx| cx.notify())
            .detach();
         cx.observe_window_visibility(window, |_, _, _, cx| cx.notify())
            .detach();
      }
      Self {
         screen: model.screen(),
         model,
         motion: Motion::with_festive(calm, is_festive),
         fonts: Fonts::of_this_computer(cx),
         fit: Fit::default(),
         pictures: Pictures::default(),
         focus: Focus {
            board,
            card: tab_stop(1, cx),
            tag: tab_stop(2, cx),
            dye: tab_stop(3, cx),
            link: tab_stop(4, cx),
            rows: Vec::new(),
         },
         title_number: 0,
         sheet_number: 0,
         is_over_bird: false,
         is_copied: false,
         sheet_size: None,
         is_on_card: false,
         pointer: None,
         moved_at: None,
         has_picture: false,
         winter: is_festive.then(|| Winter::new(calm)),
         sheet_at: None,
         run: Box::new(run),
      }
   }

   #[cfg(test)]
   pub(crate) fn requested_frame(&self) -> bool {
      self.moved_at.is_some()
   }

   pub fn is_waiting(&self) -> bool {
      !self.has_picture
   }

   // ---- The program ----

   pub fn listen(mut news: UnboundedReceiver<News>, cx: &mut Context<Self>) {
      cx.spawn(async move |this, cx| {
         while let Some(news) = news.next().await {
            if this.update(cx, |this, cx| this.hear(news, cx)).is_err() {
               break;
            }
         }
      })
      .detach();
   }

   pub fn hear(&mut self, news: News, cx: &mut Context<Self>) {
      if matches!(news, News::Quit) {
         cx.quit();
         return;
      }
      self.model.hear(news, Instant::now());
      self.show(cx);
   }

   /// Shows what the model says now.
   fn show(&mut self, cx: &mut Context<Self>) {
      let screen = self.model.screen();
      if screen.title != self.screen.title {
         self.title_number += 1;
      }
      self.screen = screen;
      let rows = match self.model.sheet {
         Sheet::None => 0,
         Sheet::More => self.screen.rows().len(),
         Sheet::Details => 2,
         Sheet::Chooser => self.model.choices().len(),
      };
      self.focus.rows.truncate(rows);
      for i in self.focus.rows.len()..rows {
         self.focus.rows.push(tab_stop(5 + i as isize, cx));
      }
      let is_ready = self.is_on_card && self.screen.main.is_some();
      self.motion.hover[CARD_BUTTON] = f64::from(is_ready);
      if self.has_picture {
         self.motion.show(self.screen.look);
      } else if self.model.snapshot.is_some() {
         self.motion.show_first(self.screen.look);
         self.has_picture = true;
      }
      cx.notify();
   }

   pub fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
      match act {
         Act::Close => {
            if self.may_leave(cx) {
               cx.quit();
            }
            return;
         },
         Act::ChoosePlace => return self.ask_for_place(window, cx),
         _ => {},
      }
      let sheet = self.model.sheet;
      if let Some(command) = self.model.act(act) {
         (self.run)(command);
      }
      if sheet != self.model.sheet {
         self.sheet_number += 1;
         self.is_copied = false;
      }
      self.show(cx);
   }

   fn ask_for_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
      let answer = cx.prompt_for_paths(PathPromptOptions {
         // An app of a Mac is a file for its dialog.
         files:       cfg!(target_os = "macos"),
         directories: true,
         multiple:    false,
         prompt:      Some("Choose Discord Phoenix".into()),
      });
      // The list of Discords stays, somebody may close the dialog again.
      if self.model.sheet != Sheet::Chooser {
         self.model.sheet = Sheet::None;
      }
      self.show(cx);
      cx.spawn_in(window, async move |this, cx| {
         if let Ok(answer) = answer.await {
            let _ = this.update(cx, |this, cx| this.choose_place(answer, cx));
         }
      })
      .detach();
   }

   /// Takes the answer of the dialog, `None` when it was closed.
   pub fn choose_place(&mut self, answer: Result<Option<Vec<PathBuf>>>, cx: &mut Context<Self>) {
      match answer {
         Ok(paths) => {
            let path = paths.and_then(|paths| paths.into_iter().next());
            if let Some(command) = path.and_then(|path| self.model.choose_place(path)) {
               (self.run)(command);
            }
            self.show(cx);
         },
         Err(error) => {
            let trouble = "The system cannot show a window for this";
            self.hear(News::Failed(work::failure(trouble, "", &error)), cx);
         },
      }
   }

   /// Discord must not stay half changed. Says so in the window when it is not
   /// the time to close it.
   pub fn may_leave(&mut self, cx: &mut Context<Self>) -> bool {
      if !work::is_mutation_in_flight() {
         return true;
      }
      self.model.asked_to_go = true;
      self.show(cx);
      false
   }

   // ---- Time ----

   pub(crate) fn is_snowing(&self, window: &Window) -> bool {
      let size = window.viewport_size();
      size.width > px(0.0)
         && size.height > px(0.0)
         && window.is_window_active()
         && window.visibility().is_visible()
         && self.winter.as_ref().is_some_and(|winter| !winter.calm)
   }

   /// Moves the picture on and paints what has changed. It runs with every
   /// frame, and the frames only come while something moves.
   pub fn go_on(&mut self, window: &mut Window) {
      let size = window.viewport_size();
      self.motion.resize(View {
         width:  f64::from(size.width),
         height: f64::from(size.height),
         dpr:    f64::from(window.scale_factor()),
      });
      if self.has_picture {
         let now = Instant::now();
         let since = |at: Instant| now.duration_since(at).as_secs_f64().min(0.05);
         let dt = self.moved_at.map_or(1.0 / 60.0, since);
         let is_snowing = self.is_snowing(window);
         let snow = self.winter.as_mut();
         let snow_moves = snow.is_some_and(|winter| winter.advance(dt, is_snowing));
         let moving = self.motion.advance(dt) | snow_moves;
         self.moved_at = moving.then_some(now);
         if moving {
            window.request_animation_frame();
         }
      }

      let scene = &mut self.motion.scene;
      if scene.dirty & (BOARD | SHADES | CORDS | LIVE) != 0 {
         put(&mut self.pictures.board, scene.paint_board(), window);
      }
      if scene.dirty & MAIN != 0 {
         put(&mut self.pictures.card, scene.paint_card(), window);
      }
      if scene.dirty & LABEL != 0 {
         put(&mut self.pictures.tag, scene.paint_tag(), window);
      }
      if scene.dirty & OUTFIT != 0 {
         match scene.take_outfit() {
            Some((image, at)) => {
               put(&mut self.pictures.outfit, image, window);
               self.pictures.outfit_at = at;
            },
            None => {
               if let Some(old) = self.pictures.outfit.take() {
                  let _ = window.drop_image(old);
               }
            },
         }
      }
      scene.dirty &= !(MAIN | LABEL | OUTFIT);
      self.fit_words(window);
   }

   fn fit_words(&mut self, window: &Window) {
      let scene = &self.motion.scene;
      let look = &self.screen.look;
      let laid = look.laid.unwrap_or(1.0);
      let texts = Texts {
         title: &self.screen.title,
         text:  &self.screen.text,
         label: self.card_label(),
         tag:   self.tag_label().unwrap_or_default(),
         wound: look.card.max(0.54 * (1.0 - laid)),
      };
      self.fit = Fit::of(&texts, &self.fonts, scene.view.scale(), window);
   }

   /// On the card.
   pub fn card_label(&self) -> &str {
      match &self.screen.main {
         Some(main) => &main.label,
         None => &self.screen.busy,
      }
   }

   pub fn tag_label(&self) -> Option<&'static str> {
      if self.screen.is_back {
         Some("Back")
      } else if self.screen.rows().is_empty() {
         None
      } else {
         Some("More")
      }
   }

   // ---- Hands ----

   pub fn point_at_card(&mut self, is_there: bool, cx: &mut Context<Self>) {
      self.is_on_card = is_there;
      self.pointer = None;
      let is_ready = is_there && self.screen.main.is_some();
      self.motion.hover[CARD_BUTTON] = f64::from(is_ready);
      if is_ready && self.screen.dyeable {
         self.motion.play_chord(3.0, 0.5, true);
      }
      cx.notify();
   }

   pub fn point_at_tag(&mut self, is_there: bool, cx: &mut Context<Self>) {
      self.pointer = None;
      self.motion.hover[TAG_BUTTON] = f64::from(is_there);
      cx.notify();
   }

   pub fn press(&mut self, button: usize, is_down: bool, cx: &mut Context<Self>) {
      if button != CARD_BUTTON || self.screen.main.is_some() {
         self.motion.hover[button] = if is_down { PRESSED } else { 1.0 };
         cx.notify();
      }
   }

   fn on_stage(&self, at: gpui::Point<gpui::Pixels>) -> Point {
      let at = [f64::from(at.x), f64::from(at.y)];
      self.motion.scene.view.to_stage(at)
   }

   pub fn move_pointer(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
      let to = self.on_stage(event.position);
      let from = self.pointer.replace(to);
      let has_plucked = from.is_some_and(|from| self.motion.pluck(from, to));
      let is_over_bird = self.screen.dyeable && self.motion.scene.is_over_bird(to);
      if has_plucked || is_over_bird != self.is_over_bird {
         self.is_over_bird = is_over_bird;
         cx.notify();
      }
   }

   /// The pointer is over paper or outside.
   pub fn forget_pointer(&mut self) {
      self.pointer = None;
      self.is_over_bird = false;
   }

   /// The pointer has left the window. Snow lies on the edges of the papers, so
   /// it is swept by whoever only goes over one of them.
   pub fn leave_board(&mut self) {
      self.forget_pointer();
      if let Some(winter) = &mut self.winter {
         winter.forget_mouse();
      }
   }

   pub fn click_board(&mut self, event: &ClickEvent, cx: &mut Context<Self>) {
      if self.model.sheet != Sheet::None && self.model.asking == Asking::Nothing {
         self.close_sheet(cx);
      } else if self.screen.dyeable
         && self
            .motion
            .scene
            .is_over_bird(self.on_stage(event.position()))
      {
         self.dye_bird(cx);
      }
   }

   pub fn dye_bird(&mut self, cx: &mut Context<Self>) {
      self.model.has_dyed = true;
      self.motion.take_next_palette();
      self.show(cx);
   }

   pub fn close_sheet(&mut self, cx: &mut Context<Self>) {
      self.model.sheet = Sheet::None;
      self.show(cx);
   }

   pub fn copy_details(&mut self, cx: &mut Context<Self>) {
      cx.write_to_clipboard(ClipboardItem::new_string(self.screen.detail.clone()));
      self.is_copied = true;
      cx.notify();
   }

   pub fn press_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
      let key = &event.keystroke;
      let is_plain = !key.modifiers.modified();
      match key.key.as_str() {
         "tab" if key.modifiers.shift => window.focus_prev(cx),
         "tab" => window.focus_next(cx),
         "escape" if self.model.asking != Asking::Nothing => {
            self.act(Act::Back, window, cx);
            self.focus.tag.focus(window, cx);
         },
         "escape" if self.model.sheet != Sheet::None => {
            self.close_sheet(cx);
            self.focus.tag.focus(window, cx);
         },
         // The usual key for the main button. A question wants a real click.
         "enter" if is_plain && !event.is_held && self.focus.board.is_focused(window) => {
            if self.model.asking == Asking::Nothing {
               self.press_main(window, cx);
            }
         },
         "down" | "up" if !self.focus.rows.is_empty() => {
            let rows = &self.focus.rows;
            let at = rows.iter().position(|row| row.is_focused(window));
            let next = match (key.key.as_str(), at) {
               ("down", at) => at.map_or(0, |at| at + 1),
               (_, at) => at.unwrap_or(0) + rows.len() - 1,
            };
            rows[next % rows.len()].focus(window, cx);
         },
         "c" if key.modifiers.secondary(cx) && self.model.sheet == Sheet::Details => {
            self.copy_details(cx);
         },
         _ => return,
      }
      cx.stop_propagation();
      cx.notify();
   }

   pub fn press_main(&mut self, window: &mut Window, cx: &mut Context<Self>) {
      if let Some(act) = self.screen.main.as_ref().map(|main| main.act) {
         self.act(act, window, cx);
      }
   }
}
