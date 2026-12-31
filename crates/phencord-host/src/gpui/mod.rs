//! Native GPUI / Mana widget bindings and Vencord-style Phencord Settings pages
//! rendered directly inside Discord Phoenix's own User Settings window.

#[forbid(unsafe_code)] mod actions;
mod builder;
mod builder_buttons;
#[forbid(unsafe_code)] mod builder_cards;
mod builder_inputs;
#[forbid(unsafe_code)] mod builder_page;
#[forbid(unsafe_code)] mod cache;
mod callbacks;
#[forbid(unsafe_code)] mod card_server_info;
#[forbid(unsafe_code)] mod chat_modal;
#[forbid(unsafe_code)] mod dispatch;
#[forbid(unsafe_code)] mod dispatch_async;
#[forbid(unsafe_code)] mod dispatch_look;
mod file_img;
pub(crate) mod live_div;
#[forbid(unsafe_code)] pub(crate) mod lost_message;
#[forbid(unsafe_code)] pub(crate) mod member_count;
#[forbid(unsafe_code)] mod modal;
#[forbid(unsafe_code)] mod modal_fakenitro;
#[forbid(unsafe_code)] mod modal_plugin;
#[forbid(unsafe_code)] mod modal_plugin_settings;
#[forbid(unsafe_code)] mod modal_plugin_wasm;
#[forbid(unsafe_code)] mod modal_theme;
#[forbid(unsafe_code)] mod modal_window;
#[forbid(unsafe_code)] pub(crate) mod mutual_groups;
#[forbid(unsafe_code)] mod net_backup;
pub(crate) mod notices;
pub(crate) mod old_edits;
#[cfg_attr(not(target_os = "windows"), forbid(unsafe_code))]
mod os_dialogs;
#[forbid(unsafe_code)] mod page_backup;
#[forbid(unsafe_code)] mod page_board;
#[forbid(unsafe_code)] mod page_gallery;
#[forbid(unsafe_code)] mod page_general;
#[forbid(unsafe_code)] mod page_history;
#[forbid(unsafe_code)] mod page_plugins;
#[forbid(unsafe_code)] mod page_themes;
#[forbid(unsafe_code)] mod page_updater;
#[forbid(unsafe_code)] mod pictures;
#[forbid(unsafe_code)] mod place;
#[forbid(unsafe_code)] pub(crate) mod popups;
mod press;
mod pseudo_snow;
mod pseudo_snowman;
mod raw_div;
pub(crate) mod select_text;
#[forbid(unsafe_code)] pub(crate) mod spotify_player;
#[forbid(unsafe_code)] mod state;
mod style;
mod symbols;
#[cfg(test)] mod tests;
#[cfg(test)] mod tests_snow;
#[cfg(test)] mod tests_wasm;
mod ui_kit;
#[forbid(unsafe_code)] pub(crate) mod voice_hover;
#[forbid(unsafe_code)] pub(crate) mod voice_timer;

