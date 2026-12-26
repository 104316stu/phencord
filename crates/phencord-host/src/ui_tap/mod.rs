//! Live UI tap: `HookCaps::UI` plugins see and change Discord's element tree
//! while it is laid out.
//!
//! Two inline hooks, attached only once an enabled plugin asks for
//! `HookCaps::UI`:
//! - every `Div` passes `Window::with_image_cache`
//!   (`UiTapSigs::div_layout_rva`) right before its children are laid out;
//!   plugins get it in `on_ui` and may insert, remove or hide there,
//! - every text passes the text model builder (`UiTapSigs::text_model_rva`);
//!   after the original ran, plugins may rewrite it in `on_ui_text`.
//!
//! A per-thread stack of the `Div`s being laid out gives ancestors (`msg#<id>`
//! around a hover bar) and text scopes. Discord reuses unchanged views between
//! frames, so a change of plugins or of their data needs a full re-layout of
//! the main window ([`request_refresh`]).

mod alloc;
#[allow(dead_code)] pub(crate) mod anchors;
mod hook;
mod keep_boxes;
mod listen;
#[cfg(test)] pub(crate) use listen::presses_of_the_gear;
pub(crate) use listen::{
   after_plugin_click,
   ask_for_settings,
   attach_snow_listeners,
   attach_snowman_listeners,
   can_see_the_mouse,
};
#[cfg(target_os = "macos")] mod mac_window;
mod node;
#[cfg(test)] mod node_fixture;
mod raw;
mod refresh;
mod table;
#[cfg(test)] mod tests_decor_anchors;
mod text;
#[cfg(test)] mod text_fixture;
mod theme_rules;
mod under_panel;

#[cfg(test)]
pub(crate) use alloc::test_hooks::Guard as AllocTestGuard;
pub(crate) use alloc::{
   alloc_bytes as alloc_raw,
   dealloc_bytes as dealloc_raw,
   owned_shared_string,
   rc_box,
};
use std::sync::{
   Arc,
   Mutex,
   OnceLock,
   PoisonError,
   RwLock,
   atomic::{
      AtomicBool,
      AtomicU64,
      AtomicUsize,
      Ordering,
   },
};

pub(crate) use listen::{
   decode_click_event,
   clicks,
   is_right_button,
   stop_propagation,
};
#[allow(unused_imports)] pub use node::AncestorInfo;
pub use node::UiNode;
pub(crate) use node::own_label;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use node_fixture::{
   TestNodeSpec,
   TestPathEntry,
   with_test_ui_node,
   with_test_ui_node_failing_push,
};
use phencord_hook::InlineHook;
use phencord_sigscan::{
   GpuiSigs,
   StyleOffsets,
};
use phencord_themes::ElementRules;
#[cfg(not(all(target_os = "macos", target_arch = "x86_64")))]
use phencord_themes::ThemeEngine;
#[allow(unused_imports)]
pub(crate) use raw::{
   ElementId,
   IdPath,
   current_view,
};
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use refresh::tests as refresh_tests;
pub(crate) use refresh::{
   cancel_snow_timer,
   schedule_snow_after,
};
#[cfg(target_os = "windows")]
pub use refresh::{
   forget_window,
   input_window_destroyed,
};
pub use refresh::{
   request_refresh,
   request_theme_repaint,
};
use table::Table;
pub use text::{
   TextContext,
   UiText,
};
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use text_fixture::{
   with_test_ui_text,
   with_test_ui_text_runs,
};
pub(crate) use theme_rules::own_hover_style;

type DivInteractivityFn = unsafe extern "C" fn(*mut u8) -> *mut u8;

/// Resolved addresses and offsets for this Discord build.
pub(crate) struct TapSyms {
   div_layout:          usize,
   text_model:          Option<usize>,
   div_interactivity:   DivInteractivityFn,
   element_id_off:      usize,
   style_off:           usize,
   automation_id_off:   Option<usize>,
   display_off:         Option<usize>,
   background_off:      Option<usize>,
   mouse_down_vec_off:  Option<usize>,
   mouse_up_vec_off:    Option<usize>,
   click_vec_off:       Option<usize>,
   aux_click_vec_off:   Option<usize>,
   app_propagate_off:   Option<usize>,
   hitbox_is_hovered:   Option<listen::HitboxIsHoveredFn>,
   window_id_stack_off: Option<usize>,
   occlude_off:         Option<usize>,
   style_offsets:       Option<StyleOffsets>,
   hover_style_off:     Option<usize>,
   style_alloc_size:    Option<usize>,
}

