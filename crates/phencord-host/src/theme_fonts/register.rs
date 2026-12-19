//! Process-local OS font registration backends for `@font-face` file sources.

/// Registers validated TTF/OTF/TTC font bytes strictly inside the current
/// process (zero system install).
///
/// Returns:
/// - `Ok(true)` if the OS font manager accepted the font bytes,
/// - `Ok(false)` if local file registration is not yet wired on this OS,
/// - `Err(reason)` if the OS rejected the font bytes.
pub(crate) fn register_font_bytes(bytes: &[u8]) -> Result<bool, String> {
   if bytes.is_empty() {
      return Err("font data is empty".to_owned());
   }
   platform::register_font_bytes(bytes)
}

#[cfg(target_os = "macos")]
mod platform {
   use std::ffi::{
      CStr,
      c_char,
      c_void,
   };

   type CFIndex = isize;
   type CFAllocatorRef = *const c_void;
   type CFDataRef = *const c_void;
   type CFErrorRef = *mut c_void;
   type CFStringRef = *const c_void;
   type CGDataProviderRef = *const c_void;
   type CGFontRef = *const c_void;

   const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

   #[link(name = "CoreFoundation", kind = "framework")]
   extern "C" {
      fn CFDataCreate(allocator: CFAllocatorRef, bytes: *const u8, length: CFIndex) -> CFDataRef;
      fn CFRelease(cf: *const c_void);
      fn CFErrorCopyDescription(err: CFErrorRef) -> CFStringRef;
      fn CFStringGetLength(the_string: CFStringRef) -> CFIndex;
      fn CFStringGetCString(
         the_string: CFStringRef,
         buffer: *mut c_char,
         buffer_size: CFIndex,
         encoding: u32,
      ) -> u8;
   }

   #[link(name = "CoreGraphics", kind = "framework")]
   extern "C" {
      fn CGDataProviderCreateWithCFData(data: CFDataRef) -> CGDataProviderRef;
      fn CGDataProviderRelease(provider: CGDataProviderRef);
      fn CGFontCreateWithDataProvider(provider: CGDataProviderRef) -> CGFontRef;
      fn CGFontRelease(font: CGFontRef);
   }

   #[link(name = "CoreText", kind = "framework")]
   extern "C" {
      fn CTFontManagerRegisterGraphicsFont(font: CGFontRef, error: *mut CFErrorRef) -> u8;
   }

   struct OwnedCf(CFDataRef);
   impl Drop for OwnedCf {
      fn drop(&mut self) {
         if !self.0.is_null() {
            // SAFETY: `OwnedCf` takes ownership of a Create/Copy-rule CF ref
            // and releases it exactly once.
            unsafe { CFRelease(self.0) };
         }
      }
   }

   struct OwnedProvider(CGDataProviderRef);
   impl Drop for OwnedProvider {
      fn drop(&mut self) {
         if !self.0.is_null() {
            // SAFETY: `OwnedProvider` owns the `CGDataProviderRef` returned by
            // `CGDataProviderCreateWithCFData` and releases it once.
            unsafe { CGDataProviderRelease(self.0) };
         }
      }
   }

   struct OwnedFont(CGFontRef);
   impl Drop for OwnedFont {
      fn drop(&mut self) {
         if !self.0.is_null() {
            // SAFETY: `OwnedFont` owns the `CGFontRef` returned by
            // `CGFontCreateWithDataProvider` and releases it once.
            unsafe { CGFontRelease(self.0) };
         }
      }
   }

