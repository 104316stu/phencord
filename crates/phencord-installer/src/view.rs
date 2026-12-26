//! How the window looks: the board with the bird, the words beside it, and the
//! paper that can be clicked.

use std::time::Duration;

use gpui::{
   Animation,
   AnimationExt,
   Bounds,
   Context,
   Corners,
   CursorStyle,
   Div,
   ElementId,
   FocusHandle,
   IntoElement,
   MouseButton,
   ParentElement,
   Pixels,
   Render,
   RenderImage,
   Rgba,
   SharedString,
   Stateful,
   Window,
   accesskit::Role,
   canvas,
   div,
   point,
   prelude::*,
   px,
   relative,
   rgb,
   size,
};

use crate::{
   model::{
      Act,
      Sheet,
   },
   picture::{
      buttons::{
         AROUND_CARD,
         AROUND_TAG,
         Around,
      },
      motion::{
         CARD_BUTTON,
         TAG_BUTTON,
      },
      paper::{
         CARD,
         Spot,
         TAG,
      },
      scene::View,
   },
   window::Installer,
   winter::{
      CARD_SNOW,
      TAG_SNOW,
      papers,
   },
   words::{
      COLUMN,
      TEXT_LINE,
      TITLE_LINE,
      letters,
   },
};

fn cream() -> Rgba {
   rgb(0xF6EEDD)
}
fn soft() -> Rgba {
   rgb(0xC5DAD5)
}
pub(crate) fn ink() -> Rgba {
   rgb(0x14252B)
}

/// The words and the sheet begin here.
pub(crate) const LEFT: f64 = 528.0;

/// From units of the stage to pixels of the window.
#[derive(Clone, Copy)]
pub(crate) struct Units(pub f64);

impl Units {
   pub fn of(self, length: f64) -> Pixels {
      px((length * self.0) as f32)
   }
}

/// Where a picture lies on the stage, on whole pixels of the screen, else it
/// would get blurred.
pub(crate) fn on_pixels(view: View, at: [f64; 2], image: &RenderImage) -> Bounds<Pixels> {
   let [left, top] = view.corner();
   let whole = |stage: f64, corner: f64| {
      let place = (stage * view.scale() + corner) * view.dpr;
      px((place.round() / view.dpr) as f32)
   };
   let pixels = image.size(0);
   let side = |pixels: i32| px((f64::from(pixels) / view.dpr) as f32);
   Bounds {
      origin: point(whole(at[0], left), whole(at[1], top)),
      size:   size(side(pixels.width.0), side(pixels.height.0)),
   }
}

pub(crate) fn paint(
   image: &std::sync::Arc<RenderImage>,
   bounds: Bounds<Pixels>,
   window: &mut Window,
) {
   let _ = window.paint_image(bounds, bounds, Corners::default(), image.clone(), 0, false);
}

/// A thin frame around a button that the keyboard has reached.
fn ring(focus: &FocusHandle, units: Units, window: &Window) -> Option<Div> {
   (focus.is_focused(window) && window.last_input_was_keyboard()).then(|| {
      div()
         .absolute()
         .top(units.of(-7.0))
         .left(units.of(-7.0))
         .right(units.of(-7.0))
         .bottom(units.of(-7.0))
         .border(units.of(2.0))
         .border_color(cream())
         .rounded(units.of(6.0))
   })
}

/// Where words are, no flakes fall there: left, top, right, bottom in pixels
/// of the window.
pub(crate) fn quiet_places_for(view: View, fit_height: Pixels) -> [[f64; 4]; 2] {
   let [left, top] = view.corner();
   let scale = view.scale();
   let high = f64::from(fit_height) / scale;
   let on_window = |[a, b, c, d]: [f64; 4]| {
      [
         a * scale + left,
         b * scale + top,
         c * scale + left,
         d * scale + top,
      ]
   };
   [
      on_window([LEFT, 503.0 - high, LEFT + COLUMN, 503.0]),
      on_window([LEFT, 592.0, 838.0, 612.0]),
   ]
}

