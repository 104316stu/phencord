//! Memory layouts, aligned item buffers, and static vtables for Discord
//! Phoenix's two native context-menu pipelines (supporting both `2.0.101081`
//! and `2.0.101686+` element strides):
//! - Pipeline 1: `app_api::menu::MenuItem::Action` (`0x210` B on `101081`,
//!   `0x220` B on `101686`)
//! - Pipeline 2: `leyline::hosted::menu::Menu` (`0xB0`), `MenuItem` (`0xE0` /
//!   `0xE8`), `RowData` (`0x178`)

use std::sync::atomic::{
   AtomicUsize,
   Ordering,
};

#[cfg(test)]
pub(super) use super::alloc::release_local_action_rc;
#[cfg(test)]
pub(super) use super::hosted::HostedActionFnVtable;
pub(super) use super::{
   alloc::{
      MenuActionPayload,
      alloc_action_rc,
      app_menu_call,
      discord_alloc,
      drop_owned_shared_string,
      menu_action_drop,
      owned_shared_string,
      read_shared_str,
      release_local_rc,
      set_allocator,
      write_shared_string,
   },
   hosted::{
      append_hosted_menu_item,
      move_last_hosted_item,
   },
};
use super::{
   registry::PreparedMenuItem,
   submenu::{
      SUBMENU_VT,
      submenu_drop,
   },
};
use crate::gpui::SharedString;

pub(super) const APP_ITEM_SIZE: usize = 0x210;
pub(super) const MAX_APP_ITEM_SIZE: usize = 0x220;
pub(super) const HOSTED_ITEM_SIZE: usize = 0xE0;
pub(super) const MAX_HOSTED_ITEM_SIZE: usize = 0xE8;
pub(super) const ROW_DATA_SIZE: usize = 0x178;
pub(super) const DEFAULT_MSG_TARGET_MSG_OFF: usize = 0x70;

static APP_ITEM_STRIDE: AtomicUsize = AtomicUsize::new(APP_ITEM_SIZE);
static HOSTED_ITEM_STRIDE: AtomicUsize = AtomicUsize::new(HOSTED_ITEM_SIZE);
static MSG_TARGET_MSG_OFF: AtomicUsize = AtomicUsize::new(DEFAULT_MSG_TARGET_MSG_OFF);

/// `stride`, if it is a size of an app menu item this code can handle.
pub(super) fn known_app_stride(stride: Option<usize>) -> Option<usize> {
   stride.filter(|&s| s == APP_ITEM_SIZE || s == MAX_APP_ITEM_SIZE)
}

/// `stride`, if it is a size of a hosted menu item this code can handle.
pub(super) fn known_hosted_stride(stride: Option<usize>) -> Option<usize> {
   stride.filter(|&s| s == HOSTED_ITEM_SIZE || s == MAX_HOSTED_ITEM_SIZE)
}

/// `offset`, if it is a plausible place of the message in a menu target.
pub(super) fn known_msg_off(offset: Option<usize>) -> Option<usize> {
   offset.filter(|&o| (0x60..=0xA0).contains(&o) && o.is_multiple_of(8))
}

/// Publishes sigscan-derived element strides and target offsets for the live
/// Discord binary.
pub(super) fn set_layout_strides(
   app_stride: Option<usize>,
   hosted_stride: Option<usize>,
   msg_target_off: Option<usize>,
) {
   let app = known_app_stride(app_stride).unwrap_or(APP_ITEM_SIZE);
   let hosted = known_hosted_stride(hosted_stride).unwrap_or(HOSTED_ITEM_SIZE);
   let msg_off = known_msg_off(msg_target_off).unwrap_or(DEFAULT_MSG_TARGET_MSG_OFF);
   APP_ITEM_STRIDE.store(app, Ordering::Release);
   HOSTED_ITEM_STRIDE.store(hosted, Ordering::Release);
   MSG_TARGET_MSG_OFF.store(msg_off, Ordering::Release);
}

pub(super) fn app_item_stride() -> usize {
   APP_ITEM_STRIDE.load(Ordering::Acquire)
}

pub(super) fn hosted_item_stride() -> usize {
   HOSTED_ITEM_STRIDE.load(Ordering::Acquire)
}

