//! Submenus of plugin rows.
//!
//! Discord asks for the rows of a submenu each time it needs them: through an
//! `Rc<dyn Fn(&mut App) -> Vec<MenuItem>>` in Pipeline 1, and through an
//! `Rc<dyn Fn(&mut Window, &mut App) -> Menu>` in Pipeline 2. The rows then
//! belong to Discord, which drops them with its own code: every call makes new
//! ones.

use std::{
   collections::BTreeMap,
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::{
      Mutex,
      MutexGuard,
      PoisonError,
   },
};

use super::{
   hosted::{
      self,
      RawMenu,
   },
   layout::{
      self,
      BuiltAppMenuItem,
      MenuActionPayload,
   },
   registry::{
      self,
      PreparedMenuItem,
   },
};
use crate::plugins::api::menus::{
   MenuItemSpec,
   MenuTarget,
};

const MAX_LIVE_SUBMENUS: usize = 1024;
const MAX_ROWS: usize = 32;

#[derive(Clone)]
struct Submenu {
   plugin_id: &'static str,
   target:    MenuTarget,
   rows:      Vec<MenuItemSpec>,
}

static SUBMENUS: Mutex<BTreeMap<u64, Submenu>> = Mutex::new(BTreeMap::new());

fn submenus() -> MutexGuard<'static, BTreeMap<u64, Submenu>> {
   SUBMENUS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps the rows of a submenu until Discord drops the row it belongs to.
pub(super) fn insert(
   slot_id: u64,
   plugin_id: &'static str,
   target: MenuTarget,
   rows: Vec<MenuItemSpec>,
) {
   let mut all = submenus();
   while all.len() >= MAX_LIVE_SUBMENUS {
      all.pop_first();
   }
   all.insert(slot_id, Submenu {
      plugin_id,
      target,
      rows,
   });
}

pub(super) fn release(slot_id: u64) -> bool {
   submenus().remove(&slot_id).is_some()
}

pub(super) fn remove_plugin(plugin_id: &'static str) {
   submenus().retain(|_, s| s.plugin_id != plugin_id);
}

/// The rows of a submenu, each with a click slot of its own.
fn expand(slot_id: u64) -> Vec<PreparedMenuItem> {
   let Some(submenu) = submenus().get(&slot_id).cloned() else {
      return Vec::new();
   };
   submenu
      .rows
      .into_iter()
      .take(MAX_ROWS)
      .map(|row| registry::prepare_row(submenu.plugin_id, &submenu.target, row))
      .collect()
}

/// `Vec<MenuItem>` as Discord has it.
#[repr(C)]
pub(super) struct RawVec {
   pub(super) cap: usize,
   pub(super) ptr: *mut u8,
   pub(super) len: usize,
}

impl RawVec {
   pub(super) const EMPTY: Self = Self {
      cap: 0,
      ptr: std::ptr::without_provenance_mut(8),
      len: 0,
   };
}

#[repr(C)]
pub(super) struct SubmenuFnVtable {
   drop_fn:         unsafe extern "C" fn(*mut u8),
   size:            usize,
   align:           usize,
   call_once:       unsafe extern "C" fn(*const u8, *mut u8) -> RawVec,
   call_mut:        unsafe extern "C" fn(*const u8, *mut u8) -> RawVec,
   pub(super) call: unsafe extern "C" fn(*const u8, *mut u8) -> RawVec,
}

pub(super) static SUBMENU_VT: SubmenuFnVtable = SubmenuFnVtable {
   drop_fn:   submenu_drop,
   size:      std::mem::size_of::<MenuActionPayload>(),
   align:     std::mem::align_of::<MenuActionPayload>(),
   call_once: submenu_rows,
   call_mut:  submenu_rows,
   call:      submenu_rows,
};

pub(super) unsafe extern "C" fn submenu_drop(data: *mut u8) {
   if data.is_null() {
      return;
   }
   // SAFETY: Discord calls the vtable's `drop_in_place` with the
   // `MenuActionPayload` of the `Rc`.
   let payload = unsafe { data.cast::<MenuActionPayload>().read() };
   let _ = panic::catch_unwind(AssertUnwindSafe(|| release(payload.slot_id)));
}

