//! Line-free cross-OS (`aarch64` & `x86_64`, Mach-O / PE / ELF) signature
//! locators for Wave 3b native plugin hook targets (part 1):
//! - `pictureInPicture`: `media_pip_gate_{1,2,3}_rva`
//! - `voiceMessages`: `voice_msg_recording_{gate,exp}_rva`
//! - `revealAllSpoilers`: `spoiler_{inline,app,state}_revealed_rva`
//! - `unlockedAvatarZoom`: `avatar_zoom_{slider,set}_rva`
//! - `colorSighted`: `avatar_status_geom_rva`
//! - `noProfileThemes` / `fakeProfileThemes`: `profile_theme_render_rva`

use std::collections::{
   BTreeMap,
   BTreeSet,
   HashSet,
};

use super::{
   composer_decode::{
      Func,
      size,
   },
   wave3::{
      Wave3HookSigs,
      direct_and_slots,
   },
   wave3b_decode::{
      has_f32_clamp_1_2,
      spoiler_inline_prologue_matches,
   },
   wave3b_part2::{
      self,
      arg3_imm_before_call,
      func_call_counts,
      func_calls_set,
      location_slots_either,
      owner_funcs_all,
      unique_owner_all,
   },
};
use crate::{
   func_decode::{
      self,
      StepOp,
      find_callers,
      func_calls,
   },
   image::{
      BinaryImage,
      CodeRef,
   },
   locate::find_access_gate_slots,
};

const MEDIA_PIP_EXP: &[u8] = b"2026-11-media-picture-in-picture";
const VOICE_MSG_NAME: &[u8] = b"VoiceMessageRecording";
const VOICE_MSG_EXP: &[u8] = b"2026-09-desktop-voice-message-recording";

const SPOILER_FILE: &[u8] = b"\rfile-spoiler-\xc0\x01";
const SPOILER_AUDIO: &[u8] = b"\x0eaudio-spoiler-\xc0";
const SPOILER_TEXT_PREVIEW: &[u8] = b"\x15text-preview-spoiler-\xc0";
const SPOILER_COVER: &[u8] = b"spoiler-cover";
const SPOILER_INLINE: &[u8] = b"\x08spoiler-\xc0\x01-\xc0";

const AVATAR_ZOOM_LABEL: &[u8] = b"IMAGE_UPLOAD_SCALE_A11Y_LABEL";

const STATUS_PULSE: &[u8] = b"{}-status-pulse";
const STATUS_MORPH: &[u8] = b"{}-status-morph";
const AVATAR_STATUS_RS: &[u8] = b"avatar_status.rs";

const THEME_IN: &[u8] = b"theme-in";
const PROFILE_THEME_RS: &[u8] = b"profile_theme.rs";

const HLPK_MAGIC: &[u8] = b"HLPK\x01";

const BLOCKED_MSG_COUNT: &[u8] = b"BLOCKED_MESSAGE_COUNT";
const IGNORED_MSG_COUNT: &[u8] = b"IGNORED_MESSAGE_COUNT";

const MEDIA_VIEWER_ZOOM: &[u8] = b"media-viewer-zoom";
const MEDIA_VIEWER_ZOOM_OUT: &[u8] = b"MEDIA_VIEWER_CTA_ZOOM_OUT";
const MEDIA_VIEWER_ZOOM_IN: &[u8] = b"MEDIA_VIEWER_CTA_ZOOM_IN";

const UPLOAD_FILE: &[u8] = b"upload-file";
const UPLOAD_FILE_LABEL: &[u8] = b"CHAT_ATTACH_UPLOAD_A_FILE";
const CHANNEL_ATTACH: &[u8] = b"channel-attach";

