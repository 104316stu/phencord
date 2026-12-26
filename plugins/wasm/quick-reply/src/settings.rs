//! Exact catalog settings schema for `QuickReply`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   SelectChoice,
   SelectSpec,
   SettingDef,
   SettingKind,
   SettingReader,
   Settings,
   read_bool,
   read_select,
};

pub const SHOULD_MENTION_ON: &str = "1";
pub const SHOULD_MENTION_OFF: &str = "0";

const SHOULD_MENTION_ALLOWED: &[&str] = &[SHOULD_MENTION_ON, SHOULD_MENTION_OFF];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickReplySettings {
   pub should_mention:             String,
   pub ignore_blocked_and_ignored: bool,
}

impl Default for QuickReplySettings {
   fn default() -> Self {
      Self {
         should_mention:             SHOULD_MENTION_ON.to_owned(),
         ignore_blocked_and_ignored: true,
      }
   }
}

impl Settings for QuickReplySettings {
   fn schema() -> Vec<SettingDef> {
      vec![
         SettingDef {
            key:              "shouldMention".to_owned(),
            label:            "Should Mention".to_owned(),
            description:      "Choose if your reply pings the person. Add Shift to Ctrl+Up or Ctrl+Down for the opposite.".to_owned(),
            kind:             SettingKind::Select(SelectSpec {
               default_val: SHOULD_MENTION_ON.to_owned(),
               options:     vec![
                  SelectChoice {
                     label: "Always Mention".to_owned(),
                     value: SHOULD_MENTION_ON.to_owned(),
                  },
                  SelectChoice {
                     label: "Never Mention".to_owned(),
                     value: SHOULD_MENTION_OFF.to_owned(),
                  },
               ],
            }),
            requires_restart: false,
         },
         SettingDef {
            key:              "ignoreBlockedAndIgnored".to_owned(),
            label:            "Ignore Blocked And Ignored".to_owned(),
            description:      "Skip messages from people you blocked or ignored".to_owned(),
            kind:             SettingKind::Bool(true),
            requires_restart: false,
         },
      ]
   }

   fn load(reader: &dyn SettingReader) -> Self {
      Self {
         should_mention:             read_select(
            reader,
            "shouldMention",
            SHOULD_MENTION_ON,
            SHOULD_MENTION_ALLOWED,
         ),
         ignore_blocked_and_ignored: read_bool(reader, "ignoreBlockedAndIgnored", true),
      }
   }
}