impl Installer {
   fn quiet_places(&self) -> [[f64; 4]; 2] {
      quiet_places_for(self.motion.scene.view, self.fit.height)
   }

   fn paint_snow_on_buttons(&mut self, window: &mut Window) {
      let has = [!self.is_waiting(), self.tag_label().is_some()];
      let Some(winter) = &mut self.winter else {
         return;
      };
      let view = self.motion.scene.view;
      let [left, top] = view.corner();
      let raised = self.motion.scene.raised;
      for (which, spot, by) in [(CARD_SNOW, CARD, [0.8, 1.2]), (TAG_SNOW, TAG, [0.7, 1.0])] {
         if !has[which] {
            continue;
         }
         let at = [
            spot.x - raised[which] * by[0],
            spot.y - raised[which] * by[1],
         ];
         let corner = point(
            px((at[0] * view.scale() + left) as f32),
            px((at[1] * view.scale() + top) as f32),
         );
         winter.paint_lying(which, corner, spot.width, view.scale(), window);
      }
   }

   fn sweep(&mut self, at: [f64; 2]) -> bool {
      let sheet = self.sheet_at.filter(|_| self.model.sheet != Sheet::None);
      let papers = papers(!self.is_waiting(), self.tag_label().is_some(), sheet);
      self
         .winter
         .as_mut()
         .is_some_and(|winter| winter.sweep(at, papers))
   }