/// Rodata string VAs, experiment descriptor slots, and `Location` slots
/// collected once before the shared single-pass code-reference scan.
pub(crate) struct Wave3bAnchors {
   pub(super) media_pip_slots:       HashSet<u64>,
   pub(super) voice_msg_name:        HashSet<u64>,
   pub(super) voice_msg_slots:       HashSet<u64>,
   pub(super) spoiler_file:          HashSet<u64>,
   pub(super) spoiler_audio:         HashSet<u64>,
   pub(super) spoiler_text_preview:  HashSet<u64>,
   pub(super) spoiler_cover:         HashSet<u64>,
   pub(super) spoiler_inline:        HashSet<u64>,
   pub(super) avatar_zoom_label:     HashSet<u64>,
   pub(super) status_pulse:          HashSet<u64>,
   pub(super) status_morph:          HashSet<u64>,
   pub(super) avatar_status_slots:   HashSet<u64>,
   pub(super) theme_in:              HashSet<u64>,
   pub(super) profile_theme_slots:   HashSet<u64>,
   pub(super) hlpk_magic:            HashSet<u64>,
   pub(super) blocked_msg_count:     HashSet<u64>,
   pub(super) ignored_msg_count:     HashSet<u64>,
   pub(super) media_viewer_zoom:     HashSet<u64>,
   pub(super) media_viewer_zoom_out: HashSet<u64>,
   pub(super) media_viewer_zoom_in:  HashSet<u64>,
   pub(super) upload_file:           HashSet<u64>,
   pub(super) upload_file_label:     HashSet<u64>,
   pub(super) channel_attach:        HashSet<u64>,
}

fn exp_struct_slots(img: &BinaryImage<'_>, needle: &[u8]) -> HashSet<u64> {
   let vas: HashSet<u64> = img.find_bytes_in_rodata(needle).into_iter().collect();
   if vas.is_empty() {
      return HashSet::new();
   }
   let (_direct, structs) = find_access_gate_slots(img, &vas, needle.len() as u64);
   structs
}

impl Wave3bAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      Self {
         media_pip_slots:       exp_struct_slots(img, MEDIA_PIP_EXP),
         voice_msg_name:        direct_and_slots(img, VOICE_MSG_NAME),
         voice_msg_slots:       exp_struct_slots(img, VOICE_MSG_EXP),
         spoiler_file:          direct_and_slots(img, SPOILER_FILE),
         spoiler_audio:         direct_and_slots(img, SPOILER_AUDIO),
         spoiler_text_preview:  direct_and_slots(img, SPOILER_TEXT_PREVIEW),
         spoiler_cover:         direct_and_slots(img, SPOILER_COVER),
         spoiler_inline:        direct_and_slots(img, SPOILER_INLINE),
         avatar_zoom_label:     direct_and_slots(img, AVATAR_ZOOM_LABEL),
         status_pulse:          direct_and_slots(img, STATUS_PULSE),
         status_morph:          direct_and_slots(img, STATUS_MORPH),
         avatar_status_slots:   location_slots_either(img, AVATAR_STATUS_RS, AVATAR_STATUS_RS),
         theme_in:              direct_and_slots(img, THEME_IN),
         profile_theme_slots:   location_slots_either(img, PROFILE_THEME_RS, PROFILE_THEME_RS),
         hlpk_magic:            img.find_bytes_in_rodata(HLPK_MAGIC).into_iter().collect(),
         blocked_msg_count:     direct_and_slots(img, BLOCKED_MSG_COUNT),
         ignored_msg_count:     direct_and_slots(img, IGNORED_MSG_COUNT),
         media_viewer_zoom:     direct_and_slots(img, MEDIA_VIEWER_ZOOM),
         media_viewer_zoom_out: direct_and_slots(img, MEDIA_VIEWER_ZOOM_OUT),
         media_viewer_zoom_in:  direct_and_slots(img, MEDIA_VIEWER_ZOOM_IN),
         upload_file:           direct_and_slots(img, UPLOAD_FILE),
         upload_file_label:     direct_and_slots(img, UPLOAD_FILE_LABEL),
         channel_attach:        direct_and_slots(img, CHANNEL_ATTACH),
      }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      for set in [
         &self.media_pip_slots,
         &self.voice_msg_name,
         &self.voice_msg_slots,
         &self.spoiler_file,
         &self.spoiler_audio,
         &self.spoiler_text_preview,
         &self.spoiler_cover,
         &self.spoiler_inline,
         &self.avatar_zoom_label,
         &self.status_pulse,
         &self.status_morph,
         &self.avatar_status_slots,
         &self.theme_in,
         &self.profile_theme_slots,
         &self.hlpk_magic,
         &self.blocked_msg_count,
         &self.ignored_msg_count,
         &self.media_viewer_zoom,
         &self.media_viewer_zoom_out,
         &self.media_viewer_zoom_in,
         &self.upload_file,
         &self.upload_file_label,
         &self.channel_attach,
      ] {
         out.extend(set);
      }
   }
}

