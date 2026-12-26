//! Runtime detours & click callbacks for User Settings overlay, section,
//! sidebar, and titles.

use std::{
   ffi::c_void,
   ptr,
   sync::atomic::Ordering,
};

use super::{
   AFTER_EXPERIENCE,
   Heading,
   HeadingFn,
   HostStateDropFn,
   IN_SIDEBAR,
   MAX_CLOSURE,
   MAX_ENTRY,
   MODAL_DEFERRED_PRIORITY,
   MODE,
   Mode,
   NEXT_CATEGORY,
   NEXT_CATEGORY_LABEL,
   NO_PAGE,
   OPEN,
   ORIG_HEADING,
   ORIG_HOST_STATE_DROP,
   ORIG_OVERLAY,
   ORIG_PAGE_CHANGED,
   ORIG_PAGE_NAME,
   ORIG_PUSH,
   ORIG_SECTION,
   ORIG_SELECT,
   ORIG_SELECTED,
   ORIG_SIDEBAR,
   ORIG_TITLE_HELPER,
   OVERLAY_DEFERRED_INTO_ANY,
   OVERLAY_GROW_ONE,
   OVERLAY_MARK_MODAL,
   OVERLAY_VEC_PUSH,
   OVERLAY_WITH_LAYER_PRIORITY,
   OverlayRenderFn,
   PAGE_OFFSET,
   PageChangedFn,
   PageNameFn,
   PushFn,
   ROWS,
   RawDeferred,
   RawVecAnyElement,
   RenderFn,
   Rows,
   SECTION_KEY,
   SECTION_TEXT,
   SELECTING,
   SETTER,
   SETTINGS_HOST_PTR,
   SETTINGS_WINDOW_PTR,
   SelectFn,
   SelectedFn,
   SidebarFn,
   TITLE_PAGE,
   TITLE_TRANSLATE,
   TitleHelperFn,
   UNSELECT,
   UNTITLED,
   Untranslated,
   lifecycle::{
      arm_pending_open,
      capture_entity,
      capture_host_state,
      capture_window,
      clear_pending_open,
      notify_app,
      on_host_state_drop,
      refresh_window,
      take_pending_open,
   },
   splice::push_overlay_elem,
   visibility::phoenix_page,
};
use crate::gpui::{
   self,
   RawAnyElement,
   RcFnVtbl,
   Scratch,
   SharedString,
   Tab,
};

pub(super) unsafe extern "C" fn overlay_detour(
   sret: *mut RawVecAnyElement,
   self_ptr: *mut c_void,
   viewport: *const c_void,
   layer_mask: u32,
   window: *mut c_void,
   cx: *mut c_void,
) -> *mut RawVecAnyElement {
   let tramp = ORIG_OVERLAY.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: `ORIG_OVERLAY` was published by `attach_sret_into` for
   // `overlay_render`.
   let orig: OverlayRenderFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding original host arguments to the trampoline.
   unsafe { orig(sret, self_ptr, viewport, layer_mask, window, cx) };
   if sret.is_null() {
      return sret;
   }
   // Only overlay on the exact Discord window that hosts User Settings (never
   // popout windows).
   let settings_win = SETTINGS_WINDOW_PTR.load(Ordering::Acquire);
   if settings_win != 0 && window as usize != settings_win {
      return sret;
   }
   // If User Settings itself closed (`len == 0`), always clear open state,
   // invalidate the cached window pointer, blur native keyboard capture, and
   // dismiss any modal. SAFETY: `sret` is a non-null `RawVecAny` initialized by
   // `orig` above.
   let len = unsafe { (*sret).len };
   if len == 0 {
      on_overlay_without_settings();
      return sret;
   }
   if !OPEN.load(Ordering::Acquire) || !gpui::has_active_modal() {
      return sret;
   }
   if let Some(deferred_into_any) = OVERLAY_DEFERRED_INTO_ANY.get().copied() {
      if OVERLAY_VEC_PUSH.get().is_some() || OVERLAY_GROW_ONE.get().is_some() {
         let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
            gpui::build_modal_overlay_element,
         ));
         if let Ok(Some(mut elem)) = built {
            // Wrap identically to Discord's own `overlay_detour`
            // (`MaybeMarkModalLayer(1)` +
            // `WithLayerPriority(MODAL_DEFERRED_PRIORITY + 1)`) so native
            // `Mana::Select` popovers (`PopoverAnchor::prepaint`) and tooltips
            // compute a deferred priority strictly ABOVE our modal layer
            // instead of falling back behind it.
            if let Some(mark_modal) = OVERLAY_MARK_MODAL.get().copied() {
               let mut wrapped = std::mem::MaybeUninit::<RawAnyElement>::zeroed();
               // SAFETY: `mark_modal` initializes `wrapped` via sret and
               // consumes `elem`.
               unsafe {
                  mark_modal(wrapped.as_mut_ptr(), 1, &raw mut elem);
                  elem = wrapped.assume_init();
               }
            }
            if let Some(with_prio) = OVERLAY_WITH_LAYER_PRIORITY.get().copied() {
               let mut wrapped = std::mem::MaybeUninit::<RawAnyElement>::zeroed();
               // SAFETY: `with_prio` initializes `wrapped` via sret and
               // consumes `elem`.
               unsafe {
                  with_prio(
                     wrapped.as_mut_ptr(),
                     MODAL_DEFERRED_PRIORITY + 1,
                     &raw mut elem,
                  );
                  elem = wrapped.assume_init();
               }
            }
            let mut def = RawDeferred {
               child:    elem,
               priority: MODAL_DEFERRED_PRIORITY,
            };
            let mut deferred_any = std::mem::MaybeUninit::<RawAnyElement>::zeroed();
            // SAFETY: `deferred_into_any` initializes `deferred_any`, and
            // `push_overlay_elem` appends it to `sret` using `Vec::push` or
            // `RawVec::grow_one`.
            unsafe {
               deferred_into_any(deferred_any.as_mut_ptr(), &raw mut def);
               push_overlay_elem(sret, deferred_any.assume_init());
            }
         }
      }
   }
   sret
}

