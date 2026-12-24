//! Pipeline 1 target capture state (with freshness and latest-builder guards)
//! and locale-independent root-menu classification helpers.

use std::{
   collections::HashSet,
   sync::{
      LazyLock,
      Mutex,
      PoisonError,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
   time::Instant,
};

use super::{
   arrange::RowInfo,
   image_url,
   layout,
   registry::normalize_menu_label,
};
use crate::plugins::api::menus::{
   MenuKind,
   MenuTarget,
};

/// Maximum age (ms) a captured Pipeline 1 builder target stays valid before
/// expiring, preventing stale IDs from leaking into later unhooked menu
/// variants (e.g. DM or server-header menus).
pub(super) const TARGET_FRESHNESS_MS: u64 = 2_000;

static MONO_EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);
static CAPTURE_SEQ: AtomicU64 = AtomicU64::new(0);

static LAST_MSG_SEQ: AtomicU64 = AtomicU64::new(0);
static LAST_MSG_TS_MS: AtomicU64 = AtomicU64::new(0);
static LAST_MSG_ID: AtomicU64 = AtomicU64::new(0);
static LAST_MSG_CHANNEL: AtomicU64 = AtomicU64::new(0);
static LAST_MSG_AUTHOR: AtomicU64 = AtomicU64::new(0);

static LAST_GUILD_SEQ: AtomicU64 = AtomicU64::new(0);
static LAST_GUILD_TS_MS: AtomicU64 = AtomicU64::new(0);
static LAST_GUILD_ID: AtomicU64 = AtomicU64::new(0);

static LAST_CHANNEL_SEQ: AtomicU64 = AtomicU64::new(0);
static LAST_CHANNEL_TS_MS: AtomicU64 = AtomicU64::new(0);
static LAST_CHANNEL_ID: AtomicU64 = AtomicU64::new(0);

static LAST_ROLE_SEQ: AtomicU64 = AtomicU64::new(0);
static LAST_ROLE_TS_MS: AtomicU64 = AtomicU64::new(0);
static LAST_ROLE_ID: AtomicU64 = AtomicU64::new(0);

static LAST_SEARCH_SEQ: AtomicU64 = AtomicU64::new(0);
static LAST_SEARCH_TS_MS: AtomicU64 = AtomicU64::new(0);
static LAST_SEARCH_MSG: AtomicU64 = AtomicU64::new(0);
static LAST_SEARCH_CHANNEL: AtomicU64 = AtomicU64::new(0);
static LAST_SEARCH_GUILD: AtomicU64 = AtomicU64::new(0);
static LAST_SEARCH_AUTHOR: AtomicU64 = AtomicU64::new(0);

/// Short-lived metadata captured from `expr_picker_menu_rva` so Pipeline 2
/// classifies `expression-picker` menus with URL and snowflake ID even when
/// Developer Mode is OFF.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ExprPickerMeta {
   pub(super) ts_ms:      u64,
   pub(super) is_sticker: bool,
   pub(super) fav_state:  u8,
   pub(super) id:         Option<u64>,
   pub(super) url:        Option<String>,
}

static LAST_EXPR_PICKER: Mutex<Option<ExprPickerMeta>> = Mutex::new(None);

const ALLOWED_EXPR_CDN_HOSTS: &[&str] = &["cdn.discordapp.com", "media.discordapp.net"];
const ALLOWED_EMOJI_EXTS: &[&str] = &["png", "gif", "webp", "jpg", "jpeg"];
const ALLOWED_STICKER_EXTS: &[&str] = &["png", "gif", "webp", "json"];