/// Populates all Wave 3b fields on `out` from the shared reference scan.
pub(crate) fn populate_wave3b(
   img: &BinaryImage<'_>,
   anchors: &Wave3bAnchors,
   all_refs: &[CodeRef],
   tooltip_hover_vas: &HashSet<u64>,
   gpui_div_rs_slots: &HashSet<u64>,
   out: &mut Wave3HookSigs,
) {
   let (g1, g2, g3) = locate_media_pip_gates(img, &anchors.media_pip_slots, all_refs);
   out.media_pip_gate_1_rva = g1.map(|va| img.va_to_rva(va));
   out.media_pip_gate_2_rva = g2.map(|va| img.va_to_rva(va));
   out.media_pip_gate_3_rva = g3.map(|va| img.va_to_rva(va));

   let (vg, ve) = locate_voice_msg_recording(
      img,
      &anchors.voice_msg_name,
      &anchors.voice_msg_slots,
      all_refs,
   );
   out.voice_msg_recording_gate_rva = vg.map(|va| img.va_to_rva(va));
   out.voice_msg_recording_exp_rva = ve.map(|va| img.va_to_rva(va));

   let (s_in, s_app, s_state) = locate_spoilers(img, anchors, all_refs);
   out.spoiler_inline_revealed_rva = s_in.map(|va| img.va_to_rva(va));
   out.spoiler_app_revealed_rva = s_app.map(|va| img.va_to_rva(va));
   out.spoiler_state_revealed_rva = s_state.map(|va| img.va_to_rva(va));

   let (az_slider, az_set) = locate_avatar_zoom(img, &anchors.avatar_zoom_label, all_refs);
   out.avatar_zoom_slider_rva = az_slider.map(|va| img.va_to_rva(va));
   out.avatar_zoom_set_rva = az_set.map(|va| img.va_to_rva(va));

   out.avatar_status_geom_rva =
      locate_avatar_status_geom(img, anchors, all_refs).map(|va| img.va_to_rva(va));
   out.profile_theme_render_rva =
      locate_profile_theme_render(img, anchors, all_refs).map(|va| img.va_to_rva(va));

   wave3b_part2::populate_wave3b_part2(
      img,
      anchors,
      all_refs,
      tooltip_hover_vas,
      gpui_div_rs_slots,
      out,
   );
}

