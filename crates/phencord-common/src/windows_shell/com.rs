//! Minimal RAII COM wrappers for `IShellLinkW`, `IPersistFile`, and
//! `SHGetKnownFolderPath`. All `unsafe` FFI in `windows_shell` is isolated
//! here behind safe Rust methods.

use std::{
   ffi::{
      OsStr,
      OsString,
      c_void,
   },
   marker::PhantomData,
   os::windows::ffi::{
      OsStrExt,
      OsStringExt,
   },
   path::{
      Path,
      PathBuf,
   },
   ptr,
};

use anyhow::{
   Result,
   bail,
};

const COINIT_APARTMENTTHREADED: u32 = 0x2;
const CLSCTX_INPROC_SERVER: u32 = 0x1;
const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const RPC_E_CHANGED_MODE: i32 = 0x8001_0106u32 as i32;
const STGM_READ: u32 = 0x0000_0000;
const SLGP_RAWPATH: u32 = 0x0004;
const WIDE_BUF_LEN: usize = 4096;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
   data1: u32,
   data2: u16,
   data3: u16,
   data4: [u8; 8],
}

const CLSID_SHELL_LINK: Guid = Guid {
   data1: 0x0002_1401,
   data2: 0x0000,
   data3: 0x0000,
   data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_ISHELL_LINK_W: Guid = Guid {
   data1: 0x0002_14F9,
   data2: 0x0000,
   data3: 0x0000,
   data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_IPERSIST_FILE: Guid = Guid {
   data1: 0x0000_010B,
   data2: 0x0000,
   data3: 0x0000,
   data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

// Known folder GUIDs from Windows SDK `KnownFolders.h`.
const FOLDERID_DESKTOP: Guid = Guid {
   data1: 0xB4BF_CC3A,
   data2: 0xDB2C,
   data3: 0x424C,
   data4: [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41],
};
const FOLDERID_START_MENU: Guid = Guid {
   data1: 0x625B_53C3,
   data2: 0xAB48,
   data3: 0x4EC1,
   data4: [0xBA, 0x1F, 0xA1, 0xEF, 0x41, 0x46, 0xFC, 0x19],
};
const FOLDERID_PROGRAMS: Guid = Guid {
   data1: 0xA77F_5D77,
   data2: 0x2E2B,
   data3: 0x44C3,
   data4: [0xA6, 0xA2, 0xAB, 0xA6, 0x01, 0x05, 0x4A, 0x51],
};
const FOLDERID_ROAMING_APPDATA: Guid = Guid {
   data1: 0x3EB6_85DB,
   data2: 0x65F9,
   data3: 0x4CF6,
   data4: [0xA0, 0x3A, 0xE3, 0xEF, 0x65, 0x72, 0x9F, 0x3D],
};

#[link(name = "ole32")]
extern "system" {
   fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
   fn CoUninitialize();
   fn CoCreateInstance(
      rclsid: *const Guid,
      p_unk_outer: *mut c_void,
      dw_cls_context: u32,
      riid: *const Guid,
      ppv: *mut *mut c_void,
   ) -> i32;
   fn CoTaskMemFree(pv: *mut c_void);
}

#[link(name = "shell32")]
extern "system" {
   fn SHGetKnownFolderPath(
      rfid: *const Guid,
      dw_flags: u32,
      h_token: *mut c_void,
      ppsz_path: *mut *mut u16,
   ) -> i32;
}

type QueryInterfaceFn =
   unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;
type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
type GetPathFn = unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> i32;
type GetStrFn = unsafe extern "system" fn(*mut c_void, *mut u16, i32) -> i32;
type SetStrFn = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;
type GetIconFn = unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut i32) -> i32;
type SetIconFn = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32;
type LoadFileFn = unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32;
type SaveFileFn = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32;

#[derive(Clone, Copy)]
pub(super) enum KnownFolder {
   Desktop,
   StartMenu,
   Programs,
   RoamingAppData,
}

fn to_wide(s: &OsStr) -> Vec<u16> {
   s.encode_wide().chain(Some(0)).collect()
}

fn from_wide_buf(buf: &[u16]) -> OsString {
   let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
   OsString::from_wide(&buf[..len])
}

struct CoTaskMemGuard(*mut u16);

impl Drop for CoTaskMemGuard {
   fn drop(&mut self) {
      if !self.0.is_null() {
         // SAFETY: `self.0` was allocated by `SHGetKnownFolderPath` via the
         // COM task allocator.
         unsafe {
            CoTaskMemFree(self.0.cast());
         }
         self.0 = ptr::null_mut();
      }
   }
}

/// Resolves a Windows Known Folder path via `SHGetKnownFolderPath`.
pub(super) fn known_folder_path(folder: KnownFolder) -> Option<PathBuf> {
   let guid = match folder {
      KnownFolder::Desktop => &FOLDERID_DESKTOP,
      KnownFolder::StartMenu => &FOLDERID_START_MENU,
      KnownFolder::Programs => &FOLDERID_PROGRAMS,
      KnownFolder::RoamingAppData => &FOLDERID_ROAMING_APPDATA,
   };
   let mut raw: *mut u16 = ptr::null_mut();
   // SAFETY: Passes a valid static GUID pointer and output pointer; returned
   // buffer is freed by `CoTaskMemGuard`.
   let hr = unsafe { SHGetKnownFolderPath(guid, 0, ptr::null_mut(), &mut raw) };
   if hr < 0 || raw.is_null() {
      return None;
   }
   let _guard = CoTaskMemGuard(raw);
   let mut len = 0usize;
   // SAFETY: `SHGetKnownFolderPath` returns a NUL-terminated UTF-16 string.
   while unsafe { *raw.add(len) } != 0 {
      len += 1;
   }
   // SAFETY: `raw` points to `len` initialized `u16` elements before the NUL.
   let slice = unsafe { std::slice::from_raw_parts(raw, len) };
   let path = PathBuf::from(OsString::from_wide(slice));
   (!path.as_os_str().is_empty()).then_some(path)
}

/// Thread-local STA COM session. `!Send + !Sync` ensures `CoUninitialize` runs
/// on the same thread that initialized COM, and borrowing `&ComSession` forces
/// all `ShellLink` objects to release before `CoUninitialize`.
pub(super) struct ComSession {
   should_uninit: bool,
   _not_send:     PhantomData<*mut ()>,
}

impl ComSession {
   pub(super) fn init_sta() -> Result<Self> {
      // SAFETY: Initializes COM on the current thread; paired with
      // `CoUninitialize` in `Drop` strictly when `CoInitializeEx` returns
      // `S_OK` or `S_FALSE` (never on `RPC_E_CHANGED_MODE`).
      let hr = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED) };
      let should_uninit = hr == S_OK || hr == S_FALSE;
      if !should_uninit && hr != RPC_E_CHANGED_MODE {
         bail!("CoInitializeEx failed with HRESULT {hr:#x}");
      }
      Ok(Self {
         should_uninit,
         _not_send: PhantomData,
      })
   }
}

