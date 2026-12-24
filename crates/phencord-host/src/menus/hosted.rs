//! Rows of Pipeline 2 menus (`leyline::hosted::menu::MenuItem`) and the menus
//! their submenus open.

use super::{
   alloc::{
      MenuActionPayload,
      alloc_action_rc,
      discord_alloc,
      discord_dealloc,
      drop_owned_shared_string,
      hosted_menu_call,
      menu_action_drop,
      owned_shared_string,
      release_local_rc,
      write_shared_string,
   },
   layout::{
      HOSTED_ITEM_SIZE,
      MAX_HOSTED_ITEM_SIZE,
      ROW_DATA_SIZE,
      hosted_item_stride,
   },
   registry::PreparedMenuItem,
   submenu::{
      HOSTED_SUBMENU_VT,
      RawVec,
      submenu_drop,
   },
};
use crate::gpui::SharedString;

const ROW_ID: usize = 0x70;
const ROW_LABEL: usize = 0x88;
/// `Rc<dyn Fn(&mut Window, &mut App) -> Menu>` of an item, of `0xE8` bytes.
const ITEM_SUBMENU: usize = 0x20;

/// 8-byte-aligned backing storage sized for the largest supported
/// `leyline::hosted::menu::MenuItem` (`0xE8` B).
#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub(super) struct HostedMenuItemBuf([u8; MAX_HOSTED_ITEM_SIZE]);

#[repr(C)]
pub(super) struct HostedActionFnVtable {
   pub(super) drop_fn:   unsafe extern "C" fn(*mut u8),
   pub(super) size:      usize,
   pub(super) align:     usize,
   pub(super) call_once: unsafe extern "C" fn(*const u8, *const u8, *mut u8, *mut u8),
   pub(super) call_mut:  unsafe extern "C" fn(*const u8, *const u8, *mut u8, *mut u8),
   pub(super) call:      unsafe extern "C" fn(*const u8, *const u8, *mut u8, *mut u8),
}

pub(super) static HOSTED_MENU_VT: HostedActionFnVtable = HostedActionFnVtable {
   drop_fn:   menu_action_drop,
   size:      std::mem::size_of::<MenuActionPayload>(),
   align:     std::mem::align_of::<MenuActionPayload>(),
   call_once: hosted_menu_call,
   call_mut:  hosted_menu_call,
   call:      hosted_menu_call,
};

/// A hosted row that nobody has taken over yet.
pub(super) struct BuiltHostedItem {
   buf:          HostedMenuItemBuf,
   row:          *mut u8,
   rc:           *mut u8,
   drop_payload: unsafe extern "C" fn(*mut u8),
}

impl BuiltHostedItem {
   /// Hands the item over to Discord, which drops it.
   fn into_owned(self) -> HostedMenuItemBuf {
      std::mem::ManuallyDrop::new(self).buf
   }
}

impl Drop for BuiltHostedItem {
   fn drop(&mut self) {
      // SAFETY: everything was made in `build_hosted_item` and is still owned
      // by it.
      unsafe {
         drop_owned_shared_string(self.row.add(ROW_ID));
         drop_owned_shared_string(self.row.add(ROW_LABEL));
         release_local_rc(self.rc, self.drop_payload);
         discord_dealloc(self.row, ROW_DATA_SIZE, 8);
      }
   }
}

