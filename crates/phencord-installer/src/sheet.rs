//! The sheet of paper that is pinned over the words: more buttons, the other
//! Discords, or the technical text.

use std::time::Duration;

use gpui::{
   Animation,
   AnimationExt,
   AnyElement,
   Bounds,
   Context,
   ElementId,
   Entity,
   FocusHandle,
   IntoElement,
   ParentElement,
   Pixels,
   SharedString,
   Window,
   accesskit::Role,
   canvas,
   div,
   fill,
   point,
   prelude::*,
   px,
   relative,
   rgb,
   rgba,
   size,
};

use crate::{
   model::Sheet,
   picture::paper::Spot,
   screens::Button,
   view::{
      LEFT,
      Units,
      ease_out,
      ink,
      link,
      on_pixels,
      paint,
   },
   window::{
      Installer,
      put,
   },
   winter::SHEET_SNOW,
   words::letters,
};

fn ink_soft() -> gpui::Rgba {
   rgb(0x4B5A5A)
}

impl Installer {
   pub(crate) fn sheet(
      &self,
      units: Units,
      window: &Window,
      cx: &mut Context<Self>,
   ) -> Option<impl IntoElement + use<>> {
      let inside = match self.model.sheet {
         Sheet::None => return None,
         Sheet::More => self.rows(self.screen.rows(), units, window, cx),
         Sheet::Chooser => {
            let title = div()
               .px(units.of(19.0))
               .pb(units.of(6.0))
               .font(self.fonts.narrow.clone())
               .text_size(letters(18.0, 15.0, units.0))
               .line_height(relative(1.2))
               .child("Which Discord?");
            div()
               .child(title)
               .child(self.rows(self.model.choices(), units, window, cx))
               .into_any_element()
         },
         Sheet::Details => self.details(units, window, cx),
      };
      let sheet = div()
         .id("sheet")
         .occlude()
         .absolute()
         .left(units.of(LEFT))
         .bottom(units.of(121.0))
         .w(units.of(316.0))
         // Never lower than the words below it.
         .min_h(self.fit.height + units.of(12.0))
         .pt(units.of(22.0))
         .pb(units.of(8.0))
         .text_color(ink())
         .on_hover(cx.listener(|this, _, _, _| this.forget_pointer()))
         .child(sheet_paper(cx.entity()))
         .child(div().relative().child(inside));
      let fall = Animation::new(Duration::from_millis(220)).with_easing(ease_out);
      let drop = units.of(-10.0);
      let number = ElementId::from(("sheet", self.sheet_number));
      Some(sheet.with_animation(number, fall, move |sheet, t| {
         sheet.mb(drop * (t - 1.0)).opacity((t * 2.0).min(1.0))
      }))
   }

   fn rows(
      &self,
      rows: Vec<Button>,
      units: Units,
      window: &Window,
      cx: &mut Context<Self>,
   ) -> AnyElement {
      let narrow = &self.fonts.narrow;
      let rows = rows.into_iter().zip(&self.focus.rows).enumerate();
      let rows = rows.map(|(i, (row, focus))| {
         let label = SharedString::from(row.label);
         let is_reached = focus.is_focused(window) && window.last_input_was_keyboard();
         let line = (i > 0).then(|| dashes(units));
         div()
            .id(("row", i))
            .role(Role::Button)
            .aria_label(label.clone())
            .aria_description(row.hint.clone())
            .track_focus(focus)
            .relative()
            .px(units.of(19.0))
            .py(units.of(6.0))
            .cursor_pointer()
            .hover(|row| row.bg(rgba(0xC4A0623D)))
            .when(is_reached, |row| {
               row.bg(rgba(0xC4A0623D)).border_2().border_color(ink())
            })
            .on_click(cx.listener(move |this, _, window, cx| this.act(row.act, window, cx)))
            .children(line)
            .child(
               div()
                  .font(narrow.clone())
                  .text_size(letters(16.0, 13.0, units.0))
                  .line_height(relative(1.2))
                  .child(label),
            )
            .child(
               div()
                  .text_size(letters(12.5, 12.0, units.0))
                  .line_height(relative(1.35))
                  .text_color(ink_soft())
                  .child(SharedString::from(row.hint)),
            )
      });
      div()
         .id("rows")
         // Up to the top of the window.
         .max_h(units.of(456.0))
         .overflow_y_scroll()
         .children(rows)
         .into_any_element()
   }

