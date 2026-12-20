//! Verified profile-body UI target selector, ID extractors, and button builders
//! for `viewIcons`.

#![forbid(unsafe_code)]

use phencord_sdk::{
   UiAncestorInfo,
   UiBoxSpec,
   UiElement,
   UiIconButtonSpec,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
};

use crate::{
   cache::AssetCache,
   cdn::validate_snowflake,
};

pub(crate) const ACTION_AVATAR: &str = "view-icons-avatar";
pub(crate) const ACTION_BANNER: &str = "view-icons-banner";
pub(crate) const ACTION_DECORATION: &str = "view-icons-decoration";

pub(crate) const PROFILE_BODY_ID: &str = "profile-body";
const MEMBER_ROW_PREFIX: &str = "member-row-";
const MEMBER_ROW_HOST_PREFIX: &str = "member-row-host-";

pub(crate) fn profile_ui_targets() -> Vec<UiTarget> {
   vec![UiTarget::Leaf(UiLeafTarget::IdOrAutomation(
      PROFILE_BODY_ID.to_owned(),
   ))]
}

fn has_ancestor(ancestors: &[UiAncestorInfo], name: &str) -> bool {
   ancestors
      .iter()
      .any(|a| a.id_name.as_deref() == Some(name) || a.automation_id.as_deref() == Some(name))
}

/// Parses a member snowflake from a verified `member-row-<uid>[-<idx>]` anchor,
/// explicitly skipping container `member-row-host-*` IDs.
fn parse_member_row_user_id(raw: &str) -> Option<String> {
   if raw.starts_with(MEMBER_ROW_HOST_PREFIX) {
      return None;
   }
   let rest = raw.strip_prefix(MEMBER_ROW_PREFIX)?;
   let head = rest.split(['-', '.']).next()?;
   validate_snowflake(head).map(str::to_owned)
}

fn extract_profile_ids(
   cache: &AssetCache,
   ancestors: &[UiAncestorInfo],
) -> Option<(Option<String>, String)> {
   for anc in ancestors {
      for candidate in [anc.id_name.as_deref(), anc.automation_id.as_deref()]
         .into_iter()
         .flatten()
      {
         if let Some(uid) = parse_member_row_user_id(candidate) {
            let gid = cache
               .last_profile()
               .filter(|(_, last_uid)| *last_uid == uid)
               .and_then(|(last_gid, _)| last_gid.map(str::to_owned));
            return Some((gid, uid));
         }
      }
   }
   cache
      .last_profile()
      .map(|(gid, uid)| (gid.map(str::to_owned), uid.to_owned()))
}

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

pub(crate) fn build_profile_ui_ops(cache: &AssetCache, node: &UiNodeSnapshot) -> Vec<UiOp> {
   if node.matched_target_idx != 0 || has_ancestor(&node.ancestors, PROFILE_BODY_ID) {
      return Vec::new();
   }
   let Some((guild_opt, user_id)) = extract_profile_ids(cache, &node.ancestors) else {
      return Vec::new();
   };
   let gid = guild_opt.as_deref();
   let has_avatar = cache.user(&user_id).is_some_and(|u| u.avatar.is_some())
      || gid.is_some_and(|g| {
         cache
            .member(g, &user_id)
            .is_some_and(|m| m.avatar.is_some())
      });
   let has_banner = cache.user(&user_id).is_some_and(|u| u.banner.is_some())
      || gid.is_some_and(|g| {
         cache
            .member(g, &user_id)
            .is_some_and(|m| m.banner.is_some())
      });
   let has_dec = cache
      .user(&user_id)
      .is_some_and(|u| u.avatar_decoration.is_some());

   let mut btns = Vec::new();
   if has_avatar {
      btns.push(icon_btn(
         ACTION_AVATAR,
         "Image",
         "View Avatar",
         &user_id,
         gid,
      ));
   }
   if has_banner {
      btns.push(icon_btn(ACTION_BANNER, "Eye", "View Banner", &user_id, gid));
   }
   if has_dec {
      btns.push(icon_btn(
         ACTION_DECORATION,
         "UserCircle",
         "View Avatar Decoration",
         &user_id,
         gid,
      ));
   }
   if btns.is_empty() {
      Vec::new()
   } else {
      vec![UiOp::PushElement(UiElement::Row(UiBoxSpec {
         gap_px:     Some(4.0),
         padding_px: None,
         children:   btns,
      }))]
   }
}
