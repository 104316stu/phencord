//! Context-menu item builders and click handlers for `permissionsViewer`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   CxV2,
   DynamicMenuItem,
   MenuKind,
   MenuTarget,
   StoreQuery,
   ToastKind,
};

use crate::{
   MAX_PENDING_CHANNELS,
   MAX_TOAST_BYTES,
   PendingQuery,
   PermissionsViewer,
   PermissionsViewerSettings,
   RoleSortOrder,
   format_toast_summary,
};

pub(crate) const ITEM_VIEW_USER_PERMS: &str = "phencord-pv-view-user-perms";
pub(crate) const ITEM_COPY_USER_PERMS: &str = "phencord-pv-copy-user-perms";
pub(crate) const ITEM_VIEW_CHANNEL_PERMS: &str = "phencord-pv-view-channel-perms";
pub(crate) const ITEM_COPY_CHANNEL_PERMS: &str = "phencord-pv-copy-channel-perms";
pub(crate) const ITEM_VIEW_ROLES: &str = "phencord-pv-view-roles";
pub(crate) const ITEM_VIEW_ROLE_PERMS: &str = "phencord-pv-view-role-perms";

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

pub(crate) fn build_items(target: &MenuTarget) -> Vec<DynamicMenuItem> {
   if !opt_snowflake_valid(target.guild_id.as_deref()) {
      return Vec::new();
   }
   match target.kind {
      MenuKind::User if validate_snowflake(target.user_id.as_deref()).is_some() => {
         vec![
            DynamicMenuItem {
               item_id:  ITEM_VIEW_USER_PERMS.to_owned(),
               label:    "View Permissions".to_owned(),
               sublabel: None,
               danger:   false,
               disabled: false,
            },
            DynamicMenuItem {
               item_id:  ITEM_COPY_USER_PERMS.to_owned(),
               label:    "Copy Permissions".to_owned(),
               sublabel: None,
               danger:   false,
               disabled: false,
            },
         ]
      },
      MenuKind::Channel if validate_snowflake(target.channel_id.as_deref()).is_some() => {
         vec![
            DynamicMenuItem {
               item_id:  ITEM_VIEW_CHANNEL_PERMS.to_owned(),
               label:    "View Permissions".to_owned(),
               sublabel: None,
               danger:   false,
               disabled: false,
            },
            DynamicMenuItem {
               item_id:  ITEM_COPY_CHANNEL_PERMS.to_owned(),
               label:    "Copy Permissions".to_owned(),
               sublabel: None,
               danger:   false,
               disabled: false,
            },
         ]
      },
      MenuKind::Guild if validate_snowflake(target.guild_id.as_deref()).is_some() => {
         vec![DynamicMenuItem {
            item_id:  ITEM_VIEW_ROLES.to_owned(),
            label:    "View Roles".to_owned(),
            sublabel: None,
            danger:   false,
            disabled: false,
         }]
      },
      MenuKind::Role if validate_snowflake(target.role_id.as_deref()).is_some() => {
         vec![DynamicMenuItem {
            item_id:  ITEM_VIEW_ROLE_PERMS.to_owned(),
            label:    "View Permissions".to_owned(),
            sublabel: None,
            danger:   false,
            disabled: false,
         }]
      },
      _ => Vec::new(),
   }
}

impl PermissionsViewer {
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

   pub(crate) fn handle_view_roles(
      &self,
      cx: &mut CxV2<'_, PermissionsViewerSettings>,
      target: &MenuTarget,
   ) {
      let Some(gid) = validate_snowflake(target.guild_id.as_deref()) else {
         return;
      };
      let order = RoleSortOrder::from_setting(&cx.settings().permissions_sort_order);
      let roles = self.store.sorted_roles(gid, order);
      if roles.is_empty() {
         let _ = cx
            .system()
            .show_typed_toast("No cached roles for this server", ToastKind::Warning);
         return;
      }
      let gname = self.store.guild_name(gid).unwrap_or(gid);
      let names: Vec<&str> = roles.iter().take(10).map(|r| r.name.as_str()).collect();
      let extra = roles.len().saturating_sub(names.len());
      let summary = if extra > 0 {
         format!(
            "{gname} roles ({}): {}, +{extra} more",
            roles.len(),
            names.join(", ")
         )
      } else {
         format!("{gname} roles ({}): {}", roles.len(), names.join(", "))
      };
      self.notify_and_panel(cx, &format!("{gname} Roles"), &summary, None);
   }

   pub(crate) fn handle_view_role_perms(
      &self,
      cx: &mut CxV2<'_, PermissionsViewerSettings>,
      target: &MenuTarget,
   ) {
      if !opt_snowflake_valid(target.guild_id.as_deref()) {
         return;
      }
      let Some(rid) = validate_snowflake(target.role_id.as_deref()) else {
         return;
      };
      let Some(gid) = validate_snowflake(target.guild_id.as_deref())
         .or_else(|| self.store.find_guild_for_role(rid))
      else {
         let _ = cx
            .system()
            .show_typed_toast("No cached data for this role", ToastKind::Warning);
         return;
      };
      let Some(role) = self.store.role_info(gid, rid) else {
         let _ = cx
            .system()
            .show_typed_toast("No cached data for this role", ToastKind::Warning);
         return;
      };
      let header = format!("Role @{}", role.name);
      let toast = format_toast_summary(&header, role.permissions, MAX_TOAST_BYTES);
      self.notify_and_panel(cx, &header, &toast, None);
   }
}
