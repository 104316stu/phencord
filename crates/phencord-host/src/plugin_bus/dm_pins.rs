//! The pinned direct messages of `pinDms`, and the list as it is shown with
//! them. The hooks are in `dm_pins_hooks`.
//!
//! Discord's own order stays as it is. What reads the list gets a copy with the
//! pinned ones on top, category by category.

use std::{
   collections::{
      HashMap,
      VecDeque,
   },
   sync::{
      Arc,
      Mutex,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use serde::Deserialize;

pub(crate) const PIN_DMS_PLUGIN_ID: &str = "pinDms";
pub(crate) const PIN_DMS_PANEL_ID: &str = "pinDmsOrder";

/// Copies kept around. Discord uses one within a frame at the longest, and only
/// a change of the list or of the pins makes a new one.
const MAX_KEPT: usize = 32;

#[derive(Deserialize)]
struct Snapshot {
   custom:     bool,
   categories: Vec<Category>,
}

#[derive(Deserialize)]
struct Category {
   channels: Vec<String>,
}

/// Where a pinned channel belongs: its category, and its place in there.
type Place = (usize, usize);

#[derive(Debug, Default, PartialEq, Eq)]
struct Pins {
   /// In the order of the plugin, not in that of the last messages.
   custom: bool,
   places: HashMap<u64, Place>,
}

struct Shown {
   discord: Box<[u64]>,
   pins:    Arc<Pins>,
   list:    Box<[u64]>,
}

static PINS: RwLock<Option<Arc<Pins>>> = RwLock::new(None);
/// Whether `PINS` is set, for the hooks.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The latest at the back.
static SHOWN: Mutex<VecDeque<Shown>> = Mutex::new(VecDeque::new());

/// Whether the plugin is on.
pub(crate) fn is_active() -> bool {
   ACTIVE.load(Ordering::Acquire)
}

fn set(pins: Option<Pins>) {
   ACTIVE.store(pins.is_some(), Ordering::Release);
   *PINS.write().unwrap_or_else(PoisonError::into_inner) = pins.map(Arc::new);
   super::dm_pins_hooks::refresh_if_attached();
}

/// Takes the order from the plugin. A broken one changes nothing.
pub(crate) fn set_dm_pins(snapshot_json: &str) -> bool {
   let Ok(snapshot) = serde_json::from_str::<Snapshot>(snapshot_json) else {
      return false;
   };
   let mut places = HashMap::new();
   for (category, Category { channels }) in snapshot.categories.iter().enumerate() {
      for (at, id) in channels.iter().enumerate() {
         if let Ok(id) = id.parse() {
            places.entry(id).or_insert((category, at));
         }
      }
   }
   set(Some(Pins {
      custom: snapshot.custom,
      places,
   }));
   true
}

pub(crate) fn clear_dm_pins() {
   if is_active() {
      set(None);
   }
}

/// `ids` with the pinned ones first, `None` when none of them is pinned.
fn arrange(ids: &[u64], pins: &Pins) -> Option<Box<[u64]>> {
   let mut pinned: Vec<(Place, usize)> = ids
      .iter()
      .enumerate()
      .filter_map(|(at, id)| Some((*pins.places.get(id)?, at)))
      .collect();
   if pinned.is_empty() {
      return None;
   }
   if pins.custom {
      pinned.sort_unstable();
   } else {
      pinned.sort_unstable_by_key(|&((category, _), at)| (category, at));
   }
   let others = ids.iter().filter(|id| !pins.places.contains_key(id));
   Some(
      pinned
         .iter()
         .map(|&(_, at)| ids[at])
         .chain(others.copied())
         .collect(),
   )
}

/// The list to show in place of `ids`, as an address and a length, or `None`
/// for `ids` itself. It stays valid while the next [`MAX_KEPT`] lists are made.
pub(super) fn shown_list(ids: &[u64]) -> Option<(*const u64, usize)> {
   if !is_active() {
      return None;
   }
   let pins = PINS
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()
      .filter(|pins| !pins.places.is_empty())?;
   let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
   let known = shown
      .iter()
      .rev()
      .find(|known| Arc::ptr_eq(&known.pins, &pins) && *known.discord == *ids);
   if let Some(known) = known {
      return Some((known.list.as_ptr(), known.list.len()));
   }
   let list = arrange(ids, &pins)?;
   // The contents of a box stay where they are when the box is moved.
   let at = (list.as_ptr(), list.len());
   if shown.len() >= MAX_KEPT {
      shown.pop_front();
   }
   shown.push_back(Shown {
      discord: ids.into(),
      pins,
      list,
   });
   Some(at)
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   set(None);
   SHOWN.lock().unwrap_or_else(PoisonError::into_inner).clear();
}