/// Extracts a validated non-zero emoji/sticker snowflake ID from a strict
/// Discord CDN URL (`https://{cdn.discordapp.com,media.discordapp.net}/{emojis,stickers}/<id>.<ext>[?...]`).
pub(super) fn parse_expression_snowflake_from_url(url: &str) -> Option<u64> {
   if url.len() > 2_048
      || url.bytes().any(|b| b <= 0x20 || b >= 0x7F)
      || url.contains('\\')
      || url.contains('#')
   {
      return None;
   }
   let rest = url.strip_prefix("https://")?;
   let (authority, path_and_query) = rest.split_once('/')?;
   if authority.contains('@') || authority.contains(['[', ']']) {
      return None;
   }
   let host = match authority.split_once(':') {
      Some((h, "443")) => h,
      Some(_) => return None,
      None => authority,
   };
   let host_lower = host.to_ascii_lowercase();
   if !ALLOWED_EXPR_CDN_HOSTS.contains(&host_lower.as_str()) {
      return None;
   }
   let path = path_and_query.split('?').next().unwrap_or(path_and_query);
   if path.contains("..") {
      return None;
   }
   let (allowed_exts, file) = if let Some(f) = path.strip_prefix("emojis/") {
      (ALLOWED_EMOJI_EXTS, f)
   } else {
      let f = path.strip_prefix("stickers/")?;
      (ALLOWED_STICKER_EXTS, f)
   };
   if file.contains('/') {
      return None;
   }
   let (id_str, ext) = file.rsplit_once('.')?;
   let ext_lower = ext.to_ascii_lowercase();
   if !allowed_exts.contains(&ext_lower.as_str()) {
      return None;
   }
   if !(17..=20).contains(&id_str.len()) || !id_str.bytes().all(|b| b.is_ascii_digit()) {
      return None;
   }
   let id = id_str.parse::<u64>().ok()?;
   (id != 0).then_some(id)
}

pub(super) fn record_expr_picker_meta(
   is_sticker: bool,
   fav_state: u8,
   id: Option<u64>,
   url: Option<String>,
) {
   let clean_url = url.filter(|u| !u.is_empty() && u.len() <= 2_048);
   let resolved_id = id.filter(|&v| v != 0).or_else(|| {
      clean_url
         .as_deref()
         .and_then(parse_expression_snowflake_from_url)
   });
   let meta = ExprPickerMeta {
      ts_ms: now_ms(),
      is_sticker,
      fav_state,
      id: resolved_id,
      url: clean_url,
   };
   *LAST_EXPR_PICKER
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = Some(meta);
}

pub(super) fn clear_expr_picker_meta() {
   *LAST_EXPR_PICKER
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = None;
}

pub(super) fn fresh_expr_picker_meta() -> Option<ExprPickerMeta> {
   let now = now_ms();
   let guard = LAST_EXPR_PICKER
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   let meta = guard.as_ref()?;
   if meta.ts_ms != 0 && now.saturating_sub(meta.ts_ms) <= TARGET_FRESHNESS_MS {
      Some(meta.clone())
   } else {
      None
   }
}

fn now_ms() -> u64 {
   // Bias past `TARGET_FRESHNESS_MS` so valid timestamps are always non-zero
   // (`0` = never captured) and synthetic expired timestamps (`1`) are always
   // stale even right after startup.
   (MONO_EPOCH.elapsed().as_millis() as u64).saturating_add(TARGET_FRESHNESS_MS + 10)
}

fn is_fresh_latest(seq: u64, ts_ms: u64, now: u64) -> bool {
   let latest = CAPTURE_SEQ.load(Ordering::Acquire);
   seq != 0 && seq == latest && ts_ms != 0 && now.saturating_sub(ts_ms) <= TARGET_FRESHNESS_MS
}

/// Summary extracted from a root Pipeline 1 menu slice
/// (`&[app_api::menu::MenuItem]`).
#[derive(Default)]
pub(super) struct AppMenuSummary {
   pub(super) existing_ids:          HashSet<String>,
   pub(super) existing_labels:       HashSet<String>,
   pub(super) has_msg_action:        bool,
   pub(super) has_chat_image_action: bool,
   pub(super) has_guild_action:      bool,
   pub(super) has_named_item_ids:    bool,
   /// Every row in Discord's order.
   pub(super) rows:                  Vec<RowInfo>,
   /// The address of the clicked image.
   pub(super) image_url:             Option<String>,
}