/// Whether the place of a submenu in a hosted menu item is known.
pub(super) fn hosted_has_submenus() -> bool {
   hosted_item_stride() == MAX_HOSTED_ITEM_SIZE
}

pub(super) fn msg_target_msg_off() -> usize {
   MSG_TARGET_MSG_OFF.load(Ordering::Acquire)
}

#[cfg(test)]
pub(super) fn reset_layout_strides_for_tests() {
   set_layout_strides(None, None, None);
}

/// 8-byte-aligned `0x210`-byte buffer (`2.0.101081` `app_api::menu::MenuItem`,
/// used in unit tests).
#[cfg(test)]
#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub(super) struct AppMenuItemBuf(pub(super) [u8; APP_ITEM_SIZE]);

#[cfg(test)]
impl AppMenuItemBuf {
   pub(super) const fn zeroed() -> Self {
      Self([0u8; APP_ITEM_SIZE])
   }
   pub(super) fn as_mut_ptr(&mut self) -> *mut u8 {
      self.0.as_mut_ptr()
   }
}

/// 8-byte-aligned backing storage sized for the largest supported
/// `app_api::menu::MenuItem` (`0x220` B).
#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub(super) struct AppMenuItemStorage(pub(super) [u8; MAX_APP_ITEM_SIZE]);

impl AppMenuItemStorage {
   pub(super) const fn zeroed() -> Self {
      Self([0u8; MAX_APP_ITEM_SIZE])
   }
   pub(super) fn as_ptr(&self) -> *const u8 {
      self.0.as_ptr()
   }
   pub(super) fn as_mut_ptr(&mut self) -> *mut u8 {
      self.0.as_mut_ptr()
   }
}

#[repr(C)]
pub(super) struct AppActionFnVtable {
   pub(super) drop_fn:   unsafe extern "C" fn(*mut u8),
   pub(super) size:      usize,
   pub(super) align:     usize,
   pub(super) call_once: unsafe extern "C" fn(*const u8, *mut u8, *mut u8),
   pub(super) call_mut:  unsafe extern "C" fn(*const u8, *mut u8, *mut u8),
   pub(super) call:      unsafe extern "C" fn(*const u8, *mut u8, *mut u8),
}

pub(super) static APP_MENU_VT: AppActionFnVtable = AppActionFnVtable {
   drop_fn:   menu_action_drop,
   size:      std::mem::size_of::<MenuActionPayload>(),
   align:     std::mem::align_of::<MenuActionPayload>(),
   call_once: app_menu_call,
   call_mut:  app_menu_call,
   call:      app_menu_call,
};

/// Where `MenuItemMeta` starts in a `MenuItem::Action` and in a
/// `MenuItem::Submenu`, and where the label and the id are in it.
const ACTION_META: usize = 0x20;
const SUBMENU_META: usize = 0x30;
const META_LABEL: usize = 0x90;
const META_ID: usize = 0xA8;

/// Temporary Pipeline 1 `app_api::menu::MenuItem` with RAII cleanup of local
/// strong refs.
pub(super) struct BuiltAppMenuItem {
   pub(super) buf: AppMenuItemStorage,
   meta:           usize,
   rc_ptr:         *mut u8,
   drop_payload:   unsafe extern "C" fn(*mut u8),
}

impl BuiltAppMenuItem {
   /// Hands the item over to Discord, which drops it.
   pub(super) fn into_owned(self) -> AppMenuItemStorage {
      std::mem::ManuallyDrop::new(self).buf
   }
}

impl Drop for BuiltAppMenuItem {
   fn drop(&mut self) {
      // SAFETY: `self.buf` holds owned `SharedString`s for the label and the id
      // and `self.rc_ptr` holds one local strong ref, all made in
      // `build_app_api_menu_item`.
      unsafe {
         let meta = self.buf.as_ptr().add(self.meta);
         drop_owned_shared_string(meta.add(META_LABEL));
         drop_owned_shared_string(meta.add(META_ID));
         release_local_rc(self.rc_ptr, self.drop_payload);
      }
   }
}

