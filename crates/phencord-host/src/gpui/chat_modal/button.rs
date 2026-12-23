//! What a plugin cannot say about its button in the chat bar: the right click,
//! and the red strike over an icon.

use phencord_sdk::types_v2_ui::{
   UiElement,
   UiLeafElement,
};

use super::{
   Control,
   SILENT_TYPING,
   TRANSLATE,
};
use crate::{
   gpui::{
      actions::Action,
      builder::Builder,
      raw_div::RawAnyElement,
      style::{
         ALIGN_CENTER,
         JUSTIFY_CENTER,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Extra {
   RightClick,
   Strike,
}

/// What to add to an element of a plugin, `None` for all but the buttons of the
/// chat bar that need it.
pub(crate) fn extra(plugin_id: &str, element: &UiElement) -> Option<Extra> {
   let UiElement::Row(row) = element else {
      return None;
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
   let button = b.ui_div(ui, plugin)?;
   let button = match extra {
      Extra::RightClick => {
         b.on_right_mouse_down_action(button, Action::Chat(Control::ToggleAutoTranslate))
      },
      Extra::Strike => {
         let button = b.style_div(button, |s| s.position(POSITION_RELATIVE));
         match b.ui_div(&Ui::icon("Slash", STRIKE_PX).color(UiColor::Error), plugin) {
            Some(strike) => {
               let strike = b.style_div(strike, |s| {
                  s.position(POSITION_ABSOLUTE);
                  s.inset(0.0, 0.0, 0.0, 0.0);
                  s.size(gpui_frac(1.0), gpui_frac(1.0));
                  s.align_items(ALIGN_CENTER);
                  s.justify_content(JUSTIFY_CENTER);
               });
               b.push_div(button, strike)
            },
            None => button,
         }
      },
   };
   Some(b.div_into_any(button))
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
