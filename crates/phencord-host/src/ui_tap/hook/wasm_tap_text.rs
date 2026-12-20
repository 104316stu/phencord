//! Text-model matching, context inference, and op dispatch for WASM v0.2
//! `ui_text_scopes` (split from `wasm_tap.rs` to stay under the line limit).

use std::{
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::Arc,
};

use phencord_sdk::types_v2_ui::{
   TextContext as WitTextContext,
   TextRunSpan,
   UiTextOp,
   UiTextSnapshot,
};

use super::super::{
   TapSyms,
   raw::IdPath,
   text::{
      TextContext,
      UiText,
   },
};
use crate::{
   plugins::api::UiColor as HostUiColor,
   wasm_v2_io::{
      self,
      WasmUiHit,
      WasmUiTable,
      ui_bridge::{
         MAX_SNAPSHOT_STR_BYTES,
         clamp_utf8,
         convert_ui_color,
      },
   },
};

const MAX_ID_PATH_LEN: usize = 32;
const MAX_MATCH_ANCESTORS: usize = 64;
const MAX_TEXT_SNAPSHOT_BYTES: usize = 4 * 1024;
const MAX_TEXT_RUN_SNAPSHOTS: usize = 256;

fn infer_text_context(
   ctx: TextContext,
   ancestors: &[(Option<&str>, Option<&str>, Option<&str>)],
   id_path: &[Option<&str>],
) -> WitTextContext {
   if ctx.is_reply_author {
      return WitTextContext::ReplyAuthor;
   }
   let all_names = ancestors
      .iter()
      .flat_map(|&(id_name, auto, _)| [id_name, auto].into_iter().flatten())
      .chain(id_path.iter().copied().flatten());
   for s in all_names {
      if s == "author" || s.starts_with("message-author-") {
         return WitTextContext::MessageAuthor;
      }
      if s == "member" || s == "member-row" || s.starts_with("member-row-") {
         return WitTextContext::MemberList;
      }
      if s.contains("typing") {
         return WitTextContext::TypingBar;
      }
      if s.contains("role") {
         return WitTextContext::RolePill;
      }
      if s.contains("channel") {
         return WitTextContext::ChannelName;
      }
      if s.contains("profile") {
         return WitTextContext::ProfileHeader;
      }
   }
   WitTextContext::Unknown
}

fn apply_text_ops(text: &mut UiText<'_>, ops: Vec<UiTextOp>) {
   for op in ops {
      match op {
         UiTextOp::SetColor(color) => {
            let host_color: HostUiColor = convert_ui_color(&color);
            let _ = text.set_color(host_color);
         },
         UiTextOp::SetRunColor(run) => {
            let host_color: HostUiColor = convert_ui_color(&run.color);
            let _ = text.set_run_color(run.run_index as usize, host_color);
         },
         UiTextOp::SetText(next) => {
            let clamped = clamp_utf8(
               &next,
               phencord_wasm_host::security_v2_ops::MAX_UI_ELEMENT_TEXT_BYTES,
            );
            let _ = text.set_text(&clamped);
         },
      }
   }
}

/// Runs native and WASM v0.2 `on_ui_text` callbacks for a just-built text
/// model.
///
/// # Safety
/// `model` and `ancestors` must be live for the duration of this call.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn dispatch_after_text(
   model: *mut u8,
   syms: &'static TapSyms,
   ancestors: &[*mut u8],
   path: Option<IdPath>,
   text_ctx: TextContext,
   mask: u64,
   table: Option<Arc<super::super::table::Table>>,
   wasm_mask: u64,
   wasm_table: Option<Arc<WasmUiTable>>,
) {
   if mask != 0 {
      if let Some(table) = table {
         for (slot, plugin) in table.plugins.iter().enumerate() {
            if slot >= u64::BITS as usize || mask & (1 << slot) == 0 {
               continue;
            }
            // SAFETY: `model` is the text model the original just built.
            let mut text = unsafe { UiText::new(model, syms, ancestors, path, text_ctx) };
            let result = catch_unwind(AssertUnwindSafe(|| {
               crate::plugins::call_on_ui_text(plugin.index, &mut text, &table.config);
            }));
            if result.is_err() {
               log::warn!("ui_tap: plugin #{} panicked in on_ui_text", plugin.index);
            }
         }
      }
   }
   if let Some(wtable) = wasm_table {
      if wasm_mask != 0 || wtable.scopes_overflow {
         // SAFETY: forwarded contract.
         unsafe {
            call_wasm_ui_text_hits(&wtable, model, syms, ancestors, path, text_ctx, wasm_mask);
         }
      }
   }
}