use builder::Builder;
use builder_page::SECTION_GAP;
use cache::cached_config;
#[allow(unused_imports)]
pub(crate) use cache::{
   change_config,
   commit_theme_param,
};
#[allow(unused_imports)]
pub use cache::{
   flush_pending_config_save,
   invalidate_ui_caches,
   on_native_input_changed,
};
pub(crate) use chat_modal::{
   ButtonExtra as ChatButtonExtra,
   build as build_chat_window,
   build_button as build_chat_button,
   button_extra as chat_button_extra,
   clicked as chat_button_clicked,
   drawn as chat_window_drawn,
   is_open as chat_window_is_open,
   open_stream_preview,
   publish_permissions,
   translate_sent,
};
#[cfg(target_os = "windows")]
pub(crate) use chat_modal::{
   Key as ChatKey,
   close as close_chat_window,
   press as press_chat_key,
   takes_keys as chat_window_takes_keys,
};
#[cfg(all(test, target_os = "windows"))]
pub(crate) use chat_modal::{
   open_for_tests as open_chat_window_for_tests,
   typed_for_tests as typed_in_chat_window,
};
pub use modal::build_modal_overlay_element;
#[allow(unused_imports)]
pub(crate) use net_backup::{
   hardened_http_agent_with_timeout,
   validate_public_https_url,
};
use page_backup::render_backup_page;
use page_general::render_general_page;
#[cfg(test)]
pub(crate) use page_history::searched as searched_history;
pub(crate) use page_history::{
   PANEL_OPEN as HISTORY_OPEN,
   PLUGIN_ID as HISTORY_PLUGIN,
   build_page as build_history_page,
   build_row as build_history_row,
   is_shown as history_is_shown,
   page_open as history_page_open,
   publish as publish_history,
   scrolled as history_scrolled,
   search as search_history,
};
#[cfg_attr(not(target_os = "windows"), allow(unused_imports))]
pub(crate) use page_history::{
   close_picture as close_history_picture,
   is_picture_open as is_history_picture_open,
};
#[cfg(test)]
pub(crate) use page_plugins::plugin_matches_search;
use page_plugins::render_plugins_page;
use page_themes::render_themes_page;
use page_updater::render_updater_page;
use phencord_common::PhencordPaths;
pub(crate) use pictures::keep_cover;
#[allow(unused_imports)]
pub(crate) use raw_div::SharedString;
pub(crate) use raw_div::shared_string_to_str;
#[allow(unused_imports)]
pub use raw_div::{
   RawAnyElement,
   RawButton,
   RawDiv,
   RawImg,
   RawSelect,
   RawSwitch,
   RcFnVtbl,
   RcInner,
   Scratch,
   intern,
   noop_drop,
};
use state::active_notice_for;
#[allow(unused_imports)]
pub use state::{
   Tab,
   clear_notice,
   close_modal,
   close_modal_immediate,
   has_active_modal,
   has_open_modal,
   select_tab,
   selected_tab,
};
#[allow(unused_imports)]
pub(crate) use state::{
   clear_theme_param_error,
   set_updater_notice,
};
#[cfg(test)]
pub(crate) use state::{
   has_notice_for_tests,
   open_modal_for_tests,
};
pub(crate) use style::StyleMut;
use symbols::SYMBOLS;
pub use symbols::{
   init,
   supports_floating_modal,
};
pub(crate) use ui_kit::{
   THEME_PSEUDO_ID_PREFIX,
   UI_ICON_ID_PREFIX,
   build_pseudo_element,
   build_ui,
   capture_default_style_template,
   icon_id,
   icon_name,
   push_child,
   ui_color,
};
#[cfg(test)]
pub(crate) use ui_kit::{
   dispatch_ui_click as dispatch_ui_click_for_tests,
   ui_button_element_id as ui_button_element_id_for_tests,
};

/// Renders the currently selected Phencord settings tab natively into Discord's
/// `sret: *mut RawAnyElement`.
pub fn render_phencord_page(sret: *mut RawAnyElement) -> bool {
   let Some(sym) = SYMBOLS.get() else {
      return false;
   };
   let b = Builder::new(sym);
   let Ok(paths) = PhencordPaths::resolve() else {
      return false;
   };
   let cfg = cached_config(&paths);

   let mut root = b.flex_col(b.flex(b.raw_div()));
   root = b.style_div(root, |s| {
      s.gap(SECTION_GAP, SECTION_GAP);
      // Breathing room at bottom of scrollable settings pane.
      s.padding(0.0, 0.0, 44.0, 0.0);
   });

   let tab = selected_tab();
   if let Some(note) = active_notice_for(tab) {
      root = b.push_div(root, b.near_the_next(b.notice_card(&note)));
   }

   root = match tab {
      Tab::General => render_general_page(&b, root, &paths, &cfg),
      Tab::Plugins => render_plugins_page(&b, root, &cfg),
      Tab::Themes => render_themes_page(&b, root, &paths, &cfg),
      Tab::Updater => render_updater_page(&b, root, &cfg),
      Tab::Backup => render_backup_page(&b, root),
   };

   b.write_any(root, sret);
   true
}

