//! `ChannelListCollapse` ABI v2 WASM Component plugin for Phencord.
//!
//! Collapses the channel list of a server with a button in the channel header
//! or a key combination, and remembers for every server whether it was
//! collapsed by hand. The state is kept in the plugin's own store.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

#[cfg(test)] mod tests;

use std::collections::BTreeSet;

use phencord_sdk::{
   ChordKey,
   Cx,
   CxV2,
   KeyChord,
   KeyModifiers,
   KeybindEvent,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
   UiActionEvent,
   UiElement,
   UiIconButtonSpec,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
};

pub const ACTION_TOGGLE: &str = "toggle_channel_list";
pub const STORE_KEY: &str = "collapsed_guilds";
pub const MAX_COLLAPSED_GUILDS: usize = 512;

/// Element ids Discord Phoenix gives the parts of the workspace: the chat
/// header where the toggle button sits, the channel list of the active server
/// (whose numeric id is the server id), the lists that take its place in direct
/// messages, Favorites and Discover, the resize handle and the user panel.
///
/// `sidebar-nav` and `channels`, the parents of the channel list, are left out
/// on purpose. Discord does not lay out what is inside a hidden element, so
/// with a hidden parent the list could not tell which server was opened next.
pub const CHANNEL_HEADER_ID: &str = "channel-header";
pub const CHANNEL_LIST_BOX_ID: &str = "channel-list-box";
pub const DM_LIST_BOX_ID: &str = "dm-list-box";
pub const FAVORITES_LIST_BOX_ID: &str = "favorites-list-box";
pub const DISCOVER_NAV_ID: &str = "discover-nav";
pub const CHANNEL_SIDEBAR_ID: &str = "channel-sidebar-resize";
pub const USER_PANELS_HOST_ID: &str = "user-panels-host";

/// Index in [`collapse_targets`] of every kind of node the plugin watches.
const TARGET_HEADER: u16 = 0;
const TARGET_CHANNEL_LIST: u16 = 1;
const TARGET_DM_LIST: u16 = 2;
const TARGET_FAVORITES_LIST: u16 = 3;
const TARGET_DISCOVER_NAV: u16 = 4;
const TARGET_CHANNEL_SIDEBAR: u16 = 5;
const TARGET_USER_PANELS_HOST: u16 = 6;

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct ChannelListCollapseSettings {
   #[setting(
      key = "showButton",
      label = "Toggle Button",
      description = "Show a button in the channel header that collapses and opens the channel list",
      default = true
   )]
   pub show_button:     bool,
   #[setting(
      key = "collapseTarget",
      label = "What to Collapse",
      description = "The whole channel list column, including the user panel, or the channel list itself",
      default = "sidebar",
      options = [
            ("Whole channel list column", "sidebar"),
            ("Channel list only", "channels"),
        ]
   )]
   pub collapse_target: String,
   #[setting(
      key = "shortcut",
      label = "Toggle Shortcut",
      description = "Key combination that collapses and opens the channel list in the current server",
      default = "ctrl-shift-backspace",
      options = [
            ("Ctrl+Shift+Backspace", "ctrl-shift-backspace"),
            ("Ctrl+Alt+Backspace", "ctrl-alt-backspace"),
            ("F8", "f8"),
            ("Off", "off"),
        ]
   )]
   pub shortcut:        String,
}

