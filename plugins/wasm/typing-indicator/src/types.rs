//! Settings, display types, CSS/element builders, and FIFO map for `typingIndicator`.

#![forbid(unsafe_code)]

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;

use phencord_sdk::{Settings, UiColor, UiElement, UiLeafElement, UiTextSpec};

pub(crate) fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct TypingIndicatorSettings {
    #[setting(
        key = "includeCurrentChannel",
        label = "Include Current Channel",
        description = "Whether to show the typing indicator for the currently selected channel",
        default = true
    )]
    pub include_current_channel: bool,
    #[setting(
        key = "includeMutedChannels",
        label = "Include Muted Channels",
        description = "Whether to show the typing indicator for muted channels.",
        default = false
    )]
    pub include_muted_channels: bool,
    #[setting(
        key = "includeIgnoredUsers",
        label = "Include Ignored Users",
        description = "Whether to show the typing indicator for ignored users.",
        default = false
    )]
    pub include_ignored_users: bool,
    #[setting(
        key = "includeBlockedUsers",
        label = "Include Blocked Users",
        description = "Whether to show the typing indicator for blocked users.",
        default = false
    )]
    pub include_blocked_users: bool,
    #[setting(
        key = "indicatorMode",
        label = "Indicator Mode",
        description = "How should the indicator be displayed?",
        default = "3",
        options = [
            ("Avatars and animated dots", "3"),
            ("Animated dots", "1"),
            ("Avatars", "2"),
        ]
    )]
    pub indicator_mode: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypingIndicatorMode {
    Dots = 1,
    Avatars = 2,
    DotsAndAvatars = 3,
}

impl TypingIndicatorMode {
    pub fn from_setting(raw: &str) -> Self {
        match raw.trim() {
            "1" => Self::Dots,
            "2" => Self::Avatars,
            _ => Self::DotsAndAvatars,
        }
    }

    pub fn show_dots(self) -> bool {
        matches!(self, Self::Dots | Self::DotsAndAvatars)
    }

    pub fn show_avatars(self) -> bool {
        matches!(self, Self::Avatars | Self::DotsAndAvatars)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypingUserInfo {
    pub user_id: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub role_color: Option<String>,
    pub is_blocked: bool,
    pub is_ignored: bool,
}

pub fn filter_channel_typers(
    channel_id: &str,
    current_channel_id: Option<&str>,
    is_channel_muted: bool,
    typers: &[TypingUserInfo],
    settings: &TypingIndicatorSettings,
) -> Vec<TypingUserInfo> {
    if is_channel_muted && !settings.include_muted_channels {
        return Vec::new();
    }
    if current_channel_id.is_some_and(|cur| cur == channel_id) && !settings.include_current_channel
    {
        return Vec::new();
    }
    let allow_blocked = settings.include_blocked_users;
    let allow_ignored = settings.include_ignored_users;
    typers
        .iter()
        .filter(|u| (allow_blocked || !u.is_blocked) && (allow_ignored || !u.is_ignored))
        .cloned()
        .collect()
}

pub fn typing_indicator_element(mode: TypingIndicatorMode, typer_count: usize) -> UiElement {
    let text = if mode.show_dots() {
        "•••".to_owned()
    } else {
        format!("•{typer_count}")
    };
    UiElement::Leaf(UiLeafElement::Text(UiTextSpec {
        text,
        color: Some(UiColor::SemanticToken("strong".to_owned())),
        font_size_px: Some(12.0),
        bold: true,
        tooltip: None,
    }))
}

pub fn build_css(mode: TypingIndicatorMode) -> String {
    let dots_rule = if mode.show_dots() { "flex" } else { "none" };
    let avatars_rule = if mode.show_avatars() { "flex" } else { "none" };
    format!(
        "/* Phencord: TypingIndicator */\n\
         .vc-typing-indicator {{ display: inline-flex; align-items: center; gap: 4px; margin-left: 6px; }}\n\
         .vc-typing-indicator-dots {{ display: {dots_rule}; align-items: center; }}\n\
         .vc-typing-indicator-avatars {{ display: {avatars_rule}; align-items: center; }}\n\
         .vc-typing-indicator-avatar {{ width: 16px; height: 16px; border-radius: 50%; margin-left: -4px; }}\n"
    )
}

#[derive(Debug)]
pub(crate) struct FifoMap<K, V> {
    pub(crate) map: HashMap<K, V>,
    order: VecDeque<K>,
}

impl<K, V> Default for FifoMap<K, V> {
    fn default() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }
}

impl<K: Eq + Hash + Clone, V> FifoMap<K, V> {
    pub(crate) fn get(&self, k: &K) -> Option<&V> {
        self.map.get(k)
    }

    pub(crate) fn get_mut(&mut self, k: &K) -> Option<&mut V> {
        self.map.get_mut(k)
    }

    pub(crate) fn insert(&mut self, k: K, v: V, max: usize) {
        if !self.map.contains_key(&k) {
            while self.map.len() >= max {
                let Some(evict) = self.order.pop_front() else {
                    break;
                };
                self.map.remove(&evict);
            }
            self.order.push_back(k.clone());
        }
        self.map.insert(k, v);
    }

    pub(crate) fn entry_or_default(&mut self, k: K, max: usize) -> &mut V
    where
        V: Default,
    {
        if !self.map.contains_key(&k) {
            while self.map.len() >= max {
                let Some(evict) = self.order.pop_front() else {
                    break;
                };
                self.map.remove(&evict);
            }
            self.order.push_back(k.clone());
            self.map.insert(k.clone(), V::default());
        }
        self.map.entry(k).or_default()
    }

    pub(crate) fn remove(&mut self, k: &K) -> Option<V> {
        let removed = self.map.remove(k)?;
        self.order.retain(|existing| existing != k);
        Some(removed)
    }

    pub(crate) fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}
