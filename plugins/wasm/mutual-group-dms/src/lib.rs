//! WASM v0.2 port of `MutualGroupDMs` (`mutualGroupDMs`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod parse;

use std::collections::{
   BTreeMap,
   BTreeSet,
   VecDeque,
};

use parse::{
   ChannelPayload,
   ReadyPayload,
   validate_snowflake,
};
pub use parse::{
   MAX_CHANNELS,
   MAX_RECIPIENTS_PER_CHANNEL,
   MAX_USERS,
};
use phencord_sdk::{
   Cx,
   CxV2,
   DynamicMenuItem,
   GatewayEvent,
   HostError,
   MenuKind,
   MenuRow,
   MenuTarget,
   NavRoute,
   NoSettings,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestInterceptClass,
   RestInterceptEvent,
   UiPanelItem,
   Verdict,
   deserialize_opt_id,
};
use serde::Deserialize;
use serde_json::json;

const GROUP_DM_CHANNEL_TYPE: u8 = 3;
const MENU_OPEN_PREFIX: &str = "phencord-mgdm-open:";
/// As many as fit into one panel item.
const GROUPS_PER_ITEM: usize = 6;
/// Phencord shows no more of them.
const MAX_GROUPS: usize = 96;
const MAX_MENU_ITEMS: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupDmEntry {
   pub id:         String,
   pub name:       String,
   /// The hash of its picture.
   pub icon:       Option<String>,
   pub recipients: BTreeSet<String>,
}

fn clamp_utf8(s: &str, max_bytes: usize) -> String {
   if s.len() <= max_bytes {
      return s.to_owned();
   }
   let mut end = max_bytes;
   while end > 0 && !s.is_char_boundary(end) {
      end -= 1;
   }
   s[..end].to_owned()
}

/// Phencord draws the groups in the profile for this panel item.
pub const PANEL_ID: &str = "mutualGroupDMs:profile";

/// The answer to Discord's question for a profile.
#[derive(Deserialize)]
struct ProfileResponse {
   user: Option<ProfileUser>,
}

#[derive(Deserialize)]
struct ProfileUser {
   #[serde(default, deserialize_with = "deserialize_opt_id")]
   id:  Option<String>,
   #[serde(default)]
   bot: Option<bool>,
}

#[phencord_sdk::plugin_v2(
    id = "mutualGroupDMs",
    name = "MutualGroupDMs",
    description = "Shows mutual group dms in profiles",
    authors = ["aerosstube"],
    tags = ["Friends", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, UiSurface],
    needs_v2 = [UiTapLayout, ContextMenus, Navigation, DiscordRestIntercept],
    gateway_events = ["READY", "CHANNEL_CREATE", "CHANNEL_UPDATE", "CHANNEL_DELETE"],
    hooks = [GatewayEvent, AsyncCallbacks, MenuContributor],
)]
#[derive(Debug, Default)]
pub struct MutualGroupDMs {
   enabled:         bool,
   current_user_id: Option<String>,
   channels:        BTreeMap<String, GroupDmEntry>,
   channel_order:   VecDeque<String>,
   user_names:      BTreeMap<String, String>,
   user_order:      VecDeque<String>,
}

impl MutualGroupDMs {
   pub fn group_dm_count(&self) -> usize {
      self.channels.len()
   }

   pub fn cached_user_count(&self) -> usize {
      self.user_names.len()
   }

   /// Returns mutual Group DM channels containing `user_id`, sorted by name
   /// then ID.
   pub fn mutual_group_dms_for_user(&self, user_id: &str) -> Vec<&GroupDmEntry> {
      if user_id.is_empty() || self.current_user_id.as_deref() == Some(user_id) {
         return Vec::new();
      }
      let mut out: Vec<&GroupDmEntry> = self
         .channels
         .values()
         .filter(|ch| ch.recipients.contains(user_id))
         .collect();
      out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
      out
   }