pub(super) unsafe extern "C" fn section_detour(
   sret: *mut RawAnyElement,
   host_state: *mut c_void,
   host_data: *mut c_void,
   host_vtable: *const c_void,
   window: *mut c_void,
   cx: *mut c_void,
) -> *mut RawAnyElement {
   capture_window(window);
   if capture_host_state(host_state) {
      reset_stale_settings_on_new_host();
   }
   // SAFETY: `cx` is the live GPUI `Context<UserSettings>` pointer passed to
   // `host::section`.
   unsafe { capture_entity(cx) };
   if !host_state.is_null() && !sret.is_null() {
      let offset = PAGE_OFFSET.load(Ordering::Acquire);
      // SAFETY: `host_state` is non-null and `offset` was verified for the host
      // `page` discriminant.
      let page = unsafe { *host_state.cast::<u8>().add(offset) };
      let show = match MODE.get().copied() {
         Some(Mode::Entry) => OPEN.load(Ordering::Acquire),
         Some(Mode::TakeOver) => {
            let is_phoenix = page == phoenix_page();
            OPEN.store(is_phoenix, Ordering::Release);
            if !is_phoenix {
               let _ =
                  std::panic::catch_unwind(std::panic::AssertUnwindSafe(crate::native_input::blur));
            }
            is_phoenix
         },
         None => false,
      };
      if show {
         let rendered =
            std::panic::catch_unwind(|| gpui::render_phencord_page(sret)).unwrap_or(false);
         if rendered {
            return sret;
         }
      }
   }
   let tramp = ORIG_SECTION.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: `ORIG_SECTION` was published by `attach_sret_into` for
   // `host::section`.
   let orig: RenderFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding original host arguments to the trampoline.
   unsafe { orig(sret, host_state, host_data, host_vtable, window, cx) }
}

pub(super) unsafe extern "C" fn sidebar_detour(
   sret: *mut RawAnyElement,
   host_state: *mut c_void,
   host_data: *mut c_void,
   window: *mut c_void,
   cx: *mut c_void,
) -> *mut RawAnyElement {
   capture_window(window);
   if capture_host_state(host_state) {
      reset_stale_settings_on_new_host();
   }
   // SAFETY: `cx` is the live `&mut Context<HostState>` passed by Discord
   // Phoenix.
   unsafe { capture_entity(cx) };
   let tramp = ORIG_SIDEBAR.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: `ORIG_SIDEBAR` was published by `attach_sret_into` for
   // `sidebar_render`.
   let orig: SidebarFn = unsafe { std::mem::transmute(tramp) };
   AFTER_EXPERIENCE.set(false);
   NEXT_CATEGORY.set(ptr::null_mut());
   NEXT_CATEGORY_LABEL.with(|c| c.borrow_mut().clear());
   IN_SIDEBAR.set(true);

   if take_pending_open() && !host_state.is_null() && !cx.is_null() {
      if let Some(setter) = SETTER.get().copied() {
         let offset = PAGE_OFFSET.load(Ordering::Acquire);
         // SAFETY: `host_state` is non-null and `offset` is the verified
         // `HostState::page` offset.
         let cur_page = unsafe { *host_state.cast::<u8>().add(offset) };
         let target_page = phoenix_page();
         if cur_page != target_page {
            SELECTING.set(true);
            // SAFETY: `setter` is Discord's verified `HostState::set_page`
            // method.
            unsafe { setter(host_state, target_page, cx) };
            SELECTING.set(false);
         }
         OPEN.store(true, Ordering::Release);
      }
   }

   let open = OPEN.load(Ordering::Acquire);
   UNSELECT.store(open, Ordering::Release);
   // SAFETY: Forwarding original host arguments to the trampoline.
   let out = unsafe { orig(sret, host_state, host_data, window, cx) };
   UNSELECT.store(false, Ordering::Release);
   IN_SIDEBAR.set(false);
   out
}

