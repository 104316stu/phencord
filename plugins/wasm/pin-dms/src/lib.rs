//! `PinDMs`, as the Vencord plugin by Ven and Aria: categories of pinned direct
//! messages on top of the list.
//!
//! Discord has a "Pin" of its own, without categories and an order. This plugin
//! only remembers what belongs where. The order of the list is Phencord's to
//! change, which reads it from the panel snapshot `ORDER_PANEL`.
#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]

mod pins;
#[cfg(test)] mod tests;

use std::collections::{
   BTreeMap,
   BTreeSet,
};

use phencord_sdk::*;
use pins::{
   Category,
   Direction,
   Pins,
   parse_names,
};
use serde::{
   Deserialize,
   Serialize,
};

/// The categories of every account, by its id.
const SAVED: &str = "categories";
pub const ORDER_PANEL: &str = "pinDmsOrder";
/// Phencord looks for the start of this id before it hides Discord's own "Pin".
const SUBMENU: &str = "pin-dms-menu";
/// The row the submenu is above: that of a person or that of a group.
const ABOVE: &[&str] = &[
   "close-dm",
   "leave-channel",
   "leave-group",
   "=Close DM",
   "=Leave Group",
];
const PIN_ITEM: &str = "pin-dms-to-";
const UNPIN_ITEM: &str = "pin-dms-unpin";
const UP_ITEM: &str = "pin-dms-up";
const DOWN_ITEM: &str = "pin-dms-down";
const CUSTOM: &str = "custom";
const DIRECT: u8 = 1;
const GROUP: u8 = 3;

#[derive(Clone, Debug, Settings)]
pub struct PinDmsSettings {
   #[setting(
        key = "pinOrder",
        label = "Pin Order",
        description = "Which order should pinned DMs be displayed in?",
        default = "custom",
        options = [
            ("Most recent message", "recent"),
            ("Custom (right click channels to reorder)", "custom")
        ]
    )]
   pub pin_order:  String,
   #[setting(
      key = "categories",
      label = "Categories",
      description = "Their names from top to bottom, with commas between them. A colour can follow a name: Friends #5865f2, Work",
      default = "Pinned"
   )]
   pub categories: String,
}

#[phencord_sdk::plugin_v2(
    id = "pinDms",
    name = "PinDMs",
    description = "Allows you to pin private channels to the top of your DM list. To pin/unpin or re-order pins, right click DMs",
    authors = ["Ven", "Aria"],
    tags = ["Friends", "Organisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, LocalStore],
    needs_v2 = [ContextMenus, SettingsPanelSnapshot],
    gateway_events = ["READY", "CHANNEL_CREATE"],
    hooks = [GatewayEvent, MenuContributor],
)]
#[derive(Debug, Default)]
pub struct PinDms {
   enabled:   bool,
   /// The signed-in account, once Discord has told.
   me:        Option<String>,
   pins:      Pins,
   channels:  BTreeSet<u64>,
   /// What Phencord was told last.
   published: Option<String>,
}

type Ctx<'a> = CxV2<'a, PinDmsSettings>;

#[derive(Deserialize)]
struct User {
   id: String,
}

#[derive(Deserialize)]
struct Ready {
   user:             User,
   #[serde(default)]
   private_channels: Vec<Channel>,
}

#[derive(Deserialize)]
struct Channel {
   id:   String,
   #[serde(rename = "type", default)]
   kind: Option<u8>,
}

/// What Phencord sorts the list by.
#[derive(Serialize)]
struct Order<'a> {
   custom:     bool,
   categories: &'a [Category],
}

/// The rows of the "Pin DMs" submenu for a direct message or group.
fn entries(pins: &Pins, channel: u64, custom: bool) -> Vec<DynamicMenuItem> {
   let row = |id: &str, label: &str| {
      MenuRow::new(id, label)
         .before(ABOVE)
         .in_submenu(SUBMENU, "Pin DMs", Some("Pin"))
   };
   if !pins.is_pinned(channel) {
      return pins
         .categories
         .iter()
         .enumerate()
         .map(|(at, category)| row(&format!("{PIN_ITEM}{at}"), &category.name).build())
         .collect();
   }
   let mut items = vec![row(UNPIN_ITEM, "Unpin DM").danger().build()];
   for (direction, id, label) in [
      (Direction::Up, UP_ITEM, "Move Up"),
      (Direction::Down, DOWN_ITEM, "Move Down"),
   ] {
      if custom && pins.can_move(channel, direction) {
         items.push(row(id, label).build());
      }
   }
   items
}