   fn cache_user_name(&mut self, id: &str, name: &str) {
      let trimmed = name.trim();
      if id.is_empty() || trimmed.is_empty() {
         return;
      }
      let clean = clamp_utf8(trimmed, 48);
      if !self.user_names.contains_key(id) {
         while self.user_names.len() >= MAX_USERS {
            let Some(oldest) = self.user_order.pop_front() else {
               break;
            };
            self.user_names.remove(&oldest);
         }
         self.user_order.push_back(id.to_owned());
      }
      self.user_names.insert(id.to_owned(), clean);
   }

   fn format_channel_name(&self, raw_name: Option<&str>, recipients: &BTreeSet<String>) -> String {
      if let Some(name) = raw_name.map(str::trim).filter(|s| !s.is_empty()) {
         return clamp_utf8(name, 64);
      }
      let labels: Vec<&str> = recipients
         .iter()
         .filter(|uid| self.current_user_id.as_deref() != Some(uid.as_str()))
         .filter_map(|uid| self.user_names.get(uid).map(String::as_str))
         .take(3)
         .collect();
      if !labels.is_empty() {
         return clamp_utf8(&labels.join(", "), 64);
      }
      format!("Group DM ({})", recipients.len())
   }

   fn upsert_channel(&mut self, payload: ChannelPayload) -> bool {
      let Some(cid) = payload.id.filter(|s| !s.is_empty()) else {
         return false;
      };
      if payload.kind != Some(GROUP_DM_CHANNEL_TYPE) {
         return self.remove_channel(&cid);
      }
      let mut recipients = BTreeSet::new();
      for user in payload.recipients {
         if let Some(uid) = user.id.as_deref().filter(|s| !s.is_empty()) {
            if recipients.len() >= MAX_RECIPIENTS_PER_CHANNEL {
               break;
            }
            if let Some(name) = user.display_name() {
               self.cache_user_name(uid, name);
            }
            recipients.insert(uid.to_owned());
         }
      }
      for item in payload.recipient_ids {
         let Some(uid) = item.0 else {
            continue;
         };
         let trimmed = uid.trim();
         if trimmed.is_empty() {
            continue;
         }
         if recipients.len() >= MAX_RECIPIENTS_PER_CHANNEL {
            break;
         }
         recipients.insert(trimmed.to_owned());
      }
      let name = self.format_channel_name(payload.name.as_deref(), &recipients);
      let entry = GroupDmEntry {
         id: cid.clone(),
         name,
         icon: payload.icon,
         recipients,
      };
      if self.channels.get(&cid) == Some(&entry) {
         return false;
      }
      if !self.channels.contains_key(&cid) {
         while self.channels.len() >= MAX_CHANNELS {
            let Some(oldest) = self.channel_order.pop_front() else {
               break;
            };
            self.channels.remove(&oldest);
         }
         self.channel_order.push_back(cid.clone());
      }
      self.channels.insert(cid, entry);
      true
   }

   fn remove_channel(&mut self, cid: &str) -> bool {
      if self.channels.remove(cid).is_none() {
         return false;
      }
      self.channel_order.retain(|id| id != cid);
      true
   }

   fn clear_state(&mut self) {
      self.current_user_id = None;
      self.channels.clear();
      self.channel_order.clear();
      self.user_names.clear();
      self.user_order.clear();
   }

   /// Tells Phencord that `person` shares `groups` with the account, or only
   /// that the plugin is on. A panel item is short, so many groups go into
   /// several, one after the other.
   fn tell(
      cx: &mut CxV2<'_, NoSettings>,
      person: Option<&str>,
      groups: &[&GroupDmEntry],
   ) -> Result<(), HostError> {
      let shown = &groups[..groups.len().min(MAX_GROUPS)];
      let mut from = 0;
      loop {
         let part = &shown[from..shown.len().min(from + GROUPS_PER_ITEM)];
         let part: Vec<_> = part
            .iter()
            .map(|group| {
               json!({
                  "id": group.id,
                  "name": group.name,
                  "icon": group.icon,
                  // The account itself is not among the recipients.
                  "members": group.recipients.len() + 1,
               })
            })
            .collect();
         let title = json!({
            "person": person,
            "count": groups.len(),
            "from": from,
            "groups": part,
         });
         cx.ui().upsert_panel_item(&UiPanelItem {
            id:        PANEL_ID.to_owned(),
            title:     title.to_string(),
            subtitle:  None,
            action_id: None,
         })?;
         from += GROUPS_PER_ITEM;
         if from >= shown.len() {
            return Ok(());
         }
      }
   }
}