unsafe extern "C" fn submenu_rows(data: *const u8, _app: *mut u8) -> RawVec {
   if data.is_null() {
      return RawVec::EMPTY;
   }
   // SAFETY: Discord calls `Fn(&mut App) -> Vec<MenuItem>` with the live
   // `MenuActionPayload` of the `Rc`.
   let payload = unsafe { data.cast::<MenuActionPayload>().read() };
   panic::catch_unwind(AssertUnwindSafe(|| {
      let mut built = Vec::new();
      for row in expand(payload.slot_id) {
         match layout::build_app_api_menu_item(&row) {
            Some(item) => built.push(item),
            None => {
               registry::release_slot(row.slot_id);
            },
         }
      }
      into_raw_vec(built)
   }))
   .unwrap_or(RawVec::EMPTY)
}

#[repr(C)]
pub(super) struct HostedSubmenuFnVtable {
   drop_fn:         unsafe extern "C" fn(*mut u8),
   size:            usize,
   align:           usize,
   call_once:       unsafe extern "C" fn(*const u8, *mut u8, *mut u8) -> RawMenu,
   call_mut:        unsafe extern "C" fn(*const u8, *mut u8, *mut u8) -> RawMenu,
   pub(super) call: unsafe extern "C" fn(*const u8, *mut u8, *mut u8) -> RawMenu,
}

pub(super) static HOSTED_SUBMENU_VT: HostedSubmenuFnVtable = HostedSubmenuFnVtable {
   drop_fn:   submenu_drop,
   size:      std::mem::size_of::<MenuActionPayload>(),
   align:     std::mem::align_of::<MenuActionPayload>(),
   call_once: hosted_submenu,
   call_mut:  hosted_submenu,
   call:      hosted_submenu,
};

/// The id of every submenu. Nothing takes a menu of this id for one of its own.
const HOSTED_SUBMENU_ID: &str = "phencord-submenu";

unsafe extern "C" fn hosted_submenu(data: *const u8, _window: *mut u8, _app: *mut u8) -> RawMenu {
   let rows = if data.is_null() {
      RawVec::EMPTY
   } else {
      // SAFETY: Discord calls `Fn(&mut Window, &mut App) -> Menu` with the live
      // `MenuActionPayload` of the `Rc`.
      let payload = unsafe { data.cast::<MenuActionPayload>().read() };
      panic::catch_unwind(AssertUnwindSafe(|| {
         let mut built = Vec::new();
         for row in expand(payload.slot_id) {
            match hosted::build_hosted_item(&row) {
               Some(item) => built.push(item),
               None => {
                  registry::release_slot(row.slot_id);
               },
            }
         }
         hosted::into_raw_items(built)
      }))
      .unwrap_or(RawVec::EMPTY)
   };
   RawMenu::new(HOSTED_SUBMENU_ID, rows)
}

/// Moves the rows into a `Vec` on Discord's heap that Discord drops.
fn into_raw_vec(rows: Vec<BuiltAppMenuItem>) -> RawVec {
   let (len, stride) = (rows.len(), layout::app_item_stride());
   // Dropping `rows` is all there is to undo when there is no memory.
   let Some(ptr) = layout::discord_alloc(len * stride, 8) else {
      return RawVec::EMPTY;
   };
   for (index, row) in rows.into_iter().enumerate() {
      let item = row.into_owned();
      // SAFETY: `ptr` has room for `len` items of `stride` bytes, and `stride`
      // is at most the size of an `AppMenuItemStorage`.
      unsafe { std::ptr::copy_nonoverlapping(item.as_ptr(), ptr.add(index * stride), stride) };
   }
   RawVec { cap: len, ptr, len }
}

#[cfg(test)]
pub(super) fn live_count() -> usize {
   submenus().len()
}

#[cfg(test)]
pub(super) fn reset_for_tests() {
   submenus().clear();
}
