//! Pipeline 2 (`leyline::hosted::menu::Menu`, `0xB0` B / `MenuItem` `0xE0` B /
//! `RowData` `0x178` B) context-menu renderer choke point for User,
//! ExpressionPicker, and MediaViewer menus.

use std::collections::HashSet;
#[cfg(any(
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "macos", target_arch = "aarch64"),
   all(test, target_os = "linux", target_arch = "x86_64")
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
#[cfg(any(
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "macos", target_arch = "aarch64"),
   all(test, target_os = "linux", target_arch = "x86_64")
))]
use super::targets::{
   clear_expr_picker_meta,
   record_expr_picker_meta,
};
use super::{
   arrange::{
      Entry,
      RowInfo,
      arrange,
   },
   image_url,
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
#[cfg(any(
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "macos", target_arch = "aarch64"),
   all(test, target_os = "linux", target_arch = "x86_64")
))]
static ORIG_EXPR_PICKER_MENU: AtomicUsize = AtomicUsize::new(0);

#[cfg(all(
   test,
   any(
      all(target_os = "macos", target_arch = "aarch64"),
      all(target_os = "windows", target_arch = "x86_64"),
      all(target_os = "linux", target_arch = "x86_64")
   )
))]
pub(super) fn orig_expr_picker_menu_slot() -> &'static AtomicUsize {
   &ORIG_EXPR_PICKER_MENU
}

/// Installs the Pipeline 2 `expr_picker_menu` metadata hook lazily only when
/// an `ExpressionPicker` contributor is registered.
#[cfg(any(
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "macos", target_arch = "aarch64")
))]
pub(super) unsafe fn attach_expr_picker_menu(addrs: &MenuAddrs) -> bool {
   let addr = addrs.expr_picker_menu;
   if addr == 0 {
      return false;
   }
   if ORIG_EXPR_PICKER_MENU.load(Ordering::Acquire) != 0 {
      return true;
   }
   // SAFETY: `expr_picker_menu` is verified on Discord Phoenix `2.0.101686`
   // across macOS arm64 (`0x2625000`, `x8` sret) and Windows x64 (`0x369158b`,
   // 14B detour safe / 19B stolen, `rcx` sret -> `rax`); `attach_sret_into`
   // publishes the trampoline before patching.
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
         true
      },
      Err(e) => {
         log::warn!("menus: pipeline2 hook 'expr_picker_menu' failed: {e}");
         false
      },
   }
}

