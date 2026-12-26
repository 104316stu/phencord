//! WASM `@0.2.0` port of `NoPendingCount` (`noPendingCount`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
   Cx,
   CxV2,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct NoPendingCountSettings {
   #[setting(
      key = "hideFriendRequestsCount",
      label = "Hide Friend Requests Count",
      description = "Hide the number of people who want to be your friend",
      default = true,
      requires_restart = false
   )]
   pub hide_friend_requests_count:  bool,
   #[setting(
      key = "hideMessageRequestsCount",
      label = "Hide Message Requests Count",
      description = "Hide the number on Message Requests",
      default = true,
      requires_restart = false
   )]
   pub hide_message_requests_count: bool,
   #[setting(
      key = "hidePremiumOffersCount",
      label = "Hide Premium Offers Count",
      description = "Hide the badge for Nitro offers",
      default = true,
      requires_restart = false
   )]
   pub hide_premium_offers_count:   bool,
}

/// Where Discord counts what waits for an answer, in the order of the targets.
const PLACES: [&str; 3] = ["home", "dm-top-item", "friends-main"];
/// The type of every red circle with a number and of every small label.
const BADGE: &str = "leyline::badge::native::";

pub fn pending_count_targets() -> Vec<UiTarget> {
   PLACES
      .iter()
      .map(|&place| UiTarget::Within(UiLeafTarget::Id(place.to_owned())))
      .collect()
}

/// Whether this is a count that the person does not want to see.
fn is_unwanted_count(node: &UiNodeSnapshot, settings: NoPendingCountSettings) -> bool {
   let is_badge = node
      .nearest_id
      .as_deref()
      .is_some_and(|id| id.starts_with(BADGE));
   if !is_badge || node.background_rgba.is_none() {
      return false;
   }
   // Every row has a name, except for the one of the message requests.
   let row = node
      .ancestors
      .iter()
      .filter_map(|a| a.id_name.as_deref())
      .find(|id| id.starts_with("dm-") && *id != "dm-top-item");
   match PLACES.get(usize::from(node.matched_target_idx)).copied() {
      // The number at Home is the sum of all three.
      Some("home") => {
         settings.hide_friend_requests_count
            && settings.hide_message_requests_count
            && settings.hide_premium_offers_count
      },
      Some("friends-main") => settings.hide_friend_requests_count,
      Some(_) => {
         match row {
            Some("dm-friends-row") => settings.hide_friend_requests_count,
            Some("dm-nitro-row") => settings.hide_premium_offers_count,
            Some(_) => false,
            None => settings.hide_message_requests_count,
         }
      },
      None => false,
   }
}

#[phencord_sdk::plugin_v2(
    id = "noPendingCount",
    name = "NoPendingCount",
    description = "Hides the red numbers for friend requests, message requests and Nitro offers",
    authors = ["aerosstube"],
    tags = ["Notifications", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [UiTapLayout],
    hooks = [UiLayout],
)]
#[derive(Debug, Default)]
pub struct NoPendingCount {
   enabled: bool,
}

impl Plugin for NoPendingCount {
   type Settings = NoPendingCountSettings;

   fn manifest() -> PluginManifest {
      NoPendingCount::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for NoPendingCount {
   fn manifest_v2() -> PluginManifestV2 {
      NoPendingCount::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      cx.ui_tap().set_ui_targets(&pending_count_targets())?;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if self.enabled {
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if self.enabled && is_unwanted_count(node, *cx.settings()) {
         vec![UiOp::Hide]
      } else {
         Vec::new()
      }
   }
}

#[cfg(test)] mod tests;
