//! Minimal RAII COM wrappers for `IShellLinkW`, `IPersistFile`, and
//! `SHGetKnownFolderPath(FOLDERID_Desktop)`. All `unsafe` FFI is isolated here.

use std::{
   ffi::{
      OsStr,
      OsString,
      c_void,
   },
   marker::PhantomData,
   mem::transmute,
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

const BUF: usize = 4096;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid(u32, u16, u16, [u8; 8]);

const CLSID_LINK: Guid = Guid(0x0002_1401, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_LINK_W: Guid = Guid(0x0002_14F9, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_PERSIST: Guid = Guid(0x0000_010B, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const FOLDERID_DESKTOP: Guid = Guid(0xB4BF_CC3A, 0xDB2C, 0x424C, [
   0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41,
]);

#[link(name = "ole32")]
extern "system" {
   fn CoInitializeEx(r: *mut c_void, init: u32) -> i32;
   fn CoUninitialize();
   fn CoCreateInstance(
      c: *const Guid,
      o: *mut c_void,
      ctx: u32,
      i: *const Guid,
      p: *mut *mut c_void,
   ) -> i32;
   fn CoTaskMemFree(pv: *mut c_void);
}

#[link(name = "shell32")]
extern "system" {
   fn SHGetKnownFolderPath(id: *const Guid, f: u32, t: *mut c_void, out: *mut *mut u16) -> i32;
}

fn check(hr: i32, op: &str) -> Result<()> {
   if hr < 0 {
      bail!("{op} failed: {hr:#x}");
   }
   Ok(())
}

fn wide(s: &OsStr) -> Vec<u16> {
   s.encode_wide().chain(Some(0)).collect()
}

fn from_wide(buf: &[u16]) -> OsString {
   OsString::from_wide(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
}

struct TaskMem(*mut u16);

impl Drop for TaskMem {
   fn drop(&mut self) {
      if !self.0.is_null() {
         // SAFETY: Allocated by `SHGetKnownFolderPath`.
         unsafe { CoTaskMemFree(self.0.cast()) };
      }
   }
}

pub(super) fn desktop_dir() -> Option<PathBuf> {
   let mut raw = ptr::null_mut();
   // SAFETY: Valid static GUID and out pointer; freed by `TaskMem`.
   if unsafe { SHGetKnownFolderPath(&FOLDERID_DESKTOP, 0, ptr::null_mut(), &mut raw) } < 0
      || raw.is_null()
   {
      return None;
   }
   let _guard = TaskMem(raw);
   let mut len = 0;
   // SAFETY: NUL-terminated UTF-16 string from `SHGetKnownFolderPath`.
   while unsafe { *raw.add(len) } != 0 {
      len += 1;
   }
   // SAFETY: `raw` is valid for `len` initialized `u16` values.
   let p = PathBuf::from(OsString::from_wide(unsafe {
      std::slice::from_raw_parts(raw, len)
   }));
   (!p.as_os_str().is_empty()).then_some(p)
}

/// Thread-local STA COM session; `&ComSession` guarantees every `ShellLink`
/// drops before `CoUninitialize`.
pub(super) struct ComSession(bool, PhantomData<*mut ()>);

impl ComSession {
   pub(super) fn init_sta() -> Result<Self> {
      // SAFETY: Paired with `CoUninitialize` strictly on `S_OK`/`S_FALSE`.
      let hr = unsafe { CoInitializeEx(ptr::null_mut(), 0x2) };
      let own = hr == 0 || hr == 1;
      if !own && hr != 0x8001_0106u32 as i32 {
         check(hr, "CoInitializeEx")?;
      }
      Ok(Self(own, PhantomData))
   }
}

impl Drop for ComSession {
   fn drop(&mut self) {
      if self.0 {
         // SAFETY: Matches `CoInitializeEx` on this thread.
         unsafe { CoUninitialize() };
      }
   }
}

struct ComPtr(*mut c_void);

impl ComPtr {
   /// # Safety
   /// `slot` must be a valid vtable index on the held COM interface.
   unsafe fn slot(&self, slot: usize) -> *const c_void {
      *(*(self.0.cast::<*const *const c_void>())).add(slot)
   }

   /// # Safety
   /// `slot` must take `(this, *const u16, u32) -> HRESULT`.
   unsafe fn call_wide_u32(&self, slot: usize, op: &str, val: &OsStr, arg: u32) -> Result<()> {
      let w = wide(val);
      let f: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32 =
         transmute(self.slot(slot));
      check(f(self.0, w.as_ptr(), arg), op)
   }
}

impl Drop for ComPtr {
   fn drop(&mut self) {
      if !self.0.is_null() {
         // SAFETY: Owned COM pointer; slot 2 is `IUnknown::Release`.
         unsafe {
            let f: unsafe extern "system" fn(*mut c_void) -> u32 = transmute(self.slot(2));
            f(self.0);
         }
      }
   }
}

/// A text of a shortcut, each with the slot of `IShellLinkW` that sets it.
#[derive(Clone, Copy)]
pub(super) enum LinkText {
   Description = 7,
   WorkDir     = 9,
   #[cfg(test)]
   Arguments   = 11,
   Target      = 20,
}

/// The same texts with the slots that read them.
#[cfg(test)]
#[derive(Clone, Copy)]
pub(super) enum LinkTextRead {
   Description = 6,
   WorkDir     = 8,
   Arguments   = 10,
}

pub(super) struct ShellLink<'a> {
   _session: &'a ComSession,
   link:     ComPtr,
   persist:  ComPtr,
}

impl<'a> ShellLink<'a> {
   pub(super) fn create(s: &'a ComSession) -> Result<Self> {
      let (mut raw, mut pf) = (ptr::null_mut(), ptr::null_mut());
      // SAFETY: COM initialized via `s`; static GUIDs are valid.
      let hr = unsafe { CoCreateInstance(&CLSID_LINK, ptr::null_mut(), 1, &IID_LINK_W, &mut raw) };
      check(hr, "CoCreateInstance")?;
      if raw.is_null() {
         bail!("CoCreateInstance returned null");
      }
      let link = ComPtr(raw);
      // SAFETY: `link` is `IShellLinkW`; slot 0 is `IUnknown::QueryInterface`.
      let hr = unsafe {
         let qi: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
            transmute(link.slot(0));
         qi(link.0, &IID_PERSIST, &mut pf)
      };
      check(hr, "QueryInterface")?;
      if pf.is_null() {
         bail!("QueryInterface returned null");
      }
      Ok(Self {
         _session: s,
         link,
         persist: ComPtr(pf),
      })
   }

   /// Loads an existing `.lnk` read-only (`STGM_READ`) without `Resolve`.
   pub(super) fn load(s: &'a ComSession, path: &Path) -> Result<Self> {
      let this = Self::create(s)?;
      // SAFETY: `persist` is `IPersistFile`; slot 5 is `Load(path, STGM_READ)`.
      unsafe { this.persist.call_wide_u32(5, "Load", path.as_os_str(), 0)? };
      Ok(this)
   }

   pub(super) fn path(&self) -> Result<Option<PathBuf>> {
      let mut buf = vec![0u16; BUF];
      // SAFETY: `link` is `IShellLinkW`; slot 3 is `GetPath`.
      let hr = unsafe {
         let f: unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> i32 =
            transmute(self.link.slot(3));
         f(
            self.link.0,
            buf.as_mut_ptr(),
            BUF as i32,
            ptr::null_mut(),
            0,
         )
      };
      check(hr, "GetPath")?;
      Ok((hr == 0)
         .then(|| from_wide(&buf))
         .filter(|s| !s.is_empty())
         .map(PathBuf::from))
   }

   #[cfg(test)]
   pub(super) fn get_str(&self, what: LinkTextRead) -> Result<OsString> {
      let mut buf = vec![0u16; BUF];
      // SAFETY: every `LinkTextRead` is a `(this, *mut u16, cch)` getter.
      let hr = unsafe {
         let f: unsafe extern "system" fn(*mut c_void, *mut u16, i32) -> i32 =
            transmute(self.link.slot(what as usize));
         f(self.link.0, buf.as_mut_ptr(), BUF as i32)
      };
      check(hr, "IShellLinkW getter")?;
      Ok(from_wide(&buf))
   }

   pub(super) fn set_str(&self, what: LinkText, val: &OsStr) -> Result<()> {
      let w = wide(val);
      // SAFETY: every `LinkText` is a `(this, *const u16)` setter.
      let hr = unsafe {
         let f: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
            transmute(self.link.slot(what as usize));
         f(self.link.0, w.as_ptr())
      };
      check(hr, "IShellLinkW setter")
   }

   pub(super) fn icon_location(&self) -> Result<(PathBuf, i32)> {
      let (mut buf, mut idx) = (vec![0u16; BUF], 0);
      // SAFETY: `link` is `IShellLinkW`; slot 16 is `GetIconLocation`.
      let hr = unsafe {
         let f: unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut i32) -> i32 =
            transmute(self.link.slot(16));
         f(self.link.0, buf.as_mut_ptr(), BUF as i32, &mut idx)
      };
      check(hr, "GetIconLocation")?;
      Ok((PathBuf::from(from_wide(&buf)), idx))
   }

   pub(super) fn set_icon(&self, icon: &Path, idx: i32) -> Result<()> {
      // SAFETY: `link` is `IShellLinkW`; slot 17 is `SetIconLocation`.
      unsafe {
         self
            .link
            .call_wide_u32(17, "SetIcon", icon.as_os_str(), idx as u32)
      }
   }

   pub(super) fn save(&self, path: &Path) -> Result<()> {
      // SAFETY: `persist` is `IPersistFile`; slot 6 is `Save(path, TRUE)`.
      unsafe { self.persist.call_wide_u32(6, "Save", path.as_os_str(), 1) }
   }
}
