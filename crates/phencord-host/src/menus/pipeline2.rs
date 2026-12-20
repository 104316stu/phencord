//! Pipeline 2 (`leyline::hosted::menu::Menu`, `0xB0` B / `MenuItem` `0xE0` B /
//! `RowData` `0x178` B) context-menu renderer choke point for User,
//! ExpressionPicker, and MediaViewer menus.

use std::collections::HashSet;
#[cfg(any(
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "macos", target_arch = "aarch64")
))]
use std::sync::atomic::{
   AtomicUsize,
   Ordering,
};

#[cfg(any(
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "macos", target_arch = "aarch64")
))]
use phencord_hook::InlineHook;

#[cfg(any(
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "macos", target_arch = "aarch64")
))]
use super::MenuAddrs;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use super::targets::record_expr_picker_meta;
use super::{
   layout::{
      self,
      HOSTED_ITEM_SIZE,
   },
   registry::{
      self,
      normalize_menu_label,
   },
   targets::{
      fresh_expr_picker_meta,
      parse_expression_snowflake_from_url,
   },
};
use crate::plugins::api::menus::{
   MenuKind,
   MenuTarget,
};

#[cfg(any(
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "macos", target_arch = "aarch64")
))]
static ORIG_HOSTED_MENU_RENDER: AtomicUsize = AtomicUsize::new(0);
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
static ORIG_EXPR_PICKER_MENU: AtomicUsize = AtomicUsize::new(0);

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn attach_expr_picker_menu(addr: usize) {
   if addr == 0 || ORIG_EXPR_PICKER_MENU.load(Ordering::Acquire) != 0 {
      return;
   }
   // SAFETY: `expr_picker_menu` (`0x2625000` on macOS `2.0.101686` arm64) is
   // an indirect-return (`x8` `sret`) function verified to have a clean stack
   // prologue; `attach_sret_into` publishes the trampoline before patching.
   match unsafe {
      InlineHook::attach_sret_into(
         addr,
         expr_picker_menu_detour as *const () as usize,
         &ORIG_EXPR_PICKER_MENU,
      )
   } {
      Ok(hook) => {
         std::mem::forget(hook);
         log::info!("menus: attached pipeline2 hook 'expr_picker_menu'");
      },
      Err(e) => {
         log::warn!("menus: pipeline2 hook 'expr_picker_menu' failed: {e}");
      },
   }
}

#[cfg(any(
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "macos", target_arch = "aarch64")
))]
/// Installs the Pipeline 2 renderer hook lazily on first Pipeline 2 contributor
/// registration.
///
/// # Safety
/// `addrs.hosted_menu_render` must be a valid function entry in the live
/// Discord image.
pub(super) unsafe fn attach(addrs: &MenuAddrs) -> bool {
   if addrs.hosted_menu_render == 0 || addrs.alloc == 0 || addrs.dealloc == 0 {
      return false;
   }
   let rendered_ok = if ORIG_HOSTED_MENU_RENDER.load(Ordering::Acquire) != 0 {
      true
   } else {
      // SAFETY: `hosted_menu_render` is verified against the live Discord
      // image; `attach_sret_into` publishes the trampoline atomically before
      // overwriting target prologue bytes.
      match unsafe {
         InlineHook::attach_sret_into(
            addrs.hosted_menu_render,
            hosted_menu_render_detour as *const () as usize,
            &ORIG_HOSTED_MENU_RENDER,
         )
      } {
         Ok(hook) => {
            std::mem::forget(hook);
            log::info!("menus: attached pipeline2 hook 'hosted_menu_render'");
            true
         },
         Err(e) => {
            log::warn!("menus: pipeline2 hook 'hosted_menu_render' failed: {e}");
            false
         },
      }
   };
   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   if rendered_ok {
      attach_expr_picker_menu(addrs.expr_picker_menu);
   }
   rendered_ok
}

#[cfg(not(any(
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "macos", target_arch = "aarch64")
)))]
pub(super) unsafe fn attach(_addrs: &super::MenuAddrs) -> bool {
   false
}

