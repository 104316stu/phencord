//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) signature
//! locators for Wave 3 native plugin hooks:
//! - `AlwaysTrust`: `ops-chat` masked-link trust gate (`link_open_checked_rva`)
//!   and `suspicious_download.rs` URL classifier (`suspicious_download_rva`)
//! - `BetterGifPicker`: `GifPicker::fetch_front_page` and
//!   `GifPicker::load_favorites` async task launchers and `Future::poll` entry
//!   points
//!
//! Targets that are inlined, metadata-only, or lack unique line-free anchors
//! on Discord Phoenix `2.0.101686` fail closed to `None` rather than guessing.

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashSet,
};

use serde::{
   Deserialize,
   Serialize,
};

use super::composer_decode::{
   Func,
   future_poll_from_vtable,
   size,
};
use crate::{
   func_decode::{
      StepOp,
      decode_func_at,
      find_callers,
      func_calls,
   },
   image::{
      BinaryImage,
      CodeRef,
   },
   locate::find_str_descriptor_slots,
};

const SUSP_DOWNLOADS: &[u8] = b"/downloads/";
const SUSP_RELEASES: &[u8] = b"/releases/download";
const SUSP_ARCHIVE_REFS: &[u8] = b"archive/refs/";
const SUSP_USER_ATTACHMENTS: &[u8] = b"/user-attachments";

const LINK_QUEST_PREVIEW: &[u8] = b"/quest-preview";
const LINK_RIOT_ACCOUNTS: &[u8] = b"https://account.riotgames.com/#connected-accounts";

const GIF_FRONT_PAGE_CLOSURE: &[u8] =
   b"discord_desktop_expressions::chat::gif_picker::GifPicker::fetch_front_page::{{closure}}";
const GIF_LOAD_FAVORITES_CLOSURE: &[u8] =
   b"discord_desktop_expressions::chat::gif_picker::GifPicker::load_favorites::{{closure}}";

const MIN_SUSPICIOUS_HITS: u32 = 3;
const SUSPICIOUS_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x100..=0x2000;
const LINK_CHECK_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x200..=0x4000;
const GIF_WRAPPER_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x40..=0x300;
const GIF_LAUNCHER_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x40..=0x600;
const GIF_NEW_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x100..=0x8000;

