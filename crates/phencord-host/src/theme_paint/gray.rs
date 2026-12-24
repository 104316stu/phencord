#![forbid(unsafe_code)]

//! Pictures in deleted messages are grey until the mouse is on them, as with
//! Vencord's `MessageLogger`. GPUI paints a picture grey or not, so there is no
//! fading in between.

use std::{
   collections::HashSet,
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

/// Element id of a message, with the message as its number.
const ROW: &str = "msg";
const MAX_MARKED: usize = 4_096;
const MAX_PAINTED: usize = 64;

/// Whether [`MARKED`] has any; read for every picture that is painted.
static ANY: AtomicBool = AtomicBool::new(false);
static MARKED: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
/// Where grey ones were painted lately, and whether the mouse was on them.
static PAINTED: Mutex<Vec<([f32; 4], bool)>> = Mutex::new(Vec::new());

/// Notes how a message is drawn. True for the first one that is marked.
pub(crate) fn mark(message: u64, deleted: bool) -> bool {
   if !deleted && !ANY.load(Ordering::Relaxed) {
      return false;
   }
   let mut marked = MARKED.lock().unwrap_or_else(PoisonError::into_inner);
   let ids = marked.get_or_insert_default();
   if !deleted {
      ids.remove(&message);
   } else if ids.len() < MAX_MARKED || ids.contains(&message) {
      ids.insert(message);
   }
   !ANY.swap(!ids.is_empty(), Ordering::Relaxed) && deleted
}

pub(crate) fn any() -> bool {
   ANY.load(Ordering::Relaxed)
}

/// Whether the message is marked as deleted.
pub(crate) fn is_marked(message: u64) -> bool {
   any() && {
      let marked = MARKED.lock().unwrap_or_else(PoisonError::into_inner);
      marked.as_ref().is_some_and(|ids| ids.contains(&message))
   }
}

/// Whether a picture with these corners is round: people and servers are.
fn is_round([_, _, width, height]: [f32; 4], corners: [f32; 4]) -> bool {
   let half = width.min(height) / 2.0;
   corners.iter().all(|&corner| corner >= half - 0.5)
}

fn is_on([x, y, width, height]: [f32; 4], [at_x, at_y]: [f32; 2]) -> bool {
   (x..x + width).contains(&at_x) && (y..y + height).contains(&at_y)
}

/// Whether a picture belongs to a deleted message; `path` has the
/// ids of the elements around it, the outermost first.
fn is_deleted<'a>(path: impl Iterator<Item = (&'a str, Option<u64>)>) -> bool {
   let mut inside = false;
   for (name, number) in path {
      if name == ROW {
         inside = number.is_some_and(is_marked);
      } else if inside && name.to_ascii_lowercase().contains("avatar") {
         return false;
      }
   }
   inside
}

/// Whether to paint the picture at `bounds` (left, top, width, height) grey,
/// `mouse` tells where the mouse is.
pub(super) fn is_gray<'a>(
   bounds: [f32; 4],
   corners: [f32; 4],
   path: impl Iterator<Item = (&'a str, Option<u64>)>,
   mouse: impl FnOnce() -> Option<[f32; 2]>,
) -> bool {
   if is_round(bounds, corners) || !is_deleted(path) {
      return false;
   }
   let hovered = mouse().is_some_and(|mouse| is_on(bounds, mouse));
   let mut painted = PAINTED.lock().unwrap_or_else(PoisonError::into_inner);
   painted.retain(|(known, _)| *known != bounds);
   if painted.len() == MAX_PAINTED {
      painted.remove(0);
   }
   painted.push((bounds, hovered));
   !hovered
}

/// The mouse moved: a picture it went onto or away from is painted anew.
/// Places from before scrolling only cost one more frame.
fn moved(mouse: [f32; 2]) -> bool {
   let mut painted = PAINTED.lock().unwrap_or_else(PoisonError::into_inner);
   let changed = painted
      .iter()
      .any(|&(bounds, hovered)| is_on(bounds, mouse) != hovered);
   if changed {
      painted.clear();
   }
   changed
}

/// Called for each move of the mouse over Discord's window.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn mouse_moved() {
   if any() && crate::actions::mouse().is_some_and(moved) {
      crate::ui_tap::request_refresh();
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   /// One test, since the state is shared.
   #[test]
   fn pictures_of_deleted_messages_are_gray_until_hovered() {
      let bounds = [100.0, 200.0, 300.0, 150.0];
      let gray = |message: u64, inner: &'static str, corners: f32, mouse| {
         let path = [("chat", None), (ROW, Some(message)), (inner, None)];
         is_gray(bounds, [corners; 4], path.into_iter(), || mouse)
      };
      assert!(!mark(7, false) && !any());
      assert!(mark(7, true), "the first one");
      assert!(!mark(8, true) && any());
      assert!(is_marked(7) && !is_marked(9));
      assert!(gray(7, "picture", 8.0, None));
      assert!(gray(7, "picture", 8.0, Some([99.0, 210.0])));
      assert!(!gray(9, "picture", 8.0, None), "not deleted");
      assert!(!gray(7, "message-avatar-1", 8.0, None));
      assert!(!gray(7, "picture", 75.0, None), "round");

      assert!(!moved([50.0, 50.0]), "still outside");
      assert!(moved([100.0, 200.0]));
      assert!(!moved([50.0, 50.0]), "forgotten until painted again");
      assert!(!gray(7, "picture", 8.0, Some([100.0, 200.0])));
      assert!(!moved([399.0, 349.0]), "still on it");
      assert!(moved([400.0, 349.0]));

      mark(7, false);
      assert!(!gray(7, "picture", 8.0, None));
      mark(8, false);
      assert!(!any());
      assert!(mark(7, true), "the first one again");
      mark(7, false);
   }
}
