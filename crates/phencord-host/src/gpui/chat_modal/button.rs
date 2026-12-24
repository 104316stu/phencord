//! What a plugin cannot say about its button in the chat bar: the right click,
//! the red strike over an icon, and the bubble while a message is translated.

use phencord_sdk::types_v2_ui::{
   UiElement,
   UiLeafElement,
};

use super::{
   Control,
   SILENT_TYPING,
   TRANSLATE,
   translation,
};
use crate::{
   gpui::{
      actions::Action,
      builder::Builder,
      pictures::{
         self,
         Icon,
      },
      raw_div::{
         RawAnyElement,
         RawDiv,
      },
      style::{
         ALIGN_CENTER,
         JUSTIFY_CENTER,
         JUSTIFY_END,
         POSITION_ABSOLUTE,
         POSITION_RELATIVE,
         gpui_frac,
      },
      symbols::SYMBOLS,
   },
   plugins::api::{
      Ui,
      UiColor,
   },
};

const STRIKE_PX: f32 = 24.0;
const PICTURE_PX: f32 = 20.0;
/// See the one of the row of the history: what waits for the mouse is drawn.
const FAINT: f32 = 0.01;
const HIDE_MEDIA: &str = "hideAttachments";
/// The room for the bubble on the left of the button.
const BUBBLE_PX: f32 = 220.0;
const BUBBLE_GAP_PX: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Extra {
   RightClick,
   Strike,
   /// An icon of Vencord in place of the one of the button.
   Picture(Icon),
   /// Not a button: the translation under the message with this id.
   Translation(u64),
}

/// What to add to an element of a plugin, `None` for all but those that need
/// it.
pub(crate) fn extra(plugin_id: &str, element: &UiElement) -> Option<Extra> {
   if let (HIDE_MEDIA, UiElement::Leaf(UiLeafElement::IconButton(button))) = (plugin_id, element) {
      return match button.icon_name.as_str() {
         "Eye" => Some(Extra::Picture(Icon::MediaShow)),
         "EyeSlash" => Some(Extra::Picture(Icon::MediaHide)),
         _ => None,
      };
   }
   let row = match element {
      UiElement::Row(row) => row,
      UiElement::Column(column) if plugin_id == TRANSLATE => {
         return translation::message(column).map(Extra::Translation);
      },
      _ => return None,
   };
   let [UiLeafElement::IconButton(button)] = &row.children[..] else {
      return None;
   };
   match (plugin_id, button.action_id.as_str()) {
      (TRANSLATE, "translate.chatbar") => Some(Extra::RightClick),
      (SILENT_TYPING, "silentTyping.toggle") if button.active => Some(Extra::Strike),
      _ => None,
   }
}

/// Builds `ui` of the plugin with registry index `plugin` for this frame.
pub(crate) fn build(ui: &Ui, plugin: usize, extra: Extra) -> Option<RawAnyElement> {
   let b = Builder::new(SYMBOLS.get()?);
   if let Extra::Translation(message) = extra {
      return Some(b.div_into_any(translation::build(&b, ui, plugin, message)?));
   }
   if let (Extra::Picture(icon), Ui::IconButton { .. }, true) = (extra, ui, pictures::are_served())
   {
      // The button is still there for the click and the tooltip.
      let button = b.ui_div(&ui.clone().color(UiColor::Clear), plugin)?;
      let button = b.style_div(button, |s| s.position(POSITION_RELATIVE));
      // A picture takes no other colour under the mouse, so it is there twice.
      let place = |color| {
         let picture = b.vencord_icon(icon, PICTURE_PX, color);
         b.push_div(centred(&b, b.flex(b.raw_div())), picture)
      };
      let idle = b.hover(place(b.pal.icon), "pc-media-idle", |s| s.opacity(0.0));
      let lit = b.style_div(place(b.pal.icon_hover), |s| s.opacity(FAINT));
      let lit = b.hover(lit, "pc-media-lit", |s| s.opacity(1.0));
      return Some(b.div_into_any(b.push_div(b.push_div(button, idle), lit)));
   }
   let button = b.ui_div(ui, plugin)?;
   let button = match extra {
      Extra::RightClick => {
         let button = b.style_div(button, |s| s.position(POSITION_RELATIVE));
         let button = if super::sending::bubble_is_shown() {
            b.push_div(button, bubble(&b))
         } else {
            button
         };
         // Over Discord's button, which may keep the mouse from what is under
         // it. Other clicks and the hover still get to the button.
         let cover = b.style_div(b.raw_div(), |s| {
            s.position(POSITION_ABSOLUTE);
            s.inset(0.0, 0.0, 0.0, 0.0);
            s.size(gpui_frac(1.0), gpui_frac(1.0));
         });
         let toggle = Action::Chat(Control::ToggleAutoTranslate);
         b.push_div(button, b.on_right_mouse_down_action(cover, toggle))
      },
      Extra::Strike => {
         let button = b.style_div(button, |s| s.position(POSITION_RELATIVE));
         match b.ui_div(&Ui::icon("Slash", STRIKE_PX).color(UiColor::Error), plugin) {
            Some(strike) => b.push_div(button, centred(&b, strike)),
            None => button,
         }
      },
      Extra::Translation(_) | Extra::Picture(_) => button,
   };
   Some(b.div_into_any(button))
}