pub(super) unsafe extern "C" fn selected_detour(page: u8) -> u8 {
   if UNSELECT.load(Ordering::Acquire) {
      return NO_PAGE;
   }
   let tramp = ORIG_SELECTED.load(Ordering::Acquire);
   if tramp == 0 {
      return page;
   }
   // SAFETY: `ORIG_SELECTED` was published by `attach_into` for `selected`.
   let orig: SelectedFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding `page` to the trampoline.
   unsafe { orig(page) }
}

pub(super) unsafe extern "C" fn page_changed_detour(state: *mut c_void, cx: *mut c_void) -> usize {
   if !SELECTING.get() {
      OPEN.store(false, Ordering::Release);
      let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
         crate::native_input::blur();
         gpui::close_modal_immediate();
         gpui::clear_notice();
      }));
   }
   let tramp = ORIG_PAGE_CHANGED.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: `ORIG_PAGE_CHANGED` was published by `attach_into` for
   // `page_changed`.
   let orig: PageChangedFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding original host arguments to the trampoline.
   unsafe { orig(state, cx) }
}

pub(super) unsafe extern "C" fn select_detour(
   state: *mut c_void,
   page: usize,
   cx: *mut c_void,
   spare: usize,
) -> usize {
   clear_pending_open();
   if OPEN.swap(false, Ordering::AcqRel) {
      let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
         crate::native_input::blur();
         gpui::close_modal_immediate();
         gpui::clear_notice();
         if !cx.is_null() {
            // SAFETY: `[cx + 0]` stores `*mut gpui::App` in GPUI's
            // `Context<T>`.
            let app = unsafe { *(cx.cast::<*mut c_void>()) };
            notify_app(app);
         }
      }));
   }
   let tramp = ORIG_SELECT.load(Ordering::Acquire);
   if tramp == 0 {
      return 0;
   }
   // SAFETY: `ORIG_SELECT` was published by `attach_into` for `select`.
   let orig: SelectFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding original host arguments to the trampoline.
   unsafe { orig(state, page, cx, spare) }
}

pub(super) unsafe extern "C" fn heading_detour(out: *mut u8, heading: *const Heading) -> *mut u8 {
   let tramp = ORIG_HEADING.load(Ordering::Acquire);
   if tramp == 0 {
      return out;
   }
   // SAFETY: `ORIG_HEADING` was published by `attach_sret_into` for `heading`.
   let orig: HeadingFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding original host arguments to the trampoline.
   let res = unsafe { orig(out, heading) };
   if let Some(group) = ROWS.get().and_then(|r| r.group.as_ref()) {
      if heading as usize == group.after {
         AFTER_EXPERIENCE.set(true);
      } else if AFTER_EXPERIENCE.replace(false) {
         NEXT_CATEGORY.set(out);
         if !out.is_null() {
            // SAFETY: `orig` just initialized `out` as `Entry::Heading`
            // (`SharedString` at `+8`).
            if let Some(lbl) = unsafe { gpui::shared_string_to_str(out.add(8).cast()) } {
               NEXT_CATEGORY_LABEL.with(|c| {
                  let mut slot = c.borrow_mut();
                  slot.clear();
                  slot.push_str(lbl);
               });
            }
         }
      }
   }
   res
}