impl Drop for ComSession {
   fn drop(&mut self) {
      if self.should_uninit {
         // SAFETY: Matches the successful `CoInitializeEx` call on this thread;
         // all `ShellLink<'_>` values borrowing `self` have already dropped.
         unsafe {
            CoUninitialize();
         }
      }
   }
}

struct ComPtr(*mut c_void);

impl ComPtr {
   /// # Safety
   /// `slot` must be a valid vtable index on the COM interface held by `self`.
   unsafe fn vtable_slot(&self, slot: usize) -> *const c_void {
      let vtbl = *(self.0.cast::<*const *const c_void>());
      *vtbl.add(slot)
   }
}

impl Drop for ComPtr {
   fn drop(&mut self) {
      if !self.0.is_null() {
         // SAFETY: `self.0` is an owned COM interface pointer; slot 2 is
         // `IUnknown::Release`.
         unsafe {
            let release: ReleaseFn = std::mem::transmute(self.vtable_slot(2));
            release(self.0);
         }
         self.0 = ptr::null_mut();
      }
   }
}

/// Safe handle over a Windows `IShellLinkW` + `IPersistFile` pair.
pub(super) struct ShellLink<'a> {
   _session: &'a ComSession,
   link:     ComPtr,
   persist:  ComPtr,
}

