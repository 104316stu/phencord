//! WASM `@0.2.0` port of `ViewIcons` (`viewIcons`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod cache;
mod cdn;
mod menu;
mod profile_ui;

use std::collections::{
   HashMap,
   VecDeque,
};

use cache::{
   AssetCache,
   ChannelPayload,
   GuildMemberUpdatePayload,
   GuildPayload,
   ReadyPayload,
   StoreChannelJson,
   StoreGuildJson,
   StoreUserJson,
   UserProfileRestPayload,
};
pub use cdn::{
   ViewIconsSettings,
   avatar_decoration_url,
   channel_icon_url,
   guild_banner_url,
   guild_icon_url,
   member_avatar_url,
   member_banner_url,
   normalized_format,
   normalized_size,
   user_avatar_url,
   user_banner_url,
   validate_asset_hash,
   validate_snowflake,
};
use phencord_sdk::{
   Cx,
   CxV2,
   DynamicMenuItem,
   GatewayEvent,
   HostError,
   MenuKind,
   MenuTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestInterceptClass,
   RestInterceptEvent,
   StoreQuery,
   StoreSnapshotEntry,
   ToastKind,
   UiActionEvent,
   UiNodeSnapshot,
   UiOp,
   Verdict,
   profile::OpenProfile,
};
use profile_ui::{
   ACTION_AVATAR,
   ACTION_BANNER,
   ACTION_DECORATION,
   build_profile_ui_ops,
};

const MAX_PENDING_REQUESTS: usize = 8;

#[derive(Clone, Debug)]
pub(crate) enum PendingLookup {
   UserAvatar {
      user_id: String,
   },
   UserBanner {
      user_id:  String,
      guild_id: Option<String>,
   },
   UserDecoration {
      user_id: String,
   },
   GuildIcon {
      guild_id: String,
   },
   GuildBanner {
      guild_id: String,
   },
   ChannelIcon {
      channel_id: String,
   },
   /// What the open profile of somebody has.
   Profile {
      user_id: String,
   },
}