static SYMS: OnceLock<TapSyms> = OnceLock::new();
/// Validated `StyleRefinement::font_family` offset (`usize::MAX` when absent or
/// out of bounds). Stored separately from `TapSyms` to keep test fixture struct
/// layouts unchanged.
static STYLE_FONT_FAMILY_OFF: AtomicUsize = AtomicUsize::new(usize::MAX);
/// Validated `Interactivity::mouse_move_listeners` and `mouse_exit_listeners`
/// offsets (`usize::MAX` when absent or disabled). Stored separately from
/// `TapSyms` to keep existing test fixture struct layouts unchanged.
static MOUSE_MOVE_VEC_OFF: AtomicUsize = AtomicUsize::new(usize::MAX);
static MOUSE_EXIT_VEC_OFF: AtomicUsize = AtomicUsize::new(usize::MAX);
/// Held through a whole [`sync`], so syncs apply one after another.
static ATTACH_LOCK: Mutex<()> = Mutex::new(());
/// Plugins or theme element rules are called only while this is set; the hooks
/// stay attached once attached.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Trips if `ui_tap` element-rule application panics; combined with
/// `theme_paint::is_poisoned()` and `theme_node::is_poisoned()` in
/// [`element_rules_poisoned`].
static UI_TAP_POISONED: AtomicBool = AtomicBool::new(false);
static TABLE: RwLock<Option<Arc<Table>>> = RwLock::new(None);
/// Bumped with every new [`TABLE`]; the UI thread reloads its snapshot when it
/// changes.
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// Active compiled Sunbird element rules for the current Dark/Light mode.
static THEME_RULES: RwLock<Option<Arc<ElementRules>>> = RwLock::new(None);
/// Bumped whenever [`THEME_RULES`] changes (reload, param change, or mode
/// flip).
static THEME_GENERATION: AtomicU64 = AtomicU64::new(0);
/// The latest `wanted` of [`sync`] (UI plugins), [`sync_theme`] (theme element
/// rules) and [`sync_backdrop`] (wallpaper). Hooks attach only when at least
/// one is `true`.
static WANTED_PLUGINS: AtomicBool = AtomicBool::new(false);
static WANTED_THEME: AtomicBool = AtomicBool::new(false);
static WANTED_BACKDROP: AtomicBool = AtomicBool::new(false);
/// Patching waits for the UI thread: a message for [`on_ui_thread`] is posted,
/// or is posted once the UI thread has a window to take it
/// ([`host_window_changed`]).
static SYNC_DEFERRED: AtomicBool = AtomicBool::new(false);
/// A Discord Dark/Light appearance flip happened inside `theme_hook`;
/// [`on_ui_thread`] runs [`sync_theme`] cleanly outside the theme detour.
static THEME_SYNC_PENDING: AtomicBool = AtomicBool::new(false);

/// Publishes Discord's `__rust_alloc` and `__rust_dealloc` entry points
/// independently of full [`init`] so `shiki_hook` can allocate Discord-owned
/// buffers even if settings or interactivity probes fail.
///
/// # Safety
/// `alloc` and `dealloc` must be Discord's verified `__rust_alloc` and
/// `__rust_dealloc` in the live process image.
pub(crate) unsafe fn set_allocator(alloc: usize, dealloc: usize) {
   // SAFETY: Forwarded contract.
   unsafe { alloc::set(alloc, dealloc) };
}

/// Returns `true` when Discord's allocator pair (or the test allocator guard)
/// is initialized.
pub(crate) fn has_allocator() -> bool {
   alloc::is_set()
}

