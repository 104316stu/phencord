//! [`UiText`]: a text Discord just prepared for layout, as `on_ui_text` sees it.

mod old_edits;
mod split;

use std::marker::PhantomData;

pub(super) use old_edits::{
   dim_old_edits,
   enter_message,
   message_of,
};

use super::{
   TapSyms,
   alloc::{
      drop_shared_string,
      owned_shared_string,
   },
   node::{
      AncestorInfo,
      Ancestors,
   },
   raw::{
      IdPath,
      shared_str,
   },
};
use crate::plugins::api::{
   UiColor,
   UiTarget,
};

/// The runs `Vec<TextRun>` (`cap`, `ptr`, `len`) of a text model
/// (`UiTapSigs::text_model_rva`) and the text right behind it.
const MODEL_RUNS_PTR_OFF: usize = 8;
const MODEL_RUNS_LEN_OFF: usize = 0x10;
const MODEL_TEXT_OFF: usize = 0x18;
/// Where they start in the model, right behind a `TextStyle` of `0xc8` bytes.
/// In Discord 2.0.101081 the model has a tag word in front of that,
/// [`find_runs`] tells whether it does.
const RUNS_OFFS: [usize; 2] = [0xC8, 0xD0];
/// `TextRun`: colour (`Hsla`) at 0, byte length at 0x40.
const RUN_SIZE: usize = 0x90;
const RUN_COLOR_OFF: usize = 0;
const RUN_LEN_OFF: usize = 0x40;
/// Runs Phencord rewrites at most; real texts have a handful.
const MAX_RUNS: usize = 4096;

/// Per-frame layout context of the `Div` immediately enclosing a [`UiText`],
/// captured from the `Div` stack without re-walking siblings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextContext {
   /// 1-based ordinal of the enclosing `Div` among its parent `Div`'s laid-out
   /// `Div` children.
   pub div_ordinal:             u32,
   /// 1-based ordinal of this text among texts laid out directly inside its
   /// enclosing `Div`.
   pub text_ordinal:            u32,
   /// Whether the enclosing `Div` matched the reply-bar author slot under
   /// `el#BODY` (also set on 5-child slash-command invokers under
   /// `executed-command-line-*`, so callers pair it with the reply-bar path
   /// `…/{}/reveal/el/el`).
   pub is_reply_author:         bool,
   /// Byte length of the `member-avatar-*` label seen inside the enclosing
   /// `member` `Div` (`0` if none was seen).
   pub member_avatar_label_len: usize,
}

/// A text right before Discord lays it out. Valid only inside `on_ui_text`.
/// Every change applies at once, so the next plugin sees it.
pub struct UiText<'a> {
   model:     *mut u8,
   ancestors: Ancestors<'a>,
   context:   TextContext,
   _frame:    PhantomData<&'a mut u8>,
}

// Plugin API: not every part has a consumer plugin yet.
#[allow(dead_code)]
impl<'a> UiText<'a> {
   /// # Safety
   /// `model` must come from [`find_runs`] on a text model used by nobody else
   /// for `'a`, `ancestors` be live `Interactivity`s of the `Div`s around it
   /// and `path` the live id path of the nearest of them with an id.
   pub(super) unsafe fn new(
      model: *mut u8,
      syms: &'static TapSyms,
      ancestors: &'a [*mut u8],
      path: Option<IdPath>,
      context: TextContext,
   ) -> Self {
      Self {
         model,
         // SAFETY: forwarded contract.
         ancestors: unsafe { Ancestors::new(ancestors, path, syms) },
         context,
         _frame: PhantomData,
      }
   }

   pub fn text(&self) -> &str {
      // SAFETY: `model` holds an initialised text (see `new`).
      unsafe { shared_str(self.model.add(MODEL_TEXT_OFF)) }.unwrap_or("")
   }

   /// Number of the nearest enclosing element whose id is called `id_name`, for
   /// example the message id from `msg`.
   pub fn ancestor_number(&self, id_name: &str) -> Option<u64> {
      self.ancestors.number(id_name)
   }

