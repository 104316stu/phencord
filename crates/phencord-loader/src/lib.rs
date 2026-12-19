//! `libphencord.dylib` / `libphencord.so` / `phencord.dll`
//!
//! Thin cross-platform `cdylib` entrypoint for Discord Phoenix (`macos`,
//! `linux`, `windows` on `aarch64` and `x86_64`). All runtime logic lives in
//! `phencord-host` (`rlib`).

#![deny(unsafe_code)]

use std::panic::{
   self,
   AssertUnwindSafe,
};

#[cfg(unix)]
#[allow(unsafe_code)]
#[used]
#[cfg_attr(target_vendor = "apple", link_section = "__DATA,__mod_init_func")]
#[cfg_attr(not(target_vendor = "apple"), link_section = ".init_array")]
static CONSTRUCTOR: extern "C" fn() = unix_init;

#[cfg(unix)]
#[forbid(unsafe_code)]
extern "C" fn unix_init() {
   if cfg!(test) {
      return;
   }
   let _ = panic::catch_unwind(AssertUnwindSafe(phencord_host::boot));
}

/// Exported anchor symbol referenced by the patched Windows PE Import Table so
/// `ntdll` statically loads `phencord.dll` before `DiscordDevelopment.exe`'s
/// entry point runs.
#[cfg(windows)]
#[allow(unsafe_code)]
#[no_mangle]
pub extern "C" fn phencord_entry() {}

/// Windows DLL entry point invoked by the OS loader.
///
/// # Safety
/// Must only be called by the Windows loader according to the `DllMain`
/// contract.
#[cfg(windows)]
#[allow(unsafe_code)]
#[no_mangle]
pub unsafe extern "system" fn DllMain(
   module: *mut std::ffi::c_void,
   reason: u32,
   _reserved: *mut std::ffi::c_void,
) -> i32 {
   if cfg!(test) {
      return 1;
   }
   const DLL_PROCESS_ATTACH: u32 = 1;

   #[link(name = "kernel32")]
   extern "system" {
      fn DisableThreadLibraryCalls(h: *mut std::ffi::c_void) -> i32;
      fn GetCurrentThread() -> *mut std::ffi::c_void;
      fn QueueUserAPC(
         pfn: unsafe extern "system" fn(usize),
         thread: *mut std::ffi::c_void,
         data: usize,
      ) -> u32;
   }

   unsafe extern "system" fn apc_entry(_: usize) {
      let _ = panic::catch_unwind(AssertUnwindSafe(phencord_host::boot));
   }

   if reason == DLL_PROCESS_ATTACH {
      unsafe {
         DisableThreadLibraryCalls(module);
         QueueUserAPC(apc_entry, GetCurrentThread(), 0);
      }
   }
   1
}