/// Stores the UI tap addresses. Attaches nothing.
///
/// # Safety
/// `base_live` must be the live base address of the running Discord image and
/// `sigs` the GPUI signatures sigscan verified against it.
pub unsafe fn init(base_live: usize, sigs: &GpuiSigs) {
   // The loader boots on Discord's main thread, before its entry point.
   crate::native_input::remember_boot_thread();
   let Some(t) = sigs.ui_tap.as_ref() else {
      log::info!("ui_tap: not available in this Discord build, UI plugins stay inactive");
      return;
   };
   let at = |rva: u64| base_live.wrapping_add(rva as usize);
   // SAFETY: both are Discord's allocator entry points verified by sigscan
   // (`locate_ui_tap`).
   unsafe { alloc::set(at(t.alloc_rva), at(t.dealloc_rva)) };
   let Some(inter_rva) = sigs.div_interactivity_rva else {
      log::info!("ui_tap: Div::interactivity not found, UI plugins stay inactive");
      return;
   };
   // Live element-listener offsets are verified on Windows and macOS; stay
   // disabled on Linux until verified against Linux Discord Phoenix builds.
   let enable_listeners = cfg!(any(target_os = "windows", target_os = "macos"));
   let hitbox_is_hovered = if enable_listeners {
      t.hitbox_is_hovered_rva
         .or(sigs.hitbox_is_hovered_rva)
         .map(|rva| {
            // SAFETY: `rva` is the verified `Hitbox::is_hovered` entry point.
            unsafe { std::mem::transmute::<usize, listen::HitboxIsHoveredFn>(at(rva)) }
         })
   } else {
      None
   };
   let (style_offsets, style_font_family_off) = match sigs.style {
      Some(st) => {
         let limit = t.style_alloc_size.map_or(st.bytes, |sz| sz.min(st.bytes));
         let valid_style = theme_rules::style_spans_fit(&st, limit).then_some(st);
         if valid_style.is_none() {
            log::warn!(
               "ui_tap: rejecting out-of-bounds style offsets (limit={limit:#x}, style_bytes={:#x})",
               st.bytes
            );
         }
         let font_off = sigs
            .theme_p2
            .and_then(|p| p.fonts.style_font_family_off)
            .filter(|&off| {
               let ok = valid_style.is_some()
                  && off
                     .checked_add(std::mem::size_of::<crate::gpui::SharedString>())
                     .is_some_and(|end| end <= limit);
               if !ok {
                  log::warn!(
                     "ui_tap: rejecting out-of-bounds style_font_family_off={off:#x} (limit={limit:#x})"
                  );
               }
               ok
            });
         (valid_style, font_off)
      },
      None => (None, None),
   };
   STYLE_FONT_FAMILY_OFF.store(
      style_font_family_off.unwrap_or(usize::MAX),
      Ordering::Release,
   );
   MOUSE_MOVE_VEC_OFF.store(
      enable_listeners
         .then_some(t.mouse_move_vec_off)
         .flatten()
         .unwrap_or(usize::MAX),
      Ordering::Release,
   );
   MOUSE_EXIT_VEC_OFF.store(
      enable_listeners
         .then_some(t.mouse_exit_vec_off)
         .flatten()
         .unwrap_or(usize::MAX),
      Ordering::Release,
   );
   keep_boxes::init(base_live, t.keep_boxes_patch.clone());
   let _ = SYMS.set(TapSyms {
      div_layout: at(t.div_layout_rva),
      text_model: t.text_model_rva.map(at),
      // SAFETY: `inter_rva` is the verified `Div::interactivity` accessor.
      div_interactivity: unsafe { std::mem::transmute::<usize, DivInteractivityFn>(at(inter_rva)) },
      element_id_off: t.element_id_off,
      style_off: t.style_off,
      automation_id_off: t.automation_id_off,
      display_off: style_offsets.as_ref().and_then(|s| s.display),
      background_off: style_offsets.as_ref().map(|s| s.background),
      mouse_down_vec_off: enable_listeners.then_some(t.mouse_down_vec_off).flatten(),
      mouse_up_vec_off: enable_listeners.then_some(t.mouse_up_vec_off).flatten(),
      click_vec_off: enable_listeners.then_some(t.click_vec_off).flatten(),
      aux_click_vec_off: enable_listeners.then_some(t.aux_click_vec_off).flatten(),
      app_propagate_off: enable_listeners.then_some(t.app_propagate_off).flatten(),
      hitbox_is_hovered,
      window_id_stack_off: t.window_id_stack_off,
      occlude_off: sigs.interactivity_occlude_off,
      style_offsets,
      hover_style_off: t.hover_style_off,
      style_alloc_size: t.style_alloc_size,
   });
}

