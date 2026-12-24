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
   anchors,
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

/// Component that draws chat rows from Discord 2.0.101686 on. Unlike the other
/// one, which is still there, it gives the name of the author no id.
const LOWERED_ROW: &str = "discord_desktop_message_row::chat::row_body::Lowered";

/// Whose name `text` is in a [`LOWERED_ROW`]. Names are buttons labelled with
/// themselves: the author three plain elements deep in the row, the author of
/// the message it replies to two. The compact mode has the author's in the
/// content of the message.
fn name_in_lowered_row(
   text: &str,
   ancestors: &[(Option<&str>, Option<&str>, Option<&str>)],
   id_path: &[Option<&str>],
) -> Option<WitTextContext> {
   let row = id_path.iter().position(|&name| name == Some(LOWERED_ROW))?;
   // The element right in it, `{}/reveal`, has an id of its own.
   let inside = id_path.get(row + 2..)?;
   let depth = ancestors.iter().position(|&(.., label)| label.is_some())?;
   if ancestors[depth] != (Some("el"), None, Some(text)) {
      return None;
   }
   match (inside, depth) {
      ([Some("el"), Some("el"), Some("el")], 2) => Some(WitTextContext::MessageAuthor),
      ([Some("el"), Some(content), Some("el"), Some("el")], 2)
         if content.starts_with(anchors::MESSAGE_CONTENT_PREFIX) =>
      {
         Some(WitTextContext::MessageAuthor)
      },
      ([Some("el"), Some("el")], 0) => Some(WitTextContext::ReplyAuthor),
      _ => None,
   }
}

/// What plugins get to know about the place of `text`: what it is and the names
/// of the elements around it, from the root on.
fn place_of(text: &UiText<'_>, ctx: TextContext) -> (WitTextContext, Vec<String>) {
   let ancestors: Vec<(Option<&str>, Option<&str>, Option<&str>)> = text
      .ancestor_infos()
      .take(MAX_MATCH_ANCESTORS)
      .map(|a| (a.id_name, a.automation_id, a.label))
      .collect();
   let names: Vec<Option<&str>> = text.id_path().take(MAX_ID_PATH_LEN).collect();
   let in_row = name_in_lowered_row(text.text(), &ancestors, &names);
   let context = in_row.unwrap_or_else(|| infer_text_context(ctx, &ancestors, &names));
   let mut id_path: Vec<String> = names
      .into_iter()
      .flatten()
      .map(|s| clamp_utf8(s, MAX_SNAPSHOT_STR_BYTES))
      .collect();
   if in_row == Some(WitTextContext::MessageAuthor) {
      // Plugins know the author by the id the name has in the other rows.
      if let Some(message) = text.ancestor_message_id() {
         id_path.push(format!("{}{message}", anchors::MESSAGE_AUTHOR_PREFIX));
      }
   }
   (context, id_path)
}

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

   let (context, id_path) = place_of(&text, text_ctx);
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
      // The plugin only names the title bar; the list is drawn here.
      if plugin_id == crate::gpui::HISTORY_PLUGIN {
         if let Some(title) = crate::gpui::history_title(text.text()) {
            let _ = text.set_text(title);
         }
         continue;
      }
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

#[cfg(test)]
mod tests {
   use super::{
      super::super::text_fixture::with_test_ui_text,
      *,
   };

   const NONE: (Option<&str>, Option<&str>) = (None, None);
   const EL: (Option<&str>, Option<&str>) = (Some("el"), None);

   /// Where `text` is, with `inside` around it in the row of message 42.
   fn place(
      text: &str,
      inside: &[&str],
      nearest: &[(Option<&str>, Option<&str>)],
   ) -> (WitTextContext, Vec<String>) {
      let mut path = vec![
         (Some("chat-rows"), None),
         (Some("msg"), Some(42)),
         (Some("chat-visit-{}"), Some(7)),
         (Some(LOWERED_ROW), None),
         (Some("{}/reveal"), Some(1)),
      ];
      path.extend(inside.iter().map(|&name| (Some(name), Some(3))));
      let mut divs = nearest.to_vec();
      divs.extend([(Some("chat-visit-{}"), None), (Some("msg"), None)]);
      let mut place = None;
      with_test_ui_text(text, &path, &divs, TextContext::default(), |text| {
         place = Some(place_of(text, TextContext::default()));
      });
      place.unwrap()
   }

   #[test]
   fn names_in_lowered_rows_are_found_by_their_place() {
      let named = |name| (Some("el"), Some(name));
      let (context, path) = place("Alice", &["el", "el", "el"], &[
         NONE,
         NONE,
         named("Alice"),
         NONE,
         EL,
      ]);
      assert_eq!(context, WitTextContext::MessageAuthor);
      assert_eq!(path.last().unwrap(), "message-author-42");
      assert_eq!(path[path.len() - 2], "el");

      let compact = ["el", "message-content-42", "el", "el"];
      let (context, path) = place("Alice", &compact, &[NONE, NONE, named("Alice"), NONE, EL]);
      assert_eq!(context, WitTextContext::MessageAuthor);
      assert_eq!(path.last().unwrap(), "message-author-42");

      // Above a reply, the one it answers. The id is of the message below.
      let (context, path) = place("@Alice", &["el", "el"], &[named("@Alice"), NONE, EL]);
      assert_eq!(context, WitTextContext::ReplyAuthor);
      assert_eq!(path.last().unwrap(), "el");
   }

   #[test]
   fn other_texts_of_lowered_rows_are_no_names() {
      let named = |name| (Some("el"), Some(name));
      let question = "Does anyone know how the lab works?";
      for (text, inside, nearest) in [
         // The message above a reply, the time, what somebody wrote.
         (
            question,
            &["el", "el"][..],
            &[NONE, named(question), NONE, EL][..],
         ),
         ("15:08", &["el"], &[NONE, NONE, EL]),
         ("15:08", &["el", "message-content-42", "el", "el"], &[
            NONE, NONE, EL, NONE, EL,
         ]),
         ("@Alice", &["el", "message-content-42", "chat-row-42.1"], &[
            NONE,
            NONE,
            named("@Alice"),
            EL,
         ]),
         ("Alice", &["el"], &[NONE, EL]),
         // Labelled with more than the text.
         ("Alice", &["el", "el", "el"], &[
            NONE,
            NONE,
            named("Alice, online"),
            EL,
         ]),
         ("Alice", &["el", "el", "el"], &[NONE, NONE, EL, NONE, EL]),
         // Buttons and embeds have ids of their own.
         ("Alice", &["el", "component-1", "el"], &[
            NONE,
            NONE,
            named("Alice"),
            EL,
         ]),
         ("Alice", &["el", "embed-article-42-0", "el", "el"], &[
            NONE,
            NONE,
            named("Alice"),
            EL,
         ]),
         ("1", &["el", "reaction-1-n", "el"], &[
            NONE,
            NONE,
            named("1"),
            EL,
         ]),
      ] {
         let (context, path) = place(text, inside, nearest);
         assert_eq!(context, WitTextContext::Unknown, "{text} in {inside:?}");
         assert!(!path.iter().any(|name| name.starts_with("message-author-")));
      }
   }
}
