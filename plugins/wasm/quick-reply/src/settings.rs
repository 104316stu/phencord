//! Exact catalog settings schema for `QuickReply`.

#![forbid(unsafe_code)]

use phencord_sdk::{
    read_bool, read_select, SelectChoice, SelectSpec, SettingDef, SettingKind, SettingReader,
    Settings,
};

pub const SHOULD_MENTION_FOLLOW: &str = "2";
pub const SHOULD_MENTION_ON: &str = "1";
pub const SHOULD_MENTION_OFF: &str = "0";

const SHOULD_MENTION_ALLOWED: &[&str] = &[
    SHOULD_MENTION_FOLLOW,
    SHOULD_MENTION_ON,
    SHOULD_MENTION_OFF,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickReplySettings {
    pub should_mention: String,
    pub ignore_blocked_and_ignored: bool,
}

impl Default for QuickReplySettings {
    fn default() -> Self {
        Self {
            should_mention: SHOULD_MENTION_FOLLOW.to_owned(),
            ignore_blocked_and_ignored: true,
        }
    }
}

impl Settings for QuickReplySettings {
    fn schema() -> Vec<SettingDef> {
        vec![
            SettingDef {
                key: "shouldMention".to_owned(),
                label: "Should Mention".to_owned(),
                description: "Ping reply by default".to_owned(),
                kind: SettingKind::Select(SelectSpec {
                    default_val: SHOULD_MENTION_FOLLOW.to_owned(),
                    options: vec![
                        SelectChoice {
                            label: "Follow NoReplyMention plugin (if enabled)".to_owned(),
                            value: SHOULD_MENTION_FOLLOW.to_owned(),
                        },
                        SelectChoice {
                            label: "Enabled".to_owned(),
                            value: SHOULD_MENTION_ON.to_owned(),
                        },
                        SelectChoice {
                            label: "Disabled".to_owned(),
                            value: SHOULD_MENTION_OFF.to_owned(),
                        },
                    ],
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "ignoreBlockedAndIgnored".to_owned(),
                label: "Ignore Blocked And Ignored".to_owned(),
                description: "Ignore messages by blocked/ignored users when navigating".to_owned(),
                kind: SettingKind::Bool(true),
                requires_restart: false,
            },
        ]
    }

    fn load(reader: &dyn SettingReader) -> Self {
        Self {
            should_mention: read_select(
                reader,
                "shouldMention",
                SHOULD_MENTION_FOLLOW,
                SHOULD_MENTION_ALLOWED,
            ),
            ignore_blocked_and_ignored: read_bool(reader, "ignoreBlockedAndIgnored", true),
        }
    }
}
