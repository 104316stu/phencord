//! Settings schema, DM classification, and unread ping tracker for `OnePingPerDM`.

use std::collections::{HashMap, VecDeque};

use phencord_sdk::{
    read_bool, read_select, SelectChoice, SelectSpec, SettingDef, SettingKind, SettingReader,
    Settings,
};

use crate::gateway::IncomingMessagePayload;

pub(crate) const MAX_CACHE_ENTRIES: usize = 4096;
const CHANNEL_OPTIONS: &[&str] = &["both_dms", "user_dm", "group_dm"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmChannelKind {
    UserDm,
    GroupDm,
    GuildChannel,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DmPingChannelState {
    pub pinged_once: bool,
    pub suppressed_pings: u32,
    pub last_message_id: Option<String>,
}

/// Active settings snapshot for `OnePingPerDM`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnePingSettings {
    pub user_dms: bool,
    pub group_dms: bool,
    pub allow_mentions: bool,
    pub allow_everyone: bool,
}

impl Default for OnePingSettings {
    fn default() -> Self {
        Self {
            user_dms: true,
            group_dms: true,
            allow_mentions: false,
            allow_everyone: false,
        }
    }
}

impl Settings for OnePingSettings {
    fn schema() -> Vec<SettingDef> {
        vec![
            SettingDef {
                key: "channelToAffect".to_owned(),
                label: "Channel To Affect".to_owned(),
                description: "Select the type of DM for the plugin to affect".to_owned(),
                kind: SettingKind::Select(SelectSpec {
                    default_val: "both_dms".to_owned(),
                    options: vec![
                        SelectChoice {
                            label: "Both".to_owned(),
                            value: "both_dms".to_owned(),
                        },
                        SelectChoice {
                            label: "User DMs".to_owned(),
                            value: "user_dm".to_owned(),
                        },
                        SelectChoice {
                            label: "Group DMs".to_owned(),
                            value: "group_dm".to_owned(),
                        },
                    ],
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "allowMentions".to_owned(),
                label: "Allow Mentions".to_owned(),
                description: "Receive audio pings for @mentions".to_owned(),
                kind: SettingKind::Bool(false),
                requires_restart: false,
            },
            SettingDef {
                key: "allowEveryone".to_owned(),
                label: "Allow Everyone".to_owned(),
                description: "Receive audio pings for @everyone and @here in group DMs".to_owned(),
                kind: SettingKind::Bool(false),
                requires_restart: false,
            },
        ]
    }

    fn load(reader: &dyn SettingReader) -> Self {
        let affect = read_select(reader, "channelToAffect", "both_dms", CHANNEL_OPTIONS);
        Self {
            user_dms: matches!(affect.as_str(), "both_dms" | "user_dm"),
            group_dms: matches!(affect.as_str(), "both_dms" | "group_dm"),
            allow_mentions: read_bool(reader, "allowMentions", false),
            allow_everyone: read_bool(reader, "allowEveryone", false),
        }
    }
}

/// Per-DM-channel notification deduplication tracker.
#[derive(Clone, Debug, Default)]
pub struct OnePingTracker {
    pub(crate) channels: HashMap<String, DmPingChannelState>,
    pub(crate) order: VecDeque<String>,
}

impl OnePingTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluates whether an incoming DM message should play an audio ping and updates unread state.
    pub fn should_play_ping(
        &mut self,
        channel_id: &str,
        kind: DmChannelKind,
        is_direct_mention: bool,
        mentions_everyone: bool,
        message_id: Option<&str>,
        settings: OnePingSettings,
    ) -> bool {
        let affected = match kind {
            DmChannelKind::UserDm => settings.user_dms,
            DmChannelKind::GroupDm => settings.group_dms,
            DmChannelKind::GuildChannel => false,
        };
        if !affected {
            return true;
        }

        if !self.channels.contains_key(channel_id) {
            while self.channels.len() >= MAX_CACHE_ENTRIES {
                if let Some(oldest) = self.order.pop_front() {
                    self.channels.remove(&oldest);
                } else {
                    break;
                }
            }
            self.order.push_back(channel_id.to_owned());
        }

        let entry = self.channels.entry(channel_id.to_owned()).or_default();
        if let Some(mid) = message_id {
            entry.last_message_id = Some(mid.to_owned());
        }

        if is_direct_mention && settings.allow_mentions {
            entry.pinged_once = true;
            return true;
        }
        if mentions_everyone && kind == DmChannelKind::GroupDm && settings.allow_everyone {
            entry.pinged_once = true;
            return true;
        }

        if !entry.pinged_once {
            entry.pinged_once = true;
            true
        } else {
            entry.suppressed_pings = entry.suppressed_pings.saturating_add(1);
            false
        }
    }

    /// Resets the unread ping limit for `channel_id` once messages are read.
    pub fn mark_channel_read(&mut self, channel_id: &str) {
        if self.channels.remove(channel_id).is_some() {
            if let Some(pos) = self.order.iter().position(|id| id == channel_id) {
                self.order.remove(pos);
            }
        }
    }

    pub fn channel_state(&self, channel_id: &str) -> Option<&DmPingChannelState> {
        self.channels.get(channel_id)
    }

    pub fn clear(&mut self) {
        self.channels.clear();
        self.order.clear();
    }
}

/// Facts captured from an incoming message and the decision made once its sound plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MessageFacts {
    pub kind: Option<DmChannelKind>,
    pub mentions_me: bool,
    pub mentions_everyone: bool,
    pub muted: Option<bool>,
}

pub(crate) fn dm_kind_from_channel_type(channel_type: u64) -> Option<DmChannelKind> {
    match channel_type {
        1 => Some(DmChannelKind::UserDm),
        3 => Some(DmChannelKind::GroupDm),
        _ => None,
    }
}

/// Returns the DM kind implied by an incoming message's own fields, or `None` for guild/unknown channels.
pub(crate) fn message_dm_kind(msg: &IncomingMessagePayload) -> Option<DmChannelKind> {
    if msg.guild_id.is_some() {
        return None;
    }
    if let Some(ch_type) = msg.channel_type {
        return dm_kind_from_channel_type(ch_type);
    }
    let recipients = msg.recipients.as_ref()?;
    if recipients.is_empty() {
        return None;
    }
    if recipients.len() > 1 {
        Some(DmChannelKind::GroupDm)
    } else {
        Some(DmChannelKind::UserDm)
    }
}