pub(super) unsafe extern "C" fn push_detour(list: *mut c_void, entry: *mut u8) {
   let tramp = ORIG_PUSH.load(Ordering::Acquire);
   if tramp == 0 {
      return;
   }
   // SAFETY: `ORIG_PUSH` was published by `attach_into` for `Vec<Entry>::push`.
   let orig: PushFn = unsafe { std::mem::transmute(tramp) };
   if let Some(rows) = ROWS.get() {
      let should_insert = if rows.group.is_some() {
         let next = NEXT_CATEGORY.get() == entry;
         if next {
            NEXT_CATEGORY.set(ptr::null_mut());
         }
         next
      } else {
         // SAFETY: `entry` is a valid sidebar `Entry` and `click_offset` is its
         // vtable slot.
         let vt = unsafe {
            entry
               .add(rows.click_offset)
               .cast::<usize>()
               .read_unaligned()
         };
         vt == rows.click_vtable
      };
      if should_insert {
         let _ = std::panic::catch_unwind(|| push_phencord_entries(orig, list, rows));
      }
   }
   // SAFETY: Forwarding original host arguments to the trampoline.
   unsafe { orig(list, entry) };
}

pub(super) fn build_phencord_entries(rows: &Rows) -> Vec<Scratch<MAX_ENTRY>> {
   let mut out = Vec::with_capacity(8);
   if let Some(group) = &rows.group {
      let mut entry = Scratch::<MAX_ENTRY>::zeroed();
      let heading = Heading {
         kind:     group.kind,
         key:      SECTION_KEY.as_ptr().cast(),
         key_len:  SECTION_KEY.count_bytes(),
         text:     SECTION_TEXT.as_ptr().cast(),
         text_len: SECTION_TEXT.count_bytes(),
         hash:     0x5048_454E_434F_5244,
      };
      // SAFETY: `group.heading` initializes `entry` via sret.
      unsafe { (group.heading)(entry.as_mut_ptr(), &raw const heading) };
      out.push(entry);

      for ((tab, icon), click) in Tab::ALL.into_iter().zip(group.icons).zip(&group.clicks) {
         out.push(build_row(rows, tab, icon, click));
      }

      let mut sep = Scratch::<MAX_ENTRY>::zeroed();
      sep.put(0, group.separator);
      out.push(sep);
   } else {
      out.push(build_row(rows, Tab::General, rows.icon, &rows.click));
   }
   out
}

fn push_phencord_entries(push: PushFn, list: *mut c_void, rows: &Rows) {
   for mut entry in build_phencord_entries(rows) {
      // SAFETY: `entry` was initialized by `build_phencord_entries` and `push`
      // moves it into `list`.
      unsafe { push(list, entry.as_mut_ptr()) };
   }
}

fn build_row(rows: &Rows, tab: Tab, icon: u16, click: &RcFnVtbl) -> Scratch<MAX_ENTRY> {
   let id = tab.id();
   let mut entry = Scratch::<MAX_ENTRY>::zeroed();
   let closure = Scratch::<MAX_CLOSURE>::zeroed();
   let label = SharedString::from_static(tab.sidebar_label());
   let selected =
      OPEN.load(Ordering::Acquire) && (rows.group.is_none() || gpui::selected_tab() == tab);
   // SAFETY: `rows.row` initializes `entry` via sret, and `click_offset`
   // patches the static vtable.
   unsafe {
      (rows.row)(
         entry.as_mut_ptr(),
         id.as_ptr(),
         id.len(),
         &raw const label,
         icon,
         selected,
         false,
         closure.as_ptr(),
      );
      entry.put(rows.click_offset, ptr::from_ref(click));
   }
   entry
}

/// Sidebar row click closure (`Rc<dyn Fn(&mut Window, &mut App)>` - 3 args:
/// self, window, app).
pub(super) unsafe extern "C" fn page_clicked<const PAGE: usize>(
   _self: *const u64,
   window: *mut c_void,
   app: *mut c_void,
) {
   let _ = std::panic::catch_unwind(|| {
      gpui::select_tab(Tab::ALL[PAGE]);
      arm_pending_open();
      OPEN.store(true, Ordering::Release);
      notify_app(app);
      refresh_window(window);
   });
}

pub(super) unsafe extern "C" fn entry_clicked(
   _self: *const u64,
   window: *mut c_void,
   app: *mut c_void,
) {
   let _ = std::panic::catch_unwind(|| {
      crate::native_input::blur();
      arm_pending_open();
      OPEN.store(true, Ordering::Release);
      notify_app(app);
      refresh_window(window);
   });
}