   /// Nearest enclosing `automation_id` starting with `prefix`.
   pub fn ancestor_automation_id(&self, prefix: &str) -> Option<&str> {
      self.ancestors.automation_id(prefix)
   }

   /// Enclosing `Div` identifiers including `automation_id`.
   pub fn ancestor_infos(&self) -> impl Iterator<Item = AncestorInfo<'_>> + '_ {
      self.ancestors.ancestor_infos()
   }

   /// Extracts a snowflake ID from enclosing `Div` / `GlobalElementId` prefixes
   /// with optional legacy `ElementId::NamedInteger` fallback.
   pub fn ancestor_snowflake(
      &self,
      prefixes: &[&str],
      legacy_named_int: Option<&str>,
   ) -> Option<u64> {
      self.ancestors.snowflake(prefixes, legacy_named_int)
   }

   /// Enclosing Discord message snowflake ID (`2.0.101686` `message-row-*` /
   /// `message-header-*` / `message-author-*` / `message-content-*` /
   /// `chat-row-*`, with legacy `2.0.101081` `NamedInteger("msg", id)`
   /// fallback).
   pub fn ancestor_message_id(&self) -> Option<u64> {
      self.ancestors.message_id()
   }

   /// Enclosing Discord member snowflake ID (`2.0.101686` `member-row-*` /
   /// `member-styled-name-*` / `member-avatar-*`, with legacy `2.0.101081`
   /// `NamedInteger("member", id)` fallback).
   pub fn ancestor_member_id(&self) -> Option<u64> {
      self.ancestors.member_id()
   }

   /// Accessibility label of the nearest enclosing element whose id is called
   /// `id_name`.
   pub fn ancestor_label(&self, id_name: &str) -> Option<&str> {
      self.ancestors.label(id_name)
   }

   /// Whether an enclosing element is picked by `target`.
   pub fn has_ancestor(&self, target: UiTarget) -> bool {
      self.ancestors.any(target)
   }

   /// Id name of the nearest enclosing element with an id, `member` for a text
   /// right inside `member#<user id>`.
   pub fn nearest_id(&self) -> Option<&str> {
      self.ancestors.nearest_id()
   }