/// The rows with an id in the menus of channels and threads. `Mark Unread` is
/// there for every channel without new messages.
const CHANNEL_ROW_IDS: &[&str] = &[
   "mark-channel-unread",
   "mute-thread",
   "report-call",
   "thread-notification-settings",
];

impl AppMenuSummary {
   fn is_of_channel(&self) -> bool {
      !self.has_named_item_ids
         || (!self.existing_ids.is_empty()
            && self
               .existing_ids
               .iter()
               .all(|id| CHANNEL_ROW_IDS.contains(&id.as_str())))
   }
}

/// Classifies a root Pipeline 1 menu using stable non-localized item IDs first
/// (`Message`, `ChatImage`, `Guild`) and fresh latest-builder captures for
/// auto-ID menus (`Role`, `SearchResult`, `Channel`) so classification works
/// across all Discord UI locales and refuses stale targets from earlier menus.
pub(super) fn classify_app_menu(summary: &AppMenuSummary, item_count: usize) -> Vec<MenuTarget> {
   let now = now_ms();

   if summary.has_msg_action {
      let fresh = is_fresh_latest(
         LAST_MSG_SEQ.load(Ordering::Acquire),
         LAST_MSG_TS_MS.load(Ordering::Acquire),
         now,
      );
      let (mid, ch, author) = if fresh {
         (
            LAST_MSG_ID.load(Ordering::Acquire),
            LAST_MSG_CHANNEL.load(Ordering::Acquire),
            LAST_MSG_AUTHOR.load(Ordering::Acquire),
         )
      } else {
         (0, 0, 0)
      };
      let make = |kind: MenuKind| {
         MenuTarget {
            kind,
            message_id: (mid != 0).then_some(mid),
            channel_id: (ch != 0).then_some(ch),
            guild_id: None,
            user_id: (author != 0).then_some(author),
            role_id: None,
            url: None,
            menu_id: None,
         }
      };
      let mut out = vec![make(MenuKind::Message)];
      if summary.has_chat_image_action {
         let mut image = make(MenuKind::ChatImage);
         image.url.clone_from(&summary.image_url);
         out.push(image);
      }
      return out;
   }

   if summary.has_guild_action {
      let fresh = is_fresh_latest(
         LAST_GUILD_SEQ.load(Ordering::Acquire),
         LAST_GUILD_TS_MS.load(Ordering::Acquire),
         now,
      );
      let gid = if fresh {
         LAST_GUILD_ID.load(Ordering::Acquire)
      } else {
         0
      };
      let mut t = MenuTarget::new(MenuKind::Guild);
      t.guild_id = (gid != 0).then_some(gid);
      return vec![t];
   }

   // Auto-ID menus (`Role`, `SearchResult`, `Channel`) have `id = None` on
   // their native items. Requiring `!has_named_item_ids` + `is_fresh_latest`
   // prevents stale IDs or unrelated named menus from ever matching, while
   // working cleanly in every Discord locale.
   if !summary.has_named_item_ids {
      if item_count <= 8
         && is_fresh_latest(
            LAST_ROLE_SEQ.load(Ordering::Acquire),
            LAST_ROLE_TS_MS.load(Ordering::Acquire),
            now,
         )
      {
         let rid = LAST_ROLE_ID.load(Ordering::Acquire);
         if rid != 0 {
            let mut t = MenuTarget::new(MenuKind::Role);
            t.role_id = Some(rid);
            return vec![t];
         }
      }

      if is_fresh_latest(
         LAST_SEARCH_SEQ.load(Ordering::Acquire),
         LAST_SEARCH_TS_MS.load(Ordering::Acquire),
         now,
      ) {
         let mid = LAST_SEARCH_MSG.load(Ordering::Acquire);
         let ch = LAST_SEARCH_CHANNEL.load(Ordering::Acquire);
         let gid = LAST_SEARCH_GUILD.load(Ordering::Acquire);
         let author = LAST_SEARCH_AUTHOR.load(Ordering::Acquire);
         if mid != 0 || ch != 0 {
            return vec![MenuTarget {
               kind:       MenuKind::SearchResult,
               message_id: (mid != 0).then_some(mid),
               channel_id: (ch != 0).then_some(ch),
               guild_id:   (gid != 0).then_some(gid),
               user_id:    (author != 0).then_some(author),
               role_id:    None,
               url:        None,
               menu_id:    None,
            }];
         }
      }
   }

   if summary.is_of_channel() {
      if is_fresh_latest(
         LAST_CHANNEL_SEQ.load(Ordering::Acquire),
         LAST_CHANNEL_TS_MS.load(Ordering::Acquire),
         now,
      ) {
         let ch = LAST_CHANNEL_ID.load(Ordering::Acquire);
         if ch != 0 {
            let mut t = MenuTarget::new(MenuKind::Channel);
            t.channel_id = Some(ch);
            return vec![t];
         }
      }
   }

   Vec::new()
}