#[phencord_sdk::plugin_v2(
    id = "viewIcons",
    name = "ViewIcons",
    description = "Opens avatars, banners and server icons in your browser from menus and profiles",
    authors = ["aerosstube"],
    tags = ["Media", "Servers", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Notifications, UiSurface],
    needs_v2 = [
        ContextMenus,
        OpenUrl,
        ClipboardWrite,
        DiscordRestIntercept,
        UiTapLayout,
        DiscordStoreRead,
    ],
    gateway_events = [
        "READY",
        "GUILD_CREATE",
        "GUILD_UPDATE",
        "GUILD_MEMBER_UPDATE",
        "CHANNEL_CREATE",
        "CHANNEL_UPDATE",
    ],
    hooks = [GatewayEvent, UiLayout, UiAction, MenuContributor, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ViewIcons {
   enabled:          bool,
   pub(crate) cache: AssetCache,
   profile:          OpenProfile,
   pending:          HashMap<u64, PendingLookup>,
   pending_order:    VecDeque<u64>,
}

impl ViewIcons {
   #[cfg(test)]
   pub(crate) fn cache_counts(&self) -> (usize, usize, usize, usize) {
      self.cache.counts()
   }

   pub fn apply_enable(&mut self, cx: &mut CxV2<'_, ViewIconsSettings>) -> Result<(), PluginError> {
      self.enabled = true;
      cx.ui_tap().register_menu_contributor(&[
         MenuKind::User,
         MenuKind::Guild,
         MenuKind::Channel,
      ])?;
      cx.rest().subscribe_rest_responses(&[
         RestInterceptClass::UserProfile,
         RestInterceptClass::GuildProfile,
      ])?;
      cx.ui_tap().set_ui_targets(&OpenProfile::targets())?;
      Ok(())
   }

   pub fn apply_disable(&mut self, cx: &mut CxV2<'_, ViewIconsSettings>) {
      self.enabled = false;
      self.cache.clear();
      self.profile = OpenProfile::default();
      for req_id in self.pending_order.drain(..) {
         let _ = cx.rest().cancel_request(req_id);
      }
      self.pending.clear();
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui_tap().unregister_menu_contributors();
      let _ = cx.rest().subscribe_rest_responses(&[]);
   }

   pub(crate) fn view_url(cx: &mut CxV2<'_, ViewIconsSettings>, url: Option<String>, label: &str) {
      let Some(clean) = url else {
         let _ = cx
            .system()
            .show_typed_toast(&format!("{label} is unavailable"), ToastKind::Failure);
         return;
      };
      if cx.system().open_url(&clean).is_ok() {
         let _ = cx
            .system()
            .show_typed_toast(&format!("Opened {label}"), ToastKind::Success);
         return;
      }
      Self::copy_url(cx, Some(clean), label);
   }

   pub(crate) fn copy_url(cx: &mut CxV2<'_, ViewIconsSettings>, url: Option<String>, label: &str) {
      let Some(clean) = url else {
         let _ = cx
            .system()
            .show_typed_toast(&format!("{label} is unavailable"), ToastKind::Failure);
         return;
      };
      match cx.system().copy_text(&clean) {
         Ok(true) => {
            let _ = cx
               .system()
               .show_typed_toast(&format!("Copied {label} URL"), ToastKind::Success);
         },
         Ok(false) | Err(_) => {
            let _ = cx
               .system()
               .show_typed_toast("Failed to copy URL to clipboard", ToastKind::Failure);
         },
      }
   }

   pub(crate) fn enqueue_store_read(
      &mut self,
      cx: &mut CxV2<'_, ViewIconsSettings>,
      query: StoreQuery,
      lookup: PendingLookup,
   ) {
      match cx.rest().store_read(&[query]) {
         Ok(req_id) => self.await_answer(cx, req_id, lookup),
         Err(_) => {
            let _ = cx
               .system()
               .show_typed_toast("Discord store is unavailable", ToastKind::Failure);
         },
      }
   }

   fn await_answer(
      &mut self,
      cx: &mut CxV2<'_, ViewIconsSettings>,
      req_id: u64,
      lookup: PendingLookup,
   ) {
      while self.pending.len() >= MAX_PENDING_REQUESTS {
         let Some(old) = self.pending_order.pop_front() else {
            break;
         };
         if self.pending.remove(&old).is_some() {
            let _ = cx.rest().cancel_request(old);
         }
      }
      self.pending_order.push_back(req_id);
      self.pending.insert(req_id, lookup);
   }

   /// Discord does not load a profile again that it had open a moment ago. What
   /// it knows about one the plugin has not seen comes from its store.
   fn learn_profile(&mut self, cx: &mut CxV2<'_, ViewIconsSettings>, uid: &str) {
      let is_asked = self.pending.values().any(
         |lookup| matches!(lookup, PendingLookup::Profile { user_id } if user_id.as_str() == uid),
      );
      if is_asked || self.cache.knows_profile(uid) {
         return;
      }
      if let Ok(req_id) = cx.rest().store_read(&[StoreQuery::User(uid.to_owned())]) {
         let user_id = uid.to_owned();
         self.await_answer(cx, req_id, PendingLookup::Profile { user_id });
      }
   }

   pub(crate) fn resolved_user_avatar(
      &self,
      uid: &str,
      settings: &ViewIconsSettings,
   ) -> Option<String> {
      let hash = self.cache.user(uid)?.avatar.as_deref()?;
      user_avatar_url(uid, hash, settings)
   }

   pub(crate) fn resolved_member_avatar(
      &self,
      gid: Option<&str>,
      uid: &str,
      settings: &ViewIconsSettings,
   ) -> Option<String> {
      let hash = self.cache.member(gid?, uid)?.avatar.as_deref()?;
      member_avatar_url(gid?, uid, hash, settings)
   }

   pub(crate) fn resolved_user_banner(
      &self,
      gid: Option<&str>,
      uid: &str,
      settings: &ViewIconsSettings,
   ) -> Option<String> {
      if let Some(g) = gid {
         if let Some(hash) = self.cache.member(g, uid).and_then(|m| m.banner.as_deref()) {
            return member_banner_url(g, uid, hash, settings);
         }
      }
      let hash = self.cache.user(uid)?.banner.as_deref()?;
      user_banner_url(uid, hash, settings)
   }

   pub(crate) fn resolved_decoration(
      &self,
      uid: &str,
      settings: &ViewIconsSettings,
   ) -> Option<String> {
      let asset = self.cache.user(uid)?.avatar_decoration.as_deref()?;
      avatar_decoration_url(asset, settings)
   }
}

impl Plugin for ViewIcons {
   type Settings = ViewIconsSettings;

   fn manifest() -> PluginManifest {
      ViewIcons::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ViewIcons {
   fn manifest_v2() -> PluginManifestV2 {
      ViewIcons::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.apply_enable(cx)
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.apply_disable(cx);
   }

   fn on_gateway_event_v2(&mut self, _cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      match event.name.as_str() {
         "READY" => {
            if let Ok(ready) = serde_json::from_str::<ReadyPayload>(&event.payload_json) {
               if let Some(user) = ready.user.as_ref() {
                  self.cache.record_user_payload(user, None);
               }
               for g in &ready.guilds {
                  self.cache.record_guild_payload(g);
               }
               for ch in &ready.private_channels {
                  self.cache.record_channel_payload(ch);
               }
               for u in &ready.users {
                  self.cache.record_user_payload(u, None);
               }
            }
         },
         "GUILD_CREATE" | "GUILD_UPDATE" => {
            if let Ok(g) = serde_json::from_str::<GuildPayload>(&event.payload_json) {
               self.cache.record_guild_payload(&g);
            }
         },
         "GUILD_MEMBER_UPDATE" => {
            if let Ok(m) = serde_json::from_str::<GuildMemberUpdatePayload>(&event.payload_json) {
               if let Some(u) = m.user.as_ref() {
                  self.cache.record_user_payload(u, None);
                  if let (Some(gid), Some(uid)) = (m.guild_id.as_deref(), u.id.as_deref()) {
                     self
                        .cache
                        .merge_member(gid, uid, m.avatar.as_deref(), m.banner.as_deref());
                  }
               }
            }
         },
         "CHANNEL_CREATE" | "CHANNEL_UPDATE" => {
            if let Ok(ch) = serde_json::from_str::<ChannelPayload>(&event.payload_json) {
               self.cache.record_channel_payload(&ch);
            }
         },
         _ => {},
      }
   }

   fn on_rest_intercept(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      ev: &RestInterceptEvent,
   ) -> Verdict {
      if !self.enabled || !(200..=299).contains(&ev.status_code) {
         return Verdict::Pass;
      }
      match ev.class {
         RestInterceptClass::UserProfile => {
            if let Ok(profile) = serde_json::from_str::<UserProfileRestPayload>(&ev.body_json) {
               self
                  .cache
                  .record_user_profile_rest(ev.guild_id.as_deref(), &profile);
            }
         },
         RestInterceptClass::GuildProfile => {
            if let Ok(guild) = serde_json::from_str::<GuildPayload>(&ev.body_json) {
               self.cache.record_guild_payload(&guild);
            }
         },
         _ => {},
      }
      Verdict::Pass
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      if let Some(changed) = self.profile.name(node) {
         if changed {
            let _ = cx.ui().request_refresh();
         }
         return Vec::new();
      }
      let Some(profile) = self.profile.body(node) else {
         return Vec::new();
      };
      self.learn_profile(cx, &profile.user_id);
      build_profile_ui_ops(&self.cache, &profile)
   }

   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if !self.enabled {
         return;
      }
      let Some(uid) = action.target_id.as_deref().and_then(validate_snowflake) else {
         return;
      };
      let gid = action.payload_json.as_deref().and_then(validate_snowflake);
      let settings = cx.settings().clone();
      match action.action_id.as_str() {
         ACTION_AVATAR => {
            let url = self
               .resolved_member_avatar(gid, uid, &settings)
               .or_else(|| self.resolved_user_avatar(uid, &settings));
            Self::view_url(cx, url, "Avatar");
         },
         ACTION_BANNER => {
            let url = self.resolved_user_banner(gid, uid, &settings);
            Self::view_url(cx, url, "Banner");
         },
         ACTION_DECORATION => {
            let url = self.resolved_decoration(uid, &settings);
            Self::view_url(cx, url, "Avatar Decoration");
         },
         _ => {},
      }
   }

   fn build_menu_items(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      target: &MenuTarget,
   ) -> Vec<DynamicMenuItem> {
      if !self.enabled {
         return Vec::new();
      }
      menu::build_items(&self.cache, target)
   }

   fn on_menu_click(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      item_id: &str,
      target: &MenuTarget,
   ) {
      if !self.enabled {
         return;
      }
      menu::handle_click(self, cx, item_id, target);
   }

   fn on_store_response(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      req_id: u64,
      res: Result<&[StoreSnapshotEntry], HostError>,
   ) {
      let Some(lookup) = self.pending.remove(&req_id) else {
         return;
      };
      self.pending_order.retain(|&id| id != req_id);
      if !self.enabled {
         return;
      }
      let settings = cx.settings().clone();
      let raw = res
         .ok()
         .and_then(|entries| entries.first())
         .filter(|e| e.found)
         .and_then(|e| e.snapshot_json.as_deref());
      match lookup {
         PendingLookup::Profile { user_id } => {
            let user = raw.and_then(|s| serde_json::from_str::<StoreUserJson>(s).ok());
            if let Some(u) = user {
               self.cache.merge_user(
                  &user_id,
                  u.avatar.as_deref(),
                  u.banner.as_deref(),
                  u.avatar_decoration_asset.as_deref(),
               );
               let _ = cx.ui().request_refresh();
            }
            if !self.cache.knows_profile(&user_id) {
               self.cache.know_profile(&user_id, None);
            }
         },
         PendingLookup::UserAvatar { user_id } => {
            let url = raw
               .and_then(|s| serde_json::from_str::<StoreUserJson>(s).ok())
               .and_then(|u| {
                  let id = u.id.as_deref().unwrap_or(&user_id);
                  self.cache.merge_user(
                     id,
                     u.avatar.as_deref(),
                     u.banner.as_deref(),
                     u.avatar_decoration_asset.as_deref(),
                  );
                  user_avatar_url(&user_id, u.avatar.as_deref()?, &settings)
               });
            Self::view_url(cx, url, "Icon");
         },
         PendingLookup::UserBanner { user_id, guild_id } => {
            let url = raw
               .and_then(|s| serde_json::from_str::<StoreUserJson>(s).ok())
               .and_then(|u| {
                  let id = u.id.as_deref().unwrap_or(&user_id);
                  self.cache.merge_user(
                     id,
                     u.avatar.as_deref(),
                     u.banner.as_deref(),
                     u.avatar_decoration_asset.as_deref(),
                  );
                  self.resolved_user_banner(guild_id.as_deref(), &user_id, &settings)
               });
            Self::view_url(cx, url, "Banner");
         },
         PendingLookup::UserDecoration { user_id } => {
            let url = raw
               .and_then(|s| serde_json::from_str::<StoreUserJson>(s).ok())
               .and_then(|u| {
                  let id = u.id.as_deref().unwrap_or(&user_id);
                  self.cache.merge_user(
                     id,
                     u.avatar.as_deref(),
                     u.banner.as_deref(),
                     u.avatar_decoration_asset.as_deref(),
                  );
                  self.resolved_decoration(&user_id, &settings)
               });
            Self::view_url(cx, url, "Avatar Decoration");
         },
         PendingLookup::GuildIcon { guild_id } => {
            let url = raw
               .and_then(|s| serde_json::from_str::<StoreGuildJson>(s).ok())
               .and_then(|g| {
                  let id = g.id.as_deref().unwrap_or(&guild_id);
                  self
                     .cache
                     .merge_guild(id, g.icon.as_deref(), g.banner.as_deref());
                  guild_icon_url(&guild_id, g.icon.as_deref()?, &settings)
               });
            Self::view_url(cx, url, "Server Icon");
         },
         PendingLookup::GuildBanner { guild_id } => {
            let url = raw
               .and_then(|s| serde_json::from_str::<StoreGuildJson>(s).ok())
               .and_then(|g| {
                  let id = g.id.as_deref().unwrap_or(&guild_id);
                  self
                     .cache
                     .merge_guild(id, g.icon.as_deref(), g.banner.as_deref());
                  guild_banner_url(&guild_id, g.banner.as_deref()?, &settings)
               });
            Self::view_url(cx, url, "Server Banner");
         },
         PendingLookup::ChannelIcon { channel_id } => {
            let url = raw
               .and_then(|s| serde_json::from_str::<StoreChannelJson>(s).ok())
               .and_then(|ch| {
                  let id = ch.id.as_deref().unwrap_or(&channel_id);
                  self.cache.merge_channel(id, ch.icon.as_deref());
                  channel_icon_url(&channel_id, ch.icon.as_deref()?, &settings)
               });
            Self::view_url(cx, url, "Group Icon");
         },
      }
   }
}

#[cfg(test)] mod tests;
