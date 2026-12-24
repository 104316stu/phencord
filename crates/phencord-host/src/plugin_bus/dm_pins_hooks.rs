//! Lazy detours of `pinDms`, on Windows `x86_64` only:
//! - `dm_list_ids_rva` returns the ids of the list of direct messages to the
//!   list itself and to the keys that walk through it. They get the list of
//!   `dm_pins::shown_list`.
//! - `dm_menu_rows_rva` collects the rows for the menu of a direct message. It
//!   tells the plugin's menu entries whose menu that is, and Discord's own
//!   "Pin" is taken out as long as those entries are there.
//! - `group_dm_menu_rva` tells the same for a group.

use std::{
   ffi::c_void,
   sync::atomic::{
      AtomicUsize,
      Ordering,
   },
};

use phencord_sigscan::Wave3HookSigs;

use super::{
   dm_pins::{
      is_active,
      shown_list,
   },
   retry::SyncOutcome,
   wave3_hooks::{
      Wave3InstallSummary,
      attach_if_needed,
   },
};

static ORIG_LIST: AtomicUsize = AtomicUsize::new(0);
static ORIG_ROWS: AtomicUsize = AtomicUsize::new(0);
static ORIG_GROUP: AtomicUsize = AtomicUsize::new(0);
static PIN_TAG: AtomicUsize = AtomicUsize::new(usize::MAX);

/// One row of the menu, its kind in the first byte. The row for "Pin" owns
/// nothing.
const ROW_SIZE: usize = 0x28;
/// More rows than any menu has.
const MAX_ROWS: usize = 256;

/// The `Vec<Row>` the answer of `dm_menu_rows_rva` starts with.
#[repr(C)]
struct RowVec {
   cap: usize,
   ptr: *mut [u8; ROW_SIZE],
   len: usize,
}

#[repr(C)]
struct DmKey {
   user:    u64,
   channel: u64,
}

type RowsFn =
   unsafe extern "C-unwind" fn(*mut RowVec, *const c_void, *const DmKey, usize) -> *mut RowVec;
type GroupFn = unsafe extern "C-unwind" fn(*mut c_void, u64, *const c_void) -> *mut c_void;

/// Has Discord draw the list with the pins of now.
pub(super) fn refresh_if_attached() {
   if ORIG_LIST.load(Ordering::Acquire) != 0 {
      #[cfg(not(test))]
      crate::ui_tap::request_theme_repaint();
   }
}

/// Attaches the detours once the plugin is on.
///
/// # Safety
/// `sigs` must be the scan of the Discord loaded at `base_live`.
#[cfg_attr(
   not(all(target_os = "windows", target_arch = "x86_64")),
   allow(unused_variables)
)]
pub(super) unsafe fn sync_dm_pin_hooks(
   base_live: usize,
   sigs: &Wave3HookSigs,
   attach_all: bool,
   outcome: &mut SyncOutcome,
   summary: &mut Wave3InstallSummary,
) {
   #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
   {
      if !attach_all && !is_active() {
         return;
      }
      if let Some(tag) = sigs.dm_menu_pin_tag {
         PIN_TAG.store(tag, Ordering::Relaxed);
      }
      let was_attached = ORIG_LIST.load(Ordering::Acquire) != 0;
      for (rva, detour, slot) in [
         (
            sigs.dm_list_ids_rva,
            shim::phencord_dm_list_ids as *const () as usize,
            &ORIG_LIST,
         ),
         (
            sigs.dm_menu_rows_rva,
            detour_menu_rows as *const () as usize,
            &ORIG_ROWS,
         ),
         (
            sigs.group_dm_menu_rva,
            detour_group_menu as *const () as usize,
            &ORIG_GROUP,
         ),
      ] {
         // SAFETY: The scan checked the arguments and answers of all three.
         // The last two write their answer where the first argument points to,
         // the first one is described at `shim`.
         unsafe {
            attach_if_needed(summary, true, base_live, rva, detour, slot, false, outcome);
         }
      }
      if !was_attached {
         refresh_if_attached();
      }
   }
}

/// Discord returns the slice in two registers, which no `extern "C"` function
/// does on Windows. The unwind information lets a panic of Discord pass.
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod shim {
   use super::{
      ORIG_LIST,
      replace_list,
   };

   std::arch::global_asm!(
      ".globl phencord_dm_list_ids",
      ".p2align 4",
      ".seh_proc phencord_dm_list_ids",
      "phencord_dm_list_ids:",
      "sub rsp, 0x38",
      ".seh_stackalloc 0x38",
      ".seh_endprologue",
      "call qword ptr [rip + {orig}]",
      "mov qword ptr [rsp + 0x20], rax",
      "mov qword ptr [rsp + 0x28], rdx",
      "lea rcx, [rsp + 0x20]",
      "call {replace}",
      "mov rax, qword ptr [rsp + 0x20]",
      "mov rdx, qword ptr [rsp + 0x28]",
      "add rsp, 0x38",
      "ret",
      ".seh_endproc",
      orig = sym ORIG_LIST,
      replace = sym replace_list,
   );

   unsafe extern "C" {
      pub(super) fn phencord_dm_list_ids();
   }
}