/// Scans a root `&[app_api::menu::MenuItem]` slice to collect existing IDs,
/// normalized labels, and non-localized structural menu classification signals.
///
/// # Safety
/// `items_ptr` must point to `items_len` valid `0x210`-byte
/// `app_api::menu::MenuItem` values.
#[cfg_attr(
   not(any(
      all(target_os = "windows", target_arch = "x86_64"),
      all(target_os = "macos", target_arch = "aarch64")
   )),
   allow(dead_code)
)]
pub(super) unsafe fn inspect_app_items(items_ptr: *const u8, items_len: usize) -> AppMenuSummary {
   let mut sum = AppMenuSummary::default();
   let stride = layout::app_item_stride();
   for i in 0..items_len {
      // SAFETY: caller guarantees `items_ptr` holds `items_len` contiguous
      // `stride`-byte items.
      unsafe {
         let it = items_ptr.add(i * stride);
         let tag = it.cast::<u64>().read();
         let (label_off, id_off) = match tag {
            2 => (0xB0usize, 0xC8usize), // MenuItem::Action (MenuItemMeta @ +0x20)
            0 | 1 | 3 => (0xC0usize, 0xD8usize), // MenuItem::Submenu (MenuItemMeta @ +0x30)
            _ => {
               sum.rows.push(RowInfo {
                  separator: tag == 4,
                  ..RowInfo::default()
               });
               continue;
            },
         };
         let mut row = RowInfo::default();
         if let Some(id) = layout::read_shared_str(it.add(id_off)) {
            if !id.is_empty() {
               sum.has_named_item_ids = true;
               sum.existing_ids.insert(id.to_owned());
               row.id = Some(id.to_owned());
            }
            if tag == 2 {
               if id == image_url::COPY_LINK_ROW {
                  let rc = it.add(0x10).cast::<usize>().read();
                  let vtable = it.add(0x18).cast::<usize>().read();
                  sum.image_url = image_url::owned_by_closure(rc, vtable);
               }
               match id {
                  "reply" | "add-reaction" | "copy-text" | "forward" => {
                     sum.has_msg_action = true;
                  },
                  "copy-image" | "save-image" => sum.has_chat_image_action = true,
                  "mark-guild-read"
                  | "invite-people"
                  | "mute-guild"
                  | "unmute-guild"
                  | "guild-notifications"
                  | "guild-settings"
                  | "leave" => sum.has_guild_action = true,
                  _ => {},
               }
            }
         }
         if let Some(label) = layout::read_shared_str(it.add(label_off)) {
            let norm = normalize_menu_label(label);
            if !norm.is_empty() {
               sum.existing_labels.insert(norm.clone());
               row.label = Some(norm);
            }
         }
         sum.rows.push(row);
      }
   }
   sum
}