/// Dynamically located RVAs for Wave 3 plugin hook targets.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wave3HookSigs {
   /// `ops-chat` masked-link trust and warning gate
   /// (`check_link(sret, client, url_ptr, url_len, ...)`), invoked by
   /// `chat::links::open_checked`. Powers `AlwaysTrust` (`domain`).
   pub link_open_checked_rva:              Option<u64>,
   /// `libdiscord/crates/markup/src/suspicious_download.rs` URL classifier
   /// (`check_url(sret, url_ptr, url_len) -> Option<...>`). Powers
   /// `AlwaysTrust` (`file`).
   pub suspicious_download_rva:            Option<u64>,
   /// `ChatPaneView::chat_start_edit` (`chat::ChatStartEdit`).
   /// `None` when not uniquely locatable line-free.
   pub chat_start_edit_rva:                Option<u64>,
   /// `ChatPaneView` pending-reply setter.
   /// `None` when not uniquely locatable line-free.
   pub chat_set_reply_rva:                 Option<u64>,
   /// Emoji autocomplete candidate builder.
   /// `None` when not uniquely locatable line-free.
   pub emoji_autocomplete_rva:             Option<u64>,
   /// `GifPicker::fetch_front_page` async task launcher (unique caller of the
   /// `fetch_front_page::{{closure}}` boxing helper). Powers `BetterGifPicker`.
   pub gif_picker_front_page_rva:          Option<u64>,
   /// `GifPicker::fetch_front_page::{{closure}}` `Future::poll` entry point
   /// decoded from the boxing helper's `Future` vtable.
   pub gif_picker_front_page_poll_rva:     Option<u64>,
   /// `GifPicker::load_favorites` async task launcher (unique caller of the
   /// `load_favorites::{{closure}}` boxing helper). Powers `BetterGifPicker`.
   pub gif_picker_load_favorites_rva:      Option<u64>,
   /// `GifPicker::load_favorites::{{closure}}` `Future::poll` entry point
   /// decoded from the boxing helper's `Future` vtable.
   pub gif_picker_load_favorites_poll_rva: Option<u64>,
   /// `GifPicker::new` (`sret`, `0x4f0` B on macOS `arm64` `2.0.101686`),
   /// located as the unique function calling `fetch_front_page` directly and
   /// `load_favorites` (directly or via its 1-hop launcher). Powers
   /// `BetterGifPicker`.
   pub gif_picker_new_rva:                 Option<u64>,
   /// `animate_gifs` runtime setting gate (`AlwaysAnimate`).
   /// `None` when inlined without a standalone gate function.
   pub animate_gifs_rva:                   Option<u64>,
   /// `animate_emojis` runtime setting gate (`AlwaysAnimate`).
   /// `None` when inlined without a standalone gate function.
   pub animate_emojis_rva:                 Option<u64>,
   /// `animate_stickers` runtime setting gate (`AlwaysAnimate`).
   /// `None` when inlined without a standalone gate function.
   pub animate_stickers_rva:               Option<u64>,
   /// Forum default sort order resolver (`OverrideForumDefaults`).
   pub forum_default_sort_rva:             Option<u64>,
   /// Forum default layout resolver (`OverrideForumDefaults`).
   pub forum_default_layout_rva:           Option<u64>,
   /// Forum default tag-setting resolver (`OverrideForumDefaults`).
   pub forum_default_tag_setting_rva:      Option<u64>,
   /// Pending requests badge/count aggregator (`NoPendingCount`).
   /// `None` when inlined without a standalone count function.
   pub pending_count_rva:                  Option<u64>,
   /// Guild-folder media badge mute gate (`MutedServersActivityBadge`).
   pub guild_muted_badge_rva:              Option<u64>,
   /// Guild activity badge builder (`MutedServersActivityBadge`).
   pub guild_activity_badge_rva:           Option<u64>,
   /// Emoji autocomplete sort+truncate helper (`favEmojiFirst` /
   /// `noServerEmojis`).
   pub emoji_sort_truncate_rva:            Option<u64>,
   /// `drop_in_place::<[ScoredEmoji]>` helper (`noServerEmojis`).
   pub emoji_drop_slice_rva:               Option<u64>,
   /// `State::frecency_lookup` helper (`favEmojiFirst`).
   pub emoji_frecency_lookup_rva:          Option<u64>,
   /// `State.frecency_settings` byte offset (`0x7bb0` on `2.0.101686`).
   pub state_frecency_off:                 Option<u32>,
   /// `State.favorite_emojis` byte offset (`0x7c18` on `2.0.101686`).
   pub state_favorite_emojis_off:          Option<u32>,
   /// Chat sticky media PiP gate (`track_exposure = 1`, reads
   /// `chat_media_pip`).
   pub media_pip_gate_1_rva:               Option<u64>,
   /// Chat sticky media PiP gate (`track_exposure = 0`, reads
   /// `chat_media_pip`).
   pub media_pip_gate_2_rva:               Option<u64>,
   /// Chat sticky media PiP settings toggle gate (`track_exposure = 0`).
   pub media_pip_gate_3_rva:               Option<u64>,
   /// Voice message recording gate (checks audio backend + experiment).
   pub voice_msg_recording_gate_rva:       Option<u64>,
   /// Voice message recording direct experiment evaluation.
   pub voice_msg_recording_exp_rva:        Option<u64>,
   /// Inline markdown spoiler revealed predicate (`||text||`).
   pub spoiler_inline_revealed_rva:        Option<u64>,
   /// App-taking attachment/embed/container spoiler revealed predicate.
   pub spoiler_app_revealed_rva:           Option<u64>,
   /// State-taking attachment/embed spoiler revealed predicate.
   pub spoiler_state_revealed_rva:         Option<u64>,
   /// Avatar crop zoom slider props builder (`1.0..=2.0`, `step = 0.025`).
   pub avatar_zoom_slider_rva:             Option<u64>,
   /// Avatar crop zoom state clamp setter (`1.0..=2.0`).
   pub avatar_zoom_set_rva:                Option<u64>,
   /// Avatar status indicator geometry builder (`colorSighted`).
   pub avatar_status_geom_rva:             Option<u64>,
   /// `ProfileThemeSurface::render` (`noProfileThemes` / `fakeProfileThemes`).
   pub profile_theme_render_rva:           Option<u64>,
   /// Syntax highlighting dispatcher (`shikiCodeblocks.desktop`).
   pub syntax_highlight_dispatch_rva:      Option<u64>,
   /// Collapsed blocked/ignored message row builders (`noBlockedMessages`).
   pub blocked_row_builder_rvas:           Vec<u64>,
   /// `Interactivity::tooltip_builder` byte offset (`Option<Box<dyn Fn>>`).
   pub tooltip_builder_off:                Option<usize>,
   /// `Interactivity::hoverable_tooltip` byte offset (`bool`).
   pub hoverable_tooltip_off:              Option<usize>,
   /// Media viewer zoom toolbar builder (`imageZoom`).
   pub media_viewer_zoom_rva:              Option<u64>,
   /// `Viewer.zoom: f32` byte offset inside the media viewer.
   pub media_viewer_zoom_off:              Option<usize>,
   /// Composer `upload-file` action handler (`betterUploadButton`).
   pub upload_file_action_rva:             Option<u64>,
   /// Composer `channel-attach` menu opener (`betterUploadButton`).
   pub channel_attach_open_rva:            Option<u64>,
   /// Pending friend-request list sorter (`sortFriendRequests`).
   pub friend_requests_sort_rva:           Option<u64>,
   /// `ExpandedGuildFolderStore::toggle_expanded_folder` (`betterFolders`).
   pub folder_toggle_rva:                  Option<u64>,
   /// `ExpandedGuildFolderStore::collapse_all_folders` (`betterFolders`).
   pub folder_collapse_all_rva:            Option<u64>,
   /// Member timeout icon `MODERATE_MEMBERS` permission gate
   /// (`showHiddenThings`).
   pub timeout_perm_gate_rva:              Option<u64>,
   /// Mod View shared guild-permission gate (`showHiddenThings`).
   pub mod_view_perm_gate_rva:             Option<u64>,
}

