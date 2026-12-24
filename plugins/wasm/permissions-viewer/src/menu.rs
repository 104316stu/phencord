//! Context-menu item builders and click handlers for `permissionsViewer`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   CxV2,
   DynamicMenuItem,
   MenuKind,
   MenuRow,
   MenuTarget,
   StoreQuery,
   ToastKind,
};

use crate::{
   MAX_PENDING_CHANNELS,
   PendingQuery,
   PermissionsViewer,
   PermissionsViewerSettings,
   window::Subject,
};

/// The id of the entry in Vencord.
pub(crate) const ITEM_VIEW_PERMS: &str = "perm-viewer-permissions";
pub(crate) const ITEM_COPY_USER_PERMS: &str = "phencord-pv-copy-user-perms";
pub(crate) const ITEM_COPY_CHANNEL_PERMS: &str = "phencord-pv-copy-channel-perms";

pub(crate) fn validate_snowflake(raw: Option<&str>) -> Option<&str> {
   let s = raw?.trim();
   ((17..=22).contains(&s.len())
      && s.bytes().all(|b| b.is_ascii_digit())
      && s.parse::<u64>().is_ok_and(|n| n > 0))
   .then_some(s)
}

pub(crate) fn opt_snowflake_valid(raw: Option<&str>) -> bool {
   raw.is_none() || validate_snowflake(raw).is_some()
}

impl PermissionsViewer {
   /// What the entry in this menu opens the window about, if there is
   /// anything to show.
   pub(crate) fn subject(&self, target: &MenuTarget) -> Option<Subject> {
      if !opt_snowflake_valid(target.guild_id.as_deref()) {
         return None;
      }
      let guild = validate_snowflake(target.guild_id.as_deref()).map(str::to_owned);
      match target.kind {
         MenuKind::User => {
            let user = validate_snowflake(target.user_id.as_deref())?;
            Some(Subject::Member {
               guild: self.resolve_user_guild_id(target, user)?,
               user:  user.to_owned(),
            })
         },
         MenuKind::Channel => {
            let channel = validate_snowflake(target.channel_id.as_deref())?;
            Some(Subject::Channel {
               guild:   guild.or_else(|| self.store.channel_guild_id(channel).map(str::to_owned)),
               channel: channel.to_owned(),
            })
         },
         MenuKind::Guild => {
            Some(Subject::Guild {
               guild: guild?,
               role:  None,
            })
         },
         MenuKind::Role => {
            let role = validate_snowflake(target.role_id.as_deref())?;
            let owner = || self.store.find_guild_for_role(role).map(str::to_owned);
            Some(Subject::Guild {
               guild: guild.or_else(owner)?,
               role:  Some(role.to_owned()),
            })
         },
         _ => None,
      }
   }

   /// `View Permissions` where Vencord has it.
   pub(crate) fn build_items(&self, target: &MenuTarget) -> Vec<DynamicMenuItem> {
      if self.subject(target).is_none() {
         return Vec::new();
      }
      let row = MenuRow::new(ITEM_VIEW_PERMS, "View Permissions").icon("Shield");
      let row = match target.kind {
         MenuKind::User => row.group_end(&["roles", "=Roles", "=Role", "=No Roles"]),
         MenuKind::Channel => {
            row.group_end(&[
               "mute-channel",
               "unmute-channel",
               "=Mute Channel",
               "=Unmute Channel",
               "=Mute Category",
               "=Unmute Category",
            ])
         },
         MenuKind::Guild => row.group_end(&["privacy"]),
         _ => row,
      };
      vec![row.build()]
   }

   fn resolve_user_guild_id(&self, target: &MenuTarget, user_id: &str) -> Option<String> {
      if let Some(gid) = validate_snowflake(target.guild_id.as_deref()) {
         return Some(gid.to_owned());
      }
      if let Some(cid) = validate_snowflake(target.channel_id.as_deref()) {
         if let Some(gid) = self.store.channel_guild_id(cid) {
            return Some(gid.to_owned());
         }
      }
      self
         .store
         .find_unique_guild_for_user(user_id)
         .map(str::to_owned)
   }

   pub(crate) fn handle_user_perms(
      &mut self,
      cx: &mut CxV2<'_, PermissionsViewerSettings>,
      target: &MenuTarget,
      copy: bool,
   ) {
      if !opt_snowflake_valid(target.guild_id.as_deref()) {
         return;
      }
      let Some(uid) = validate_snowflake(target.user_id.as_deref()) else {
         return;
      };
      let Some(gid) = self.resolve_user_guild_id(target, uid) else {
         let _ = cx
            .system()
            .show_typed_toast("No cached guild data for permissions", ToastKind::Warning);
         return;
      };
      let cid = validate_snowflake(target.channel_id.as_deref());
      if self.show_user_perms(cx, &gid, uid, cid, copy) {
         return;
      }
      if !self.store.has_guild(&gid) {
         let _ = cx
            .system()
            .show_typed_toast("No cached guild data for permissions", ToastKind::Warning);
         return;
      }
      if self.pending_channels.len() < MAX_PENDING_CHANNELS {
         if let Ok(req_id) = cx
            .rest()
            .store_read(&[StoreQuery::Member(gid.clone(), uid.to_owned())])
         {
            self.pending_channels.insert(req_id, PendingQuery::Member {
               guild_id: gid,
               channel_id: cid.map(str::to_owned),
               copy,
            });
            return;
         }
      }
      let _ = cx
         .system()
         .show_typed_toast("No cached member data for permissions", ToastKind::Warning);
   }

   pub(crate) fn handle_channel_perms(
      &mut self,
      cx: &mut CxV2<'_, PermissionsViewerSettings>,
      target: &MenuTarget,
      copy: bool,
   ) {
      if !opt_snowflake_valid(target.guild_id.as_deref()) {
         return;
      }
      let Some(cid) = validate_snowflake(target.channel_id.as_deref()) else {
         return;
      };
      let gid = validate_snowflake(target.guild_id.as_deref())
         .or_else(|| self.store.channel_guild_id(cid));
      if let Some(gid) = gid {
         if self.show_channel_perms(cx, gid, cid, copy) {
            return;
         }
      }
      if self.pending_channels.len() < MAX_PENDING_CHANNELS {
         if let Ok(req_id) = cx.rest().store_read(&[StoreQuery::Channel(cid.to_owned())]) {
            self.pending_channels.insert(req_id, PendingQuery::Channel {
               guild_id: gid.map(str::to_owned),
               copy,
            });
            return;
         }
      }
      let _ = cx
         .system()
         .show_typed_toast("No cached channel data for permissions", ToastKind::Warning);
   }
}