fn locate_media_pip_gates(
   img: &BinaryImage<'_>,
   pip_slots: &HashSet<u64>,
   all_refs: &[CodeRef],
) -> (Option<u64>, Option<u64>, Option<u64>) {
   let funcs: Vec<Func> = owner_funcs_all(img, all_refs, &[pip_slots])
      .into_iter()
      .filter(|f| (0x20..=0x160).contains(&size(*f)))
      .collect();
   if funcs.len() != 3 {
      return (None, None, None);
   }

   let callee_sets: Vec<HashSet<u64>> = funcs.iter().map(|&f| func_calls_set(img, f)).collect();
   let g3_idxs: Vec<usize> = (0..3)
      .filter(|&i| {
         let others: Vec<usize> = (0..3).filter(|&j| j != i).collect();
         !callee_sets[i].is_empty()
            && others.iter().all(|&j| {
               callee_sets[i].is_subset(&callee_sets[j])
                  && callee_sets[i].len() < callee_sets[j].len()
            })
      })
      .collect();
   let [g3_idx] = g3_idxs[..] else {
      return (None, None, None);
   };
   let g3_va = funcs[g3_idx].0;
   let pair: Vec<usize> = (0..3).filter(|&i| i != g3_idx).collect();
   let (a_idx, b_idx) = (pair[0], pair[1]);

   // Both remaining gates must share an extra user-setting helper absent from
   // the settings toggle gate.
   let extra_a: HashSet<u64> = callee_sets[a_idx]
      .difference(&callee_sets[g3_idx])
      .copied()
      .collect();
   let extra_b: HashSet<u64> = callee_sets[b_idx]
      .difference(&callee_sets[g3_idx])
      .copied()
      .collect();
   if extra_a.is_empty() || extra_a != extra_b {
      return (None, None, None);
   }

   // Identify the shared evaluator call taking `track_exposure` (`arg3 = 1` vs
   // `arg3 = 0`).
   let mut gate_1 = None;
   let mut gate_2 = None;
   let mut eval_candidates: Vec<u64> = callee_sets[g3_idx].iter().copied().collect();
   eval_candidates.sort_unstable();
   for eval_va in eval_candidates {
      let arg_a = arg3_for_callee(img, funcs[a_idx], eval_va);
      let arg_b = arg3_for_callee(img, funcs[b_idx], eval_va);
      match (arg_a, arg_b) {
         (Some(1), Some(0)) => {
            gate_1 = Some(funcs[a_idx].0);
            gate_2 = Some(funcs[b_idx].0);
            break;
         },
         (Some(0), Some(1)) => {
            gate_1 = Some(funcs[b_idx].0);
            gate_2 = Some(funcs[a_idx].0);
            break;
         },
         _ => {},
      }
   }
   match (gate_1, gate_2) {
      (Some(g1), Some(g2)) => (Some(g1), Some(g2), Some(g3_va)),
      _ => (None, None, None),
   }
}

fn arg3_for_callee(img: &BinaryImage<'_>, f: Func, callee_va: u64) -> Option<u64> {
   let steps = func_decode::decode_func(img, f.0, f.1);
   for (idx, step) in steps.iter().enumerate() {
      if let StepOp::Call { target } = step.op {
         if func_decode::through_outlined(img, target) == callee_va {
            return arg3_imm_before_call(img, &steps, idx);
         }
      }
   }
   None
}

fn locate_voice_msg_recording(
   img: &BinaryImage<'_>,
   name_vas: &HashSet<u64>,
   exp_slots: &HashSet<u64>,
   all_refs: &[CodeRef],
) -> (Option<u64>, Option<u64>) {
   let funcs: Vec<Func> = owner_funcs_all(img, all_refs, &[name_vas, exp_slots])
      .into_iter()
      .filter(|f| (0x40..=0x200).contains(&size(*f)))
      .collect();
   if funcs.len() != 2 {
      return (None, None);
   }

   let mut first_name_ref: BTreeMap<u64, u64> = BTreeMap::new();
   for r in all_refs {
      if !name_vas.contains(&r.target_va) {
         continue;
      }
      let Some(fr) = img.find_function(r.insn_va) else {
         continue;
      };
      first_name_ref
         .entry(fr.start)
         .and_modify(|va| *va = (*va).min(r.insn_va))
         .or_insert(r.insn_va);
   }

   let mut with_pre_call = Vec::new();
   let mut without_pre_call = Vec::new();
   for f in funcs {
      let Some(&ref_va) = first_name_ref.get(&f.0) else {
         return (None, None);
      };
      let calls = func_calls(img, f.0, f.1);
      if calls.iter().any(|&(site_va, _)| site_va < ref_va) {
         with_pre_call.push(f.0);
      } else {
         without_pre_call.push(f.0);
      }
   }
   match (with_pre_call.as_slice(), without_pre_call.as_slice()) {
      ([gate], [exp]) => (Some(*gate), Some(*exp)),
      _ => (None, None),
   }
}