impl Wave3HookSigs {
   pub const TOTAL_FIELDS: usize = 43;
   pub const TOTAL_OFFSET_FIELDS: usize = 5;

   /// Returns every scalar Wave 3/3b RVA field paired with its optional RVA.
   pub fn all_fields(&self) -> [(&'static str, Option<u64>); Self::TOTAL_FIELDS] {
      [
         ("link_open_checked_rva", self.link_open_checked_rva),
         ("suspicious_download_rva", self.suspicious_download_rva),
         ("chat_start_edit_rva", self.chat_start_edit_rva),
         ("chat_set_reply_rva", self.chat_set_reply_rva),
         ("emoji_autocomplete_rva", self.emoji_autocomplete_rva),
         ("gif_picker_front_page_rva", self.gif_picker_front_page_rva),
         (
            "gif_picker_front_page_poll_rva",
            self.gif_picker_front_page_poll_rva,
         ),
         (
            "gif_picker_load_favorites_rva",
            self.gif_picker_load_favorites_rva,
         ),
         (
            "gif_picker_load_favorites_poll_rva",
            self.gif_picker_load_favorites_poll_rva,
         ),
         ("gif_picker_new_rva", self.gif_picker_new_rva),
         ("animate_gifs_rva", self.animate_gifs_rva),
         ("animate_emojis_rva", self.animate_emojis_rva),
         ("animate_stickers_rva", self.animate_stickers_rva),
         ("forum_default_sort_rva", self.forum_default_sort_rva),
         ("forum_default_layout_rva", self.forum_default_layout_rva),
         (
            "forum_default_tag_setting_rva",
            self.forum_default_tag_setting_rva,
         ),
         ("pending_count_rva", self.pending_count_rva),
         ("guild_muted_badge_rva", self.guild_muted_badge_rva),
         ("guild_activity_badge_rva", self.guild_activity_badge_rva),
         ("emoji_sort_truncate_rva", self.emoji_sort_truncate_rva),
         ("emoji_drop_slice_rva", self.emoji_drop_slice_rva),
         ("emoji_frecency_lookup_rva", self.emoji_frecency_lookup_rva),
         ("media_pip_gate_1_rva", self.media_pip_gate_1_rva),
         ("media_pip_gate_2_rva", self.media_pip_gate_2_rva),
         ("media_pip_gate_3_rva", self.media_pip_gate_3_rva),
         (
            "voice_msg_recording_gate_rva",
            self.voice_msg_recording_gate_rva,
         ),
         (
            "voice_msg_recording_exp_rva",
            self.voice_msg_recording_exp_rva,
         ),
         (
            "spoiler_inline_revealed_rva",
            self.spoiler_inline_revealed_rva,
         ),
         ("spoiler_app_revealed_rva", self.spoiler_app_revealed_rva),
         (
            "spoiler_state_revealed_rva",
            self.spoiler_state_revealed_rva,
         ),
         ("avatar_zoom_slider_rva", self.avatar_zoom_slider_rva),
         ("avatar_zoom_set_rva", self.avatar_zoom_set_rva),
         ("avatar_status_geom_rva", self.avatar_status_geom_rva),
         ("profile_theme_render_rva", self.profile_theme_render_rva),
         (
            "syntax_highlight_dispatch_rva",
            self.syntax_highlight_dispatch_rva,
         ),
         ("media_viewer_zoom_rva", self.media_viewer_zoom_rva),
         ("upload_file_action_rva", self.upload_file_action_rva),
         ("channel_attach_open_rva", self.channel_attach_open_rva),
         ("friend_requests_sort_rva", self.friend_requests_sort_rva),
         ("folder_toggle_rva", self.folder_toggle_rva),
         ("folder_collapse_all_rva", self.folder_collapse_all_rva),
         ("timeout_perm_gate_rva", self.timeout_perm_gate_rva),
         ("mod_view_perm_gate_rva", self.mod_view_perm_gate_rva),
      ]
   }

   /// Returns every dynamically decoded Wave 3b struct field offset.
   pub fn offset_fields(&self) -> [(&'static str, Option<usize>); Self::TOTAL_OFFSET_FIELDS] {
      [
         ("tooltip_builder_off", self.tooltip_builder_off),
         ("hoverable_tooltip_off", self.hoverable_tooltip_off),
         ("media_viewer_zoom_off", self.media_viewer_zoom_off),
         (
            "state_frecency_off",
            self.state_frecency_off.map(|v| v as usize),
         ),
         (
            "state_favorite_emojis_off",
            self.state_favorite_emojis_off.map(|v| v as usize),
         ),
      ]
   }

   /// Counts how many Wave 3/3b targets resolved (scalar RVAs, offsets, and
   /// non-empty `blocked_row_builder_rvas`).
   pub fn resolved_count(&self) -> usize {
      self
         .all_fields()
         .into_iter()
         .filter(|(_, v)| v.is_some())
         .count()
         + self
            .offset_fields()
            .into_iter()
            .filter(|(_, v)| v.is_some())
            .count()
         + usize::from(!self.blocked_row_builder_rvas.is_empty())
   }

   /// Whether both `AlwaysTrust` gates (`link_open_checked_rva` and
   /// `suspicious_download_rva`) resolved.
   pub const fn has_always_trust(&self) -> bool {
      self.link_open_checked_rva.is_some() && self.suspicious_download_rva.is_some()
   }

   /// Whether both `BetterGifPicker` launchers resolved.
   pub const fn has_better_gif_picker(&self) -> bool {
      self.gif_picker_front_page_rva.is_some() && self.gif_picker_load_favorites_rva.is_some()
   }
}

/// Rodata string VAs and `(&str)` descriptor slots collected once before the
/// shared single-pass code-reference scan.
pub(crate) struct Wave3Anchors {
   susp_downloads:        HashSet<u64>,
   susp_releases:         HashSet<u64>,
   susp_archive_refs:     HashSet<u64>,
   susp_user_attachments: HashSet<u64>,
   link_quest_preview:    HashSet<u64>,
   link_riot_accounts:    HashSet<u64>,
   gif_front_page:        HashSet<u64>,
   gif_load_favorites:    HashSet<u64>,
   wave3b:                super::wave3b::Wave3bAnchors,
   wave3c:                super::wave3c::Wave3cAnchors,
   wave4:                 super::wave4::Wave4Anchors,
   wave4_muted_badge:     super::wave4_muted_badge::Wave4MutedBadgeAnchors,
   wave4_emoji:           super::wave4_emoji::Wave4EmojiAnchors,
}

pub(super) fn direct_and_slots(img: &BinaryImage<'_>, needle: &[u8]) -> HashSet<u64> {
   let mut vas: HashSet<u64> = img.find_bytes_in_rodata(needle).into_iter().collect();
   if !vas.is_empty() {
      let slots = find_str_descriptor_slots(img, &vas, needle.len() as u64);
      vas.extend(slots);
   }
   vas
}

impl Wave3Anchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         susp_downloads:        direct_and_slots(img, SUSP_DOWNLOADS),
         susp_releases:         direct_and_slots(img, SUSP_RELEASES),
         susp_archive_refs:     direct_and_slots(img, SUSP_ARCHIVE_REFS),
         susp_user_attachments: direct_and_slots(img, SUSP_USER_ATTACHMENTS),
         link_quest_preview:    direct_and_slots(img, LINK_QUEST_PREVIEW),
         link_riot_accounts:    direct_and_slots(img, LINK_RIOT_ACCOUNTS),
         gif_front_page:        direct_and_slots(img, GIF_FRONT_PAGE_CLOSURE),
         gif_load_favorites:    direct_and_slots(img, GIF_LOAD_FAVORITES_CLOSURE),
         wave3b:                super::wave3b::Wave3bAnchors::collect(img),
         wave3c:                super::wave3c::Wave3cAnchors::collect(img),
         wave4:                 super::wave4::Wave4Anchors::collect(img),
         wave4_muted_badge:     super::wave4_muted_badge::Wave4MutedBadgeAnchors::collect(img),
         wave4_emoji:           super::wave4_emoji::Wave4EmojiAnchors::collect(img),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      for set in [
         &self.susp_downloads,
         &self.susp_releases,
         &self.susp_archive_refs,
         &self.susp_user_attachments,
         &self.link_quest_preview,
         &self.link_riot_accounts,
         &self.gif_front_page,
         &self.gif_load_favorites,
      ] {
         out.extend(set);
      }
      self.wave3b.extend_targets(out);
      self.wave3c.extend_targets(out);
      self.wave4.extend_targets(out);
      self.wave4_muted_badge.extend_targets(out);
      self.wave4_emoji.extend_targets(out);
   }
}

