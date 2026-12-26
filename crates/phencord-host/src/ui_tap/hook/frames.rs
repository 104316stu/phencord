#![forbid(unsafe_code)]
//! Pure per-`Div` frame counters that assemble [`TextContext`] as the `Div`
//! stack opens and closes.

use phencord_themes::Color;

use super::reply::{
   REPLY_NONE,
   advance_reply_bar,
};
use crate::ui_tap::{
   anchors,
   table::{
      Hit,
      Learned,
      MAX_PARENT_LEVELS,
      Names,
      Table,
      id_key,
      path_key,
   },
   text::TextContext,
};

/// Layout counters for one open `Div` frame, kept free of raw GPUI pointers so
/// the state machine can be unit-tested directly against real Discord `Div`
/// sequences.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct FrameMeta {
   /// Child `Div`s laid out so far, the 1-based ordinal of the next child.
   pub(super) calls:                   u32,
   /// 1-based ordinal of this `Div` among its parent `Div`'s children (`0` for
   /// a pass root).
   pub(super) ordinal:                 u32,
   /// 1-based position across all parent `AnyElement` children (matching
   /// `parent.child_count`) for theme `:nth-child` / `:last-child`. Falls back
   /// to `ordinal` when child slots are unavailable.
   pub(super) child_index:             u32,
   /// Direct texts laid out inside this `Div` so far.
   pub(super) texts:                   u32,
   /// Byte length of the `member-avatar-*` label seen inside this `member`
   /// `Div`.
   pub(super) member_avatar_label_len: u16,
   /// Reply-bar state tracked on `el#BODY` (`REPLY_*`).
   pub(super) reply_bar:               u8,
   /// Whether this `Div` is the reply author `el` inside `el#BODY`.
   pub(super) reply_author:            bool,
   /// Whether this `Div`'s own element id name is `"el"`.
   pub(super) is_el:                   bool,
   /// Whether this `Div`'s own element id name is `"member"`.
   pub(super) is_member:               bool,
   /// Plugins whose text scope includes this `Div`.
   pub(super) scopes:                  u64,
   /// `Table::within_hits` bits active on this `Div` and inherited by its
   /// descendants.
   pub(super) within:                  u64,
   /// WASM `WasmUiTable::scope_hits` bits active on this `Div`.
   pub(super) wasm_scopes:             u64,
   /// WASM `WasmUiTable::within_hits` bits active on this `Div`.
   pub(super) wasm_within:             u64,
   /// Original non-pseudo child count of this `Div` captured before injecting
   /// `::before` / `::after`, for `:last-child` / `:nth-last-child`.
   pub(super) child_count:             u32,
   /// Effective `::text` / inherited container `color` from Sunbird element
   /// rules for text laid out inside this `Div`.
   pub(super) theme_text_color:        Option<Color>,
   /// Whether this frame counts toward sibling ordinals, `outer_depth`, and
   /// theme path matching (`false` for injected `::before` / `::after`).
   pub(super) counted:                 bool,
}

impl FrameMeta {
   /// Lightweight frame for an injected `::before` / `::after` pseudo-element:
   /// blocks host `theme_text_color` and plugin `scopes` during `after_text`
   /// without disturbing sibling ordinals or matching rules.
   pub(super) fn pseudo() -> Self {
      Self::default()
   }
}

/// Access to the pure [`FrameMeta`] inside either the hook's `Frame` or a test
/// stack of `FrameMeta`s.
pub(super) trait HasMeta {
   fn meta(&self) -> &FrameMeta;
   fn meta_mut(&mut self) -> &mut FrameMeta;
}

impl HasMeta for FrameMeta {
   fn meta(&self) -> &FrameMeta {
      self
   }

   fn meta_mut(&mut self) -> &mut FrameMeta {
      self
   }
}

/// Updates the enclosing stack for a child `Div` about to be laid out and
/// returns its initial [`FrameMeta`] (with `scopes` left `0` for the caller to
/// populate once scopes are resolved).
pub(super) fn enter_div<F: HasMeta>(
   stack: &mut [F],
   id_name: Option<&str>,
   automation: Option<&str>,
   label: Option<&str>,
   child_count: impl FnOnce() -> usize,
) -> FrameMeta {
   let is_el = id_name == Some("el");
   let is_member = anchors::is_member_row_anchor(id_name, automation);
   let mut ordinal = 0;
   let mut reply_author = false;
   let mut parent_scopes = 0;
   if let Some(parent) = stack.last_mut().map(HasMeta::meta_mut) {
      parent.calls += 1;
      ordinal = parent.calls;
      parent_scopes = parent.scopes;
      if parent.scopes != 0 && parent.is_el {
         reply_author = advance_reply_bar(
            &mut parent.reply_bar,
            parent.calls,
            is_el,
            label.is_some(),
            child_count,
         );
      }
   }
   if parent_scopes != 0
      && (id_name.is_some_and(|n| n.starts_with(anchors::MEMBER_AVATAR_PREFIX))
         || automation.is_some_and(|a| a.starts_with(anchors::MEMBER_AVATAR_PREFIX)))
   {
      if let Some(lbl) = label {
         if let Some(member) = stack
            .iter_mut()
            .rev()
            .take(3)
            .map(HasMeta::meta_mut)
            .find(|f| f.is_member)
         {
            member.member_avatar_label_len = u16::try_from(lbl.len()).unwrap_or(0);
         }
      }
   }
   FrameMeta {
      calls: 0,
      ordinal,
      child_index: ordinal,
      texts: 0,
      member_avatar_label_len: 0,
      reply_bar: REPLY_NONE,
      reply_author,
      is_el,
      is_member,
      scopes: 0,
      within: 0,
      wasm_scopes: 0,
      wasm_within: 0,
      child_count: 0,
      theme_text_color: None,
      counted: true,
   }
}