   fn cf_error_description(err: CFErrorRef) -> String {
      if err.is_null() {
         return "unknown CoreText error".to_owned();
      }
      // SAFETY: `err` is a live `CFErrorRef`; `CFErrorCopyDescription` returns
      // a Copy-rule `CFStringRef` wrapped immediately in `OwnedCf`.
      let desc = OwnedCf(unsafe { CFErrorCopyDescription(err) });
      if desc.0.is_null() {
         return "CoreText error (no description)".to_owned();
      }
      // SAFETY: `desc.0` is a valid non-null `CFStringRef`.
      let len = unsafe { CFStringGetLength(desc.0) };
      let cap = usize::try_from(len)
         .ok()
         .and_then(|n| n.checked_mul(4))
         .and_then(|n| n.checked_add(1))
         .unwrap_or(512)
         .clamp(64, 4096);
      let mut buf = vec![0u8; cap];
      // SAFETY: `buf` holds `cap` writable bytes; `CFStringGetCString`
      // NUL-terminates on success.
      let ok = unsafe {
         CFStringGetCString(
            desc.0,
            buf.as_mut_ptr().cast::<c_char>(),
            cap as CFIndex,
            K_CF_STRING_ENCODING_UTF8,
         )
      };
      if ok == 0 {
         return "CoreText error (description unavailable)".to_owned();
      }
      CStr::from_bytes_until_nul(&buf)
         .map(|s| s.to_string_lossy().into_owned())
         .unwrap_or_else(|_| "CoreText error".to_owned())
   }

   pub(super) fn register_font_bytes(bytes: &[u8]) -> Result<bool, String> {
      let len = CFIndex::try_from(bytes.len()).map_err(|_| "font length overflow".to_owned())?;

      // SAFETY: `kCFAllocatorDefault` (null) causes `CFDataCreate` to copy
      // `bytes[..len]` into CF-managed memory; all returned CoreFoundation /
      // CoreGraphics refs are immediately wrapped in RAII drop guards.
      let cf_data = OwnedCf(unsafe { CFDataCreate(std::ptr::null(), bytes.as_ptr(), len) });
      if cf_data.0.is_null() {
         return Err("CFDataCreate returned null".to_owned());
      }

      // SAFETY: `cf_data.0` is a valid non-null `CFDataRef` retained for the
      // duration of this call; `CGDataProviderCreateWithCFData` retains it
      // internally.
      let provider = OwnedProvider(unsafe { CGDataProviderCreateWithCFData(cf_data.0) });
      if provider.0.is_null() {
         return Err("CGDataProviderCreateWithCFData returned null".to_owned());
      }

      // SAFETY: `provider.0` is a valid non-null `CGDataProviderRef`.
      let cg_font = OwnedFont(unsafe { CGFontCreateWithDataProvider(provider.0) });
      if cg_font.0.is_null() {
         return Err("CGFontCreateWithDataProvider rejected font data".to_owned());
      }

      let mut err: CFErrorRef = std::ptr::null_mut();
      // SAFETY: `cg_font.0` is a valid non-null `CGFontRef` and `&mut err` is a
      // valid out-parameter initialized to null; any returned `CFErrorRef` is
      // immediately wrapped in `OwnedCf` so it is released once.
      let ok = unsafe { CTFontManagerRegisterGraphicsFont(cg_font.0, &mut err) };
      let _owned_err = OwnedCf(err.cast_const());
      if ok == 0 {
         return Err(cf_error_description(err));
      }
      Ok(true)
   }
}

#[cfg(target_os = "windows")]
mod platform {
   use std::sync::atomic::{
      AtomicBool,
      Ordering,
   };

   static WARNED_WINDOWS: AtomicBool = AtomicBool::new(false);

   pub(super) fn register_font_bytes(_bytes: &[u8]) -> Result<bool, String> {
      // GPUI uses DirectWrite on Windows, which ignores GDI-only
      // `AddFontMemResourceEx` private memory fonts. Returning `Ok(false)`
      // avoids aliasing Discord's font to an unresolved family name while
      // leaving `src: local(...)` family remapping active.
      if !WARNED_WINDOWS.swap(true, Ordering::AcqRel) {
         log::info!(
            "theme_fonts: local file registration on Windows requires TextSystem::add_fonts \
             (DirectWrite ignores GDI AddFontMemResourceEx); local() family remapping remains \
             active"
         );
      }
      Ok(false)
   }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
   use std::sync::atomic::{
      AtomicBool,
      Ordering,
   };

   static WARNED_LINUX: AtomicBool = AtomicBool::new(false);

   pub(super) fn register_font_bytes(_bytes: &[u8]) -> Result<bool, String> {
      if !WARNED_LINUX.swap(true, Ordering::AcqRel) {
         log::info!(
            "theme_fonts: local file registration on Linux awaits TextSystem::add_fonts wiring; \
             local() family remapping remains active"
         );
      }
      Ok(false)
   }
}