/// Locates Wave 3/3b plugin hook targets from the shared code-reference list.
#[cfg(test)]
pub(crate) fn locate_wave3(
   img: &BinaryImage<'_>,
   anchors: &Wave3Anchors,
   all_refs: &[CodeRef],
) -> Wave3HookSigs {
   let empty = HashSet::new();
   locate_wave3_with_gpui(img, anchors, all_refs, &empty, &empty)
}

/// Locates Wave 3/3b plugin hook targets, reusing GPUI anchor sets for
/// `Interactivity` tooltip offsets.
pub(crate) fn locate_wave3_with_gpui(
   img: &BinaryImage<'_>,
   anchors: &Wave3Anchors,
   all_refs: &[CodeRef],
   tooltip_hover_vas: &HashSet<u64>,
   gpui_div_rs_slots: &HashSet<u64>,
) -> Wave3HookSigs {
   let mut susp_hits: BTreeMap<Func, u8> = BTreeMap::new();
   let mut link_hits: BTreeMap<Func, u8> = BTreeMap::new();
   let mut gif_front_wraps: BTreeSet<Func> = BTreeSet::new();
   let mut gif_fav_wraps: BTreeSet<Func> = BTreeSet::new();

   for r in all_refs {
      let Some(fr) = img.find_function(r.insn_va) else {
         continue;
      };
      let func = (fr.start, fr.end);

      let mut sbit = 0u8;
      if anchors.susp_downloads.contains(&r.target_va) {
         sbit |= 1;
      }
      if anchors.susp_releases.contains(&r.target_va) {
         sbit |= 2;
      }
      if anchors.susp_archive_refs.contains(&r.target_va) {
         sbit |= 4;
      }
      if anchors.susp_user_attachments.contains(&r.target_va) {
         sbit |= 8;
      }
      if sbit != 0 {
         *susp_hits.entry(func).or_insert(0) |= sbit;
      }

      let mut lbit = 0u8;
      if anchors.link_quest_preview.contains(&r.target_va) {
         lbit |= 1;
      }
      if anchors.link_riot_accounts.contains(&r.target_va) {
         lbit |= 2;
      }
      if lbit != 0 {
         *link_hits.entry(func).or_insert(0) |= lbit;
      }

      if anchors.gif_front_page.contains(&r.target_va) {
         gif_front_wraps.insert(func);
      }
      if anchors.gif_load_favorites.contains(&r.target_va) {
         gif_fav_wraps.insert(func);
      }
   }

   let suspicious_va = locate_suspicious_download(&susp_hits);
   let link_open_checked_va = locate_link_open_checked(img, &link_hits, suspicious_va);

   let gif_front_wrap = unique_sized_func(&gif_front_wraps, GIF_WRAPPER_SIZE_RANGE);
   let gif_fav_wrap = unique_sized_func(&gif_fav_wraps, GIF_WRAPPER_SIZE_RANGE);

   let gif_picker_front_page_poll_rva = gif_front_wrap
      .and_then(|(s, _)| unique_future_poll(img, s))
      .map(|va| img.va_to_rva(va));
   let gif_picker_load_favorites_poll_rva = gif_fav_wrap
      .and_then(|(s, _)| unique_future_poll(img, s))
      .map(|va| img.va_to_rva(va));

   let mut wrap_targets = HashSet::new();
   if let Some((s, _)) = gif_front_wrap {
      wrap_targets.insert(s);
   }
   if let Some((s, _)) = gif_fav_wrap {
      wrap_targets.insert(s);
   }
   let caller_hits = find_callers(img, &wrap_targets);
   let gif_front_va = gif_front_wrap
      .and_then(|(s, _)| unique_caller(img, &caller_hits, s, GIF_LAUNCHER_SIZE_RANGE));
   let gif_fav_va =
      gif_fav_wrap.and_then(|(s, _)| unique_caller(img, &caller_hits, s, GIF_LAUNCHER_SIZE_RANGE));
   let gif_picker_front_page_rva = gif_front_va.map(|va| img.va_to_rva(va));
   let gif_picker_load_favorites_rva = gif_fav_va.map(|va| img.va_to_rva(va));
   let gif_picker_new_rva =
      locate_gif_picker_new(img, gif_front_va, gif_fav_va).map(|va| img.va_to_rva(va));

   let mut sigs = Wave3HookSigs {
      link_open_checked_rva: link_open_checked_va.map(|va| img.va_to_rva(va)),
      suspicious_download_rva: suspicious_va.map(|va| img.va_to_rva(va)),
      gif_picker_front_page_rva,
      gif_picker_front_page_poll_rva,
      gif_picker_load_favorites_rva,
      gif_picker_load_favorites_poll_rva,
      gif_picker_new_rva,
      ..Wave3HookSigs::default()
   };
   super::wave3b::populate_wave3b(
      img,
      &anchors.wave3b,
      all_refs,
      tooltip_hover_vas,
      gpui_div_rs_slots,
      &mut sigs,
   );
   super::wave3c::populate_wave3c(img, &anchors.wave3c, all_refs, &mut sigs);
   super::wave4::populate_wave4(img, &anchors.wave4, all_refs, &mut sigs);
   super::wave4_muted_badge::populate_wave4_muted_badge(
      img,
      &anchors.wave4_muted_badge,
      all_refs,
      &mut sigs,
   );
   super::wave4_emoji::populate_wave4_emoji(img, &anchors.wave4_emoji, all_refs, &mut sigs);
   sigs
}