/// Classifies a Pipeline 2 `Menu` from its `id` (`menu + 0x58`) and existing
/// row IDs.
pub(super) fn classify_hosted_menu(
   menu_id: &str,
   existing_ids: &HashSet<String>,
) -> Option<MenuTarget> {
   if let Some(uid_str) = menu_id
      .strip_prefix("user-menu-")
      .or_else(|| menu_id.strip_prefix("member-menu-"))
   {
      let mut t = MenuTarget::new(MenuKind::User);
      t.user_id = uid_str.parse::<u64>().ok();
      t.menu_id = Some(menu_id.to_owned());
      return Some(t);
   }
   if menu_id == "expression-picker" {
      let mut t = MenuTarget::new(MenuKind::ExpressionPicker);
      t.menu_id = Some(menu_id.to_owned());
      // When Dev Mode is enabled, Discord embeds the emoji/sticker snowflake in
      // the row ID.
      let mut devmode_id = None;
      for id in existing_ids {
         if let Some(raw) = id.strip_prefix("devmode-copy-id-") {
            if let Ok(sn) = raw.parse::<u64>() {
               if sn != 0 {
                  devmode_id = Some(sn);
                  break;
               }
            }
         }
      }
      if let Some(sn) = devmode_id {
         t.message_id = Some(sn);
         if let Some(meta) = fresh_expr_picker_meta() {
            let meta_id = meta.id.or_else(|| {
               meta
                  .url
                  .as_deref()
                  .and_then(parse_expression_snowflake_from_url)
            });
            if meta_id.is_none() || meta_id == Some(sn) {
               t.url = meta.url;
            }
         }
      } else if let Some(meta) = fresh_expr_picker_meta() {
         let parsed_id = meta.id.or_else(|| {
            meta
               .url
               .as_deref()
               .and_then(parse_expression_snowflake_from_url)
         });
         t.message_id = parsed_id;
         t.url = meta.url;
      }
      return Some(t);
   }
   if menu_id == "media-viewer-more" || menu_id == "image-context" {
      let mut t = MenuTarget::new(MenuKind::MediaViewer);
      t.menu_id = Some(menu_id.to_owned());
      return Some(t);
   }
   None
}

/// Inspects `Menu.items` and injects any deduplicated Pipeline 2 contributor
/// items.
///
/// # Safety
/// `menu` must point to a valid mutable `leyline::hosted::menu::Menu` whose
/// `items` `Vec` uses Discord's allocator.
pub(super) unsafe fn inject_into_hosted_menu(menu: *mut u8) -> usize {
   if menu.is_null() || !registry::has_pipeline2_contributors() {
      return 0;
   }
   // SAFETY: `menu` is a live `leyline::hosted::menu::Menu`: `+0x08` items ptr,
   // `+0x10` len, `+0x58` `id: SharedString`.
   let (menu_id, existing_ids, existing_labels) = unsafe {
      let Some(menu_id) = layout::read_shared_str(menu.add(0x58)) else {
         return 0;
      };
      let ptr = menu.add(8).cast::<*const u8>().read();
      let len = menu.add(0x10).cast::<usize>().read();
      // Bail out safely if the menu exceeds the scan cap or has a null backing
      // buffer with non-zero length, so we never skip deduplication and append
      // duplicates on re-renders.
      if len > 128 || (len > 0 && ptr.is_null()) {
         return 0;
      }
      let stride = layout::hosted_item_stride();
      let delta = stride.saturating_sub(HOSTED_ITEM_SIZE);
      let mut existing_ids = HashSet::new();
      let mut existing_labels = HashSet::new();
      for i in 0..len {
         let it = ptr.add(i * stride);
         if *it.add(0x30 + delta) == 0x1A {
            let row = it.add(0x38 + delta).cast::<*const u8>().read();
            if (row as usize) > 0x10000 {
               if let Some(rid) = layout::read_shared_str(row.add(0x70)) {
                  if !rid.is_empty() {
                     existing_ids.insert(rid.to_owned());
                  }
               }
               if let Some(lbl) = layout::read_shared_str(row.add(0x88)) {
                  let norm = normalize_menu_label(lbl);
                  if !norm.is_empty() {
                     existing_labels.insert(norm);
                  }
               }
            }
         }
      }
      (menu_id.to_owned(), existing_ids, existing_labels)
   };

   let Some(target) = classify_hosted_menu(&menu_id, &existing_ids) else {
      return 0;
   };
   let prepared = registry::collect_prepared_items(&target, &existing_ids, &existing_labels);
   let mut injected = 0usize;
   for item in &prepared {
      // SAFETY: `menu` is a valid mutable `Menu` backed by Discord's allocator.
      if unsafe { layout::append_hosted_menu_item(menu, item) } {
         injected += 1;
      } else {
         registry::release_slot(item.slot_id);
      }
   }
   injected
}

