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

use super::composer_decode::{
   Func,
   future_poll_from_vtable,
   size,
};
pub use super::wave3_sigs::Wave3HookSigs;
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

/// Rodata string VAs and `(&str)` descriptor slots collected once before the
/// shared single-pass code-reference scan.
pub(crate) struct Wave3Anchors {
   susp_downloads:         HashSet<u64>,
   susp_releases:          HashSet<u64>,
   susp_archive_refs:      HashSet<u64>,
   susp_user_attachments:  HashSet<u64>,
   link_quest_preview:     HashSet<u64>,
   link_riot_accounts:     HashSet<u64>,
   gif_front_page:         HashSet<u64>,
   gif_load_favorites:     HashSet<u64>,
   wave3b:                 super::wave3b::Wave3bAnchors,
   wave3c:                 super::wave3c::Wave3cAnchors,
   wave4:                  super::wave4::Wave4Anchors,
   wave4_muted_badge:      super::wave4_muted_badge::Wave4MutedBadgeAnchors,
   wave4_emoji:            super::wave4_emoji::Wave4EmojiAnchors,
   wave4_profile_mentions: super::wave4_profile_mentions::Wave4ProfileMentionsAnchors,
   profile_card:           super::profile_card::ProfileCardAnchors,
   dm_call_avatar:         super::dm_call_avatar::DmCallAvatarAnchors,
   wave4_actions:          super::wave4_actions::Wave4ActionsAnchors,
   wave4_chat_ops:         super::wave4_chat_ops::Wave4ChatOpsAnchors,
   channel_list:           super::channel_list::ChannelListAnchors,
   dm_pins:                super::dm_pins::DmPinAnchors,
   server_hints:           super::server_hints::ServerHintAnchors,
   stream_clips:           super::stream_clips::StreamClipAnchors,
   expression_view:        super::expression_view::ExpressionViewAnchors,
   relative_time:          super::relative_time::RelativeTimeAnchors,
   media_address:          super::media_address::MediaAddressAnchors,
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
         susp_downloads:         direct_and_slots(img, SUSP_DOWNLOADS),
         susp_releases:          direct_and_slots(img, SUSP_RELEASES),
         susp_archive_refs:      direct_and_slots(img, SUSP_ARCHIVE_REFS),
         susp_user_attachments:  direct_and_slots(img, SUSP_USER_ATTACHMENTS),
         link_quest_preview:     direct_and_slots(img, LINK_QUEST_PREVIEW),
         link_riot_accounts:     direct_and_slots(img, LINK_RIOT_ACCOUNTS),
         gif_front_page:         direct_and_slots(img, GIF_FRONT_PAGE_CLOSURE),
         gif_load_favorites:     direct_and_slots(img, GIF_LOAD_FAVORITES_CLOSURE),
         wave3b:                 super::wave3b::Wave3bAnchors::collect(img),
         wave3c:                 super::wave3c::Wave3cAnchors::collect(img),
         wave4:                  super::wave4::Wave4Anchors::collect(img),
         wave4_muted_badge:      super::wave4_muted_badge::Wave4MutedBadgeAnchors::collect(img),
         wave4_emoji:            super::wave4_emoji::Wave4EmojiAnchors::collect(img),
         wave4_profile_mentions:
            super::wave4_profile_mentions::Wave4ProfileMentionsAnchors::collect(img),
         profile_card:           super::profile_card::ProfileCardAnchors::collect(img),
         dm_call_avatar:         super::dm_call_avatar::DmCallAvatarAnchors::collect(img),
         wave4_actions:          super::wave4_actions::Wave4ActionsAnchors::collect(img),
         wave4_chat_ops:         super::wave4_chat_ops::Wave4ChatOpsAnchors::collect(img),
         channel_list:           super::channel_list::ChannelListAnchors::collect(img),
         dm_pins:                super::dm_pins::DmPinAnchors::collect(img),
         server_hints:           super::server_hints::ServerHintAnchors::collect(img),
         stream_clips:           super::stream_clips::StreamClipAnchors::collect(img),
         expression_view:        super::expression_view::ExpressionViewAnchors::collect(img),
         relative_time:          super::relative_time::RelativeTimeAnchors::collect(img),
         media_address:          super::media_address::MediaAddressAnchors::collect(img),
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
      self.profile_card.extend_targets(out);
      self.dm_call_avatar.extend_targets(out);
      self.wave4_muted_badge.extend_targets(out);
      self.wave4_emoji.extend_targets(out);
      self.wave4_profile_mentions.extend_targets(out);
      self.wave4_actions.extend_targets(out);
      self.wave4_chat_ops.extend_targets(out);
      self.channel_list.extend_targets(out);
      self.dm_pins.extend_targets(out);
      self.server_hints.extend_targets(out);
      self.stream_clips.extend_targets(out);
      self.expression_view.extend_targets(out);
      self.relative_time.extend_targets(out);
      self.media_address.extend_targets(out);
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
   let gif_picker_new_va = locate_gif_picker_new(img, gif_front_va, gif_fav_va);
   let gif_picker_new_rva = gif_picker_new_va.map(|va| img.va_to_rva(va));
   let gif_layout = gif_picker_new_va.and_then(|va| decode_gif_picker_layout(img, va));