fn locate_suspicious_download(hits: &BTreeMap<Func, u8>) -> Option<u64> {
   let max_bits = hits
      .iter()
      .filter(|(f, _)| SUSPICIOUS_SIZE_RANGE.contains(&size(**f)))
      .map(|(_, mask)| mask.count_ones())
      .max()
      .unwrap_or(0);
   if max_bits < MIN_SUSPICIOUS_HITS {
      return None;
   }
   let matches: Vec<u64> = hits
      .iter()
      .filter(|(f, mask)| {
         SUSPICIOUS_SIZE_RANGE.contains(&size(**f)) && mask.count_ones() == max_bits
      })
      .map(|(f, _)| f.0)
      .collect();
   (matches.len() == 1).then(|| matches[0])
}

fn locate_link_open_checked(
   img: &BinaryImage<'_>,
   hits: &BTreeMap<Func, u8>,
   suspicious_va: Option<u64>,
) -> Option<u64> {
   let matches: Vec<u64> = hits
      .iter()
      .filter(|(f, mask)| {
         **mask == 0b11
            && LINK_CHECK_SIZE_RANGE.contains(&size(**f))
            && suspicious_va
               .is_none_or(|sva| func_calls(img, f.0, f.1).iter().any(|&(_, dst)| dst == sva))
      })
      .map(|(f, _)| f.0)
      .collect();
   (matches.len() == 1).then(|| matches[0])
}