unsafe fn call_wasm_ui_text_hits(
   wtable: &WasmUiTable,
   model: *mut u8,
   syms: &'static TapSyms,
   ancestors: &[*mut u8],
   path: Option<IdPath>,
   text_ctx: TextContext,
   wasm_mask: u64,
) {
   // SAFETY: `model` and `ancestors` are live for this call.
   let mut text = unsafe { UiText::new(model, syms, ancestors, path, text_ctx) };
   let mut hits: Vec<WasmUiHit> = Vec::new();
   if wtable.scopes_overflow {
      let mut scratch = Vec::new();
      for a in text.ancestor_infos().take(MAX_MATCH_ANCESTORS) {
         wtable
            .scopes
            .find(a.id_name, a.automation_id, a.label, &mut scratch);
      }
      for name in text.id_path().flatten() {
         wtable.scopes.find(Some(name), None, None, &mut scratch);
      }
      for h in scratch {
         if let Some(&real) = wtable.scope_hits.get(usize::from(h.target_idx)) {
            hits.push(real);
         }
      }
   } else {
      let mut sm = wasm_mask;
      while sm != 0 {
         let bit = sm.trailing_zeros() as usize;
         if let Some(&hit) = wtable.scope_hits.get(bit) {
            hits.push(hit);
         }
         sm &= sm - 1;
      }
   }
   if hits.is_empty() {
      return;
   }
   hits.sort_unstable();
   hits.dedup_by_key(|h| h.plugin_idx);

   let ancestor_tuples: Vec<(Option<&str>, Option<&str>, Option<&str>)> = text
      .ancestor_infos()
      .take(MAX_MATCH_ANCESTORS)
      .map(|a| (a.id_name, a.automation_id, a.label))
      .collect();
   let id_path_refs: Vec<Option<&str>> = text.id_path().take(MAX_ID_PATH_LEN).collect();
   let context = infer_text_context(text_ctx, &ancestor_tuples, &id_path_refs);
   let id_path: Vec<String> = id_path_refs
      .into_iter()
      .flatten()
      .map(|s| clamp_utf8(s, MAX_SNAPSHOT_STR_BYTES))
      .collect();
   let ancestor_divs = u32::try_from(ancestors.len()).unwrap_or(u32::MAX);
   let runs: Vec<TextRunSpan> = text
      .run_spans(MAX_TEXT_RUN_SNAPSHOTS)
      .into_iter()
      .map(|(run_index, start_byte, end_byte, color_rgba)| {
         TextRunSpan {
            run_index,
            start_byte,
            end_byte,
            color_rgba,
         }
      })
      .collect();
   let clamped_text = clamp_utf8(text.text(), MAX_TEXT_SNAPSHOT_BYTES);
   let has_plain_color = text.has_plain_color();

   for hit in hits {
      let Some(plugin_id) = wtable.plugin_id(hit.plugin_idx) else {
         continue;
      };
      let snap = UiTextSnapshot {
         matched_scope_idx: hit.target_idx,
         text: clamped_text.clone(),
         context,
         has_plain_color,
         id_path: id_path.clone(),
         ancestor_divs,
         runs: runs.clone(),
      };
      let res = catch_unwind(AssertUnwindSafe(|| {
         let ops = wasm_v2_io::dispatch_on_ui_text(plugin_id, &snap);
         if !ops.is_empty() {
            apply_text_ops(&mut text, ops);
         }
      }));
      if res.is_err() {
         log::warn!("ui_tap: WASM plugin `{plugin_id}` panicked in on_ui_text");
      }
   }
}