fn locate_spoilers(
   img: &BinaryImage<'_>,
   anchors: &Wave3bAnchors,
   all_refs: &[CodeRef],
) -> (Option<u64>, Option<u64>, Option<u64>) {
   let (spoiler_app, hashset_pair_fn) = locate_spoiler_app(img, anchors, all_refs);
   let spoiler_state = match (spoiler_app, hashset_pair_fn) {
      (Some(app_va), Some(hs_va)) => {
         locate_spoiler_state(img, &anchors.spoiler_cover, all_refs, app_va, hs_va)
      },
      _ => None,
   };
   let spoiler_inline = locate_spoiler_inline(
      img,
      &anchors.spoiler_inline,
      all_refs,
      spoiler_app,
      spoiler_state,
   );
   (spoiler_inline, spoiler_app, spoiler_state)
}

fn locate_spoiler_app(
   img: &BinaryImage<'_>,
   anchors: &Wave3bAnchors,
   all_refs: &[CodeRef],
) -> (Option<u64>, Option<u64>) {
   let Some(owner) = unique_owner_all(img, all_refs, &[
      &anchors.spoiler_file,
      &anchors.spoiler_audio,
      &anchors.spoiler_text_preview,
   ]) else {
      return (None, None);
   };

   let arg0 = func_decode::arg0_reg(img);
   let counts = func_call_counts(img, owner);
   let mut matches = Vec::new();
   for (callee_va, count) in counts {
      if count < 3 {
         continue;
      }
      let Some(fr) = img.find_function(callee_va) else {
         continue;
      };
      if !(0x20..=0x90).contains(&size((fr.start, fr.end))) {
         continue;
      }
      let calls = func_calls(img, fr.start, fr.end);
      if calls.len() != 1 {
         continue;
      }
      let steps = func_decode::decode_func(img, fr.start, fr.end);
      let loads_nested_state = steps.iter().any(|s| {
         matches!(
            s.op,
            StepOp::Load { base, offset, size: 8, .. } if base == arg0 && offset >= 0x20
         )
      });
      if loads_nested_state {
         matches.push((fr.start, calls[0].1));
      }
   }
   match matches[..] {
      [(app_va, hs_va)] => (Some(app_va), Some(hs_va)),
      _ => (None, None),
   }
}

fn locate_spoiler_state(
   img: &BinaryImage<'_>,
   cover_vas: &HashSet<u64>,
   all_refs: &[CodeRef],
   app_va: u64,
   hs_va: u64,
) -> Option<u64> {
   let owners = owner_funcs_all(img, all_refs, &[cover_vas]);
   let mut matches = BTreeSet::new();
   for owner in owners {
      for (_, callee_va) in func_calls(img, owner.0, owner.1) {
         if callee_va == app_va {
            continue;
         }
         let Some(fr) = img.find_function(callee_va) else {
            continue;
         };
         if !(0x20..=0x90).contains(&size((fr.start, fr.end))) {
            continue;
         }
         let calls = func_calls(img, fr.start, fr.end);
         if calls.len() == 1 && calls[0].1 == hs_va {
            matches.insert(fr.start);
         }
      }
   }
   (matches.len() == 1).then(|| *matches.iter().next().unwrap())
}