fn unique_sized_func(funcs: &BTreeSet<Func>, range: std::ops::RangeInclusive<u64>) -> Option<Func> {
   let matches: Vec<Func> = funcs
      .iter()
      .copied()
      .filter(|f| range.contains(&size(*f)))
      .collect();
   (matches.len() == 1).then(|| matches[0])
}

fn unique_future_poll(img: &BinaryImage<'_>, wrap_va: u64) -> Option<u64> {
   let mut polls = BTreeSet::new();
   for step in decode_func_at(img, wrap_va) {
      if let StepOp::Addr { target, .. } = step.op {
         if let Some(poll_va) = future_poll_from_vtable(img, target) {
            polls.insert(poll_va);
         }
      }
   }
   (polls.len() == 1)
      .then(|| polls.into_iter().next())
      .flatten()
}

fn unique_caller(
   img: &BinaryImage<'_>,
   caller_hits: &[(u64, u64)],
   target_va: u64,
   size_range: std::ops::RangeInclusive<u64>,
) -> Option<u64> {
   let mut callers = BTreeSet::new();
   for &(site_va, dst_va) in caller_hits {
      if dst_va != target_va {
         continue;
      }
      let Some(fr) = img.find_function(site_va) else {
         continue;
      };
      let func = (fr.start, fr.end);
      if fr.start != target_va && size_range.contains(&size(func)) {
         callers.insert(fr.start);
      }
   }
   (callers.len() == 1)
      .then(|| callers.into_iter().next())
      .flatten()
}