   let mut sigs = Wave3HookSigs {
      link_open_checked_rva: link_open_checked_va.map(|va| img.va_to_rva(va)),
      suspicious_download_rva: suspicious_va.map(|va| img.va_to_rva(va)),
      gif_picker_front_page_rva,
      gif_picker_front_page_poll_rva,
      gif_picker_load_favorites_rva,
      gif_picker_load_favorites_poll_rva,
      gif_picker_new_rva,
      gif_picker_struct_len: gif_layout.map(|l| l.struct_len),
      gif_picker_ctx_off: gif_layout.map(|l| l.ctx_off),
      gif_picker_view_off: gif_layout.map(|l| l.view_off),
      gif_picker_flag_off: gif_layout.map(|l| l.flag_off),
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
   super::avatar_render::populate_avatar_render(img, &mut sigs);
   super::wave3c::populate_wave3c(img, &anchors.wave3c, all_refs, &mut sigs);
   super::wave4::populate_wave4(img, &anchors.wave4, all_refs, &mut sigs);
   super::wave3_zoom::populate_image_zoom(img, &mut sigs);
   super::wave4_muted_badge::populate_wave4_muted_badge(
      img,
      &anchors.wave4_muted_badge,
      all_refs,
      &mut sigs,
   );
   super::wave4_emoji::populate_wave4_emoji(img, &anchors.wave4_emoji, all_refs, &mut sigs);
   super::wave4_profile_mentions::populate_wave4_profile_mentions(
      img,
      &anchors.wave4_profile_mentions,
      all_refs,
      &mut sigs,
   );
   super::profile_card::populate_profile_card(img, &anchors.profile_card, all_refs, &mut sigs);
   super::dm_call_avatar::populate_dm_call_avatar(
      img,
      &anchors.dm_call_avatar,
      all_refs,
      &mut sigs,
   );
   super::wave4_actions::populate_wave4_actions(img, &anchors.wave4_actions, all_refs, &mut sigs);
   super::wave4_chat_ops::populate_wave4_chat_ops(
      img,
      &anchors.wave4_chat_ops,
      all_refs,
      &mut sigs,
   );
   super::channel_list::populate_channel_list(img, &anchors.channel_list, all_refs, &mut sigs);
   super::media_address::populate_media_address(img, &anchors.media_address, all_refs, &mut sigs);
   super::relative_time::populate_relative_time(img, &anchors.relative_time, all_refs, &mut sigs);
   super::expression_view::populate_expression_view(
      img,
      &anchors.expression_view,
      all_refs,
      &mut sigs,
   );
   super::channel_list::populate_channel_list(img, &anchors.channel_list, all_refs, &mut sigs);
   super::dm_pins::populate_dm_pins(img, &anchors.dm_pins, all_refs, &mut sigs);
   super::server_hints::populate_server_hints(img, &anchors.server_hints, all_refs, &mut sigs);
   super::stream_clips::populate_stream_clips(img, &anchors.stream_clips, all_refs, &mut sigs);
   super::old_edits::populate_old_edits(img, &mut sigs);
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
   let mut matches = BTreeSet::new();
   for &func in &front_callers {
      if !GIF_NEW_SIZE_RANGE.contains(&size(func)) {
         continue;
      }
      if super::wave4_muted_badge::outgoing_calls_and_tails(img, func)
         .iter()
         .any(|dst| *dst != func.0 && fav_launchers.contains(dst))
      {
         matches.insert(func.0);
      }
   }
   (matches.len() == 1)
      .then(|| matches.into_iter().next())
      .flatten()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GifPickerLayout {
   pub(super) struct_len: usize,
   pub(super) ctx_off:    usize,
   pub(super) view_off:   usize,
   pub(super) flag_off:   usize,
}

/// Decodes `GifPicker`'s struct byte size and tail offsets (`ctx_off`,
/// `view_off`, `flag_off`) from `GifPicker::new`'s `memcpy` size cross-checked
/// against its direct init callee (`0x4f0/0x4d8/0x4e7/0x4e8` on `2.0.101686`,
/// `0x4c8/0x4b0/0x4bf/0x4c0` on `2.0.101991`).
pub(super) fn decode_gif_picker_layout(
   img: &BinaryImage<'_>,
   gif_new_va: u64,
) -> Option<GifPickerLayout> {
   let fr = img.find_function(gif_new_va)?;
   let steps = crate::func_decode::decode_func(img, fr.start, fr.end);
   let arg2 = crate::func_decode::arg2_reg(img);
   let mut sizes = BTreeSet::new();
   for (idx, s) in steps.iter().enumerate() {
      let StepOp::MovImm { reg, value } = s.op else {
         continue;
      };
      if reg != arg2 || !(0x300..=0x800).contains(&value) || !value.is_multiple_of(8) {
         continue;
      }
      let followed_by_call = steps[idx + 1..]
         .iter()
         .take(4)
         .any(|n| matches!(n.op, StepOp::Call { .. }));
      if followed_by_call {
         sizes.insert(value as usize);
      }
   }
   let mut confirmed = BTreeSet::new();
   let calls = func_calls(img, fr.start, fr.end);
   let callee_steps: Vec<Vec<crate::func_decode::Step>> = calls
      .iter()
      .filter_map(|&(_, dst)| {
         let cfr = img.find_function(dst)?;
         Some(crate::func_decode::decode_func(img, cfr.start, cfr.end))
      })
      .collect();

   // Cross-check each candidate `memcpy` size against a direct callee of
   // `GifPicker::new` that reads `embedded_ctx` (8 B), reads `active_view`
   // (1 B), and writes the search-init halfword `(view = 1, flag = 3..=6)` at
   // `view_off`. `GifPicker::new` also `memcpy`s smaller fields (e.g. `0x340`,
   // `0x350`), so only the unique candidate matching the tail layout is kept.
   for struct_len in sizes {
      let (Some(want_ctx), Some(want_view), Some(want_flag)) = (
         struct_len.checked_sub(0x18),
         struct_len.checked_sub(0x09),
         struct_len.checked_sub(0x08),
      ) else {
         continue;
      };
      let matched = callee_steps.iter().any(|csteps| {
         let reads_ctx = csteps.iter().any(|s| {
            matches!(
               s.op,
               StepOp::Load { offset, size: 8, .. } if offset == want_ctx as i64
            )
         });
         let reads_view = csteps.iter().any(|s| {
            matches!(
               s.op,
               StepOp::Load { offset, size: 1, .. } if offset == want_view as i64
            )
         });
         let writes_search_pair = csteps.windows(3).any(|w| {
            let is_search_imm = |v: u64| (v & 0xFF) == 1 && (3..=6).contains(&(v >> 8));
            matches!(
               w[0].op,
               StepOp::AddImm { imm, .. } if imm == want_view as i64
            ) && w[1..]
               .iter()
               .any(|n| matches!(n.op, StepOp::MovImm { value, .. } if is_search_imm(value)))
         }) || csteps.iter().any(|s| {
            matches!(
               s.op,
               StepOp::Store { offset, size: 2, imm: Some(v), .. }
                  if offset == want_view as i64 && (v & 0xFF) == 1 && (3..=6).contains(&(v >> 8))
            )
         });
         reads_ctx && reads_view && writes_search_pair
      });
      if matched {
         confirmed.insert((struct_len, want_ctx, want_view, want_flag));
      }
   }
   let [(struct_len, ctx_off, view_off, flag_off)] = confirmed.into_iter().collect::<Vec<_>>()[..]
   else {
      return None;
   };
   Some(GifPickerLayout {
      struct_len,
      ctx_off,
      view_off,
      flag_off,
   })
}