impl PinDms {
   fn saved(cx: &mut Ctx<'_>) -> BTreeMap<String, Vec<Category>> {
      let saved = cx.store().get(SAVED).ok().flatten();
      saved
         .and_then(|json| serde_json::from_str(&json).ok())
         .unwrap_or_default()
   }

   fn save(&self, cx: &mut Ctx<'_>) {
      let Some(me) = &self.me else {
         return;
      };
      let mut all = Self::saved(cx);
      if all.get(me) == Some(&self.pins.categories) {
         return;
      }
      all.insert(me.clone(), self.pins.categories.clone());
      if let Ok(json) = serde_json::to_string(&all) {
         let _ = cx.store().set(SAVED, &json);
      }
   }

   fn publish(&mut self, cx: &mut Ctx<'_>) {
      if self.me.is_none() {
         return;
      }
      let order = Order {
         custom:     cx.settings().pin_order == CUSTOM,
         categories: &self.pins.categories,
      };
      let Ok(json) = serde_json::to_string(&order) else {
         return;
      };
      if self.published.as_ref() != Some(&json)
         && cx
            .ui_tap()
            .publish_panel_snapshot(ORDER_PANEL, &json)
            .is_ok()
      {
         self.published = Some(json);
      }
   }

   fn channel(&mut self, channel: &Channel) {
      let (Some(DIRECT | GROUP), Ok(id)) = (channel.kind, channel.id.parse()) else {
         return;
      };
      self.channels.insert(id);
   }

   /// The direct message or group a menu was opened on.
   fn menu_channel(&self, target: &MenuTarget) -> Option<u64> {
      if !self.enabled || self.me.is_none() || target.guild_id.is_some() {
         return None;
      }
      let channel = target.channel_id.as_ref()?.parse().ok()?;
      self.channels.contains(&channel).then_some(channel)
   }
}

impl Plugin for PinDms {
   type Settings = PinDmsSettings;

   fn manifest() -> PluginManifest {
      PinDms::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for PinDms {
   fn manifest_v2() -> PluginManifestV2 {
      PinDms::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut Ctx<'_>) -> Result<(), PluginError> {
      cx.ui_tap()
         .register_menu_contributor(&[MenuKind::User, MenuKind::Channel])?;
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut Ctx<'_>) {
      self.save(cx);
      self.enabled = false;
      self.published = None;
      let _ = cx.ui_tap().unregister_menu_contributors();
      let _ = cx.ui_tap().clear_panel_snapshot(ORDER_PANEL);
   }

   fn on_setting_changed_v2(&mut self, cx: &mut Ctx<'_>, _key: &str, _value: &SettingValue) {
      if self.enabled && self.me.is_some() {
         self.pins.set_names(parse_names(&cx.settings().categories));
         self.publish(cx);
      }
   }

   fn on_gateway_event_v2(&mut self, cx: &mut Ctx<'_>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      match event.name.as_str() {
         "READY" => {
            let Ok(ready) = serde_json::from_str::<Ready>(&event.payload_json) else {
               return;
            };
            self.save(cx);
            self.channels.clear();
            for channel in &ready.private_channels {
               self.channel(channel);
            }
            let saved = Self::saved(cx).remove(&ready.user.id).unwrap_or_default();
            self.me = Some(ready.user.id);
            self.pins = Pins::new(saved);
            self.pins.set_names(parse_names(&cx.settings().categories));
            self.pins.forget_gone();
            self.publish(cx);
         },
         "CHANNEL_CREATE" => {
            if let Ok(channel) = serde_json::from_str::<Channel>(&event.payload_json) {
               self.channel(&channel);
            }
         },
         _ => {},
      }
   }

   fn build_menu_items(&mut self, cx: &mut Ctx<'_>, target: &MenuTarget) -> Vec<DynamicMenuItem> {
      let Some(channel) = self.menu_channel(target) else {
         return Vec::new();
      };
      // Nobody types in the settings while opening a menu.
      self.pins.forget_gone();
      entries(&self.pins, channel, cx.settings().pin_order == CUSTOM)
   }

   fn on_menu_click(&mut self, cx: &mut Ctx<'_>, item_id: &str, target: &MenuTarget) {
      let Some(channel) = self.menu_channel(target) else {
         return;
      };
      let changed = match item_id {
         UNPIN_ITEM => self.pins.unpin(channel),
         UP_ITEM => self.pins.shift(channel, Direction::Up),
         DOWN_ITEM => self.pins.shift(channel, Direction::Down),
         _ => {
            let category = item_id
               .strip_prefix(PIN_ITEM)
               .and_then(|at| at.parse().ok());
            category.is_some_and(|at| self.pins.pin(channel, at))
         },
      };
      if changed {
         self.save(cx);
         self.publish(cx);
      }
   }
}