pub(super) unsafe extern "C" fn title_helper_detour(
   sret: *mut c_void,
   a0: usize,
   a1: usize,
   a2: usize,
   a3: usize,
) -> *mut c_void {
   let tramp = ORIG_TITLE_HELPER.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   // SAFETY: `ORIG_TITLE_HELPER` was published by `attach_sret_into` for
   // `title_helper`.
   let orig: TitleHelperFn = unsafe { std::mem::transmute(tramp) };
   if OPEN.load(Ordering::Acquire) {
      let page = a0.to_le_bytes()[0];
      TITLE_PAGE.store(u16::from(page), Ordering::Release);
   }
   // SAFETY: Forwarding original host arguments to the trampoline.
   let out = unsafe { orig(sret, a0, a1, a2, a3) };
   TITLE_PAGE.store(UNTITLED, Ordering::Release);
   out
}

pub(super) unsafe extern "C" fn page_name_detour(sret: *mut c_void, page: u8) -> *mut c_void {
   let tramp = ORIG_PAGE_NAME.load(Ordering::Acquire);
   if tramp == 0 {
      return sret;
   }
   if u16::from(page) == TITLE_PAGE.load(Ordering::Acquire) {
      if let Some(translate) = TITLE_TRANSLATE.get().copied() {
         const HASH_BASE: u64 = 0x5048_454E_434F_5200;
         let tab = gpui::selected_tab();
         let key = tab.id();
         let name = tab.header_title();
         let default = Untranslated {
            text: name.as_ptr(),
            len:  name.len(),
            one:  1,
            zero: 0,
         };
         // SAFETY: `translate` is Discord's verified sret-wrapped i18n
         // translator; static key/name stay live.
         return unsafe {
            translate(
               sret,
               key.as_ptr(),
               key.len(),
               HASH_BASE + tab as u64,
               &raw const default,
            )
         };
      }
   }
   // SAFETY: `ORIG_PAGE_NAME` was published by `attach_sret_into` for
   // `page_name`.
   let orig: PageNameFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding original host arguments to the trampoline.
   unsafe { orig(sret, page) }
}

pub(super) unsafe extern "C" fn host_state_drop_detour(host_state: *mut c_void) {
   if on_host_state_drop(host_state) {
      let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
         crate::native_input::blur();
         gpui::close_modal_immediate();
         gpui::clear_notice();
         log::info!("settings: closed (HostState dropped)");
      }));
   }
   let tramp = ORIG_HOST_STATE_DROP.load(Ordering::Acquire);
   if tramp == 0 {
      return;
   }
   // SAFETY: `ORIG_HOST_STATE_DROP` was published by `attach_into` for
   // `drop_in_place::<HostState>`.
   let orig: HostStateDropFn = unsafe { std::mem::transmute(tramp) };
   // SAFETY: Forwarding original `host_state` pointer to the drop trampoline.
   unsafe { orig(host_state) };
}

fn reset_stale_settings_on_new_host() {
   OPEN.store(false, Ordering::Release);
   let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      crate::native_input::blur();
      gpui::close_modal_immediate();
      gpui::clear_notice();
   }));
}

/// Discord drew its overlays without the settings. When they have just gone,
/// everything that was open in them goes as well, `HostState` is dropped only
/// after this.
fn on_overlay_without_settings() {
   let have_gone = clear_settings_state_on_overlay_close();
   let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      crate::native_input::blur();
      if have_gone || gpui::has_active_modal() {
         gpui::close_modal_immediate();
      }
      if have_gone {
         gpui::clear_notice();
      }
   }));
}

/// Returns whether the settings were there until now.
fn clear_settings_state_on_overlay_close() -> bool {
   let was_open = OPEN.swap(false, Ordering::AcqRel);
   let had_window = SETTINGS_WINDOW_PTR.swap(0, Ordering::AcqRel) != 0;
   let had_host = SETTINGS_HOST_PTR.swap(0, Ordering::AcqRel) != 0;
   let have_gone = was_open || had_window || had_host;
   if have_gone {
      clear_pending_open();
   }
   have_gone
}

#[cfg(test)]
mod tests {
   use std::sync::PoisonError;

   use super::*;