fn locate_spoiler_inline(
   img: &BinaryImage<'_>,
   inline_vas: &HashSet<u64>,
   all_refs: &[CodeRef],
   app_va: Option<u64>,
   state_va: Option<u64>,
) -> Option<u64> {
   let owners = owner_funcs_all(img, all_refs, &[inline_vas]);
   let arg0 = func_decode::arg0_reg(img);
   let mut matches = BTreeSet::new();
   for owner in owners {
      for (_, callee_va) in func_calls(img, owner.0, owner.1) {
         if Some(callee_va) == app_va || Some(callee_va) == state_va {
            continue;
         }
         let Some(fr) = img.find_function(callee_va) else {
            continue;
         };
         if !(0x20..=0x80).contains(&size((fr.start, fr.end))) {
            continue;
         }
         let calls = func_calls(img, fr.start, fr.end);
         if calls.len() != 1 {
            continue;
         }
         if spoiler_inline_prologue_matches(img, fr.start, fr.end, arg0) {
            matches.insert(fr.start);
         }
      }
   }
   (matches.len() == 1).then(|| *matches.iter().next().unwrap())
}

fn locate_avatar_zoom(
   img: &BinaryImage<'_>,
   label_vas: &HashSet<u64>,
   all_refs: &[CodeRef],
) -> (Option<u64>, Option<u64>) {
   let slider_funcs: Vec<Func> = owner_funcs_all(img, all_refs, &[label_vas])
      .into_iter()
      .filter(|f| (0x60..=0x800).contains(&size(*f)))
      .collect();
   let [slider] = slider_funcs[..] else {
      return (None, None);
   };
   let slider_va = slider.0;

   let targets = HashSet::from([slider_va]);
   let caller_hits = find_callers(img, &targets);
   let mut candidates = BTreeSet::new();
   for (site_va, dst_va) in caller_hits {
      if dst_va != slider_va {
         continue;
      }
      let Some(fr) = img.find_function(site_va) else {
         continue;
      };
      let calls = func_calls(img, fr.start, fr.end);
      let Some(pos) = calls.iter().position(|&(cva, _)| cva == site_va) else {
         continue;
      };
      for &(_, callee_va) in calls[pos + 1..].iter().take(12) {
         if callee_va == slider_va {
            continue;
         }
         let Some(cfr) = img.find_function(callee_va) else {
            continue;
         };
         if !(0x40..=0x280).contains(&size((cfr.start, cfr.end))) {
            continue;
         }
         if !func_calls(img, cfr.start, cfr.end).is_empty() {
            continue;
         }
         if has_f32_clamp_1_2(img, (cfr.start, cfr.end)) {
            candidates.insert(cfr.start);
         }
      }
   }
   let set_va = (candidates.len() == 1).then(|| *candidates.iter().next().unwrap());
   (Some(slider_va), set_va)
}

fn locate_avatar_status_geom(
   img: &BinaryImage<'_>,
   anchors: &Wave3bAnchors,
   all_refs: &[CodeRef],
) -> Option<u64> {
   let owner = unique_owner_all(img, all_refs, &[
      &anchors.status_pulse,
      &anchors.status_morph,
   ])?;
   let slot_owners: HashSet<u64> = owner_funcs_all(img, all_refs, &[&anchors.avatar_status_slots])
      .into_iter()
      .map(|f| f.0)
      .collect();
   let counts = func_call_counts(img, owner);
   let matches: Vec<u64> = counts
      .into_iter()
      .filter(|&(callee_va, count)| {
         count == 2
            && slot_owners.contains(&callee_va)
            && img
               .find_function(callee_va)
               .is_some_and(|fr| (0x200..=0x1000).contains(&size((fr.start, fr.end))))
      })
      .map(|(va, _)| va)
      .collect();
   (matches.len() == 1).then(|| matches[0])
}

fn locate_profile_theme_render(
   img: &BinaryImage<'_>,
   anchors: &Wave3bAnchors,
   all_refs: &[CodeRef],
) -> Option<u64> {
   let matches: Vec<Func> = owner_funcs_all(img, all_refs, &[
      &anchors.theme_in,
      &anchors.profile_theme_slots,
   ])
   .into_iter()
   .filter(|f| (0x400..=0x4000).contains(&size(*f)))
   .collect();
   (matches.len() == 1).then(|| matches[0].0)
}
