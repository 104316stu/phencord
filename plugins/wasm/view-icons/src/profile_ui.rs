//! The buttons `viewIcons` puts into an open profile.

#![forbid(unsafe_code)]

use phencord_sdk::{
   UiBoxSpec,
   UiElement,
   UiIconButtonSpec,
   UiLeafElement,
   UiOp,
   profile::Profile,
};

use crate::cache::AssetCache;

pub(crate) const ACTION_AVATAR: &str = "view-icons-avatar";
pub(crate) const ACTION_BANNER: &str = "view-icons-banner";
pub(crate) const ACTION_DECORATION: &str = "view-icons-decoration";

fn icon_btn(
   action_id: &str,
   icon_name: &str,
   tooltip: &str,
   user_id: &str,
   guild_id: Option<&str>,
) -> UiLeafElement {
   UiLeafElement::IconButton(UiIconButtonSpec {
      action_id:    action_id.to_owned(),
      icon_name:    icon_name.to_owned(),
      tooltip:      Some(tooltip.to_owned()),
      target_id:    Some(user_id.to_owned()),
      payload_json: guild_id.map(str::to_owned),
      color:        None,
      active:       false,
   })
}

pub(crate) fn build_profile_ui_ops(cache: &AssetCache, profile: &Profile) -> Vec<UiOp> {
   let user_id = profile.user_id.as_str();
   let gid = cache.profile_guild(user_id);
   let has_avatar = cache.user(user_id).is_some_and(|u| u.avatar.is_some())
      || gid.is_some_and(|g| cache.member(g, user_id).is_some_and(|m| m.avatar.is_some()));
   let has_banner = cache.user(user_id).is_some_and(|u| u.banner.is_some())
      || gid.is_some_and(|g| cache.member(g, user_id).is_some_and(|m| m.banner.is_some()));
   let has_dec = cache
      .user(user_id)
      .is_some_and(|u| u.avatar_decoration.is_some());

   let mut btns = Vec::new();
   if has_avatar {
      btns.push(icon_btn(
         ACTION_AVATAR,
         "Image",
         "View Avatar",
         user_id,
         gid,
      ));
   }
   if has_banner {
      btns.push(icon_btn(ACTION_BANNER, "Eye", "View Banner", user_id, gid));
   }
   if has_dec {
      btns.push(icon_btn(
         ACTION_DECORATION,
         "UserCircle",
         "View Avatar Decoration",
         user_id,
         gid,
      ));
   }
   if btns.is_empty() {
      Vec::new()
   } else {
      vec![UiOp::PushElement(UiElement::Row(UiBoxSpec {
         gap_px:     Some(4.0),
         padding_px: profile.beside_dm.then_some(12.0),
         children:   btns,
      }))]
   }
}