/// Whether elements can be built at all.
#[cfg_attr(
   not(all(target_os = "windows", target_arch = "x86_64")),
   allow(dead_code)
)]
pub(crate) fn can_draw() -> bool {
   SYMBOLS.get().is_some()
}

/// An element with nothing in it. Only once [`can_draw`] said yes.
#[cfg_attr(
   not(all(target_os = "windows", target_arch = "x86_64")),
   allow(dead_code)
)]
pub(crate) fn empty_element() -> RawAnyElement {
   let b = Builder::new(SYMBOLS.get().expect("asked before"));
   b.div_into_any(b.raw_div())
}

/// Returns `true` when GPUI symbols required to build and prepend a native
/// `Img` element (`img_from_url`, `img_into_element`, `div_child_img`,
/// `div_push_any`, `style`) are available.
#[cfg_attr(
   not(all(target_os = "macos", target_arch = "aarch64")),
   allow(dead_code)
)]
pub(crate) fn supports_img_child() -> bool {
   SYMBOLS.get().is_some_and(|s| {
      s.img_from_url.is_some()
         && s.img_into_element.is_some()
         && s.div_child_img.is_some()
         && s.div_push_any.is_some()
         && s.style.is_some()
   })
}

/// Builds a native GPUI `Img` element for `url` without interning `url` or
/// the static element ID literal. Validates required symbols and image handle
/// strictly before allocating a `RawDiv`.
#[cfg_attr(
   not(all(target_os = "macos", target_arch = "aarch64")),
   allow(dead_code)
)]
pub(crate) fn build_img_element(url: &str, size_px: f32, radius_px: f32) -> Option<RawAnyElement> {
   if url.is_empty() || !supports_img_child() {
      return None;
   }
   let sym = SYMBOLS.get()?;
   let b = Builder::new(sym);
   let div = b.new_img_div(builder::UI_IMG_ELEMENT_ID, url, size_px, radius_px)?;
   Some(b.div_into_any(div))
}

/// Configures a live `Div` as an inline centered flex row with `gap_px` spacing
/// via Discord's `div_style_mut` helper (zero hardcoded `Div` struct offsets).
///
/// Returns `false` without mutating if `div_style_mut`, `StyleOffsets.display`,
/// or `StyleOffsets.flex_direction` is unavailable.
///
/// # Safety
/// `div` must point to a live `Div` (or wrapper such as `Stateful<Div>` whose
/// first field is `Div`) with initialized `Interactivity` not yet laid out.
pub(crate) unsafe fn style_div_inline_row(div: *mut RawDiv, gap_px: f32) -> bool {
   if div.is_null() {
      return false;
   }
   let Some(sym) = SYMBOLS.get() else {
      return false;
   };
   let (Some(style_mut_fn), Some(st)) = (sym.div_style_mut, sym.style) else {
      return false;
   };
   if st.display.is_none() || st.flex_direction.is_none() {
      return false;
   }
   // SAFETY: Caller guarantees `div` points to a live `Div` with initialized
   // `Interactivity`.
   let ptr = unsafe { style_mut_fn(div) };
   if ptr.is_null() {
      return false;
   }
   // SAFETY: `ptr` points to a valid uniquely mutable `StyleRefinement`
   // matching `st`.
   let mut style = unsafe { StyleMut::new(ptr, st) };
   style.display(style::DISPLAY_FLEX);
   style.flex_direction(style::FLEX_DIR_ROW);
   style.align_items(style::ALIGN_CENTER);
   style.gap(gap_px, gap_px);
   true
}