   /// Element id names along the nearest enclosing id path, from root to
   /// nearest (`None` for unnamed ids such as `view:…`).
   pub fn id_path(&self) -> impl DoubleEndedIterator<Item = Option<&str>> + ExactSizeIterator + '_ {
      self.ancestors.id_path()
   }

   /// Enclosing `Div` frames from nearest to outermost as `(id_name, label)`.
   /// Lazy: reads `Interactivity` pointers only as iterated.
   pub fn ancestor_divs(&self) -> impl Iterator<Item = (Option<&str>, Option<&str>)> + '_ {
      self.ancestors.div_chain()
   }

   /// Layout context captured from the `Div` stack for this text.
   pub fn context(&self) -> TextContext {
      self.context
   }

   /// Whether the whole text is drawn in the theme's plain text colours, as
   /// Discord draws a name without a role colour.
   pub fn has_plain_color(&self) -> bool {
      self.drawn_in(&crate::theme_hook::plain_text_colors())
   }

   /// Whether every run is drawn in one of `colors`.
   fn drawn_in(&self, colors: &[[f32; 4]]) -> bool {
      let Some((ptr, n)) = self.raw_runs() else {
         return false;
      };
      (0..n).all(|i| {
         // SAFETY: `ptr` points at `n` initialised `TextRun`s.
         let have = unsafe {
            ptr.add(i * RUN_SIZE + RUN_COLOR_OFF)
               .cast::<[f32; 4]>()
               .read_unaligned()
         };
         colors.iter().any(|&c| same_color(have, c))
      })
   }

   fn raw_runs(&self) -> Option<(*mut u8, usize)> {
      // SAFETY: `model` is an initialised model (see `new`).
      let (ptr, len) = unsafe {
         (
            self
               .model
               .add(MODEL_RUNS_PTR_OFF)
               .cast::<*mut u8>()
               .read_unaligned(),
            self
               .model
               .add(MODEL_RUNS_LEN_OFF)
               .cast::<usize>()
               .read_unaligned(),
         )
      };
      (!ptr.is_null() && (1..=MAX_RUNS).contains(&len)).then_some((ptr, len))
   }

   fn run_lens(&self) -> Option<Vec<usize>> {
      let (ptr, n) = self.raw_runs()?;
      // SAFETY: `ptr` points at `n` initialised `TextRun`s.
      Some(
         (0..n)
            .map(|i| unsafe {
               ptr.add(i * RUN_SIZE + RUN_LEN_OFF)
                  .cast::<usize>()
                  .read_unaligned()
            })
            .collect(),
      )
   }

   /// Number of existing `TextRun`s in this text (`0` when unavailable).
   pub fn runs(&self) -> usize {
      self.raw_runs().map_or(0, |(_, n)| n)
   }

   /// Returns bounded `(run_index, start_byte, end_byte, color_rgba)` spans for
   /// existing runs lying on UTF-8 character boundaries.
   pub(super) fn run_spans(&self, max_runs: usize) -> Vec<(u32, u32, u32, Option<u32>)> {
      let Some((ptr, n)) = self.raw_runs() else {
         return Vec::new();
      };
      let text = self.text();
      let limit = n.min(max_runs);
      let mut out = Vec::with_capacity(limit);
      let mut start = 0usize;
      for i in 0..limit {
         // SAFETY: `ptr` points at `n` initialized `TextRun`s and `i < limit <=
         // n`.
         let (len, hsla) = unsafe {
            let base = ptr.add(i * RUN_SIZE);
            (
               base.add(RUN_LEN_OFF).cast::<usize>().read_unaligned(),
               base.add(RUN_COLOR_OFF).cast::<[f32; 4]>().read_unaligned(),
            )
         };
         let Some(end) = start.checked_add(len) else {
            break;
         };
         if end > text.len() || !text.is_char_boundary(end) {
            break;
         }
         let color_rgba = crate::theme_hook::hsla_to_rgb_u32(hsla).map(|rgb| {
            let alpha = (hsla[3].clamp(0.0, 1.0) * 255.0).round() as u32;
            (rgb << 8) | alpha
         });
         out.push((
            u32::try_from(i).unwrap_or(u32::MAX),
            u32::try_from(start).unwrap_or(u32::MAX),
            u32::try_from(end).unwrap_or(u32::MAX),
            color_rgba,
         ));
         start = end;
      }
      out
   }

   /// Byte range within [`UiText::text`] covered by existing run `index`.
   /// Returns `None` if `index` is out of bounds or run lengths do not lie on
   /// UTF-8 character boundaries.
   pub fn run_range(&self, index: usize) -> Option<std::ops::Range<usize>> {
      let lens = self.run_lens()?;
      if index >= lens.len() {
         return None;
      }
      let text = self.text();
      let mut start = 0usize;
      for (i, &len) in lens.iter().enumerate() {
         let end = start.checked_add(len)?;
         if end > text.len() || !text.is_char_boundary(end) {
            return None;
         }
         if i == index {
            return Some(start..end);
         }
         start = end;
      }
      None
   }

   /// Colours existing run `index` without splitting or resizing runs.
   pub fn set_run_color(&mut self, index: usize, color: UiColor) -> bool {
      let Some((ptr, n)) = self.raw_runs() else {
         return false;
      };
      if index >= n {
         return false;
      }
      let hsla = crate::gpui::ui_color(color);
      // SAFETY: `ptr` points at `n` initialised `TextRun`s (`stride = RUN_SIZE
      // = 0x90`, `Hsla` colour at `+0`) owned by the model, and `index < n`.
      unsafe {
         ptr.add(index * RUN_SIZE + RUN_COLOR_OFF)
            .cast::<[f32; 4]>()
            .write_unaligned(hsla);
      }
      true
   }

   /// Replaces text and run lengths together; the runs must cover the new text
   /// exactly.
   fn replace(&mut self, text: &str, lens: &[usize]) -> bool {
      let Some((ptr, n)) = self.raw_runs() else {
         return false;
      };
      if lens.len() != n || lens.iter().sum::<usize>() != text.len() {
         return false;
      }
      let Some(ss) = owned_shared_string(text) else {
         return false;
      };
      // SAFETY: the model owns its text and its `n` runs; the old text is
      // dropped exactly once and replaced by one Discord's allocator owns.
      unsafe {
         let slot = self.model.add(MODEL_TEXT_OFF);
         drop_shared_string(slot);
         slot.cast::<crate::gpui::SharedString>().write_unaligned(ss);
         for (i, len) in lens.iter().enumerate() {
            ptr.add(i * RUN_SIZE + RUN_LEN_OFF)
               .cast::<usize>()
               .write_unaligned(*len);
         }
      }
      true
   }

   /// Replaces the whole text. With several differently styled runs those at
   /// the end that stay the same keep their words, the other styles are spread
   /// over the rest in proportion; returns `false` (and changes nothing) when
   /// that is impossible.
   pub fn set_text(&mut self, text: &str) -> bool {
      let Some(lens) = self.run_lens() else {
         return false;
      };
      if lens.iter().sum::<usize>() != self.text().len() {
         return false;
      }
      match runs_of_changed(&lens, self.text(), text) {
         Some(new) => self.replace(text, &new),
         None => false,
      }
   }

   /// Adds text at the end, in the style of the last run.
   pub fn append(&mut self, suffix: &str) -> bool {
      let Some(mut lens) = self.run_lens() else {
         return false;
      };
      let joined = format!("{}{suffix}", self.text());
      if let Some(last) = lens.last_mut() {
         *last += suffix.len();
      }
      self.replace(&joined, &lens)
   }

   /// Adds text at the start, in the style of the first run.
   pub fn prepend(&mut self, prefix: &str) -> bool {
      let Some(mut lens) = self.run_lens() else {
         return false;
      };
      let joined = format!("{prefix}{}", self.text());
      lens[0] += prefix.len();
      self.replace(&joined, &lens)
   }

   /// Colours the whole text.
   pub fn set_color(&mut self, color: UiColor) -> bool {
      let Some((ptr, n)) = self.raw_runs() else {
         return false;
      };
      let hsla = crate::gpui::ui_color(color);
      for i in 0..n {
         // SAFETY: `ptr` points at `n` initialised `TextRun`s owned by the
         // model.
         unsafe {
            ptr.add(i * RUN_SIZE + RUN_COLOR_OFF)
               .cast::<[f32; 4]>()
               .write_unaligned(hsla);
         }
      }
      true
   }
}