   fn pictures(&self, entity: gpui::Entity<Self>) -> impl IntoElement + use<> {
      let is_festive = self.winter.is_some();
      let outfit = self.pictures.outfit.clone();
      let at = self.pictures.outfit_at;
      let view = self.motion.scene.view;
      let board = self.pictures.board.clone();
      let is_waiting = self.is_waiting();
      let corner = |spot: Spot, around: Around| [spot.x - around.left, spot.y - around.top];
      let papers = [
         (
            self.pictures.card.clone().filter(|_| !is_waiting),
            corner(CARD, AROUND_CARD),
         ),
         (
            self
               .pictures
               .tag
               .clone()
               .filter(|_| self.tag_label().is_some()),
            corner(TAG, AROUND_TAG),
         ),
      ];
      canvas(
         |_, _, _| (),
         move |bounds, (), window, cx| {
            if let Some(board) = &board {
               paint(board, bounds, window);
            }
            if let Some(outfit) = &outfit {
               let side = |pixels: i32| px((f64::from(pixels) / view.dpr) as f32);
               let pixels = outfit.size(0);
               let place = Bounds {
                  origin: point(px((at[0] / view.dpr) as f32), px((at[1] / view.dpr) as f32)),
                  size:   size(side(pixels.width.0), side(pixels.height.0)),
               };
               paint(outfit, place, window);
            }
            if is_festive {
               entity.update(cx, |this, cx| {
                  if let Some(winter) = &this.winter {
                     winter.paint_falling(view, &this.quiet_places(), window, cx);
                  }
               });
            }
            for (paper, at) in &papers {
               if let Some(paper) = paper {
                  paint(paper, on_pixels(view, *at, paper), window);
               }
            }
            if is_festive {
               entity.update(cx, |this, _| this.paint_snow_on_buttons(window));
               window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _, cx| {
                  if phase.bubble() {
                     let at = [f64::from(event.position.x), f64::from(event.position.y)];
                     entity.update(cx, |this, cx| {
                        if this.sweep(view.to_stage(at)) {
                           cx.notify();
                        }
                     });
                  }
               });
            }
         },
      )
      .absolute()
      .size_full()
   }

   fn words(&self, units: Units) -> impl IntoElement + use<> {
      let fit = self.fit;
      let title = div()
         .id("title")
         .role(Role::Heading)
         .aria_level(1)
         .font(self.fonts.narrow.clone())
         .text_size(fit.title)
         .line_height(relative(TITLE_LINE))
         .w(fit.title_width)
         .mb(fit.gap)
         .child(SharedString::from(self.screen.title.clone()));
      let text = div()
         .w(fit.text_width)
         .text_size(fit.text)
         .line_height(relative(TEXT_LINE))
         .text_color(soft())
         .child(SharedString::from(self.screen.text.clone()));
      let words = div()
         .id("words")
         .role(Role::Status)
         .absolute()
         .left(units.of(LEFT))
         .bottom(units.of(117.0))
         .w(units.of(COLUMN))
         .when(self.model.sheet != Sheet::None, |words| words.invisible())
         .child(title)
         .when(!self.screen.text.is_empty(), |words| words.child(text));
      let number = ElementId::from(("words", self.title_number));
      if self.is_waiting() {
         // Most of the time the answer is faster than these words.
         let late = Animation::new(Duration::from_millis(900));
         let appear = |words: Stateful<Div>, t: f32| words.opacity((t * 3.0 - 2.0).max(0.0));
         return words.with_animation(number, late, appear);
      }
      let fade = Animation::new(Duration::from_millis(260)).with_easing(ease_out);
      words.with_animation(number, fade, |words, t| words.opacity(t))
   }

   /// The label moves with its paper.
   fn label(&self, button: usize, by: [f64; 2], units: Units) -> Div {
      let raised = self.motion.scene.raised[button];
      div()
         .absolute()
         .top(units.of(-raised * by[1]))
         .h_full()
         .flex()
         .items_center()
         .justify_center()
         .whitespace_nowrap()
         .font(self.fonts.narrow.clone())
         .line_height(relative(1.1))
         .text_color(ink())
         .right(units.of(raised * by[0]))
   }

   fn card(
      &self,
      units: Units,
      window: &Window,
      cx: &mut Context<Self>,
   ) -> impl IntoElement + use<> {
      let is_ready = self.screen.main.is_some();
      let raised = self.motion.scene.raised[CARD_BUTTON];
      let text = SharedString::from(self.card_label().to_owned());
      let label = self
         .label(CARD_BUTTON, [0.8, 1.2], units)
         .left(units.of(self.motion.scene.label_left() - raised * 0.8))
         .text_size(self.fit.label)
         .pr(self.fit.label * 0.55)
         .child(text.clone());
      button("card", CARD, text, units)
         .when(is_ready, |card| {
            card
               .track_focus(&self.focus.card)
               .cursor_pointer()
               .on_click(cx.listener(|this, _, window, cx| this.press_main(window, cx)))
         })
         .on_hover(cx.listener(|this, is_there, _, cx| this.point_at_card(*is_there, cx)))
         .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| this.press(CARD_BUTTON, true, cx)),
         )
         .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| this.press(CARD_BUTTON, false, cx)),
         )
         .child(label)
         .children(ring(&self.focus.card, units, window))
   }

   fn tag(
      &self,
      units: Units,
      window: &Window,
      cx: &mut Context<Self>,
   ) -> Option<impl IntoElement + use<>> {
      let text = self.tag_label()?;
      let raised = self.motion.scene.raised[TAG_BUTTON];
      let label = self
         .label(TAG_BUTTON, [0.7, 1.0], units)
         .left(units.of(-raised * 0.7))
         .text_size(self.fit.tag)
         .pl(self.fit.tag * 0.55)
         .child(text);
      let act = if self.screen.is_back {
         Act::Back
      } else {
         Act::More
      };
      Some(
         button("tag", TAG, text.into(), units)
            .track_focus(&self.focus.tag)
            .aria_expanded(self.model.sheet != Sheet::None)
            .cursor_pointer()
            .on_hover(cx.listener(|this, is_there, _, cx| this.point_at_tag(*is_there, cx)))
            .on_mouse_down(
               MouseButton::Left,
               cx.listener(|this, _, _, cx| this.press(TAG_BUTTON, true, cx)),
            )
            .on_mouse_up(
               MouseButton::Left,
               cx.listener(|this, _, _, cx| this.press(TAG_BUTTON, false, cx)),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.act(act, window, cx)))
            .child(label)
            .children(ring(&self.focus.tag, units, window)),
      )
   }

   fn foot(
      &self,
      units: Units,
      window: &Window,
      cx: &mut Context<Self>,
   ) -> impl IntoElement + use<> {
      let note = SharedString::from(self.screen.note.clone());
      let left = if self.screen.dyeable {
         link("dye", note, &self.focus.dye, cream(), window)
            .truncate()
            .hover(|link| link.underline())
            .text_color(soft())
            .on_click(cx.listener(|this, _, _, cx| this.dye_bird(cx)))
            .into_any_element()
      } else {
         div().truncate().child(note).into_any_element()
      };
      let is_working = self.model.running.is_some();
      let right = match (self.model.newer(), &self.model.snapshot) {
         (Some(update), _) if !is_working => {
            let label = SharedString::from(format!("Get v{}", update.latest));
            link("update", label, &self.focus.link, cream(), window)
               .underline()
               .text_color(cream())
               .on_click(cx.listener(|this, _, window, cx| {
                  this.act(Act::GetUpdate, window, cx);
               }))
               .into_any_element()
         },
         (_, Some(snapshot)) => {
            div()
               .child(SharedString::from(format!("v{}", snapshot.version)))
               .into_any_element()
         },
         _ => div().into_any_element(),
      };
      div()
         .absolute()
         .left(units.of(LEFT))
         .right(units.of(22.0))
         .bottom(units.of(10.0))
         .flex()
         .justify_between()
         .gap(units.of(12.0))
         .whitespace_nowrap()
         .text_size(letters(12.5, 12.0, units.0))
         .line_height(relative(TEXT_LINE))
         .text_color(soft())
         .child(left)
         .child(right)
   }
}