impl Plugin for MutualGroupDMs {
   type Settings = NoSettings;

   fn manifest() -> PluginManifest {
      MutualGroupDMs::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for MutualGroupDMs {
   fn manifest_v2() -> PluginManifestV2 {
      MutualGroupDMs::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      cx.rest()
         .subscribe_rest_responses(&[RestInterceptClass::UserProfile])?;
      Self::tell(cx, None, &[])?;
      cx.ui_tap().register_menu_contributor(&[MenuKind::User])?;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.clear_state();
      let _ = cx.ui().remove_panel_item(PANEL_ID);
      let _ = cx.rest().subscribe_rest_responses(&[]);
      let _ = cx.ui_tap().unregister_menu_contributors();
   }

   fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      // Filter event.name strictly BEFORE deserializing any JSON payload.
      match event.name.as_str() {
         "READY" => {
            let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) else {
               return;
            };
            self.clear_state();
            self.current_user_id = event
               .current_user_id
               .clone()
               .or_else(|| ready.user.and_then(|u| u.id));
            for ch in ready.private_channels {
               self.upsert_channel(ch);
            }
         },
         "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
            let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
               return;
            };
            if self.current_user_id.is_none() {
               self.current_user_id = event.current_user_id.clone();
            }
            self.upsert_channel(ch);
         },
         "CHANNEL_DELETE" => {
            let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) else {
               return;
            };
            if let Some(id) = ch.id.as_deref() {
               self.remove_channel(id);
            }
         },
         _ => {},
      }
   }

   fn on_rest_intercept(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      ev: &RestInterceptEvent,
   ) -> Verdict {
      if !self.enabled
         || ev.class != RestInterceptClass::UserProfile
         || !(200..300).contains(&ev.status_code)
      {
         return Verdict::Pass;
      }
      let user = serde_json::from_str::<ProfileResponse>(&ev.body_json)
         .ok()
         .and_then(|profile| profile.user);
      let Some(user) = user else {
         return Verdict::Pass;
      };
      let Some(id) = validate_snowflake(user.id.as_deref()) else {
         return Verdict::Pass;
      };
      // Vencord leaves bots out.
      let groups = if user.bot == Some(true) {
         Vec::new()
      } else {
         self.mutual_group_dms_for_user(id)
      };
      if Self::tell(cx, Some(id), &groups).is_err() {
         cx.log().warn("[mutualGroupDMs] the groups were not taken");
      }
      Verdict::Pass
   }

   fn build_menu_items(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      target: &MenuTarget,
   ) -> Vec<DynamicMenuItem> {
      if !self.enabled || target.kind != MenuKind::User {
         return Vec::new();
      }
      let Some(uid) = validate_snowflake(target.user_id.as_deref()) else {
         return Vec::new();
      };
      let matches = self.mutual_group_dms_for_user(uid);
      matches
         .into_iter()
         .take(MAX_MENU_ITEMS)
         .map(|entry| {
            MenuRow::new(
               format!("{MENU_OPEN_PREFIX}{}", entry.id),
               clamp_utf8(&format!("Open Group DM: {}", entry.name), 120),
            )
            .icon("Group")
            .before_last_group()
            .build()
         })
         .collect()
   }

   fn on_menu_click(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      item_id: &str,
      _target: &MenuTarget,
   ) {
      if !self.enabled {
         return;
      }
      let Some(raw_cid) = item_id.strip_prefix(MENU_OPEN_PREFIX) else {
         return;
      };
      let Some(cid) = validate_snowflake(Some(raw_cid)) else {
         return;
      };
      if !self.channels.contains_key(cid) {
         return;
      }
      let _ = cx.system().navigate(&NavRoute::DmChannel(cid.to_owned()));
   }
}

#[cfg(test)] mod tests;