/// Every node the plugin taps, in the order of the `TARGET_*` indices.
pub fn collapse_targets() -> Vec<UiTarget> {
   vec![
      UiTarget::Leaf(UiLeafTarget::IdOrAutomation(CHANNEL_HEADER_ID.to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(CHANNEL_LIST_BOX_ID.to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(DM_LIST_BOX_ID.to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(FAVORITES_LIST_BOX_ID.to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(DISCOVER_NAV_ID.to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(CHANNEL_SIDEBAR_ID.to_owned())),
      UiTarget::Leaf(UiLeafTarget::Id(USER_PANELS_HOST_ID.to_owned())),
   ]
}

/// A server id as Discord sends it in a named id.
pub fn is_snowflake_u64(value: u64) -> bool {
   value >= 10_000_000_000_000_000
}

/// The key combination for a shortcut setting value, `None` when off.
pub fn chord_for(shortcut: &str) -> Option<KeyChord> {
   match shortcut {
      "ctrl-shift-backspace" => {
         Some(KeyChord {
            key:       ChordKey::Backspace,
            modifiers: KeyModifiers::CTRL | KeyModifiers::SHIFT,
         })
      },
      "ctrl-alt-backspace" => {
         Some(KeyChord {
            key:       ChordKey::Backspace,
            modifiers: KeyModifiers::CTRL | KeyModifiers::ALT,
         })
      },
      "f8" => {
         Some(KeyChord {
            key:       ChordKey::F8,
            modifiers: KeyModifiers::EMPTY,
         })
      },
      _ => None,
   }
}

/// The comma-separated list of server ids that were collapsed by hand.
pub fn serialize_store(collapsed: &BTreeSet<String>) -> String {
   collapsed
      .iter()
      .map(String::as_str)
      .collect::<Vec<_>>()
      .join(",")
}

/// Parses a stored list, keeping only server snowflakes and at most
/// [`MAX_COLLAPSED_GUILDS`] entries.
pub fn parse_store(raw: &str) -> BTreeSet<String> {
   raw.split(',')
      .map(str::trim)
      .filter(|id| !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()))
      .filter(|id| id.parse::<u64>().is_ok_and(is_snowflake_u64))
      .take(MAX_COLLAPSED_GUILDS)
      .map(str::to_owned)
      .collect()
}

/// The header button that collapses or opens the channel list.
pub fn toggle_button(collapsed: bool) -> UiElement {
   UiElement::Leaf(UiLeafElement::IconButton(UiIconButtonSpec {
      action_id:    ACTION_TOGGLE.to_owned(),
      icon_name:    if collapsed {
         "ChevronSmallRight"
      } else {
         "ChevronSmallDown"
      }
      .to_owned(),
      tooltip:      Some(
         if collapsed {
            "Show channel list"
         } else {
            "Hide channel list"
         }
         .to_owned(),
      ),
      target_id:    None,
      payload_json: None,
      color:        None,
      active:       collapsed,
   }))
}

#[phencord_sdk::plugin_v2(
    id = "channelListCollapse",
    name = "ChannelListCollapse",
    description = "Collapses the channel list of a server with a button or a shortcut, and remembers it for each server",
    authors = ["GekkeTovie"],
    tags = ["Appearance", "Servers", "Shortcuts"],
    default_enabled = false,
    requires_restart = false,
    needs = [LocalStore, UiSurface],
    needs_v2 = [UiTapLayout, Keybind],
    hooks = [UiLayout, UiAction, Keybind],
)]
#[derive(Debug, Default)]
pub struct ChannelListCollapse {
   enabled:        bool,
   hydrated:       bool,
   /// Servers whose channel list is collapsed by hand.
   collapsed:      BTreeSet<String>,
   /// The server whose channel list is on screen, `None` when another list is
   /// there or before any server is open.
   active_guild:   Option<String>,
   /// Last collapse state sent to the host layout library.
   host_collapsed: bool,
}

impl ChannelListCollapse {
   pub fn is_collapsed(&self, guild: &str) -> bool {
      self.collapsed.contains(guild)
   }

   pub fn active_guild(&self) -> Option<&str> {
      self.active_guild.as_deref()
   }

   fn active_is_collapsed(&self) -> bool {
      self
         .active_guild
         .as_deref()
         .is_some_and(|guild| self.collapsed.contains(guild))
   }

   fn hydrate(&mut self, cx: &mut CxV2<'_, ChannelListCollapseSettings>) {
      if self.hydrated {
         return;
      }
      if let Ok(Some(raw)) = cx.store().get(STORE_KEY) {
         self.collapsed = parse_store(&raw);
      }
      self.hydrated = true;
   }

   fn sync_keybinds(&self, cx: &mut CxV2<'_, ChannelListCollapseSettings>) {
      let chords: Vec<KeyChord> = chord_for(&cx.settings().shortcut).into_iter().collect();
      let _ = cx.keybinds().set_keybinds(&chords);
   }

   /// Tells the host layout library whether the outer sidebar column should
   /// collapse. Only the whole-sidebar target needs it; the channel-list-only
   /// target keeps the outer sidebar and hides just the list.
   ///
   /// The host says no where it cannot do that, and also until its hooks are
   /// there. So a hidden list asks again in every frame and hides just itself
   /// meanwhile.
   fn sync_host_collapse(&mut self, cx: &mut CxV2<'_, ChannelListCollapseSettings>) {
      let want =
         self.enabled && cx.settings().collapse_target == "sidebar" && self.active_is_collapsed();
      if self.host_collapsed == want {
         return;
      }
      let sent = cx.ui_tap().set_sidebar_collapsed(want).is_ok();
      if sent || !want {
         self.host_collapsed = want;
      }
   }

   /// Collapses or opens the active server and stores the choice for it.
   fn toggle_active(&mut self, cx: &mut CxV2<'_, ChannelListCollapseSettings>) -> bool {
      let Some(guild) = self.active_guild.clone() else {
         return false;
      };
      if !self.collapsed.remove(&guild) {
         if self.collapsed.len() >= MAX_COLLAPSED_GUILDS {
            self.collapsed.pop_first();
         }
         self.collapsed.insert(guild);
      }
      let _ = cx.store().set(STORE_KEY, &serialize_store(&self.collapsed));
      self.sync_host_collapse(cx);
      let _ = cx.ui().request_refresh();
      true
   }

   /// Whether the matched node must be hidden in the current state.
   ///
   /// While the host keeps the whole column at zero width, only the user panel
   /// and the resize handle are left to hide. In the "Channel list only"
   /// setting, or when the host cannot help, the list itself hides and
   /// everything around it stays.
   fn hides(&self, node: &UiNodeSnapshot, settings: &ChannelListCollapseSettings) -> bool {
      if !self.active_is_collapsed() {
         return false;
      }
      if settings.collapse_target == "sidebar" && self.host_collapsed {
         matches!(
            node.matched_target_idx,
            TARGET_CHANNEL_SIDEBAR | TARGET_USER_PANELS_HOST
         )
      } else {
         node.matched_target_idx == TARGET_CHANNEL_LIST
      }
   }

   fn hide_ops(&self, node: &UiNodeSnapshot, settings: &ChannelListCollapseSettings) -> Vec<UiOp> {
      if self.hides(node, settings) {
         vec![UiOp::Hide]
      } else {
         Vec::new()
      }
   }

   pub fn apply_enable(
      &mut self,
      cx: &mut CxV2<'_, ChannelListCollapseSettings>,
   ) -> Result<(), PluginError> {
      self.enabled = true;
      self.hydrate(cx);
      cx.ui_tap().set_ui_targets(&collapse_targets())?;
      self.sync_keybinds(cx);
      self.host_collapsed = false;
      if cx.settings().collapse_target == "sidebar" {
         // Ask the host to attach its sidebar collapse hooks now so they are
         // there before anyone clicks.
         let _ = cx.ui_tap().set_sidebar_collapsed(false);
      }
      Ok(())
   }

   pub fn apply_disable(&mut self, cx: &mut CxV2<'_, ChannelListCollapseSettings>) {
      self.enabled = false;
      self.hydrated = false;
      self.collapsed.clear();
      self.active_guild = None;
      if self.host_collapsed {
         let _ = cx.ui_tap().set_sidebar_collapsed(false);
         self.host_collapsed = false;
      }
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.keybinds().set_keybinds(&[]);
   }

   pub fn apply_setting_change(
      &mut self,
      cx: &mut CxV2<'_, ChannelListCollapseSettings>,
      key: &str,
   ) {
      cx.reload_settings();
      if !self.enabled {
         return;
      }
      if key == "shortcut" {
         self.sync_keybinds(cx);
      }
      self.sync_host_collapse(cx);
      let _ = cx.ui().request_refresh();
   }
}

impl Plugin for ChannelListCollapse {
   type Settings = ChannelListCollapseSettings;

   fn manifest() -> PluginManifest {
      ChannelListCollapse::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ChannelListCollapse {
   fn manifest_v2() -> PluginManifestV2 {
      ChannelListCollapse::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.apply_enable(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.apply_disable(cx);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      key: &str,
      _value: &SettingValue,
   ) {
      self.apply_setting_change(cx, key);
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if self.enabled && action.action_id == ACTION_TOGGLE {
         let _ = self.toggle_active(cx);
      }
   }

   fn on_keybind(&mut self, cx: &mut CxV2<'_, Self::Settings>, ev: &KeybindEvent) {
      if !self.enabled {
         return;
      }
      if chord_for(&cx.settings().shortcut) == Some(ev.chord) {
         let _ = self.toggle_active(cx);
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      match node.matched_target_idx {
         TARGET_HEADER => {
            if cx.settings().show_button && self.active_guild.is_some() {
               vec![UiOp::PushElement(toggle_button(self.active_is_collapsed()))]
            } else {
               Vec::new()
            }
         },
         TARGET_CHANNEL_LIST => {
            let Some(guild) = node.id_number.filter(|&id| is_snowflake_u64(id)) else {
               return Vec::new();
            };
            let guild = guild.to_string();
            if self.active_guild.as_deref() != Some(guild.as_str()) {
               self.active_guild = Some(guild);
               let _ = cx.ui().request_refresh();
            }
            self.sync_host_collapse(cx);
            self.hide_ops(node, cx.settings())
         },
         TARGET_DM_LIST | TARGET_FAVORITES_LIST | TARGET_DISCOVER_NAV => {
            if self.active_guild.is_some() {
               self.active_guild = None;
               self.sync_host_collapse(cx);
               let _ = cx.ui().request_refresh();
            }
            Vec::new()
         },
         TARGET_CHANNEL_SIDEBAR | TARGET_USER_PANELS_HOST => self.hide_ops(node, cx.settings()),
         _ => Vec::new(),
      }
   }
}