/// What the text model builder takes over from its arguments: a `SharedString`
/// and an `Option<Vec<TextRun>>`.
#[derive(Clone, Copy)]
pub(super) struct BuilderArgs {
   text: [u64; 3],
   runs: [u64; 3],
}

impl BuilderArgs {
   /// # Safety
   /// `text` and `runs` must be the arguments of a call that has not begun.
   pub(super) unsafe fn read(text: *const u8, runs: *const u8) -> Self {
      // SAFETY: per the contract both hold three words.
      unsafe {
         Self {
            text: text.cast::<[u64; 3]>().read_unaligned(),
            runs: runs.cast::<[u64; 3]>().read_unaligned(),
         }
      }
   }
}

/// Finds the runs and the text in a `model` the builder filled from `args`.
/// Returns `None` when they are not where any known Discord keeps them.
///
/// # Safety
/// `model` must be a text model the original builder just filled.
pub(super) unsafe fn find_runs(model: *mut u8, args: &BuilderArgs) -> Option<*mut u8> {
   RUNS_OFFS.into_iter().find_map(|off| {
      // SAFETY: a model is larger than the six words behind either offset.
      let (at, [runs, text]) = unsafe {
         let at = model.add(off);
         (at, at.cast::<[[u64; 3]; 2]>().read_unaligned())
      };
      // Without runs the builder makes one for the whole text.
      let one_run = matches!(runs, [1, ptr, 1] if ptr != 0);
      (text == args.text && (runs == args.runs || one_run)).then_some(at)
   })
}