/// Builds a temporary Pipeline 1 `app_api::menu::MenuItem` matching the active
/// `app_item_stride()` (`0x210` on `2.0.101081`, `0x220` on `2.0.101686+`): a
/// `Submenu` when the row has one, else an `Action`.
pub(super) fn build_app_api_menu_item(item: &PreparedMenuItem) -> Option<BuiltAppMenuItem> {
   let label_ss = owned_shared_string(&item.label)?;
   let Some(id_ss) = owned_shared_string(&item.id) else {
      // SAFETY: release `label_ss` on partial failure.
      unsafe { drop_owned_shared_string((&raw const label_ss).cast()) };
      return None;
   };
   let Some(rc_ptr) = alloc_action_rc(item.slot_id) else {
      // SAFETY: release both owned strings on partial failure.
      unsafe {
         drop_owned_shared_string((&raw const label_ss).cast());
         drop_owned_shared_string((&raw const id_ss).cast());
      }
      return None;
   };

   let mut buf = AppMenuItemStorage::zeroed();
   let meta = if item.submenu {
      SUBMENU_META
   } else {
      ACTION_META
   };
   // SAFETY: `buf` is 8-byte aligned and `MAX_APP_ITEM_SIZE` (`0x220`) bytes;
   // every typed write hits an aligned offset matching
   // `app_api::menu::MenuItem` on Windows x64 & macOS arm64.
   unsafe {
      let base = buf.as_mut_ptr();
      if item.submenu {
         base.cast::<u64>().write(1); // MenuItem::Submenu, rows from Fn(&mut App)
         base.add(8).cast::<usize>().write(rc_ptr as usize);
         base
            .add(0x10)
            .cast::<usize>()
            .write((&raw const SUBMENU_VT) as usize);
         base.add(0x18).cast::<u64>().write(2); // no action of its own
      } else {
         base.cast::<u64>().write(2); // MenuItem::Action
         base.add(8).cast::<u64>().write(1); // Action::WithWindow
         base.add(0x10).cast::<usize>().write(rc_ptr as usize);
         base
            .add(0x18)
            .cast::<usize>()
            .write((&raw const APP_MENU_VT) as usize);
      }
      write_item_meta(base.add(meta), item, label_ss, id_ss);
   }

   Some(BuiltAppMenuItem {
      buf,
      meta,
      rc_ptr,
      drop_payload: if item.submenu {
         submenu_drop
      } else {
         menu_action_drop
      },
   })
}

/// Writes a `MenuItemMeta` as Discord's own constructor does, with the icon in
/// the place of `MenuItem::icon()`: Discord draws it at the end of the row.
///
/// # Safety
/// `meta` must point at the zeroed, 8-byte-aligned `MenuItemMeta` of an item of
/// `app_item_stride()` bytes.
unsafe fn write_item_meta(
   meta: *mut u8,
   item: &PreparedMenuItem,
   label: SharedString,
   id: SharedString,
) {
   // `2.0.101686+` (`0x220`-byte `MenuItem`): tail shifted by +0x10/+0x11.
   // There the tone is 2 for the red rows, such as "Delete Message".
   let (icons, (danger, red), last) = if app_item_stride() >= MAX_APP_ITEM_SIZE {
      (0x1D8, (0x1EE, 2), 0x1EF)
   } else {
      (0x1C8, (0x1D8, 1), 0x1DE)
   };
   // SAFETY: the caller upholds the contract above.
   unsafe {
      meta.cast::<u64>().write(0xFFFF_FFFF_FFFF_FFFE); // Leading::None
      meta.add(0x38).cast::<usize>().write(0);
      meta.add(0x40).cast::<usize>().write(8);
      meta.add(0x48).cast::<usize>().write(0);
      *meta.add(0x68) = 2;
      *meta.add(0x88) = 0xFF;
      write_shared_string(meta.add(META_LABEL), label);
      write_shared_string(meta.add(META_ID), id);
      for off in [0xC0, 0xD8, 0xF0, 0x108, 0x120, 0x138, 0x158] {
         *meta.add(off) = 0xFF;
      }
      meta.add(icons).cast::<u64>().write(u64::MAX);
      if let Some(icon) = item.icon.and_then(crate::gpui::icon_id) {
         meta.add(icons).cast::<u16>().write(icon);
      }
      *meta.add(danger) = if item.danger { red } else { 0 };
      *meta.add(last) = 0xFF;
   }
}