   fn details(&self, units: Units, window: &Window, cx: &mut Context<Self>) -> AnyElement {
      let link = |id: &'static str, label: &'static str, focus: &FocusHandle| {
         link(id, label.into(), focus, ink(), window)
            .underline()
            .mr(units.of(20.0))
            .font(self.fonts.narrow.clone())
            .text_size(letters(14.5, 13.0, units.0))
            .line_height(relative(1.2))
      };
      let copy = if self.is_copied { "Copied" } else { "Copy" };
      let [first, second] = [&self.focus.rows[0], &self.focus.rows[1]];
      div()
         .px(units.of(19.0))
         .pt(units.of(4.0))
         .pb(units.of(6.0))
         .child(
            div()
               .id("technical")
               .max_h(units.of(170.0))
               .mb(units.of(9.0))
               .overflow_y_scroll()
               .font(self.fonts.technical.clone())
               .text_size(letters(11.5, 11.5, units.0))
               .line_height(relative(1.5))
               .child(SharedString::from(self.screen.detail.clone())),
         )
         .child(
            div()
               .flex()
               .child(
                  link("copy", copy, first).on_click(cx.listener(|this, _, _, cx| {
                     this.copy_details(cx);
                  })),
               )
               .child(
                  link("close", "Close", second).on_click(cx.listener(|this, _, _, cx| {
                     this.close_sheet(cx);
                  })),
               ),
         )
         .into_any_element()
   }

   /// The paper is as large as the words on it, so it is painted when their
   /// place is known.
   fn paint_sheet(&mut self, bounds: Bounds<Pixels>, window: &mut Window) {
      let scene = &self.motion.scene;
      let units = |length: Pixels| f64::from(length) / scene.view.scale();
      let size = [units(bounds.size.width), units(bounds.size.height)];
      let sharpness = scene.view.scale() * scene.view.dpr;
      if self.sheet_size != Some((size, sharpness)) {
         let paper = scene.paint_sheet(size[0], size[1]);
         put(&mut self.pictures.sheet, paper, window);
         self.sheet_size = Some((size, sharpness));
      }
      if let Some(paper) = &self.pictures.sheet {
         let [left, top] = scene.view.corner();
         let at = [
            (f64::from(bounds.origin.x) - left) / scene.view.scale(),
            (f64::from(bounds.origin.y) - top) / scene.view.scale(),
         ];
         paint(paper, on_pixels(scene.view, at, paper), window);
         if let Some(winter) = &mut self.winter {
            winter.paint_lying(
               SHEET_SNOW,
               bounds.origin,
               size[0],
               scene.view.scale(),
               window,
            );
         }
         self.sheet_at = Some(Spot {
            x:      at[0],
            y:      at[1],
            width:  size[0],
            height: size[1],
         });
      }
   }
}

/// Between two rows. A thin dashed border of GPUI fades away, so every dash is
/// painted on whole pixels of the screen.
fn dashes(units: Units) -> impl IntoElement {
   canvas(
      |_, _, _| (),
      |bounds, (), window, _| {
         let dpr = window.scale_factor();
         let whole = |length: Pixels| (length * dpr).round() / dpr;
         let dash = size(whole(px(3.0)), whole(px(1.0)));
         let top = whole(bounds.top());
         let mut left = bounds.left();
         while left < bounds.right() {
            let place = Bounds::new(point(whole(left), top), dash);
            window.paint_quad(fill(place, rgb(0xD3C5A7)));
            left += px(6.0);
         }
      },
   )
   .absolute()
   .top_0()
   .left(units.of(19.0))
   .right(units.of(19.0))
   .h(px(1.0))
}

fn sheet_paper(entity: Entity<Installer>) -> impl IntoElement {
   canvas(
      |_, _, _| (),
      move |bounds, (), window, cx| {
         entity.update(cx, |this, _| this.paint_sheet(bounds, window));
      },
   )
   .absolute()
   .top_0()
   .left_0()
   .size_full()
}