/// Returns the validated `StyleRefinement::font_family` offset when available.
pub(super) fn style_font_family_off() -> Option<usize> {
   let off = STYLE_FONT_FAMILY_OFF.load(Ordering::Acquire);
   (off != usize::MAX).then_some(off)
}

/// Returns the proven `Interactivity::mouse_move_listeners` offset when live.
pub(super) fn mouse_move_vec_off() -> Option<usize> {
   let off = MOUSE_MOVE_VEC_OFF.load(Ordering::Acquire);
   (off != usize::MAX).then_some(off)
}

/// Returns the proven `Interactivity::mouse_exit_listeners` offset when live.
pub(super) fn mouse_exit_vec_off() -> Option<usize> {
   let off = MOUSE_EXIT_VEC_OFF.load(Ordering::Acquire);
   (off != usize::MAX).then_some(off)
}

/// Shared circuit breaker across `ui_tap`, `theme_paint`, and `theme_node` so
/// tripping element rules in any module disables all element-rule surfaces.
pub(crate) fn element_rules_poisoned() -> bool {
   UI_TAP_POISONED.load(Ordering::Acquire)
      || crate::theme_paint::is_poisoned()
      || crate::theme_node::is_poisoned()
}

/// Trips the `ui_tap` element-rule breaker and clears active element rules.
pub(super) fn trip_element_rules_breaker(reason: &str) {
   if !UI_TAP_POISONED.swap(true, Ordering::AcqRel) {
      log::error!("ui_tap: disabling element rules: {reason}");
      phencord_common::health::set_subsystem(
         "element_rules",
         phencord_common::health::HookState::Failed,
         reason.to_owned(),
      );
   }
   WANTED_THEME.store(false, Ordering::Release);
   let mut slot = THEME_RULES.write().unwrap_or_else(PoisonError::into_inner);
   *slot = None;
   THEME_GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// Attaches both hooks once, under `ATTACH_LOCK`. Returns whether the `Div`
/// hook is live.
fn attach() -> bool {
   #[cfg(test)]
   if let Some(attached) = tests::fake_attach() {
      return attached;
   }
   let Some(syms) = SYMS.get() else {
      return false;
   };
   if hook::ORIG_DIV_LAYOUT.load(Ordering::Acquire) == 0 {
      // SAFETY: `div_layout` is the verified `with_image_cache` entry; the
      // trampoline is published into `ORIG_DIV_LAYOUT` before the prologue is
      // patched.
      match unsafe {
         InlineHook::attach_into(
            syms.div_layout,
            hook::div_layout_detour as *const () as usize,
            &hook::ORIG_DIV_LAYOUT,
         )
      } {
         Ok(h) => {
            let _ = h.leak();
            log::info!("ui_tap: attached Div layout hook");
         },
         Err(e) => {
            log::warn!("ui_tap: Div layout hook failed: {e}");
            return false;
         },
      }
   }
   if let Some(addr) = syms.text_model {
      if hook::ORIG_TEXT_MODEL.load(Ordering::Acquire) == 0 {
         // SAFETY: `addr` is the verified text model builder; trampoline
         // published first.
         match unsafe {
            InlineHook::attach_into(
               addr,
               hook::text_model_detour as *const () as usize,
               &hook::ORIG_TEXT_MODEL,
            )
         } {
            Ok(h) => {
               let _ = h.leak();
               log::info!("ui_tap: attached text model hook");
            },
            Err(e) => log::warn!("ui_tap: text model hook failed, text scopes inactive: {e}"),
         }
      }
   }
   true
}

/// Whether one of the hooks still has to be patched in.
fn needs_attach() -> bool {
   let Some(syms) = SYMS.get() else {
      return false;
   };
   hook::ORIG_DIV_LAYOUT.load(Ordering::Acquire) == 0
      || (syms.text_model.is_some() && hook::ORIG_TEXT_MODEL.load(Ordering::Acquire) == 0)
}

/// Whether patching has to wait for Discord's UI thread. Windows patches
/// without stopping threads, and a thread inside a prologue being overwritten
/// would go on in the middle of the jump. Only the UI thread runs the two
/// hooked functions (both take the `gpui::Window`, which is neither `Send` nor
/// `Sync`), and while it handles a message it is not inside a prologue. The
/// boot sync runs on that thread before Discord's entry point.
fn attach_waits_for_ui_thread() -> bool {
   #[cfg(test)]
   if let Some(waits) = tests::fake_attach_waits() {
      return waits;
   }
   needs_attach() && crate::native_input::off_ui_thread()
}

/// Whether patching `keep_boxes` has to wait for Discord's UI thread (same
/// reason as [`attach_waits_for_ui_thread`]: Windows patches code without
/// stopping threads).
fn keep_boxes_waits_for_ui_thread() -> bool {
   #[cfg(test)]
   if let Some(waits) = tests::fake_attach_waits() {
      return waits;
   }
   crate::native_input::off_ui_thread()
}

/// Leaves patching to the UI thread, where [`on_ui_thread`] syncs again. A
/// message that cannot be posted yet goes with the next sync or the next host
/// window.
fn defer_attach() {
   SYNC_DEFERRED.store(true, Ordering::Release);
   if !refresh::post() {
      log::info!("ui_tap: UI plugins attach once Discord's UI thread takes messages");
   }
}

/// Attaches the hooks for UI plugins that start later. During boot Discord has
/// no other thread yet, so this needs neither to stop one nor to wait for the
/// UI thread.
pub fn attach_at_boot() {
   let _guard = ATTACH_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   attach();
}

/// Follows the active plugins (called by `plugin_bus::ensure_caps`): attaches
/// the hooks the first time a UI plugin is enabled, rebuilds the target table,
/// and lays the window out again when the set of UI plugins or the config they
/// read changed.
pub fn sync(wanted: bool) {
   let _guard = ATTACH_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   WANTED_PLUGINS.store(wanted, Ordering::Release);
   apply_wanted_locked(false);
}

/// Keeps the hooks attached while a wallpaper shows, so that the lists end
/// above the panel with the user's name (`under_panel`).
pub(crate) fn sync_backdrop(wanted: bool) {
   let _guard = ATTACH_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   if WANTED_BACKDROP.swap(wanted, Ordering::AcqRel) != wanted {
      apply_wanted_locked(false);
   }
}

/// Syncs compiled Sunbird element rules from `ThemeEngine` into `theme_paint`,
/// `theme_node`, and the UI tap. Attaches zero `div_layout`/`text_model` hooks
/// when the active mode has no container/hover/`node`/`::before`/`::after`
/// rules and no fallback text rules, when element rules are poisoned, or on
/// Intel macOS.
pub fn sync_theme() {
   let _guard = ATTACH_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
   {
      let paint_changed = crate::theme_paint::sync(None);
      let node_changed = crate::theme_node::sync(None);
      let ui_changed = set_theme_rules_locked(None);
      WANTED_THEME.store(false, Ordering::Release);
      apply_wanted_locked(ui_changed);
      if paint_changed || node_changed {
         refresh::request_theme_repaint();
      }
   }
   #[cfg(not(all(target_os = "macos", target_arch = "x86_64")))]
   {
      let active_rules = (!element_rules_poisoned())
         .then(|| ThemeEngine::global().active_element_rules())
         .flatten();
      #[cfg(test)]
      let (paint_changed, node_changed) = if tests::record_fake_paint_sync(&active_rules) {
         (false, false)
      } else {
         (
            crate::theme_paint::sync(active_rules.clone()),
            crate::theme_node::sync(active_rules.clone()),
         )
      };
      #[cfg(not(test))]
      let (paint_changed, node_changed) = (
         crate::theme_paint::sync(active_rules.clone()),
         crate::theme_node::sync(active_rules.clone()),
      );
      // Re-check after `theme_paint`/`theme_node` sync because a hook-install
      // failure inside either trips the shared circuit breaker.
      let needs_div = !element_rules_poisoned()
         && active_rules.as_ref().is_some_and(|r| {
            r.needs_div_hook()
               || crate::theme_node::wants_div_window()
               || (r.needs_text_hook() && !crate::theme_paint::paint_glyph_handled())
         });
      let ui_rules = needs_div.then_some(active_rules).flatten();
      let has_snow_rules = ui_rules.as_ref().is_some_and(|r| r.has_snow_effect());
      crate::lying_snow::on_theme_rules_changed(has_snow_rules);
      let changed = set_theme_rules_locked(ui_rules);
      WANTED_THEME.store(needs_div, Ordering::Release);
      apply_wanted_locked(changed);
      if paint_changed || node_changed {
         refresh::request_theme_repaint();
      }
   }
}

fn set_theme_rules_locked(ui_rules: Option<Arc<ElementRules>>) -> bool {
   let mut slot = THEME_RULES.write().unwrap_or_else(PoisonError::into_inner);
   let changed = match (slot.as_deref(), ui_rules.as_deref()) {
      (None, None) => false,
      (Some(a), Some(b)) => a.rules != b.rules,
      _ => true,
   };
   if changed {
      *slot = ui_rules;
      THEME_GENERATION.fetch_add(1, Ordering::AcqRel);
   }
   changed
}

/// Called from `theme_hook` when Discord switches between Dark and Light modes.
/// Never acquires `ATTACH_LOCK`, never reads `ThemeEngine`, and never attaches
/// inline hooks synchronously inside the theme detour.
pub(crate) fn on_theme_mode_changed() {
   THEME_SYNC_PENDING.store(true, Ordering::SeqCst);
   if !refresh::post() {
      #[cfg(all(not(test), not(any(target_os = "macos", target_os = "windows"))))]
      {
         static LINUX_SYNC_RUNNING: AtomicBool = AtomicBool::new(false);
         if !LINUX_SYNC_RUNNING.swap(true, Ordering::SeqCst) {
            let _ = std::thread::Builder::new()
               .name("phencord-theme-sync".into())
               .spawn(|| {
                  loop {
                     while THEME_SYNC_PENDING.swap(false, Ordering::SeqCst) {
                        sync_theme();
                        crate::wallpaper::reapply_for_active_mode();
                     }
                     LINUX_SYNC_RUNNING.store(false, Ordering::SeqCst);
                     if !THEME_SYNC_PENDING.load(Ordering::SeqCst)
                        || LINUX_SYNC_RUNNING.swap(true, Ordering::SeqCst)
                     {
                        break;
                     }
                  }
               });
         }
      }
      #[cfg(any(test, target_os = "macos", target_os = "windows"))]
      log::info!("ui_tap: theme mode sync waits until Discord's UI thread takes messages");
   }
}

/// Whether Phencord can add to Discord's main window.
pub(crate) fn draws_main_window() -> bool {
   ACTIVE.load(Ordering::Acquire) && refresh::MAIN_WINDOW.load(Ordering::Acquire) != 0
}

fn wanted_wasm_ui() -> bool {
   #[cfg(test)]
   if let Some(wanted) = tests::fake_wasm_ui() {
      return wanted;
   }
   crate::wasm_v2_io::has_any_ui_hook()
      || crate::gpui::voice_timer::is_shown()
      || crate::gpui::old_edits::is_any()
      || crate::gpui::member_count::is_on()
      || crate::gpui::spotify_player::is_on()
      || crate::gpui::voice_hover::is_on()
      || crate::gpui::mutual_groups::is_on()
      || crate::gpui::notices::is_any()
      // Needs to know which server is open.
      || crate::plugin_bus::server_hints::shows_crowns()
}

/// Whether a plugin runs that finds its place among the elements as Discord
/// draws them without a screen reader. `keep_boxes` adds more around them.
fn needs_plain_elements() -> bool {
   const PLUGINS: [&str; 9] = [
      "hideAttachments",
      "keepDeleted",
      "messageLogger",
      "quickMention",
      "sendTimestamps",
      "silentTyping",
      "translate",
      "unsuppressEmbeds",
      "viewRaw",
   ];
   PLUGINS
      .into_iter()
      .any(crate::wasm_bridge::is_plugin_active)
}

fn apply_wanted_locked(theme_changed: bool) {
   let wanted_plugins = WANTED_PLUGINS.load(Ordering::Acquire);
   let wanted_wasm_ui = wanted_wasm_ui();
   let wanted_theme = WANTED_THEME.load(Ordering::Acquire) && !element_rules_poisoned();
   let wanted_backdrop = WANTED_BACKDROP.load(Ordering::Acquire);
   let wanted = wanted_plugins || wanted_theme || wanted_wasm_ui || wanted_backdrop;
   let was_live = ACTIVE.load(Ordering::Acquire);
   let live = wanted
      && if attach_waits_for_ui_thread() {
         defer_attach();
         hook::ORIG_DIV_LAYOUT.load(Ordering::Acquire) != 0
      } else {
         attach()
      };
   let want_boxes =
      live && (wanted_plugins || wanted_wasm_ui || wanted_theme) && !needs_plain_elements();
   let boxes_changed = if keep_boxes::needs_sync(want_boxes) {
      if keep_boxes_waits_for_ui_thread() {
         defer_attach();
         false
      } else {
         keep_boxes::sync(want_boxes)
      }
   } else {
      false
   };
   let plugins_live = live && wanted_plugins;
   let (plugins, config) = if plugins_live {
      ui_plugins()
   } else {
      (Vec::new(), Arc::default())
   };
   let plugin_relayout = {
      let mut table = TABLE.write().unwrap_or_else(PoisonError::into_inner);
      let relayout = changes_layout(table.as_deref(), plugins_live, &plugins, &config);
      if relayout {
         *table = plugins_live.then(|| Arc::new(Table::new(plugins, config)));
         GENERATION.fetch_add(1, Ordering::AcqRel);
      }
      relayout
   };
   let relayout = plugin_relayout || (live && theme_changed) || (was_live != live) || boxes_changed;
   ACTIVE.store(live, Ordering::SeqCst);
   if !live {
      refresh::tap_off(relayout);
   } else if relayout {
      request_refresh();
   }
}

fn ui_plugins() -> (
   Vec<crate::plugins::UiPlugin>,
   Arc<phencord_common::PhencordConfig>,
) {
   #[cfg(test)]
   if let Some(found) = tests::fake_ui_plugins() {
      return found;
   }
   crate::plugins::ui_plugins()
}

/// Whether going from `old`, the table in use, to `plugins` reading `config`
/// changes what the window shows: UI plugins came or went, or one of their
/// settings changed. UI plugins read only their own settings, so a config saved
/// for anything else keeps the table and what was learned.
fn changes_layout(
   old: Option<&Table>,
   live: bool,
   plugins: &[crate::plugins::UiPlugin],
   config: &phencord_common::PhencordConfig,
) -> bool {
   match old {
      None => live,
      Some(old) => {
         !live
            || !old.same_plugins(plugins)
            || plugins
               .iter()
               .any(|p| old.config.plugin_settings.get(p.id) != config.plugin_settings.get(p.id))
      },
   }
}

/// Runs on Discord's UI thread for messages posted by [`sync`],
/// [`on_theme_mode_changed`], and [`request_refresh`].
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub fn on_ui_thread() {
   let theme_pending = THEME_SYNC_PENDING.swap(false, Ordering::SeqCst);
   let sync_deferred = SYNC_DEFERRED.swap(false, Ordering::AcqRel);
   // Complete deferred paint/font/node attaches BEFORE `apply_wanted_locked`
   // so `paint_glyph_handled()` and `wants_div_window()` reflect the real
   // live hook state.
   let mut repainted = crate::theme_paint::on_ui_thread();
   repainted |= crate::theme_fonts::on_ui_thread();
   repainted |= crate::theme_node::on_ui_thread();
   if theme_pending {
      sync_theme();
      crate::wallpaper::reapply_for_active_mode();
      repainted = true;
   } else if sync_deferred {
      let _guard = ATTACH_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
      apply_wanted_locked(false);
   }
   if repainted {
      refresh::mark_repaint_needed();
   }
   refresh::on_ui_thread();
}

/// Posts a lightweight wake-up to Discord's UI thread (`on_ui_thread`) even
/// before `MAIN_WINDOW` is observed.
pub(crate) fn post_ui_thread() {
   let _ = refresh::post();
}

/// Runs on Discord's UI thread when the re-layout for learned containers is
/// due.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub fn on_trailing() {
   refresh::on_trailing(std::time::Instant::now());
}

/// The UI thread's messages now go to another window, those posted to the
/// previous one never come: posts the waiting work again.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn host_window_changed() {
   if SYNC_DEFERRED.load(Ordering::Acquire)
      || THEME_SYNC_PENDING.load(Ordering::SeqCst)
      || crate::theme_paint::has_deferred()
      || crate::theme_fonts::has_deferred()
      || crate::theme_node::has_deferred()
   {
      let _ = refresh::post();
   }
   refresh::host_window_changed();
}

#[cfg(test)] mod keep_boxes_tests;
#[cfg(test)] mod tests;