/// Resolves the 1-based theme child index from an optional matched child slot,
/// falling back to `ordinal` (`parent.calls`) when snapshotting was unavailable
/// or no slot matched.
pub(super) fn resolve_child_index(slot_ordinal: Option<usize>, ordinal: u32) -> u32 {
   slot_ordinal
      .and_then(|idx| u32::try_from(idx).ok())
      .unwrap_or(ordinal)
}

/// Advances the direct text count on the innermost open `Div` and builds the
/// [`TextContext`] for the text currently being laid out.
pub(super) fn next_text_context<F: HasMeta>(stack: &mut [F]) -> TextContext {
   let Some(top) = stack.last_mut().map(HasMeta::meta_mut) else {
      return TextContext::default();
   };
   top.texts = top.texts.saturating_add(1);
   let div_ordinal = top.ordinal;
   let text_ordinal = top.texts;
   let is_reply_author = top.reply_author;
   let member_avatar_label_len = stack
      .iter()
      .rev()
      .take(4)
      .map(HasMeta::meta)
      .find(|f| f.is_member)
      .map_or(0, |f| usize::from(f.member_avatar_label_len));
   TextContext {
      div_ordinal,
      text_ordinal,
      is_reply_author,
      member_avatar_label_len,
   }
}

/// Teaches the containers `hits` name, each as many levels up as its
/// `ParentOf`s say. Returns whether something new was learned.
pub(super) fn learn(
   learned: &mut Learned,
   table: &Table,
   up: &[Option<u64>],
   hits: &[Hit],
) -> bool {
   let mut new = false;
   for (level, key) in up.iter().enumerate() {
      let Some(key) = *key else {
         break;
      };
      let at: Vec<Hit> = hits
         .iter()
         .copied()
         .filter(|&h| table.levels(h) == level + 1)
         .collect();
      if !at.is_empty() {
         new |= learned.learn(key, &at);
      }
   }
   new
}

/// Keys of what is around a `Div` that Discord lays out in a pass of its own,
/// like the picture of an attachment. No frames are around it then, so they
/// come from the `ids` in its path, nearest first.
pub(super) fn keys_from_path<'n>(
   ids: impl Iterator<Item = (&'n str, Option<u64>)>,
) -> [Option<u64>; MAX_PARENT_LEVELS] {
   let mut up = [None; MAX_PARENT_LEVELS];
   for (slot, (name, number)) in up.iter_mut().zip(ids) {
      *slot = Some(id_key(name, number));
   }
   up
}

/// Text scopes a `Div` gets from around it: its parent's. A list row is laid
/// out in a pass of its own, without frames around it, so a pass root takes
/// them from the ids `around` it in its path.
pub(super) fn inherited_scopes<'n>(
   table: &Table,
   parent: Option<u64>,
   around: impl Iterator<Item = &'n str>,
   scratch: &mut Vec<Hit>,
) -> u64 {
   match parent {
      Some(scopes) => scopes,
      None => {
         around.fold(0, |mask, id| {
            let names = Names {
               id: Some(id),
               ..Names::default()
            };
            mask | table.scope_mask(names, scratch)
         })
      },
   }
}

/// Identity of an element across frames: its id, or for elements without one
/// the key of its parent and its position among the parent's children laid out
/// so far.
pub(super) fn element_key(id: Option<(&str, Option<u64>)>, parent: Option<(u64, u32)>) -> u64 {
   match (id, parent) {
      (Some((name, number)), _) => id_key(name, number),
      (None, Some((parent_key, ordinal))) => path_key(parent_key, ordinal),
      (None, None) => path_key(0, 0),
   }
}

/// Id of the name of a button in the bar over a message.
pub(super) const BAR_TEXT: &str = "bar-text-{}-{}";
/// Id of the element around the column a message is drawn in.
const MESSAGE: &str = "chat-visit-{}";
/// A button holds an icon and its texts, the bar has more in it.
const MAX_BUTTON_CHILDREN: u32 = 3;

/// Key of the bar over a message, from the key, child count and id of the
/// `Div`s around the name of one of its buttons, nearest first.
///
/// Discord draws the bar with more or fewer elements around it and its buttons,
/// so it is not a fixed number of levels up. The column of the message is not
/// the bar: what is put in there stays without the mouse over it.
pub(super) fn message_bar<'n>(
   around: impl Iterator<Item = (u64, u32, Option<&'n str>)>,
) -> Option<u64> {
   let mut around = around.peekable();
   while let Some((key, children, _)) = around.next() {
      let &(.., outer) = around.peek()?;
      if outer == Some(MESSAGE) {
         return None;
      }
      if children > MAX_BUTTON_CHILDREN {
         return Some(key);
      }
   }
   None
}

/// Depths in a `Div`'s id path of the components between it and the nearest
/// `Div` with an id around it, whose path is `outer` ids long; none without
/// such a `Div`.
pub(super) fn wrapper_depths(len: usize, outer: Option<usize>) -> std::ops::Range<usize> {
   match outer {
      Some(from) if from < len => from..len - 1,
      _ => 0..0,
   }
}