pub(super) fn record_msg_target(mid: u64, ch: u64, author: u64) {
   LAST_MSG_ID.store(mid, Ordering::Release);
   LAST_MSG_CHANNEL.store(ch, Ordering::Release);
   LAST_MSG_AUTHOR.store(author, Ordering::Release);
   LAST_MSG_TS_MS.store(now_ms(), Ordering::Release);
   LAST_MSG_SEQ.store(
      CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed) + 1,
      Ordering::Release,
   );
}

pub(super) fn record_guild_target(guild_id: u64) {
   LAST_GUILD_ID.store(guild_id, Ordering::Release);
   LAST_GUILD_TS_MS.store(now_ms(), Ordering::Release);
   LAST_GUILD_SEQ.store(
      CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed) + 1,
      Ordering::Release,
   );
}

pub(super) fn record_channel_target(channel_id: u64) {
   LAST_CHANNEL_ID.store(channel_id, Ordering::Release);
   LAST_CHANNEL_TS_MS.store(now_ms(), Ordering::Release);
   LAST_CHANNEL_SEQ.store(
      CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed) + 1,
      Ordering::Release,
   );
}

pub(super) fn record_role_target(role_id: u64) {
   LAST_ROLE_ID.store(role_id, Ordering::Release);
   LAST_ROLE_TS_MS.store(now_ms(), Ordering::Release);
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
   LAST_SEARCH_TS_MS.store(now_ms(), Ordering::Release);
   LAST_SEARCH_SEQ.store(
      CAPTURE_SEQ.fetch_add(1, Ordering::Relaxed) + 1,
      Ordering::Release,
   );
}

#[cfg(test)]
pub(super) fn expire_guild_target_for_tests() {
   LAST_GUILD_TS_MS.store(1, Ordering::Release);
}

#[cfg(test)]
pub(super) fn expire_expr_picker_for_tests() {
   let mut guard = LAST_EXPR_PICKER
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   if let Some(meta) = guard.as_mut() {
      meta.ts_ms = 1;
   }
}

#[cfg(test)]
pub(super) fn reset_targets_for_tests() {
   CAPTURE_SEQ.store(0, Ordering::Release);
   LAST_MSG_SEQ.store(0, Ordering::Release);
   LAST_MSG_TS_MS.store(0, Ordering::Release);
   LAST_MSG_ID.store(0, Ordering::Release);
   LAST_MSG_CHANNEL.store(0, Ordering::Release);
   LAST_MSG_AUTHOR.store(0, Ordering::Release);
   LAST_GUILD_SEQ.store(0, Ordering::Release);
   LAST_GUILD_TS_MS.store(0, Ordering::Release);
   LAST_GUILD_ID.store(0, Ordering::Release);
   LAST_CHANNEL_SEQ.store(0, Ordering::Release);
   LAST_CHANNEL_TS_MS.store(0, Ordering::Release);
   LAST_CHANNEL_ID.store(0, Ordering::Release);
   LAST_ROLE_SEQ.store(0, Ordering::Release);
   LAST_ROLE_TS_MS.store(0, Ordering::Release);
   LAST_ROLE_ID.store(0, Ordering::Release);
   LAST_SEARCH_SEQ.store(0, Ordering::Release);
   LAST_SEARCH_TS_MS.store(0, Ordering::Release);
   LAST_SEARCH_MSG.store(0, Ordering::Release);
   LAST_SEARCH_CHANNEL.store(0, Ordering::Release);
   LAST_SEARCH_GUILD.store(0, Ordering::Release);
   LAST_SEARCH_AUTHOR.store(0, Ordering::Release);
   *LAST_EXPR_PICKER
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = None;
}