#[repr(C)]
struct Ids {
   ptr: *const u64,
   len: usize,
}

/// Puts the list to show in place of the one Discord returned.
unsafe extern "C" fn replace_list(ids: *mut Ids) {
   // SAFETY: The shim passes what Discord just returned, a slice of ids that is
   // borrowed from the app. It is on the shim's stack and nobody else's.
   unsafe {
      let Ids { ptr, len } = *ids;
      if ptr.is_null() || !ptr.is_aligned() || len == 0 {
         return;
      }
      let discord = std::slice::from_raw_parts(ptr, len);
      if let Some((ptr, len)) = shown_list(discord) {
         *ids = Ids { ptr, len };
      }
   }
}

unsafe extern "C-unwind" fn detour_menu_rows(
   out: *mut RowVec,
   client: *const c_void,
   dm: *const DmKey,
   flag: usize,
) -> *mut RowVec {
   // SAFETY: Published before the function was patched.
   let orig: RowsFn = unsafe { std::mem::transmute(ORIG_ROWS.load(Ordering::Acquire)) };
   // SAFETY: Discord's own arguments.
   let answer = unsafe { orig(out, client, dm, flag) };
   if is_active() {
      // SAFETY: Discord read both ids there, and has just written `out`.
      unsafe {
         crate::menus::record_dm_menu((*dm).channel, Some((*dm).user));
         if crate::menus::shows_dm_entries() {
            remove_row(out, PIN_TAG.load(Ordering::Relaxed));
         }
      }
   }
   answer
}

/// Takes the row of the kind `tag` out.
///
/// # Safety
/// `rows` must point to a live vector of rows, and the row must own nothing.
unsafe fn remove_row(rows: *mut RowVec, tag: usize) {
   // SAFETY: Per the contract. The values are checked before the rows are read.
   unsafe {
      let RowVec { cap, ptr, len } = *rows;
      if ptr.is_null() || !(ptr as usize).is_multiple_of(8) || len > cap || len > MAX_ROWS {
         return;
      }
      let kinds = (0..len).map(|at| usize::from(*ptr.add(at).cast::<u8>()));
      if let Some(at) = kinds.into_iter().position(|kind| kind == tag) {
         ptr.add(at + 1).copy_to(ptr.add(at), len - at - 1);
         (*rows).len = len - 1;
      }
   }
}

#[cfg(all(test, target_os = "windows", target_arch = "x86_64"))]
pub(super) mod for_tests {
   use super::*;

   pub(in crate::plugin_bus) static LIST: &AtomicUsize = &ORIG_LIST;
   pub(in crate::plugin_bus) static ROWS: &AtomicUsize = &ORIG_ROWS;

   pub(in crate::plugin_bus) fn list_shim() -> usize {
      shim::phencord_dm_list_ids as *const () as usize
   }

   /// Runs the detour with `kinds` as Discord's rows and returns what is left.
   pub(in crate::plugin_bus) fn menu_rows(kinds: &[u8], user: u64, channel: u64) -> Vec<u8> {
      PIN_TAG.store(3, Ordering::Relaxed);
      let mut rows: Vec<[u64; ROW_SIZE / 8]> = kinds
         .iter()
         .map(|&kind| [u64::from(kind), 0, 0, 0, u64::from(kind)])
         .collect();
      let mut out = RowVec {
         cap: rows.capacity(),
         ptr: rows.as_mut_ptr().cast(),
         len: rows.len(),
      };
      let dm = DmKey { user, channel };
      // SAFETY: The caller put a function behind the detour that ignores its
      // arguments. `rows` outlives the call.
      let answer = unsafe { detour_menu_rows(&raw mut out, std::ptr::null(), &raw const dm, 1) };
      assert_eq!(answer, &raw mut out);
      rows[..out.len]
         .iter()
         .map(|row| {
            assert_eq!(row[0], row[4], "a whole row moved");
            row[0] as u8
         })
         .collect()
   }
}

unsafe extern "C-unwind" fn detour_group_menu(
   out: *mut c_void,
   channel: u64,
   app: *const c_void,
) -> *mut c_void {
   if is_active() {
      crate::menus::record_dm_menu(channel, None);
   }
   // SAFETY: Published before the function was patched.
   let orig: GroupFn = unsafe { std::mem::transmute(ORIG_GROUP.load(Ordering::Acquire)) };
   // SAFETY: Discord's own arguments.
   unsafe { orig(out, channel, app) }
}
