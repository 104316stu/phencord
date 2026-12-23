//! The translation under a message, as the original shows it.

use phencord_sdk::{
   UiActionEvent,
   types_v2_ui::{
      UiBoxSpec,
      UiLeafElement,
   },
};

use super::{
   Control,
   TRANSLATE,
   languages,
};
use crate::{
   gpui::{
      actions::Action,
      builder::Builder,
      raw_div::RawDiv,
      style::{
         CURSOR_POINTER,
         gpui_px,
      },
   },
   plugins::api::{
      Ui,
      UiColor,
   },
};

const DISMISS: &str = "translate.dismiss";
const TEXT_PX: f32 = 16.0;
const LINE_PX: f32 = 19.0;
const ICON_PX: f32 = 16.0;

/// The message that `column` of the plugin is the translation of. Its last
/// child is the button to dismiss it.
pub(super) fn message(column: &UiBoxSpec) -> Option<u64> {
   match column.children.last()? {
      UiLeafElement::Button(button) if button.action_id == DISMISS => {
         button.target_id.as_deref()?.parse().ok()
      },
      _ => None,
   }
}

/// The translation, which comes in pieces, and the code of its language.
fn parts(ui: &Ui) -> Option<(String, &str)> {
   let Ui::Column { children, .. } = ui else {
      return None;
   };
   let mut texts: Vec<&str> = children
      .iter()
      .filter_map(|child| {
         match child {
            Ui::Text { text, .. } => Some(text.as_str()),
            _ => None,
         }
      })
      .collect();
   let from = texts.pop()?;
   Some((texts.concat(), from))
}

/// Draws `ui`, the translation of `message`.
pub(super) fn build(b: &Builder, ui: &Ui, plugin: usize, message: u64) -> Option<RawDiv> {
   let (text, from) = parts(ui)?;
   let line = |text: &str, color| {
      let line = b.style_div(b.raw_div(), |s| {
         s.font_size(TEXT_PX);
         s.line_height(LINE_PX);
         s.text_color(color);
      });
      b.push_owned_str(line, text)
   };
   let muted = b.pal.text_muted;

   let icon = b.style_div(b.raw_div(), |s| {
      s.size(gpui_px(ICON_PX), gpui_px(ICON_PX));
      s.flex_shrink(0.0);
      s.margin(1.0, 0.0, 0.0, 0.0);
   });
   let icon = b.push_div(
      icon,
      b.ui_div(&Ui::icon("Language", ICON_PX).color(UiColor::Muted), plugin)?,
   );
   // Each line on its own: a text element has no line breaks.
   let mut lines = b.style_div(b.v_stack(0.0), |s| {
      s.min_width(gpui_px(0.0));
      s.flex_shrink(1.0);
   });
   for text in text.lines() {
      let text = if text.is_empty() { " " } else { text };
      lines = b.push_div(lines, line(text, muted)?);
   }
   let first = b.style_div(b.flex(b.raw_div()), |s| s.gap(4.0, 0.0));
   let first = b.push_div(b.push_div(first, icon), lines);

   let link = b.style_div(line("Dismiss", b.pal.text_link)?, |s| {
      s.cursor(CURSOR_POINTER);
   });
   let link = b.on_left_mouse_down_action(
      b.occlude(link),
      Action::Chat(Control::DismissTranslation(message)),
   );
   let from = format!("(translated from {} -\u{a0}", languages::name(from));
   let second = b.push_div(b.flex(b.raw_div()), line(&from, muted)?);
   let second = b.push_div(b.push_div(second, link), line(")", muted)?);

   let all = b.style_div(b.v_stack(0.0), |s| s.margin(8.0, 0.0, 0.0, 0.0));
   Some(b.push_div(b.push_div(all, first), second))
}

pub(super) fn dismiss(message: u64) {
   if let Some(tell) = crate::wasm_v2_io::state::callbacks().on_ui_action {
      tell(TRANSLATE, &UiActionEvent {
         action_id:    DISMISS.to_owned(),
         target_id:    Some(message.to_string()),
         payload_json: None,
      });
   }
}

#[cfg(test)]
mod tests {
   use phencord_sdk::types_v2_ui::UiButtonSpec;

   use super::*;

   #[test]
   fn a_translation_is_told_by_its_button() {
      let mut column = UiBoxSpec {
         gap_px:     None,
         padding_px: None,
         children:   vec![UiLeafElement::Button(UiButtonSpec {
            action_id:    DISMISS.to_owned(),
            label:        "Dismiss".to_owned(),
            tooltip:      None,
            target_id:    Some("140000000000000042".to_owned()),
            payload_json: None,
         })],
      };
      assert_eq!(message(&column), Some(140_000_000_000_000_042));
      column.children.clear();
      assert_eq!(message(&column), None);
   }

   #[test]
   fn pieces_become_one_text() {
      let text = |text: &str| {
         Ui::Text {
            text:   text.to_owned(),
            color:  None,
            size:   None,
            weight: None,
         }
      };
      let ui = Ui::Column {
         gap:      0.0,
         padding:  0.0,
         children: vec![text("hello "), text("world"), text("nl")],
      };
      assert_eq!(parts(&ui), Some(("hello world".to_owned(), "nl")));
      assert_eq!(languages::name("nl"), "Dutch");
      assert_eq!(languages::name("xx"), "xx");
   }
}