impl<'a> ShellLink<'a> {
   pub(super) fn create(session: &'a ComSession) -> Result<Self> {
      let mut raw_link: *mut c_void = ptr::null_mut();
      // SAFETY: COM is initialized via `session`; static CLSID/IID pointers
      // are valid for the call.
      let hr = unsafe {
         CoCreateInstance(
            &CLSID_SHELL_LINK,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELL_LINK_W,
            &mut raw_link,
         )
      };
      if hr < 0 || raw_link.is_null() {
         bail!("CoCreateInstance(ShellLink) failed with HRESULT {hr:#x}");
      }
      let link = ComPtr(raw_link);

      let mut raw_persist: *mut c_void = ptr::null_mut();
      // SAFETY: `link` is a valid `IShellLinkW`; vtable slot 0 is
      // `IUnknown::QueryInterface`.
      let hr_qi = unsafe {
         let qi: QueryInterfaceFn = std::mem::transmute(link.vtable_slot(0));
         qi(link.0, &IID_IPERSIST_FILE, &mut raw_persist)
      };
      if hr_qi < 0 || raw_persist.is_null() {
         bail!("QueryInterface(IPersistFile) failed with HRESULT {hr_qi:#x}");
      }
      Ok(Self {
         _session: session,
         link,
         persist: ComPtr(raw_persist),
      })
   }

   /// Loads an existing `.lnk` file read-only (`STGM_READ`) without modifying
   /// it or invoking `IShellLinkW::Resolve`.
   pub(super) fn load(session: &'a ComSession, lnk_path: &Path) -> Result<Self> {
      let this = Self::create(session)?;
      let path_w = to_wide(lnk_path.as_os_str());
      // SAFETY: `persist` is a valid `IPersistFile`; slot 5 is `Load` and
      // `path_w` is NUL-terminated.
      let hr = unsafe {
         let load_fn: LoadFileFn = std::mem::transmute(this.persist.vtable_slot(5));
         load_fn(this.persist.0, path_w.as_ptr(), STGM_READ)
      };
      if hr < 0 {
         bail!("IPersistFile::Load failed with HRESULT {hr:#x}");
      }
      Ok(this)
   }

   /// Reads the shortcut target path without resolving missing targets.
   pub(super) fn path(&self) -> Result<Option<PathBuf>> {
      for flags in [0u32, SLGP_RAWPATH] {
         let mut buf = vec![0u16; WIDE_BUF_LEN];
         // SAFETY: `link` is a valid `IShellLinkW`; slot 3 is `GetPath`. `buf`
         // has `buf.len()` writable UTF-16 units and `pfd` may be null.
         let hr = unsafe {
            let get_path: GetPathFn = std::mem::transmute(self.link.vtable_slot(3));
            get_path(
               self.link.0,
               buf.as_mut_ptr(),
               buf.len() as i32,
               ptr::null_mut(),
               flags,
            )
         };
         if hr < 0 {
            bail!("IShellLinkW::GetPath failed with HRESULT {hr:#x}");
         }
         if hr == S_OK {
            let os = from_wide_buf(&buf);
            if !os.is_empty() {
               return Ok(Some(PathBuf::from(os)));
            }
         }
      }
      Ok(None)
   }

   fn get_wide_str(&self, slot: usize, label: &str) -> Result<OsString> {
      let mut buf = vec![0u16; WIDE_BUF_LEN];
      // SAFETY: Caller passes a valid `IShellLinkW` getter slot taking
      // `(this, *mut u16, cch)`.
      let hr = unsafe {
         let getter: GetStrFn = std::mem::transmute(self.link.vtable_slot(slot));
         getter(self.link.0, buf.as_mut_ptr(), buf.len() as i32)
      };
      if hr < 0 {
         bail!("IShellLinkW::{label} failed with HRESULT {hr:#x}");
      }
      Ok(from_wide_buf(&buf))
   }

