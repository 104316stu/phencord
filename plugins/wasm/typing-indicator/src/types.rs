//! Settings, display types, CSS/element builders, and FIFO map for
//! `typingIndicator`.

#![forbid(unsafe_code)]

use std::{
   collections::{
      HashMap,
      VecDeque,
   },
   hash::Hash,
};

use phencord_sdk::{
   Settings,
   UiBoxSpec,
   UiColor,
   UiElement,
   UiIconSpec,
   UiLeafElement,
   UiTextSpec,
};

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct TypingIndicatorSettings {
   #[setting(
      key = "includeCurrentChannel",
      label = "Include Current Channel",
      description = "Mark the channel you have open too when somebody types in it",
      default = true
   )]
   pub include_current_channel: bool,
   #[setting(
      key = "includeMutedChannels",
      label = "Include Muted Channels",
      description = "Mark channels and servers you muted too when somebody types there",
      default = false
   )]
   pub include_muted_channels:  bool,
   #[setting(
      key = "includeIgnoredUsers",
      label = "Include Ignored Users",
      description = "Include people you ignore among those who are typing",
      default = false
   )]
   pub include_ignored_users:   bool,
   #[setting(
      key = "includeBlockedUsers",
      label = "Include Blocked Users",
      description = "Include people you blocked among those who are typing",
      default = false
   )]
   pub include_blocked_users:   bool,
   #[setting(
        key = "indicatorMode",
        label = "Indicator Mode",
        description = "What stands next to a channel while somebody types there. Servers and direct messages always show dots.",
        default = "3",
        options = [
            ("Avatars and dots", "3"),
            ("Dots", "1"),
            ("Avatars", "2"),
        ]
    )]
   pub indicator_mode:          String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypingIndicatorMode {
   Dots           = 1,
   Avatars        = 2,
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

/// Somebody who types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typer {
   pub user:     u64,
   pub avatar:   Option<String>,
   pub since_ms: u64,
}

const MAX_AVATARS: usize = 3;

fn dots(text: &str, size: f32) -> UiLeafElement {
   UiLeafElement::Text(UiTextSpec {
      text:         text.to_owned(),
      color:        Some(UiColor::SemanticToken("strong".to_owned())),
      font_size_px: Some(size),
      bold:         true,
      tooltip:      None,
   })
}

/// What stands in the row of a channel or a direct message.
pub fn row_element(mode: TypingIndicatorMode, typers: &[&Typer]) -> UiElement {
   let mut children = Vec::new();
   if mode.show_avatars() {
      children.extend(typers.iter().take(MAX_AVATARS).map(|typer| {
         UiLeafElement::Icon(UiIconSpec {
            icon_name: match &typer.avatar {
               Some(hash) => format!("avatar:{}/{hash}", typer.user),
               None => format!("avatar:{}", typer.user),
            },
            size_px:   Some(16.0),
            color:     None,
            tooltip:   None,
         })
      }));
   }
   if mode.show_dots() {
      children.push(dots("•••", 12.0));
   }
   UiElement::Row(UiBoxSpec {
      gap_px: Some(4.0),
      padding_px: None,
      children,
   })
}

/// What stands beside the picture of a server or a person, where only a narrow
/// strip is free.
pub fn rail_element() -> UiElement {
   UiElement::Leaf(dots("⋮", 16.0))
}

#[derive(Debug)]
pub(crate) struct FifoMap<K, V> {
   pub(crate) map: HashMap<K, V>,
   order:          VecDeque<K>,
}

impl<K, V> Default for FifoMap<K, V> {
   fn default() -> Self {
      Self {
         map:   HashMap::new(),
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