/// Builds a `leyline::hosted::menu::MenuItem::Row` (`0xE0` or `0xE8` B +
/// `Box<RowData 0x178>`), with a submenu if the row has one.
pub(super) fn build_hosted_item(item: &PreparedMenuItem) -> Option<BuiltHostedItem> {
   let id = owned_shared_string(&item.id)?;
   let Some(label) = owned_shared_string(&item.label) else {
      // SAFETY: release `id` on partial failure.
      unsafe { drop_owned_shared_string((&raw const id).cast()) };
      return None;
   };
   let drop_payload = if item.submenu {
      submenu_drop
   } else {
      menu_action_drop
   };
   let rc = alloc_action_rc(item.slot_id);
   let row = discord_alloc(ROW_DATA_SIZE, 8);
   let (Some(rc), Some(row)) = (rc, row) else {
      // SAFETY: release what there is on partial failure. The slot stays with
      // the caller, so the payload is not dropped.
      unsafe {
         drop_owned_shared_string((&raw const id).cast());
         drop_owned_shared_string((&raw const label).cast());
         if let Some(rc) = rc {
            release_local_rc(rc, keep_slot);
         }
         if let Some(row) = row {
            discord_dealloc(row, ROW_DATA_SIZE, 8);
         }
      }
      return None;
   };

   let delta = hosted_item_stride().saturating_sub(HOSTED_ITEM_SIZE);
   let mut buf = HostedMenuItemBuf([0u8; MAX_HOSTED_ITEM_SIZE]);
   // SAFETY: `row` is an 8-byte-aligned `ROW_DATA_SIZE`-byte allocation and
   // `buf` is 8-byte aligned; all offsets are of the layouts above.
   unsafe {
      write_row_data(row, item, id, label);
      let base = buf.0.as_mut_ptr();
      if item.submenu {
         base.add(ITEM_SUBMENU).cast::<usize>().write(rc as usize);
         base
            .add(ITEM_SUBMENU + 8)
            .cast::<usize>()
            .write((&raw const HOSTED_SUBMENU_VT) as usize);
      } else {
         row.add(0x100).cast::<usize>().write(rc as usize);
         row.add(0x108)
            .cast::<usize>()
            .write((&raw const HOSTED_MENU_VT) as usize);
      }
      *base.add(0x18) = 2;
      *base.add(0x30 + delta) = 0x1A; // HostedMenuItem::Row
      base.add(0x38 + delta).cast::<*mut u8>().write(row);
      *base.add(0x68 + delta) = 0xFF;
      *base.add(0x80 + delta) = 0;
      *base.add(0xD8 + delta) = 0xFF;
      *base.add(0xD9 + delta) = 0x00;
   }
   Some(BuiltHostedItem {
      buf,
      row,
      rc,
      drop_payload,
   })
}

unsafe extern "C" fn keep_slot(_data: *mut u8) {}

/// Writes a `RowData` without an action.
///
/// # Safety
/// `row` must point to `ROW_DATA_SIZE` writable bytes, 8-byte aligned.
unsafe fn write_row_data(
   row: *mut u8,
   item: &PreparedMenuItem,
   id: SharedString,
   label: SharedString,
) {
   // SAFETY: the caller upholds the contract above.
   unsafe {
      std::ptr::write_bytes(row, 0, ROW_DATA_SIZE);
      row.cast::<u64>().write(0xFFFF_FFFF_FFFF_FFFE);
      row.add(0x38).cast::<usize>().write(0);
      row.add(0x40).cast::<usize>().write(8);
      row.add(0x48).cast::<usize>().write(0);
      *row.add(0x68) = 0xFF;
      write_shared_string(row.add(ROW_ID), id);
      write_shared_string(row.add(ROW_LABEL), label);
      for off in [0xA0, 0xB8, 0xD0, 0xE8] {
         *row.add(off) = 0xFF;
      }
      row.add(0x160).cast::<u64>().write(u64::MAX);
      if let Some(icon) = item.icon.and_then(crate::gpui::icon_id) {
         row.add(0x160).cast::<u16>().write(icon);
      }
      *row.add(0x168) = 0; // selection_kind = None
      *row.add(0x16E) = 0; // disabled = false
      *row.add(0x16F) = 2; // close_on_select = None (auto-dismiss)
      *row.add(0x170) = if item.danger { 2 } else { 0 }; // 0 = Default, 2 = Danger
   }
}

