//! Where plugin rows go among Discord's own rows of a context menu.

use super::registry::normalize_menu_label;
use crate::plugins::api::menus::MenuPlace;

/// What is known about one of Discord's own rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct RowInfo {
   pub(super) id:        Option<String>,
   /// The label as [`normalize_menu_label`] gives it.
   pub(super) label:     Option<String>,
   pub(super) separator: bool,
}

/// One row of the finished menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Entry {
   /// Discord's row of this index.
   Native(usize),
   /// The plugin row of this index.
   Ours(usize),
}

/// The order of Discord's `rows` together with one plugin row for each of
/// `places`. Plugin rows of the same place keep their order.
pub(super) fn arrange<'a>(
   rows: &[RowInfo],
   places: impl IntoIterator<Item = &'a MenuPlace>,
) -> Vec<Entry> {
   let before: Vec<usize> = places.into_iter().map(|p| row_below(rows, p)).collect();
   let mut out = Vec::with_capacity(rows.len() + before.len());
   for native in 0..=rows.len() {
      let ours = before.iter().enumerate().filter(|&(_, &at)| at == native);
      out.extend(ours.map(|(ours, _)| Entry::Ours(ours)));
      if native < rows.len() {
         out.push(Entry::Native(native));
      }
   }
   out
}

/// Takes Discord's rows with these ids out of `order`, and the separators that
/// have nothing left to separate.
pub(super) fn leave_out(order: Vec<Entry>, rows: &[RowInfo], ids: &[String]) -> Vec<Entry> {
   if ids.is_empty() {
      return order;
   }
   let is_line = |entry: &Entry| matches!(*entry, Entry::Native(n) if rows[n].separator);
   let is_left_out = |entry: &Entry| {
      let Entry::Native(n) = *entry else {
         return false;
      };
      rows[n].id.as_ref().is_some_and(|id| ids.contains(id))
   };
   let mut out: Vec<Entry> = Vec::with_capacity(order.len());
   for entry in order.into_iter().filter(|entry| !is_left_out(entry)) {
      if !is_line(&entry) || out.last().is_some_and(|last| !is_line(last)) {
         out.push(entry);
      }
   }
   out.pop_if(|last| is_line(last));
   out
}

/// The index of Discord's row that follows a plugin row of this place.
fn row_below(rows: &[RowInfo], place: &MenuPlace) -> usize {
   let found = match place {
      MenuPlace::End => return rows.len(),
      MenuPlace::BeforeLastGroup => None,
      MenuPlace::Before(anchors) => find(rows, anchors),
      MenuPlace::After(anchors) => find(rows, anchors).map(|at| at + 1),
      MenuPlace::GroupEnd(anchors) => {
         find(rows, anchors).map(|at| {
            let below = rows.iter().skip(at).position(|r| r.separator);
            below.map_or(rows.len(), |n| at + n)
         })
      },
   };
   found
      .or_else(|| rows.iter().rposition(|r| r.separator))
      .unwrap_or(rows.len())
}

fn find(rows: &[RowInfo], anchors: &[String]) -> Option<usize> {
   anchors.iter().find_map(|anchor| {
      match anchor.strip_prefix('=') {
         Some(label) => {
            let label = normalize_menu_label(label);
            rows.iter().position(|r| r.label.as_ref() == Some(&label))
         },
         None => rows.iter().position(|r| r.id.as_ref() == Some(anchor)),
      }
   })
}
