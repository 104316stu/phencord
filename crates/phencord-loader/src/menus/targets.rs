//! Pipeline 1 target capture state and root-menu classification helpers.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::plugins::api::menus::{MenuKind, MenuTarget};

use super::layout::{self, APP_ITEM_SIZE};

static CAPTURE_SEQ: AtomicU64 = AtomicU64::new(0);

static LAST_MSG_SEQ: AtomicU64 = AtomicU64::new(0);
static LAST_MSG_ID: AtomicU64 = AtomicU64::new(0);
static LAST_MSG_CHANNEL: AtomicU64 = AtomicU64::new(0);
static LAST_MSG_AUTHOR: AtomicU64 = AtomicU64::new(0);

static LAST_GUILD_SEQ: AtomicU64 = AtomicU64::new(0);
static LAST_GUILD_ID: AtomicU64 = AtomicU64::new(0);

static LAST_CHANNEL_SEQ: AtomicU64 = AtomicU64::new(0);
static LAST_CHANNEL_ID: AtomicU64 = AtomicU64::new(0);

static LAST_ROLE_SEQ: AtomicU64 = AtomicU64::new(0);
static LAST_ROLE_ID: AtomicU64 = AtomicU64::new(0);

static LAST_SEARCH_SEQ: AtomicU64 = AtomicU64::new(0);
static LAST_SEARCH_MSG: AtomicU64 = AtomicU64::new(0);
static LAST_SEARCH_CHANNEL: AtomicU64 = AtomicU64::new(0);
static LAST_SEARCH_GUILD: AtomicU64 = AtomicU64::new(0);
static LAST_SEARCH_AUTHOR: AtomicU64 = AtomicU64::new(0);

/// Summary extracted from a root Pipeline 1 menu slice (`&[app_api::menu::MenuItem]`).
#[derive(Default)]
pub(super) struct AppMenuSummary {
    pub(super) existing_ids: HashSet<String>,
    pub(super) has_msg_action: bool,
    pub(super) has_chat_image_action: bool,
    pub(super) has_guild_action: bool,
    pub(super) has_role_copy_label: bool,
    pub(super) has_search_labels: bool,
    pub(super) has_channel_labels: bool,
}

/// Classifies a root Pipeline 1 menu from its existing items and recent builder captures, returning
/// one or two matching `MenuTarget`s (a chat-image menu matches both `Message` and `ChatImage`).
pub(super) fn classify_app_menu(summary: &AppMenuSummary, item_count: usize) -> Vec<MenuTarget> {
    if summary.has_msg_action {
        let mid = LAST_MSG_ID.load(Ordering::Acquire);
        let ch = LAST_MSG_CHANNEL.load(Ordering::Acquire);
        let author = LAST_MSG_AUTHOR.load(Ordering::Acquire);
        let make = |kind: MenuKind| MenuTarget {
            kind,
            message_id: (mid != 0).then_some(mid),
            channel_id: (ch != 0).then_some(ch),
            guild_id: None,
            user_id: (author != 0).then_some(author),
            role_id: None,
            url: None,
            menu_id: None,
        };
        let mut out = vec![make(MenuKind::Message)];
        if summary.has_chat_image_action {
            out.push(make(MenuKind::ChatImage));
        }
        return out;
    }

    if summary.has_guild_action {
        let gid = LAST_GUILD_ID.load(Ordering::Acquire);
        let mut t = MenuTarget::new(MenuKind::Guild);
        t.guild_id = (gid != 0).then_some(gid);
        return vec![t];
    }

    if summary.has_role_copy_label && item_count <= 8 {
        let rid = LAST_ROLE_ID.load(Ordering::Acquire);
        let mut t = MenuTarget::new(MenuKind::Role);
        t.role_id = (rid != 0).then_some(rid);
        return vec![t];
    }

    let search_seq = LAST_SEARCH_SEQ.load(Ordering::Acquire);
    let chan_seq = LAST_CHANNEL_SEQ.load(Ordering::Acquire);
    if summary.has_search_labels && search_seq > 0 && search_seq >= chan_seq {
        let mid = LAST_SEARCH_MSG.load(Ordering::Acquire);
        let ch = LAST_SEARCH_CHANNEL.load(Ordering::Acquire);
        let gid = LAST_SEARCH_GUILD.load(Ordering::Acquire);
        let author = LAST_SEARCH_AUTHOR.load(Ordering::Acquire);
        return vec![MenuTarget {
            kind: MenuKind::SearchResult,
            message_id: (mid != 0).then_some(mid),
            channel_id: (ch != 0).then_some(ch),
            guild_id: (gid != 0).then_some(gid),
            user_id: (author != 0).then_some(author),
            role_id: None,
            url: None,
            menu_id: None,
        }];
    }

    if summary.has_channel_labels && chan_seq > 0 {
        let ch = LAST_CHANNEL_ID.load(Ordering::Acquire);
        let mut t = MenuTarget::new(MenuKind::Channel);
        t.channel_id = (ch != 0).then_some(ch);
        return vec![t];
    }

    Vec::new()
}

