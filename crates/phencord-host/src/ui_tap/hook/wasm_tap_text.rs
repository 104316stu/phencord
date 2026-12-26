//! Text-model matching, context inference, and op dispatch for WASM v0.2
//! `ui_text_scopes` (split from `wasm_tap.rs` to stay under the line limit).

use std::{
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::{
      Arc,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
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

/// Components around the line that says who is typing. Their numbers are the
/// open channel and its server, zero without one.
const TYPING_IN: [&str; 2] = ["chat-typing-channel", "chat-typing-guild"];

const MAX_ID_PATH_LEN: usize = 32;
const MAX_MATCH_ANCESTORS: usize = 64;
const MAX_TEXT_SNAPSHOT_BYTES: usize = 4 * 1024;
const MAX_TEXT_RUN_SNAPSHOTS: usize = 256;

/// Component that draws chat rows from Discord 2.0.101686 on. Unlike the other
/// one, which is still there, it gives the name of the author no id.
const LOWERED_ROW: &str = "discord_desktop_message_row::chat::row_body::Lowered";

/// Whether a name was seen that stands twice in its button. In such a Discord
/// one that stands there once above a reply is no name but a notice, like the
/// one that the original message was deleted.
static NAMES_STAND_TWICE: AtomicBool = AtomicBool::new(false);

/// A text of a [`LOWERED_ROW`] that plugins look for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum InRow {
   Author,
   RepliedTo,
   Time,
}

/// What `text` is in a [`LOWERED_ROW`]. Names are buttons labelled with
/// themselves: the author three plain elements deep in the row, the author of
/// the message it replies to two. The compact mode has the author's in the
/// content of the message. From Discord 2.0.102043 on the time is such a button
/// too, the header around both is labelled with the name first and the time
/// last, and in the button of a name stands one more element with that label,
/// the name one can see. The other text there only keeps the room for it.
fn find_in_lowered_row(
   text: &str,
   ancestors: &[(Option<&str>, Option<&str>, Option<&str>)],
   id_path: &[Option<&str>],
   names_stand_twice: &AtomicBool,
) -> Option<InRow> {
   let row = id_path.iter().position(|&name| name == Some(LOWERED_ROW))?;
   // The element right in it, `{}/reveal`, has an id of its own.
   let mut inside = id_path.get(row + 2..)?;
   let named = (Some("el"), None, Some(text));
   let nearest = |ancestors: &[(Option<&str>, Option<&str>, Option<&str>)]| {
      ancestors.iter().position(|&(.., label)| label.is_some())
   };
   let mut ancestors = ancestors;
   let mut twice = false;
   if let Some((first, outside)) = ancestors.split_first() {
      if *first == named && nearest(outside).is_some_and(|i| outside[i] == named) {
         ancestors = outside;
         inside = inside.strip_suffix(&[Some("el")])?;
         twice = true;
      }
   }
   let depth = nearest(ancestors)?;
   if ancestors[depth] != named {
      // Without a screen reader, Discord draws the message timestamp directly
      // inside the header (`inside = ["el", "el"]`, four unnamed wrappers deep
      // under the header labelled `"<Author> <Time>"`).
      let is_plain_time = !twice
         && depth == 4
         && inside == [Some("el"), Some("el")]
         && ancestors[..depth].iter().all(|&a| a == (None, None, None))
         && matches!(
            ancestors[depth],
            (Some("el"), None, Some(all))
               if all
                  .strip_suffix(text)
                  .is_some_and(|head| !head.trim().is_empty() && head.ends_with(' '))
         );
      return is_plain_time.then_some(InRow::Time);
   }
   let header = ancestors[depth + 1..].iter().find_map(|&(.., label)| label);
   let is_last = header.is_some_and(|all| all.ends_with(text) && !all.starts_with(text));
   let found = match (inside, depth) {
      ([Some("el"), Some("el"), Some("el")], 2) if is_last => Some(InRow::Time),
      ([Some("el"), Some("el"), Some("el")], 2) => Some(InRow::Author),
      ([Some("el"), Some(content), Some("el"), Some("el")], 2)
         if content.starts_with(anchors::MESSAGE_CONTENT_PREFIX) =>
      {
         Some(InRow::Author)
      },
      ([Some("el"), Some("el")], 0) if twice || !names_stand_twice.load(Ordering::Relaxed) => {
         Some(InRow::RepliedTo)
      },
      _ => None,
   };
   if twice && found.is_some() {
      names_stand_twice.store(true, Ordering::Relaxed);
   }
   found
}

/// The names from the root to a text. Behind the element of a message stands
/// `chat-messages-<channel>-<message>`, the name it has for tests, or
/// `msg-<message>` from `msg#<id>` when no screen reader adds the automation
/// id.
fn path_with_message(
   names: &[Option<&str>],
   ancestors: &[(Option<&str>, Option<&str>, Option<&str>)],
   message_id: Option<u64>,
) -> Vec<String> {
   let has_ids = |name: &&str| {
      name
         .strip_prefix(anchors::MESSAGE_NAME_PREFIX)
         .is_some_and(|ids| ids.starts_with(|c: char| c.is_ascii_digit()))
   };
   let message = ancestors
      .iter()
      .find_map(|&(_, name, _)| name.filter(has_ids))
      .map(str::to_owned)
      .or_else(|| {
         message_id
            .filter(|&id| id != 0)
            .map(|id| format!("msg-{id}"))
      });
   names
      .iter()
      .flatten()
      .flat_map(|&name| {
         let extra = (name == anchors::LEGACY_MSG)
            .then_some(message.as_deref())
            .flatten();
         [Some(name), extra]
      })
      .flatten()
      .map(|s| clamp_utf8(s, MAX_SNAPSHOT_STR_BYTES))
      .collect()
}

/// What plugins get to know about the place of `text`: what it is and the names
/// of the elements around it, from the root on.
fn place_of(
   text: &UiText<'_>,
   ctx: TextContext,
   names_stand_twice: &AtomicBool,
) -> (WitTextContext, Vec<String>) {
   let ancestors: Vec<(Option<&str>, Option<&str>, Option<&str>)> = text
      .ancestor_infos()
      .take(MAX_MATCH_ANCESTORS)
      .map(|a| (a.id_name, a.automation_id, a.label))
      .collect();
   let names: Vec<Option<&str>> = text.id_path().take(MAX_ID_PATH_LEN).collect();
   let in_row = find_in_lowered_row(text.text(), &ancestors, &names, names_stand_twice);
   let context = match in_row {
      Some(InRow::Author) => WitTextContext::MessageAuthor,
      Some(InRow::RepliedTo) => WitTextContext::ReplyAuthor,
      Some(InRow::Time) => WitTextContext::Unknown,
      None => infer_text_context(ctx, &ancestors, &names),
   };
   let message_id = text.ancestor_message_id();
   let mut id_path = path_with_message(&names, &ancestors, message_id);
   // Plugins know the author and the time by the ids they have in the other
   // rows.
   let prefix = match in_row {
      Some(InRow::Author) => Some(anchors::MESSAGE_AUTHOR_PREFIX),
      Some(InRow::Time) => Some(anchors::MESSAGE_TIME_PREFIX),
      _ => None,
   };
   if let (Some(prefix), Some(message)) = (prefix, message_id) {
      id_path.push(format!("{prefix}{message}"));
   }
   for name in TYPING_IN {
      if let Some(number) = text.ancestor_number(name).filter(|&n| n != 0) {
         id_path.push(format!("{name}:{number}"));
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

/// Puts what `text` says now into the snapshot. Its place stays the one it had
/// before the first plugin changed it.
fn read_text(snap: &mut UiTextSnapshot, text: &UiText<'_>) {
   snap.text = clamp_utf8(text.text(), MAX_TEXT_SNAPSHOT_BYTES);
   snap.has_plain_color = text.has_plain_color();
   snap.runs = text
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

   let (context, id_path) = place_of(&text, text_ctx, &NAMES_STAND_TWICE);
   let ancestor_divs = u32::try_from(ancestors.len()).unwrap_or(u32::MAX);
   let mut snap = UiTextSnapshot {
      matched_scope_idx: 0,
      text: String::new(),
      context,
      has_plain_color: false,
      id_path,
      ancestor_divs,
      runs: Vec::new(),
   };
   read_text(&mut snap, &text);

   let plugins = hits
      .iter()
      .filter_map(|hit| Some((hit.target_idx, wtable.plugin_id(hit.plugin_idx)?)));
   ask_plugins(&mut text, &mut snap, plugins, |plugin_id, snap| {
      wasm_v2_io::dispatch_on_ui_text(plugin_id, snap)
   });
}

/// Asks one plugin after the other what to do with `text`. Each one sees what
/// the ones before it have written.
fn ask_plugins<'p>(
   text: &mut UiText<'_>,
   snap: &mut UiTextSnapshot,
   plugins: impl Iterator<Item = (u16, &'p str)>,
   ask: impl Fn(&str, &UiTextSnapshot) -> Vec<UiTextOp>,
) {
   for (scope, plugin_id) in plugins {
      snap.matched_scope_idx = scope;
      let res = catch_unwind(AssertUnwindSafe(|| {
         let ops = ask(plugin_id, snap);
         if !ops.is_empty() {
            apply_text_ops(text, ops);
            read_text(snap, text);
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
      super::super::text_fixture::{
         with_test_ui_text,
         with_test_ui_text_runs,
      },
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
      place_in(&AtomicBool::new(false), text, inside, nearest)
   }

   fn place_in(
      names_stand_twice: &AtomicBool,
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
         place = Some(place_of(text, TextContext::default(), names_stand_twice));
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

      // From 2.0.102043 on the time is a button too, in a header that says
      // both.
      let header = named("Alice 3:08 PM");
      let (context, path) = place("Alice", &["el", "el", "el"], &[
         NONE,
         NONE,
         named("Alice"),
         NONE,
         NONE,
         NONE,
         header,
         EL,
      ]);
      assert_eq!(context, WitTextContext::MessageAuthor);
      assert_eq!(path.last().unwrap(), "message-author-42");
      let (context, path) = place("3:08 PM", &["el", "el", "el"], &[
         NONE,
         NONE,
         named("3:08 PM"),
         NONE,
         header,
         EL,
      ]);
      assert_eq!(context, WitTextContext::Unknown);
      assert_eq!(path.last().unwrap(), "message-time-42");

      // Without a screen reader, the time sits directly inside the header
      // (`["el", "el"]`, 4 unnamed wrappers below the header labelled
      // `"Alice 3:08 PM"`).
      let (context, path) = place("3:08 PM", &["el", "el"], &[
         NONE, NONE, NONE, NONE, header, EL,
      ]);
      assert_eq!(context, WitTextContext::Unknown);
      assert_eq!(path.last().unwrap(), "message-time-42");

      // Non-header depths, non-empty wrappers, or missing space boundary must
      // never be mistaken for a timestamp.
      for (txt, inside_el, ancs) in [
         ("3:08 PM", &["el", "el"][..], &[NONE, NONE, header, EL][..]),
         ("3:08 PM", &["el", "el", "el"], &[
            NONE, NONE, NONE, NONE, header, EL,
         ]),
         ("3:08 PM", &["el", "el"], &[
            NONE, EL, NONE, NONE, header, EL,
         ]),
         ("PM", &["el", "el"], &[
            NONE,
            NONE,
            NONE,
            NONE,
            named("Alice3:08PM"),
            EL,
         ]),
         ("Alice 3:08 PM", &["el", "el"], &[
            NONE, NONE, NONE, NONE, header, EL,
         ]),
      ] {
         let (ctx, p) = place(txt, inside_el, ancs);
         assert_eq!(ctx, WitTextContext::Unknown);
         assert!(
            !p.iter().any(|s| s.starts_with("message-time-")),
            "false message-time match for {txt:?} in {inside_el:?}: {p:?}"
         );
      }

      // Above a reply, the one it answers. The id is of the message below.
      let (context, path) = place("@Alice", &["el", "el"], &[named("@Alice"), NONE, EL]);
      assert_eq!(context, WitTextContext::ReplyAuthor);
      assert_eq!(path.last().unwrap(), "el");
      let row = named("@Alice, see you at eight");
      let (context, _) = place("@Alice", &["el", "el"], &[named("@Alice"), NONE, row, EL]);
      assert_eq!(context, WitTextContext::ReplyAuthor);

      // Names stand twice in their button from 2.0.102043 on. This is the one
      // that can be seen.
      let (context, path) = place("Alice", &["el", "el", "el", "el"], &[
         named("Alice"),
         NONE,
         NONE,
         named("Alice"),
         NONE,
         NONE,
         NONE,
         header,
         EL,
      ]);
      assert_eq!(context, WitTextContext::MessageAuthor);
      assert_eq!(path.last().unwrap(), "message-author-42");
      let (context, path) = place("Alice", &["el", "el", "el"], &[
         named("Alice"),
         named("Alice"),
         NONE,
         EL,
      ]);
      assert_eq!(context, WitTextContext::ReplyAuthor);
      assert_eq!(path.last().unwrap(), "el");
   }

   #[test]
   fn the_line_about_typing_tells_the_channel_and_the_server() {
      for (server, last) in [
         (120, vec![
            "chat-typing-channel:130",
            "chat-typing-guild:120",
         ]),
         // A direct message has no server.
         (0, vec!["chat-typing-channel:130"]),
      ] {
         let path = [
            (Some("chat-typing-channel"), Some(130)),
            (Some("chat-typing-guild"), Some(server)),
            (Some("typing-row"), None),
            (Some("{}/text"), Some(3)),
         ];
         let divs = [(Some("typing-row"), None)];
         let line = "Mia is typing...";
         with_test_ui_text(line, &path, &divs, TextContext::default(), |text| {
            let (context, path) = place_of(text, TextContext::default(), &AtomicBool::new(false));
            assert_eq!(context, WitTextContext::TypingBar);
            assert_eq!(path[..4], [
               "chat-typing-channel",
               "chat-typing-guild",
               "typing-row",
               "{}/text"
            ]);
            assert_eq!(path[4..], last);
         });
      }
   }

   #[test]
   fn a_notice_above_a_reply_is_no_name() {
      let named = |name| (Some("el"), Some(name));
      let twice = AtomicBool::new(false);
      let notice = "Original message was deleted";
      let context_of_notice =
         || place_in(&twice, notice, &["el", "el"], &[named(notice), NONE, EL]).0;
      // Where names stand once in their button, nothing tells them apart.
      for _ in 0..2 {
         assert_eq!(context_of_notice(), WitTextContext::ReplyAuthor);
      }
      let alice = [named("Alice"), named("Alice"), NONE, EL];
      let (context, _) = place_in(&twice, "Alice", &["el", "el", "el"], &alice);
      assert_eq!(context, WitTextContext::ReplyAuthor);
      assert_eq!(context_of_notice(), WitTextContext::Unknown);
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
         // In a button that says something else.
         ("Alice", &["el", "el", "el", "el"], &[
            named("Alice"),
            NONE,
            NONE,
            named("Ask Alice"),
            EL,
         ]),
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

   #[test]
   fn the_path_of_a_text_says_channel_and_message() {
      let path = [Some("chat-messages"), None, Some("msg"), Some("el")];
      let message = (Some("msg"), Some("chat-messages-13-42"), Some("Mia, hi"));
      let list = (Some("chat"), Some("chat-messages-list"), None);
      let plain = ["chat-messages", "msg", "el"];
      assert_eq!(
         path_with_message(&path, &[(None, None, None), message, list], Some(42)),
         ["chat-messages", "msg", "chat-messages-13-42", "el"]
      );
      assert_eq!(path_with_message(&path, &[list], None), plain);
      assert_eq!(path_with_message(&path, &[list], Some(0)), plain);
      assert_eq!(path_with_message(&path, &[list], Some(42)), [
         "chat-messages",
         "msg",
         "msg-42",
         "el"
      ]);
      let elsewhere = [Some("member"), Some("name")];
      assert_eq!(path_with_message(&elsewhere, &[message], Some(42)), [
         "member", "name"
      ]);
   }

   #[test]
   fn a_plugin_adds_to_what_the_one_before_it_has_written() {
      let divs = [(Some("msg"), None)];
      with_test_ui_text_runs(&["3:08 PM"], &[], &divs, TextContext::default(), |text| {
         let mut snap = UiTextSnapshot {
            matched_scope_idx: 0,
            text:              String::new(),
            context:           WitTextContext::Unknown,
            has_plain_color:   false,
            id_path:           Vec::new(),
            ancestor_divs:     1,
            runs:              Vec::new(),
         };
         read_text(&mut snap, text);
         let plugins = [(3, "first"), (1, "silent"), (4, "second")];
         ask_plugins(text, &mut snap, plugins.into_iter(), |plugin, seen| {
            assert_eq!(seen.runs.last().unwrap().end_byte as usize, seen.text.len());
            match (plugin, seen.matched_scope_idx, seen.text.as_str()) {
               ("first", 3, "3:08 PM") => vec![UiTextOp::SetText("3:08 PM, she/her".to_owned())],
               ("silent", 1, "3:08 PM, she/her") => Vec::new(),
               ("second", 4, was) => vec![UiTextOp::SetText(format!("{was}, new"))],
               other => panic!("{other:?}"),
            }
         });
         assert_eq!(text.text(), "3:08 PM, she/her, new");
         assert_eq!(snap.text, "3:08 PM, she/her, new");
      });
   }
}