#[cfg(not(any(
   all(target_os = "windows", target_arch = "x86_64"),
   all(target_os = "macos", target_arch = "aarch64")
)))]
pub(super) unsafe fn attach_expr_picker_menu(_addrs: &super::MenuAddrs) -> bool {
   false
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
   if ORIG_HOSTED_MENU_RENDER.load(Ordering::Acquire) != 0 {
      return true;
   }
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
   if let Some(target) = super::dm::classify(menu_id) {
      return Some(target);
   }
   // `vu-menu-` belongs to the people in a voice channel.
   if let Some(uid) = menu_id
      .strip_prefix("user-menu-")
      .or_else(|| menu_id.strip_prefix("member-menu-"))
      .or_else(|| menu_id.strip_prefix("vu-menu-"))
   {
      let mut t = MenuTarget::new(MenuKind::User);
      t.user_id = uid.parse::<u64>().ok();
      // `2.0.102170` has one id for the menus of members and of everybody else.
      // The server is the open one, so the user need not be in it.
      #[cfg(not(test))]
      crate::actions::request_active_channel_refresh_if_stale();
      t.guild_id = crate::actions::active_guild_id();
      t.menu_id = Some(menu_id.to_owned());
      return Some(t);
   }
   if menu_id == "expression-picker" {
      let mut t = MenuTarget::new(MenuKind::ExpressionPicker);
      #[cfg(not(test))]
      crate::actions::request_active_channel_refresh_if_stale();
      t.guild_id = crate::actions::active_guild_id();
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
            if meta_id == Some(sn) {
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
   let (menu_id, existing_ids, existing_labels, rows, url) = unsafe {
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
      let mut rows = Vec::with_capacity(len);
      let mut url = None;
      for i in 0..len {
         let it = ptr.add(i * stride);
         let kind = *it.add(0x30 + delta);
         let mut info = RowInfo {
            separator: kind == 0x1B,
            ..RowInfo::default()
         };
         if kind == 0x1A {
            let row = it.add(0x38 + delta).cast::<*const u8>().read();
            if (row as usize) > 0x10000 {
               if let Some(rid) = layout::read_shared_str(row.add(0x70)) {
                  if !rid.is_empty() {
                     existing_ids.insert(rid.to_owned());
                     info.id = Some(rid.to_owned());
                  }
                  if rid == image_url::COPY_LINK_ROW {
                     let rc = row.add(0x100).cast::<usize>().read();
                     let vtable = row.add(0x108).cast::<usize>().read();
                     url = image_url::owned_by_closure(rc, vtable);
                  }
               }
               if let Some(lbl) = layout::read_shared_str(row.add(0x88)) {
                  let norm = normalize_menu_label(lbl);
                  if !norm.is_empty() {
                     existing_labels.insert(norm.clone());
                     info.label = Some(norm);
                  }
               }
            }
         }
         rows.push(info);
      }
      (menu_id.to_owned(), existing_ids, existing_labels, rows, url)
   };

   let target = classify_hosted_menu(&menu_id, &existing_ids);
   super::dm::log_kind(&menu_id, &existing_ids, target.as_ref());
   let Some(mut target) = target else {
      return 0;
   };
   if target.kind == MenuKind::MediaViewer {
      target.url = url;
   }
   let prepared = registry::collect_prepared_items(&target, &existing_ids, &existing_labels);
   super::dm::entries_added(prepared.iter().map(|item| item.id.as_str()));
   let mut injected = 0usize;
   let mut failed = 0usize;
   let order = arrange(&rows, prepared.iter().map(|item| &item.place));
   for (at, entry) in order.into_iter().enumerate() {
      let Entry::Ours(ours) = entry else {
         continue;
      };
      let item = &prepared[ours];
      // SAFETY: `menu` is a valid mutable `Menu` backed by Discord's allocator.
      // The rows above `at` are in place already.
      unsafe {
         if layout::append_hosted_menu_item(menu, item) {
            layout::move_last_hosted_item(menu, at - failed);
            injected += 1;
         } else {
            registry::release_slot(item.slot_id);
            failed += 1;
         }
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
#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(test, target_os = "linux", target_arch = "x86_64")
))]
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

#[cfg(any(
   all(target_os = "macos", target_arch = "aarch64"),
   all(target_os = "windows", target_arch = "x86_64"),
   all(test, target_os = "linux", target_arch = "x86_64")
))]
pub(super) unsafe extern "C-unwind" fn expr_picker_menu_detour(
   out: *mut u8,
   target: *const u8,
   image_url: *const u8,
   handler_data: usize,
   handler_vtbl: usize,
) -> *mut u8 {
   // Fast path: do zero work beyond forwarding when no `ExpressionPicker`
   // contributor is registered.
   if registry::has_expr_picker_contributors() {
      // Verified on Discord Phoenix `2.0.101686`:
      // - macOS arm64 (`0x2625000`): `x8=out`, `x0=target`, `x1=image_url`,
      //   `x2=cb_data`, `x3=cb_vtable`
      // - Windows PE x86_64 (`0x369158b`): `rcx=out`, `rdx=target`,
      //   `r8=image_url`, `r9=cb_data`, `[rsp+0x28]=cb_vtable`, `rax=out`
      // Identical `ExprTarget` (`0x68` B) & `Option<String>` offsets:
      // - `target + 0x18`: `Option<String>` entity ID (formatted into
      //   `devmode-copy-id-{}`)
      // - `target + 0x60`: `u8` `is_sticker` (0 = emoji, 1 = sticker)
      // - `target + 0x61`: `u8` `fav_state` (0 = favorite, 1 = unfavorite, 2 =
      //   omit)
      // Always read `image_url` from arg 3 (`*const Option<String>`), never
      // from `target + 0x48` (which is a 2-niche enum).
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
            } else {
               clear_expr_picker_meta();
            }
         }
      } else {
         clear_expr_picker_meta();
      }
   }
   let orig_ptr = ORIG_EXPR_PICKER_MENU.load(Ordering::Acquire);
   if orig_ptr == 0 {
      return out;
   }
   type FnTy = unsafe extern "C-unwind" fn(*mut u8, *const u8, *const u8, usize, usize) -> *mut u8;
   // SAFETY: trampoline published by `attach_sret_into` before hook
   // installation.
   unsafe {
      let orig: FnTy = std::mem::transmute(orig_ptr);
      orig(out, target, image_url, handler_data, handler_vtbl)
   }
}