/// Fast in the beginning, then slower.
pub(crate) fn ease_out(t: f32) -> f32 {
   1.0 - (1.0 - t).powi(3)
}

/// A button whose paper is painted below it.
fn button(id: &'static str, spot: Spot, label: SharedString, units: Units) -> Stateful<Div> {
   div()
      .id(id)
      .role(Role::Button)
      .aria_label(label)
      .occlude()
      .absolute()
      .left(units.of(spot.x))
      .top(units.of(spot.y))
      .w(units.of(spot.width))
      .h(units.of(spot.height))
}

/// `frame` is the color of the frame around one that the keyboard has reached.
pub(crate) fn link(
   id: &'static str,
   label: SharedString,
   focus: &FocusHandle,
   frame: Rgba,
   window: &Window,
) -> Stateful<Div> {
   let is_reached = focus.is_focused(window) && window.last_input_was_keyboard();
   div()
      .id(id)
      .role(Role::Button)
      .aria_label(label.clone())
      .occlude()
      .track_focus(focus)
      .cursor_pointer()
      .when(is_reached, |link| link.border_1().border_color(frame))
      .child(label)
}

impl Render for Installer {
   fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
      self.go_on(window);
      let view = self.motion.scene.view;
      let units = Units(view.scale());
      let [left, top] = view.corner().map(|side| px(side as f32));
      let stage = div()
         .absolute()
         .left(left)
         .top(top)
         .w(units.of(crate::picture::bird::STAGE_W))
         .h(units.of(crate::picture::bird::STAGE_H))
         .child(self.words(units))
         .when(!self.is_waiting(), |stage| {
            stage
               .child(self.card(units, window, cx))
               .children(self.tag(units, window, cx))
               .child(self.foot(units, window, cx))
               .children(self.sheet(units, window, cx))
         });
      div()
         .id("board")
         .size_full()
         .relative()
         .overflow_hidden()
         .bg(rgb(0x17535F))
         .text_color(cream())
         .font(self.fonts.plain.clone())
         .cursor(if self.is_over_bird {
            CursorStyle::PointingHand
         } else {
            CursorStyle::Arrow
         })
         .track_focus(&self.focus.board)
         .on_key_down(cx.listener(Self::press_key))
         .on_mouse_move(cx.listener(|this, event, _, cx| this.move_pointer(event, cx)))
         .on_mouse_exit(cx.listener(|this, _, _, _| this.leave_board()))
         .on_click(cx.listener(|this, event, _, cx| this.click_board(event, cx)))
         .child(self.pictures(cx.entity()))
         .child(stage)
   }
}