fn caller_funcs_excluding(
   img: &BinaryImage<'_>,
   caller_hits: &[(u64, u64)],
   target_va: u64,
) -> BTreeSet<Func> {
   let mut out = BTreeSet::new();
   for &(site_va, dst_va) in caller_hits {
      if dst_va != target_va {
         continue;
      }
      let Some(fr) = img.find_function(site_va) else {
         continue;
      };
      if fr.start != target_va {
         out.insert((fr.start, fr.end));
      }
   }
   out
}

/// Locates `GifPicker::new` as the unique function calling
/// `fetch_front_page` directly and `load_favorites` either directly or through
/// a single intermediate launcher helper (`0x26025dc` on macOS `arm64`).
fn locate_gif_picker_new(
   img: &BinaryImage<'_>,
   front_va: Option<u64>,
   fav_va: Option<u64>,
) -> Option<u64> {
   let (Some(front_va), Some(fav_va)) = (front_va, fav_va) else {
      return None;
   };
   let targets = HashSet::from([front_va, fav_va]);
   let hits = find_callers(img, &targets);
   let front_callers = caller_funcs_excluding(img, &hits, front_va);
   let fav_callers = caller_funcs_excluding(img, &hits, fav_va);

   let direct: Vec<u64> = front_callers
      .intersection(&fav_callers)
      .copied()
      .filter(|f| GIF_NEW_SIZE_RANGE.contains(&size(*f)))
      .map(|f| f.0)
      .collect();
   if !direct.is_empty() {
      return (direct.len() == 1).then(|| direct[0]);
   }

   let front_starts: HashSet<u64> = front_callers.iter().map(|f| f.0).collect();
   let fav_launchers: HashSet<u64> = fav_callers
      .iter()
      .map(|f| f.0)
      .filter(|va| *va != front_va && !front_starts.contains(va))
      .collect();
   if fav_launchers.is_empty() {
      return None;
   }
   let indirect_hits = find_callers(img, &fav_launchers);
   let mut matches = BTreeSet::new();
   for &(site_va, dst_va) in &indirect_hits {
      if !fav_launchers.contains(&dst_va) {
         continue;
      }
      let Some(fr) = img.find_function(site_va) else {
         continue;
      };
      let func = (fr.start, fr.end);
      if fr.start != dst_va
         && front_callers.contains(&func)
         && GIF_NEW_SIZE_RANGE.contains(&size(func))
      {
         matches.insert(fr.start);
      }
   }
   (matches.len() == 1)
      .then(|| matches.into_iter().next())
      .flatten()
}
