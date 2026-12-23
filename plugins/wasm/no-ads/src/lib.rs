//! `NoAds` (`noAds`): hides quests, shop marketing, and Nitro promotions.
//!
//! Only what Discord draws is changed. Its requests and stores are left alone.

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
pub struct NoAdsSettings {
   #[setting(
      key = "quests",
      label = "Quests",
      description = "Hide the quest bar and quest cards (turn off to keep earning Orbs)",
      default = true
   )]
   pub quests:         bool,
   #[setting(
      key = "questsTab",
      label = "Quests Tab",
      description = "Remove Quests from the direct message sidebar",
      default = true
   )]
   pub quests_tab:     bool,
   #[setting(
      key = "shopMarketing",
      label = "Shop Marketing",
      description = "Hide banners and popups for the Shop",
      default = true
   )]
   pub shop_marketing: bool,
   #[setting(
      key = "shopTab",
      label = "Shop Tab",
      description = "Remove Shop from the direct message sidebar",
      default = false
   )]
   pub shop_tab:       bool,
   #[setting(
      key = "nitroPromos",
      label = "Nitro Promotions",
      description = "Hide banners and popups for Nitro",
      default = true
   )]
   pub nitro_promos:   bool,
   #[setting(
      key = "nitroTab",
      label = "Nitro Tab",
      description = "Remove Nitro from the direct message sidebar",
      default = false
   )]
   pub nitro_tab:      bool,
}

/// Exact element ids of each setting. Pages the user opens (`quest-home`,
/// `nitro-home`, `shop-home`), payment, and gift dialogs are never listed.
fn hidden_ids(s: NoAdsSettings) -> impl Iterator<Item = &'static str> {
   let groups: [(bool, &'static [&'static str]); 6] = [
      (s.quests, &[
         "quest-bar",
         "quest-bar-container",
         // Parts of a friend's Active Now card. The card itself is `active`
         // with a number, like the cards of other friends, so it stays.
         "quest-active-now-game",
         "quest-active-link",
         "quest-active-accept",
         "quest-onboarding-popover",
      ]),
      (s.quests_tab, &["dm-quests"]),
      (s.shop_marketing, &["shop-nagbar"]),
      (s.shop_tab, &["dm-shop-row"]),
      (s.nitro_promos, &[
         "premium-marketing-nagbar",
         "outbound-promotion-notice",
      ]),
      (s.nitro_tab, &["dm-nitro-row"]),
   ];
   groups
      .into_iter()
      .filter(|(on, _)| *on)
      .flat_map(|(_, ids)| ids.iter().copied())
}

#[phencord_sdk::plugin_v2(
    id = "noAds",
    name = "NoAds",
    description = "Hides quests, Shop marketing, and Nitro promotions. Does not change any network requests.",
    authors = ["104316stu"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [],
    needs_v2 = [UiTapLayout],
    hooks = [UiLayout],
)]
#[derive(Debug, Default)]
pub struct NoAds {
   enabled: bool,
}

impl NoAds {
   fn sync(cx: &mut CxV2<'_, NoAdsSettings>) -> Result<(), PluginError> {
      let targets: Vec<UiTarget> = hidden_ids(*cx.settings())
         .map(|id| UiTarget::Leaf(UiLeafTarget::IdOrAutomation(id.to_owned())))
         .collect();
      cx.ui_tap().set_ui_targets(&targets)?;
      Ok(())
   }
}

impl Plugin for NoAds {
   type Settings = NoAdsSettings;

   fn manifest() -> PluginManifest {
      NoAds::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for NoAds {
   fn manifest_v2() -> PluginManifestV2 {
      NoAds::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      Self::sync(cx)?;
      self.enabled = true;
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
         let _ = Self::sync(cx);
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let is_ad = [&node.id_name, &node.automation_id]
         .into_iter()
         .flatten()
         .any(|id| hidden_ids(*cx.settings()).any(|ad| id == ad));
      if is_ad { vec![UiOp::Hide] } else { Vec::new() }
   }
}

#[cfg(test)] mod tests;
