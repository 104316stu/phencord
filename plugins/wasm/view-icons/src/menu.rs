//! Context-menu item builders and click handlers for `viewIcons`.

#![forbid(unsafe_code)]

use phencord_sdk::{CxV2, DynamicMenuItem, MenuKind, MenuTarget, StoreQuery};

use crate::cache::AssetCache;
use crate::cdn::{channel_icon_url, guild_banner_url, guild_icon_url, validate_snowflake, ViewIconsSettings};
use crate::{PendingLookup, ViewIcons};

pub(crate) const ITEM_USER_AVATAR: &str = "phencord-vi-user-avatar";
pub(crate) const ITEM_MEMBER_AVATAR: &str = "phencord-vi-member-avatar";
pub(crate) const ITEM_USER_BANNER: &str = "phencord-vi-user-banner";
pub(crate) const ITEM_USER_DECORATION: &str = "phencord-vi-user-decoration";
pub(crate) const ITEM_GUILD_ICON: &str = "phencord-vi-guild-icon";
pub(crate) const ITEM_GUILD_BANNER: &str = "phencord-vi-guild-banner";
pub(crate) const ITEM_CHANNEL_ICON: &str = "phencord-vi-channel-icon";

fn menu_item(id: &str, label: &str) -> DynamicMenuItem {
    DynamicMenuItem {
        item_id: id.to_owned(),
        label: label.to_owned(),
        sublabel: None,
        danger: false,
        disabled: false,
    }
}

pub(crate) fn build_items(cache: &AssetCache, target: &MenuTarget) -> Vec<DynamicMenuItem> {
    let mut items = Vec::new();
    match target.kind {
        MenuKind::User => {
            let Some(uid) = target.user_id.as_deref().and_then(validate_snowflake) else {
                return items;
            };
            let gid = target.guild_id.as_deref().and_then(validate_snowflake);
            items.push(menu_item(ITEM_USER_AVATAR, "View Icon"));
            if gid.is_some_and(|g| cache.member(g, uid).is_some_and(|m| m.avatar.is_some())) {
                items.push(menu_item(ITEM_MEMBER_AVATAR, "View Server Avatar"));
            }
            let has_banner = cache.user(uid).is_some_and(|u| u.banner.is_some())
                || gid.is_some_and(|g| cache.member(g, uid).is_some_and(|m| m.banner.is_some()));
            if has_banner {
                items.push(menu_item(ITEM_USER_BANNER, "View Banner"));
            }
            if cache
                .user(uid)
                .is_some_and(|u| u.avatar_decoration.is_some())
            {
                items.push(menu_item(ITEM_USER_DECORATION, "View Avatar Decoration"));
            }
        }
        MenuKind::Guild => {
            if target
                .guild_id
                .as_deref()
                .and_then(validate_snowflake)
                .is_some()
            {
                items.push(menu_item(ITEM_GUILD_ICON, "View Icon"));
                items.push(menu_item(ITEM_GUILD_BANNER, "View Banner"));
            }
        }
        MenuKind::Channel => {
            if let Some(cid) = target.channel_id.as_deref().and_then(validate_snowflake) {
                if cache.channel(cid).is_some_and(|c| c.icon.is_some()) {
                    items.push(menu_item(ITEM_CHANNEL_ICON, "View Icon"));
                }
            }
        }
        _ => {}
    }
    items
}

pub(crate) fn handle_click(
    plugin: &mut ViewIcons,
    cx: &mut CxV2<'_, ViewIconsSettings>,
    item_id: &str,
    target: &MenuTarget,
) {
    let settings = cx.settings().clone();
    match item_id {
        ITEM_USER_AVATAR => {
            let Some(uid) = target.user_id.as_deref().and_then(validate_snowflake) else {
                return;
            };
            if let Some(url) = plugin.resolved_user_avatar(uid, &settings) {
                ViewIcons::view_url(cx, Some(url), "Icon");
            } else {
                let owned = uid.to_owned();
                plugin.enqueue_store_read(
                    cx,
                    StoreQuery::User(owned.clone()),
                    PendingLookup::UserAvatar { user_id: owned },
                );
            }
        }
        ITEM_MEMBER_AVATAR => {
            let (Some(gid), Some(uid)) = (
                target.guild_id.as_deref().and_then(validate_snowflake),
                target.user_id.as_deref().and_then(validate_snowflake),
            ) else {
                return;
            };
            ViewIcons::view_url(
                cx,
                plugin.resolved_member_avatar(Some(gid), uid, &settings),
                "Server Avatar",
            );
        }
        ITEM_USER_BANNER => {
            let Some(uid) = target.user_id.as_deref().and_then(validate_snowflake) else {
                return;
            };
            let gid = target.guild_id.as_deref().and_then(validate_snowflake);
            if let Some(url) = plugin.resolved_user_banner(gid, uid, &settings) {
                ViewIcons::view_url(cx, Some(url), "Banner");
            } else {
                let owned = uid.to_owned();
                plugin.enqueue_store_read(
                    cx,
                    StoreQuery::User(owned.clone()),
                    PendingLookup::UserBanner {
                        user_id: owned,
                        guild_id: gid.map(str::to_owned),
                    },
                );
            }
        }
        ITEM_USER_DECORATION => {
            let Some(uid) = target.user_id.as_deref().and_then(validate_snowflake) else {
                return;
            };
            if let Some(url) = plugin.resolved_decoration(uid, &settings) {
                ViewIcons::view_url(cx, Some(url), "Avatar Decoration");
            } else {
                let owned = uid.to_owned();
                plugin.enqueue_store_read(
                    cx,
                    StoreQuery::User(owned.clone()),
                    PendingLookup::UserDecoration { user_id: owned },
                );
            }
        }
        ITEM_GUILD_ICON => {
            let Some(gid) = target.guild_id.as_deref().and_then(validate_snowflake) else {
                return;
            };
            if let Some(hash) = plugin.cache.guild(gid).and_then(|g| g.icon.as_deref()) {
                ViewIcons::view_url(cx, guild_icon_url(gid, hash, &settings), "Server Icon");
            } else {
                let owned = gid.to_owned();
                plugin.enqueue_store_read(
                    cx,
                    StoreQuery::Guild(owned.clone()),
                    PendingLookup::GuildIcon { guild_id: owned },
                );
            }
        }
        ITEM_GUILD_BANNER => {
            let Some(gid) = target.guild_id.as_deref().and_then(validate_snowflake) else {
                return;
            };
            if let Some(hash) = plugin.cache.guild(gid).and_then(|g| g.banner.as_deref()) {
                ViewIcons::view_url(cx, guild_banner_url(gid, hash, &settings), "Server Banner");
            } else {
                let owned = gid.to_owned();
                plugin.enqueue_store_read(
                    cx,
                    StoreQuery::Guild(owned.clone()),
                    PendingLookup::GuildBanner { guild_id: owned },
                );
            }
        }
        ITEM_CHANNEL_ICON => {
            let Some(cid) = target.channel_id.as_deref().and_then(validate_snowflake) else {
                return;
            };
            if let Some(url) = plugin
                .cache
                .channel(cid)
                .and_then(|c| c.icon.as_deref())
                .and_then(|h| channel_icon_url(cid, h, &settings))
            {
                ViewIcons::view_url(cx, Some(url), "Group Icon");
            } else {
                let owned = cid.to_owned();
                plugin.enqueue_store_read(
                    cx,
                    StoreQuery::Channel(owned.clone()),
                    PendingLookup::ChannelIcon { channel_id: owned },
                );
            }
        }
        _ => {}
    }
}
