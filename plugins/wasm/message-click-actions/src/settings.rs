//! Exact catalog settings schema for `MessageClickActions`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   SettingDef,
   SettingKind,
   SettingReader,
   Settings,
   read_bool,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageClickActionsSettings {
   pub enable_delete_on_click:       bool,
   pub enable_double_click_to_edit:  bool,
   pub enable_double_click_to_reply: bool,
   pub require_modifier:             bool,
}

impl Default for MessageClickActionsSettings {
   fn default() -> Self {
      Self {
         enable_delete_on_click:       true,
         enable_double_click_to_edit:  true,
         enable_double_click_to_reply: true,
         require_modifier:             false,
      }
   }
}

impl MessageClickActionsSettings {
   pub(crate) fn any_active(&self) -> bool {
      self.enable_delete_on_click
         || self.enable_double_click_to_edit
         || self.enable_double_click_to_reply
   }
}

impl Settings for MessageClickActionsSettings {
   fn schema() -> Vec<SettingDef> {
      vec![
         SettingDef {
            key:              "enableDeleteOnClick".to_owned(),
            label:            "Enable Delete On Click".to_owned(),
            description:      "Delete a message when you click it while holding Backspace"
               .to_owned(),
            kind:             SettingKind::Bool(true),
            requires_restart: false,
         },
         SettingDef {
            key:              "enableDoubleClickToEdit".to_owned(),
            label:            "Enable Double Click To Edit".to_owned(),
            description:
               "Double-click your own message to edit it, on Apple Silicon only for now".to_owned(),
            kind:             SettingKind::Bool(true),
            requires_restart: false,
         },
         SettingDef {
            key:              "enableDoubleClickToReply".to_owned(),
            label:            "Enable Double Click To Reply".to_owned(),
            description:      "Double-click a message to reply to it".to_owned(),
            kind:             SettingKind::Bool(true),
            requires_restart: false,
         },
         SettingDef {
            key:              "requireModifier".to_owned(),
            label:            "Require Modifier".to_owned(),
            description:
               "Edit or reply on a double-click only while you hold Shift or Ctrl. Shift replies to your own message, Ctrl edits it."
               .to_owned(),
            kind:             SettingKind::Bool(false),
            requires_restart: false,
         },
      ]
   }

   fn load(reader: &dyn SettingReader) -> Self {
      Self {
         enable_delete_on_click:       read_bool(reader, "enableDeleteOnClick", true),
         enable_double_click_to_edit:  read_bool(reader, "enableDoubleClickToEdit", true),
         enable_double_click_to_reply: read_bool(reader, "enableDoubleClickToReply", true),
         require_modifier:             read_bool(reader, "requireModifier", false),
      }
   }
}