/// Appends a row onto `Menu.items` (`menu + 0x00`), transferring full ownership
/// to Discord. On failure nothing changed, except that the slot of the row is
/// released.
///
/// # Safety
/// `menu` must point to a valid mutable `leyline::hosted::menu::Menu` whose
/// `items` `Vec` uses Discord's allocator.
pub(super) unsafe fn append_hosted_menu_item(menu: *mut u8, item: &PreparedMenuItem) -> bool {
   if menu.is_null() {
      return false;
   }
   let Some(built) = build_hosted_item(item) else {
      return false;
   };
   let stride = hosted_item_stride();
   // SAFETY: `menu` is a valid mutable `Menu`; `Menu.items` grows before the
   // item is committed, so an allocation failure leaves it as it was.
   unsafe {
      let cap = menu.cast::<usize>().read();
      let mut ptr = menu.add(8).cast::<*mut u8>().read();
      let len = menu.add(0x10).cast::<usize>().read();
      if len >= cap {
         let new_cap = cap.saturating_mul(2).max(4);
         let Some(new_buf) = discord_alloc(new_cap * stride, 8) else {
            return false;
         };
         if len > 0 && !ptr.is_null() {
            std::ptr::copy_nonoverlapping(ptr, new_buf, len * stride);
         }
         if cap > 0 && !ptr.is_null() {
            discord_dealloc(ptr, cap * stride, 8);
         }
         menu.cast::<usize>().write(new_cap);
         menu.add(8).cast::<*mut u8>().write(new_buf);
         ptr = new_buf;
      }
      let item = built.into_owned();
      std::ptr::copy_nonoverlapping(item.0.as_ptr(), ptr.add(len * stride), stride);
      menu.add(0x10).cast::<usize>().write(len + 1);
   }
   true
}

/// Moves the last row of `Menu.items` up to index `to`.
///
/// # Safety
/// `menu` must point to a valid mutable `leyline::hosted::menu::Menu`.
pub(super) unsafe fn move_last_hosted_item(menu: *mut u8, to: usize) {
   let stride = hosted_item_stride();
   let mut item = HostedMenuItemBuf([0u8; MAX_HOSTED_ITEM_SIZE]);
   // SAFETY: `Menu.items` holds `len` initialized items of `stride` bytes; the
   // items only change places, so each still has one owner.
   unsafe {
      let ptr = menu.add(8).cast::<*mut u8>().read();
      let len = menu.add(0x10).cast::<usize>().read();
      let Some(last) = len
         .checked_sub(1)
         .filter(|&last| to < last && !ptr.is_null())
      else {
         return;
      };
      let dst = ptr.add(to * stride);
      std::ptr::copy_nonoverlapping(ptr.add(last * stride), item.0.as_mut_ptr(), stride);
      std::ptr::copy(dst, dst.add(stride), (last - to) * stride);
      std::ptr::copy_nonoverlapping(item.0.as_ptr(), dst, stride);
   }
}

/// Moves the rows into a `Vec` on Discord's heap that Discord drops.
pub(super) fn into_raw_items(rows: Vec<BuiltHostedItem>) -> RawVec {
   let (len, stride) = (rows.len(), hosted_item_stride());
   // Dropping `rows` is all there is to undo when there is no memory.
   let Some(ptr) = discord_alloc(len * stride, 8) else {
      return RawVec::EMPTY;
   };
   for (index, row) in rows.into_iter().enumerate() {
      let item = row.into_owned();
      // SAFETY: `ptr` has room for `len` items of `stride` bytes, and `stride`
      // is at most the size of a `HostedMenuItemBuf`.
      unsafe { std::ptr::copy_nonoverlapping(item.0.as_ptr(), ptr.add(index * stride), stride) };
   }
   RawVec { cap: len, ptr, len }
}

/// `leyline::hosted::menu::Menu`, as Discord's own constructor leaves it.
#[repr(C, align(8))]
pub(super) struct RawMenu([u8; Self::SIZE]);

impl RawMenu {
   const SIZE: usize = 0xB0;

   pub(super) fn new(id: &str, items: RawVec) -> Self {
      let mut menu = Self([0u8; Self::SIZE]);
      let id = owned_shared_string(id).unwrap_or_else(|| SharedString::from_static("submenu"));
      // SAFETY: `menu` is 8-byte aligned and all offsets are inside it.
      unsafe {
         let base = menu.0.as_mut_ptr();
         base.cast::<RawVec>().write(items);
         base.add(0x20).cast::<usize>().write(8); // an empty `Vec`
         write_shared_string(base.add(0x58), id);
         *base.add(0x70) = 0xFF; // no label
      }
      menu
   }

   #[cfg(test)]
   pub(super) fn as_ptr(&self) -> *const u8 {
      self.0.as_ptr()
   }
}