#[cfg(any(
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "macos", target_arch = "aarch64")
))]
unsafe extern "C-unwind" fn hosted_menu_render_detour(
   out: *mut u8,
   menu: *mut u8,
   window: *mut u8,
   app_ptr: *mut u8,
) -> *mut u8 {
   // SAFETY: `menu` is `&mut leyline::hosted::menu::Menu` passed to
   // `Menu::render`.
   unsafe {
      let _ = inject_into_hosted_menu(menu);
   }
   type FnTy = unsafe extern "C-unwind" fn(*mut u8, *mut u8, *mut u8, *mut u8) -> *mut u8;
   // SAFETY: trampoline published by `attach_sret_into` before hook
   // installation.
   unsafe {
      let orig: FnTy = std::mem::transmute(ORIG_HOSTED_MENU_RENDER.load(Ordering::Acquire));
      orig(out, menu, window, app_ptr)
   }
}

/// Reads a Discord `Option<String>` (`{ cap: usize, ptr: *const u8, len: usize
/// }`, `cap > isize::MAX` for `None` niche) without taking ownership.
///
/// # Safety
/// `p` must be null or point to a valid live 24-byte `Option<String>`.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(super) unsafe fn read_opt_rust_string<'a>(p: *const u8) -> Option<&'a str> {
   if (p as usize) <= 0x10000 {
      return None;
   }
   // SAFETY: caller guarantees `p` references a live `Option<String>` whose
   // `String` discriminant niche puts values `> isize::MAX` in `cap` (`+0x00`).
   unsafe {
      let cap = p.cast::<usize>().read_unaligned();
      if cap > isize::MAX as usize {
         return None;
      }
      let ptr = p.add(8).cast::<*const u8>().read_unaligned();
      let len = p.add(16).cast::<usize>().read_unaligned();
      if len == 0 || len > 2_048 || len > cap || (ptr as usize) <= 0x10000 {
         return None;
      }
      std::str::from_utf8(std::slice::from_raw_parts(ptr, len)).ok()
   }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
unsafe extern "C-unwind" fn expr_picker_menu_detour(
   out: *mut u8,
   target: *const u8,
   image_url: *const u8,
   handler_data: usize,
   handler_vtbl: usize,
) -> *mut u8 {
   // Verified against macOS arm64 Discord Phoenix `2.0.101686` (`0x2625000`):
   // - `target + 0x18`: `Option<String>` entity ID (formatted into
   //   `devmode-copy-id-{}`)
   // - `target + 0x60`: `u8` `is_sticker` (0 = emoji, 1 = sticker)
   // - `target + 0x61`: `u8` `fav_state` (0 = favorite, 1 = unfavorite, 2 =
   //   hidden)
   // - `image_url` (`x1`): `*const Option<String>` cloned from `target + 0x48`
   if (target as usize) > 0x10000 {
      // SAFETY: `target` and `image_url` are live borrowed arguments for the
      // duration of `expr_picker_menu_rva`.
      unsafe {
         let is_sticker = *target.add(0x60) != 0;
         let fav_state = *target.add(0x61);
         let id = read_opt_rust_string(target.add(0x18)).and_then(|s| s.parse::<u64>().ok());
         let url = read_opt_rust_string(image_url).map(str::to_owned);
         if id.is_some() || url.is_some() {
            record_expr_picker_meta(is_sticker, fav_state, id, url);
         }
      }
   }
   type FnTy = unsafe extern "C-unwind" fn(*mut u8, *const u8, *const u8, usize, usize) -> *mut u8;
   // SAFETY: trampoline published by `attach_sret_into` before hook
   // installation.
   unsafe {
      let orig: FnTy = std::mem::transmute(ORIG_EXPR_PICKER_MENU.load(Ordering::Acquire));
      orig(out, target, image_url, handler_data, handler_vtbl)
   }
}