/// Applies an arbitrary GPUI HSLA color (`[h, s, l, a]`) to every run in
/// `model`.
///
/// # Safety
/// `model` must come from [`find_runs`] on a live text model.
pub(super) unsafe fn apply_text_color(model: *mut u8, hsla: [f32; 4]) -> bool {
   if model.is_null() {
      return false;
   }
   // SAFETY: `model` holds `Vec<TextRun>` `(ptr, len)` at `MODEL_RUNS_PTR_OFF`
   // / `MODEL_RUNS_LEN_OFF` (see `find_runs`).
   let (ptr, len) = unsafe {
      (
         model
            .add(MODEL_RUNS_PTR_OFF)
            .cast::<*mut u8>()
            .read_unaligned(),
         model
            .add(MODEL_RUNS_LEN_OFF)
            .cast::<usize>()
            .read_unaligned(),
      )
   };
   if ptr.is_null() || !(1..=MAX_RUNS).contains(&len) {
      return false;
   }
   for i in 0..len {
      // SAFETY: `ptr` points at `len` initialized `TextRun`s owned by `model`.
      unsafe {
         ptr.add(i * RUN_SIZE + RUN_COLOR_OFF)
            .cast::<[f32; 4]>()
            .write_unaligned(hsla);
      }
   }
   true
}

/// New run lengths for `new` in place of `old`. The runs at the end that say
/// the same in both stay, as " are typing..." does when names come before it.
fn runs_of_changed(lens: &[usize], old: &str, new: &str) -> Option<Vec<usize>> {
   let mut same = 0;
   let kept = lens
      .iter()
      .skip(1)
      .rev()
      .take_while(|&&len| {
         let end = old.get(old.len() - same - len..);
         let stays = end.is_some_and(|end| new.len() > end.len() && new.ends_with(end));
         same += if stays { len } else { 0 };
         stays
      })
      .count();
   let (changed, kept) = lens.split_at(lens.len() - kept);
   let mut out = spread_runs(changed, &new[..new.len() - same])?;
   out.extend(kept);
   Some(out)
}

/// New run lengths for `text` that keep the old proportions, every run at least
/// one character and every boundary on a character boundary.
fn spread_runs(old: &[usize], text: &str) -> Option<Vec<usize>> {
   let total: usize = old.iter().sum();
   match old.len() {
      0 => return None,
      1 => return Some(vec![text.len()]),
      _ if total == 0 => return None,
      _ => {},
   }
   let mut out = Vec::with_capacity(old.len());
   let (mut prev, mut cum) = (0usize, 0usize);
   for (i, len) in old.iter().enumerate() {
      cum += len;
      let end = if i + 1 == old.len() {
         text.len()
      } else {
         let mut cut = (cum as u128 * text.len() as u128 / total as u128) as usize;
         cut = cut.max(next_char(text, prev)?);
         while !text.is_char_boundary(cut) {
            cut += 1;
         }
         cut
      };
      if end <= prev || end > text.len() {
         return None;
      }
      out.push(end - prev);
      prev = end;
   }
   Some(out)
}

/// Colours equal up to rounding; the hue does not count for greys.
fn same_color(a: [f32; 4], b: [f32; 4]) -> bool {
   const EPS: f32 = 0.002;
   let close = |x: f32, y: f32| (x - y).abs() <= EPS;
   let hue = close(a[0], b[0]) || (a[0] - b[0]).abs() >= 1.0 - EPS || (a[1] <= EPS && b[1] <= EPS);
   hue && close(a[1], b[1]) && close(a[2], b[2]) && close(a[3], b[3])
}

/// The first character boundary after `at`, if `at` is not the end.
fn next_char(text: &str, at: usize) -> Option<usize> {
   text.get(at..)?.chars().next().map(|c| at + c.len_utf8())
}

#[cfg(test)] mod tests;