   fn set_wide_str(&self, slot: usize, label: &str, value: &OsStr) -> Result<()> {
      let wide = to_wide(value);
      // SAFETY: Caller passes a valid `IShellLinkW` setter slot taking
      // `(this, *const u16)` and `wide` is NUL-terminated.
      let hr = unsafe {
         let setter: SetStrFn = std::mem::transmute(self.link.vtable_slot(slot));
         setter(self.link.0, wide.as_ptr())
      };
      if hr < 0 {
         bail!("IShellLinkW::{label} failed with HRESULT {hr:#x}");
      }
      Ok(())
   }

   #[cfg(test)]
   pub(super) fn description(&self) -> Result<String> {
      Ok(self
         .get_wide_str(6, "GetDescription")?
         .to_string_lossy()
         .into_owned())
   }

   pub(super) fn set_description(&self, desc: &str) -> Result<()> {
      self.set_wide_str(7, "SetDescription", OsStr::new(desc))
   }

   pub(super) fn working_directory(&self) -> Result<PathBuf> {
      Ok(PathBuf::from(self.get_wide_str(8, "GetWorkingDirectory")?))
   }

   pub(super) fn set_working_directory(&self, dir: &Path) -> Result<()> {
      self.set_wide_str(9, "SetWorkingDirectory", dir.as_os_str())
   }

   pub(super) fn arguments(&self) -> Result<String> {
      Ok(self
         .get_wide_str(10, "GetArguments")?
         .to_string_lossy()
         .into_owned())
   }

   pub(super) fn set_arguments(&self, args: &str) -> Result<()> {
      self.set_wide_str(11, "SetArguments", OsStr::new(args))
   }

   pub(super) fn icon_location(&self) -> Result<(PathBuf, i32)> {
      let mut buf = vec![0u16; WIDE_BUF_LEN];
      let mut icon_index = 0i32;
      // SAFETY: `link` is a valid `IShellLinkW`; slot 16 is `GetIconLocation`.
      let hr = unsafe {
         let get_icon: GetIconFn = std::mem::transmute(self.link.vtable_slot(16));
         get_icon(
            self.link.0,
            buf.as_mut_ptr(),
            buf.len() as i32,
            &mut icon_index,
         )
      };
      if hr < 0 {
         bail!("IShellLinkW::GetIconLocation failed with HRESULT {hr:#x}");
      }
      Ok((PathBuf::from(from_wide_buf(&buf)), icon_index))
   }

   pub(super) fn set_icon_location(&self, icon: &Path, index: i32) -> Result<()> {
      let wide = to_wide(icon.as_os_str());
      // SAFETY: `link` is a valid `IShellLinkW`; slot 17 is `SetIconLocation`
      // and `wide` is NUL-terminated.
      let hr = unsafe {
         let set_icon: SetIconFn = std::mem::transmute(self.link.vtable_slot(17));
         set_icon(self.link.0, wide.as_ptr(), index)
      };
      if hr < 0 {
         bail!("IShellLinkW::SetIconLocation failed with HRESULT {hr:#x}");
      }
      Ok(())
   }

   pub(super) fn set_path(&self, target: &Path) -> Result<()> {
      self.set_wide_str(20, "SetPath", target.as_os_str())
   }

   pub(super) fn save(&self, lnk_path: &Path) -> Result<()> {
      let wide = to_wide(lnk_path.as_os_str());
      // SAFETY: `persist` is a valid `IPersistFile`; slot 6 is `Save` and
      // `wide` is NUL-terminated.
      let hr = unsafe {
         let save_fn: SaveFileFn = std::mem::transmute(self.persist.vtable_slot(6));
         save_fn(self.persist.0, wide.as_ptr(), 1)
      };
      if hr < 0 {
         bail!("IPersistFile::Save failed with HRESULT {hr:#x}");
      }
      Ok(())
   }
}
