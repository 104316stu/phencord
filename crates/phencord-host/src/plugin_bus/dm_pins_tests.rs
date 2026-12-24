use std::sync::{
   Mutex,
   MutexGuard,
   PoisonError,
};

use super::dm_pins::{
   clear_dm_pins,
   is_active,
   reset_for_tests,
   set_dm_pins,
   shown_list,
};

static LOCK: Mutex<()> = Mutex::new(());

struct Guard(#[allow(dead_code)] MutexGuard<'static, ()>);

impl Guard {
   fn new() -> Self {
      let lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
      reset_for_tests();
      Self(lock)
   }
}

impl Drop for Guard {
   fn drop(&mut self) {
      reset_for_tests();
   }
}

fn pin(custom: bool, categories: &[&[u64]]) {
   let categories: Vec<_> = categories
      .iter()
      .map(|ids| {
         let ids: Vec<String> = ids.iter().map(u64::to_string).collect();
         serde_json::json!({ "name": "Friends", "color": null, "channels": ids })
      })
      .collect();
   let snapshot = serde_json::json!({ "custom": custom, "categories": categories });
   assert!(set_dm_pins(&snapshot.to_string()));
}

fn shown(ids: &[u64]) -> Option<Vec<u64>> {
   // SAFETY: The lists are kept until the end of the test.
   shown_list(ids).map(|(ptr, len)| unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec())
}

const IDS: [u64; 6] = [11, 12, 13, 14, 15, 16];

#[test]
fn pins_come_first_by_category() {
   let _guard = Guard::new();
   assert_eq!(shown(&IDS), None, "the plugin is off");
   pin(true, &[&[15, 12], &[], &[99, 14]]);
   assert_eq!(shown(&IDS).unwrap(), [15, 12, 14, 11, 13, 16]);
   pin(false, &[&[15, 12], &[], &[99, 14]]);
   assert_eq!(shown(&IDS).unwrap(), [12, 15, 14, 11, 13, 16]);
   assert_eq!(shown(&[21, 22]), None, "none of these is pinned");
   assert_eq!(shown(&[]), None);
   pin(true, &[&[]]);
   assert!(is_active());
   assert_eq!(shown(&IDS), None);
   clear_dm_pins();
   assert!(!is_active());
}

#[test]
fn pins_of_two_categories_count_once() {
   let _guard = Guard::new();
   pin(true, &[&[13], &[13, 11, 11]]);
   assert_eq!(shown(&IDS).unwrap(), [13, 11, 12, 14, 15, 16]);
}

#[test]
fn pins_stay_when_the_order_is_broken() {
   let _guard = Guard::new();
   pin(true, &[&[16]]);
   for broken in ["", "[]", "{}", r#"{"custom":1,"categories":[]}"#] {
      assert!(!set_dm_pins(broken));
   }
   assert_eq!(shown(&IDS).unwrap()[0], 16);
   assert!(set_dm_pins(
      r#"{"custom":true,"categories":[{"channels":["x","-1","15"]}]}"#
   ));
   assert_eq!(shown(&IDS).unwrap()[0], 15);
}

#[test]
fn pins_hand_out_the_same_list_until_something_changes() {
   let _guard = Guard::new();
   pin(true, &[&[16]]);
   let first = shown_list(&IDS).unwrap();
   let again = IDS;
   assert_eq!(shown_list(&again).unwrap(), first);
   let mut moved = IDS;
   moved.swap(0, 3);
   assert_ne!(shown_list(&moved).unwrap(), first);
   assert_eq!(shown_list(&IDS).unwrap(), first, "kept for its reader");
   pin(true, &[&[15]]);
   assert_ne!(shown_list(&IDS).unwrap(), first);
   // SAFETY: The list is among the last ones made.
   assert_eq!(unsafe { *first.0 }, 16);
   for id in 100..1000 {
      shown_list(&[id, 15]).unwrap();
   }
   assert_eq!(shown(&IDS).unwrap()[0], 15);
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod detours {
   use std::{
      arch::asm,
      ffi::c_void,
      sync::atomic::{
         AtomicUsize,
         Ordering,
      },
   };

   use super::{
      super::dm_pins_hooks::for_tests::{
         LIST,
         ROWS,
         list_shim,
         menu_rows,
      },
      *,
   };

   // Returns its second argument as an address and what its first one points to
   // as a length, in the registers Discord uses.
   std::arch::global_asm!(
      ".globl phencord_test_dm_list",
      ".p2align 4",
      "phencord_test_dm_list:",
      "mov rax, rdx",
      "mov rdx, qword ptr [rcx]",
      "ret",
   );
   unsafe extern "C" {
      fn phencord_test_dm_list();
   }

   struct Restore(&'static AtomicUsize, usize);
   impl Restore {
      fn put(slot: &'static AtomicUsize, addr: usize) -> Self {
         Self(slot, slot.swap(addr, Ordering::AcqRel))
      }
   }
   impl Drop for Restore {
      fn drop(&mut self) {
         self.0.store(self.1, Ordering::Release);
      }
   }

   fn through_shim(ids: &[u64]) -> (usize, usize) {
      let len = ids.len();
      let (ptr, out_len): (usize, usize);
      // SAFETY: Calls the shim as Discord does, with the space for four
      // registers on an aligned stack.
      unsafe {
         asm!(
            "mov r12, rsp",
            "and rsp, -16",
            "sub rsp, 0x20",
            "call {shim}",
            "mov rsp, r12",
            shim = in(reg) list_shim(),
            inout("rcx") &raw const len => _,
            inout("rdx") ids.as_ptr() => out_len,
            lateout("rax") ptr,
            out("r12") _,
            clobber_abi("win64"),
         );
      }
      (ptr, out_len)
   }

   #[test]
   fn pins_pass_through_the_registers_of_discord() {
      let _guard = Guard::new();
      let _orig = Restore::put(LIST, phencord_test_dm_list as *const () as usize);
      let same = (IDS.as_ptr() as usize, IDS.len());
      assert_eq!(through_shim(&IDS), same);
      assert_eq!(through_shim(&[]).1, 0);
      pin(true, &[&[14]]);
      let (ptr, len) = through_shim(&IDS);
      // SAFETY: A list that was just made.
      let list = unsafe { std::slice::from_raw_parts(ptr as *const u64, len) };
      assert_eq!(list, [14, 11, 12, 13, 15, 16]);
      assert_eq!(through_shim(&[]).1, 0);
      clear_dm_pins();
      assert_eq!(through_shim(&IDS), same);
   }

   #[test]
   fn pins_of_discord_leave_the_menu_while_the_plugin_is_on() {
      unsafe extern "C-unwind" fn rows(
         out: *mut c_void,
         _: *const c_void,
         _: *const c_void,
         _: usize,
      ) -> *mut c_void {
         out
      }
      let _guard = Guard::new();
      let _menus = crate::menus::lock_dm_menus_for_tests();
      let _orig = Restore::put(ROWS, rows as *const () as usize);
      let kinds = [1, 0xFF, 3, 5, 0xFF, 25];
      assert_eq!(menu_rows(&kinds, 1, 2), kinds);
      pin(true, &[&[]]);
      assert_eq!(menu_rows(&kinds, 1, 2), [1, 0xFF, 5, 0xFF, 25]);
      assert_eq!(menu_rows(&[1, 3], 1, 2), [1]);
      assert_eq!(menu_rows(&[1, 2], 1, 2), [1, 2]);
      assert!(menu_rows(&[], 1, 2).is_empty());
   }
}