/// Scans a root `&[app_api::menu::MenuItem]` slice to collect existing IDs and menu signals.
///
/// # Safety
/// `items_ptr` must point to `items_len` valid `0x210`-byte `app_api::menu::MenuItem` values.
#[cfg_attr(
    not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    )),
    allow(dead_code)
)]
pub(super) unsafe fn inspect_app_items(items_ptr: *const u8, items_len: usize) -> AppMenuSummary {
    let mut sum = AppMenuSummary::default();
    for i in 0..items_len {
        // SAFETY: caller guarantees `items_ptr` holds `items_len` contiguous `0x210`-byte items.
        unsafe {
            let it = items_ptr.add(i * APP_ITEM_SIZE);
            if it.cast::<u64>().read() != 2 {
                continue;
            }
            if let Some(id) = layout::read_shared_str(it.add(0xC8)) {
                if !id.is_empty() {
                    sum.existing_ids.insert(id.to_owned());
                }
                match id {
                    "reply" | "add-reaction" | "copy-text" | "forward" => sum.has_msg_action = true,
                    "copy-image" | "save-image" => sum.has_chat_image_action = true,
                    "mark-guild-read"
                    | "mute-guild"
                    | "unmute-guild"
                    | "guild-notifications"
                    | "guild-settings"
                    | "leave" => sum.has_guild_action = true,
                    _ => {}
                }
            }
            if let Some(label) = layout::read_shared_str(it.add(0xB0)) {
                if label == "Copy Role ID" {
                    sum.has_role_copy_label = true;
                }
                if matches!(
                    label,
                    "Mark Unread" | "Copy Message Link" | "Copy Author ID" | "Copy Message ID"
                ) {
                    sum.has_search_labels = true;
                }
                if matches!(
                    label,
                    "Mark As Read"
                        | "Mute Channel"
                        | "Unmute Channel"
                        | "Edit Channel"
                        | "Invite to Channel"
                        | "Notification Settings"
                        | "Copy Channel ID"
                ) {
                    sum.has_channel_labels = true;
                }
            }
        }
    }
    sum
}

pub(super) fn record_msg_target(mid: u64, ch: u64, author: u64) {
    LAST_MSG_ID.store(mid, Ordering::Release);
    LAST_MSG_CHANNEL.store(ch, Ordering::Release);
    LAST_MSG_AUTHOR.store(author, Ordering::Release);
    LAST_MSG_SEQ.store(
        CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed) + 1,
        Ordering::Release,
    );
}

#[cfg_attr(
    not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    )),
    allow(dead_code)
)]
pub(super) fn record_guild_target(guild_id: u64) {
    LAST_GUILD_ID.store(guild_id, Ordering::Release);
    LAST_GUILD_SEQ.store(
        CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed) + 1,
        Ordering::Release,
    );
}

#[cfg_attr(
    not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    )),
    allow(dead_code)
)]
pub(super) fn record_channel_target(channel_id: u64) {
    LAST_CHANNEL_ID.store(channel_id, Ordering::Release);
    LAST_CHANNEL_SEQ.store(
        CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed) + 1,
        Ordering::Release,
    );
}

pub(super) fn record_role_target(role_id: u64) {
    LAST_ROLE_ID.store(role_id, Ordering::Release);
    LAST_ROLE_SEQ.store(
        CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed) + 1,
        Ordering::Release,
    );
}

pub(super) fn record_search_target(mid: u64, ch: u64, gid: u64, author: u64) {
    LAST_SEARCH_MSG.store(mid, Ordering::Release);
    LAST_SEARCH_CHANNEL.store(ch, Ordering::Release);
    LAST_SEARCH_GUILD.store(gid, Ordering::Release);
    LAST_SEARCH_AUTHOR.store(author, Ordering::Release);
    LAST_SEARCH_SEQ.store(
        CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed) + 1,
        Ordering::Release,
    );
}

#[cfg(test)]
pub(super) fn reset_targets_for_tests() {
    LAST_MSG_SEQ.store(0, Ordering::Release);
    LAST_MSG_ID.store(0, Ordering::Release);
    LAST_MSG_CHANNEL.store(0, Ordering::Release);
    LAST_MSG_AUTHOR.store(0, Ordering::Release);
    LAST_GUILD_SEQ.store(0, Ordering::Release);
    LAST_GUILD_ID.store(0, Ordering::Release);
    LAST_CHANNEL_SEQ.store(0, Ordering::Release);
    LAST_CHANNEL_ID.store(0, Ordering::Release);
    LAST_ROLE_SEQ.store(0, Ordering::Release);
    LAST_ROLE_ID.store(0, Ordering::Release);
    LAST_SEARCH_SEQ.store(0, Ordering::Release);
    LAST_SEARCH_MSG.store(0, Ordering::Release);
    LAST_SEARCH_CHANNEL.store(0, Ordering::Release);
    LAST_SEARCH_GUILD.store(0, Ordering::Release);
    LAST_SEARCH_AUTHOR.store(0, Ordering::Release);
}