   #[test]
   fn overlay_close_clears_pending_only_when_settings_was_active() {
      let _guard = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      OPEN.store(false, Ordering::Release);
      SETTINGS_WINDOW_PTR.store(0, Ordering::Release);
      clear_pending_open();

      // Already-closed idle overlay frames must preserve a freshly armed open.
      arm_pending_open();
      clear_settings_state_on_overlay_close();
      assert!(take_pending_open());

      // Closing while Phencord Settings was open clears pending.
      OPEN.store(true, Ordering::Release);
      arm_pending_open();
      clear_settings_state_on_overlay_close();
      assert!(!OPEN.load(Ordering::Acquire));
      assert!(!take_pending_open());

      // Closing from a Discord Settings tab (OPEN=false, window captured)
      // clears pending too.
      SETTINGS_WINDOW_PTR.store(0x1234, Ordering::Release);
      arm_pending_open();
      clear_settings_state_on_overlay_close();
      assert_eq!(SETTINGS_WINDOW_PTR.load(Ordering::Acquire), 0);
      assert!(!take_pending_open());
   }

   #[test]
   fn what_was_open_in_the_settings_goes_with_them() {
      let _guard = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      SETTINGS_HOST_PTR.store(0x1000, Ordering::Release);
      SETTINGS_WINDOW_PTR.store(0x9000, Ordering::Release);
      OPEN.store(true, Ordering::Release);
      crate::gpui::open_modal_for_tests();
      crate::gpui::set_updater_notice("Checking");
      on_overlay_without_settings();
      assert!(!crate::gpui::has_active_modal());
      assert!(!crate::gpui::has_notice_for_tests());

      // A frame without the settings that were not there before either.
      crate::gpui::set_updater_notice("Restart Discord to finish");
      on_overlay_without_settings();
      assert!(crate::gpui::has_notice_for_tests());
      crate::gpui::clear_notice();
   }

   #[test]
   fn host_state_drop_clears_open_state_and_ignores_stale_instances() {
      let _guard = crate::plugins::api::THEME_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      let host_a = 0x1000usize as *mut c_void;
      let host_b = 0x2000usize as *mut c_void;
      SETTINGS_HOST_PTR.store(0, Ordering::Release);
      SETTINGS_WINDOW_PTR.store(0, Ordering::Release);
      OPEN.store(false, Ordering::Release);
      clear_pending_open();

      // First capture records host_a without flagging a host change.
      assert!(!capture_host_state(host_a));
      assert!(!capture_host_state(host_a));
      SETTINGS_WINDOW_PTR.store(0x9000, Ordering::Release);
      OPEN.store(true, Ordering::Release);
      arm_pending_open();
      crate::gpui::open_modal_for_tests();
      assert!(crate::gpui::has_active_modal());

      // Dropping an unrelated HostState leaves active state untouched.
      assert!(!on_host_state_drop(host_b));
      assert!(OPEN.load(Ordering::Acquire));
      assert_eq!(SETTINGS_WINDOW_PTR.load(Ordering::Acquire), 0x9000);
      assert_eq!(SETTINGS_HOST_PTR.load(Ordering::Acquire), host_a as usize);

      // Dropping host_a clears OPEN, cached window/host pointers, pending
      // open, and active modal via host_state_drop_detour.
      ORIG_HOST_STATE_DROP.store(0, Ordering::Release);
      // SAFETY: `ORIG_HOST_STATE_DROP == 0` so detour only runs state cleanup.
      unsafe { host_state_drop_detour(host_a) };
      assert!(!OPEN.load(Ordering::Acquire));
      assert_eq!(SETTINGS_WINDOW_PTR.load(Ordering::Acquire), 0);
      assert_eq!(SETTINGS_HOST_PTR.load(Ordering::Acquire), 0);
      assert!(!take_pending_open());
      assert!(!crate::gpui::has_active_modal());

      // Fast reopen before the old host finishes closing: capture_host_state
      // detects host_b != host_a, resets stale OPEN without wiping a freshly
      // armed pending open, and the delayed drop of host_a does not touch
      // host_b.
      assert!(!capture_host_state(host_a));
      OPEN.store(true, Ordering::Release);
      SETTINGS_WINDOW_PTR.store(0x9000, Ordering::Release);
      arm_pending_open();
      assert!(capture_host_state(host_b));
      reset_stale_settings_on_new_host();
      assert!(!OPEN.load(Ordering::Acquire));
      assert!(take_pending_open());
      OPEN.store(true, Ordering::Release);
      assert!(!on_host_state_drop(host_a));
      assert!(OPEN.load(Ordering::Acquire));
      assert_eq!(SETTINGS_HOST_PTR.load(Ordering::Acquire), host_b as usize);

      // `note_closed()` clears tracked host pointer so a delayed drop cannot
      // cancel a toolbox pending open armed right after `note_closed()`.
      crate::settings::note_closed();
      arm_pending_open();
      assert!(!on_host_state_drop(host_b));
      assert!(take_pending_open());
   }
}
