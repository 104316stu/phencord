//! Floating full-window dimmed modal overlay and local Theme Info modal card.

use std::sync::PoisonError;

use phencord_common::PhencordPaths;

use super::{
   builder::Builder,
   cache::cached_config,
   modal_fakenitro::build_fakenitro_popup_card,
   modal_history::build_history_card,
   modal_plugin::build_plugin_info_popup_card,
   modal_theme::build_theme_info_popup_card,
   raw_div::RawAnyElement,
   state::{
      OPEN_PLUGIN_MODAL,
      PluginModal,
   },
   style::{
      ALIGN_CENTER,
      JUSTIFY_CENTER,
      POSITION_ABSOLUTE,
      gpui_frac,
   },
   symbols::{
      SYMBOLS,
      supports_floating_modal,
   },
};

/// Builds a standalone full-window dimmed floating Vencord-style modal overlay
/// element appended directly to Discord's root `nav-overlay` layer stack
/// (centered over the entire window) with smooth 60/120fps enter/exit fade +
/// vertical slide animations.
pub fn build_modal_overlay_element() -> Option<RawAnyElement> {
   let sym = SYMBOLS.get()?;
   if !supports_floating_modal() {
      return None;
   }
   let modal_state = OPEN_PLUGIN_MODAL
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .clone()?;
   let progress = modal_state.progress();
   let closing = modal_state.is_closing();
   let modal_kind = modal_state.modal().clone();

   let paths = PhencordPaths::resolve().ok()?;
   let cfg = cached_config(&paths);
   let b = Builder::new(sym);

   // Full-window centered overlay layer (`position: absolute; inset: 0; width:
   // 100%; height: 100%`).
   let mut overlay = b.flex(b.raw_div());
   overlay = b.style_div(overlay, |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(0.0, 0.0, 0.0, 0.0);
      s.size(gpui_frac(1.0), gpui_frac(1.0));
      s.align_items(ALIGN_CENTER);
      s.justify_content(JUSTIFY_CENTER);
   });

   // Sibling 1: Translucent dimmed backdrop covering the entire Discord window;
   // clicking it closes the popup and `occlude` (`HitboxBehavior::BlockMouse`)
   // blocks clicks & scroll from leaking to Settings underneath.
   let mut scrim_bg = b.pal.scrim_bg;
   scrim_bg[3] = (scrim_bg[3] * progress).clamp(0.0, 0.90);
   let mut scrim = b.raw_div();
   scrim = b.style_div(scrim, |s| {
      s.position(POSITION_ABSOLUTE);
      s.inset(0.0, 0.0, 0.0, 0.0);
      s.size(gpui_frac(1.0), gpui_frac(1.0));
      s.bg(scrim_bg);
   });
   scrim = b.occlude(scrim);
   if !closing {
      scrim = b.on_mouse_down_close(scrim);
   }
   overlay = b.push_div(overlay, scrim);

   // Sibling 2: Floating modal card painted dead-center above the dimmed window
   // with smooth slide + fade.
   let mut card = match modal_kind {
      PluginModal::FakeNitro => build_fakenitro_popup_card(&b, &cfg),
      PluginModal::PluginInfo(ref id) => build_plugin_info_popup_card(&b, &cfg, id),
      PluginModal::History => build_history_card(&b),
      PluginModal::ThemeInfo(ref fname) => build_theme_info_popup_card(&b, &paths, &cfg, fname),
   };
   if progress < 0.999 {
      let slide_y = (1.0 - progress) * 20.0;
      let alpha = progress.clamp(0.01, 1.0);
      card = b.style_div(card, |s| {
         s.opacity(alpha);
         s.margin(slide_y, 0.0, 0.0, 0.0);
      });
   }
   overlay = b.push_div(overlay, card);

   Some(b.div_into_any(overlay))
}