/// Puts `d` over the whole button, with what is in it in the middle.
fn centred(b: &Builder, d: RawDiv) -> RawDiv {
   b.style_div(d, |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(0.0, 0.0, 0.0, 0.0);
      s.size(gpui_frac(1.0), gpui_frac(1.0));
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
   })
}

/// A bubble beside the button. Discord cuts off what is drawn over its message
/// box, where its own bubbles are.
fn bubble(b: &Builder) -> RawDiv {
   let text = b.text_line(
      "Auto Translate Enabled",
      14.0,
      Some(500.0),
      b.pal.text_strong,
   );
   let text = b.style_div(text, |s| {
      s.flex_shrink(0.0);
      s.padding(6.0, 10.0, 6.0, 10.0);
      s.corner_radii(8.0, 8.0, 8.0, 8.0);
      s.border_widths(1.0, 1.0, 1.0, 1.0);
      s.border_color(b.pal.modal_border);
      s.bg(b.pal.modal_bg);
   });
   let place = b.style_div(b.flex(b.raw_div()), |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(0.0, BUBBLE_GAP_PX, 0.0, -BUBBLE_PX);
      s.justify_content(JUSTIFY_END);
      s.align_items(ALIGN_CENTER);
   });
   b.push_div(place, text)
}

#[cfg(test)]
mod tests {
   use phencord_sdk::types_v2_ui::{
      UiBoxSpec,
      UiIconButtonSpec,
   };

   use super::*;

   fn button(action_id: &str, active: bool) -> UiElement {
      UiElement::Row(UiBoxSpec {
         gap_px:     None,
         padding_px: Some(2.0),
         children:   vec![UiLeafElement::IconButton(UiIconButtonSpec {
            action_id: action_id.to_owned(),
            icon_name: "Keyboard".to_owned(),
            tooltip: None,
            target_id: None,
            payload_json: None,
            color: None,
            active,
         })],
      })
   }

   #[test]
   fn only_hidden_typing_is_struck_out() {
      let silent = |active| extra("silentTyping", &button("silentTyping.toggle", active));
      assert_eq!(silent(true), Some(Extra::Strike));
      assert_eq!(silent(false), None);
   }

   #[test]
   fn the_button_for_media_has_the_icons_of_vencord() {
      let button = |icon_name: &str| {
         let UiElement::Row(mut row) = button("toggle_hide_media", false) else {
            unreachable!();
         };
         let Some(UiLeafElement::IconButton(mut button)) = row.children.pop() else {
            unreachable!();
         };
         button.icon_name = icon_name.to_owned();
         UiElement::Leaf(UiLeafElement::IconButton(button))
      };
      let icon = |name| extra("hideAttachments", &button(name));
      assert_eq!(icon("Eye"), Some(Extra::Picture(Icon::MediaShow)));
      assert_eq!(icon("EyeSlash"), Some(Extra::Picture(Icon::MediaHide)));
      assert_eq!(extra("other", &button("Eye")), None);
   }

   #[test]
   fn only_the_translate_button_takes_right_clicks() {
      let translate = button("translate.chatbar", false);
      assert_eq!(extra("translate", &translate), Some(Extra::RightClick));
      assert_eq!(extra("other", &translate), None);
      assert_eq!(
         extra("translate", &button("translate.dismiss", false)),
         None
      );
   }
}
