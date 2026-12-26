//! The Themes page: the wall with all themes, and links to themes on the web.

use std::sync::PoisonError;

use phencord_common::{
   PhencordConfig,
   PhencordPaths,
};

use super::{
   actions::Action,
   builder::Builder,
   modal_theme::build_theme_info_popup_card,
   page_gallery::render_gallery,
   raw_div::RawDiv,
   state::{
      OPEN_PLUGIN_MODAL,
      PluginModal,
      THEMES_SUBTAB,
      ThemesSubTab,
   },
   style::{
      BtnSize,
      BtnVariant,
      CURSOR_POINTER,
   },
};
use crate::native_input::InputField;

pub(super) fn render_themes_page(
   b: &Builder,
   mut root: RawDiv,
   paths: &PhencordPaths,
   cfg: &PhencordConfig,
) -> RawDiv {
   if !crate::settings::has_overlay_hook() {
      let active_modal = OPEN_PLUGIN_MODAL
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .as_ref()
         .map(|st| st.modal().clone());
      if let Some(PluginModal::ThemeInfo(fname)) = active_modal {
         let modal = build_theme_info_popup_card(b, paths, cfg, &fname);
         return b.push_div(root, modal);
      }
   }

   let subtab = *THEMES_SUBTAB.lock().unwrap_or_else(PoisonError::into_inner);

   let mut tabs = b.h_row(28.0, false, false);
   for (index, label, active) in [
      (0u8, "Local Themes", subtab == ThemesSubTab::Local),
      (1u8, "Online Themes", subtab == ThemesSubTab::Online),
   ] {
      tabs = b.push_div(tabs, tab(b, index, label, active));
   }
   root = b.push_div(root, b.near_the_next(tabs));

   match subtab {
      ThemesSubTab::Local => root = render_gallery(b, root, paths, cfg),
      ThemesSubTab::Online => root = b.push_div(root, online_themes(b, cfg)),
   }

   root
}

fn tab(b: &Builder, index: u8, label: &str, active: bool) -> RawDiv {
   let (weight, color) = if active {
      (600.0, b.pal.text_strong)
   } else {
      (500.0, b.pal.text_muted)
   };
   let mut tab = b.style_div(b.flex_col(b.flex(b.raw_div())), |s| {
      s.padding(2.0, 0.0, 10.0, 0.0);
      s.border_widths(0.0, 0.0, 2.0, 0.0);
      let line = if active { b.pal.accent } else { [0.0; 4] };
      s.border_color(line);
      s.cursor(CURSOR_POINTER);
   });
   tab = b.push_div(tab, b.text_line(label, 16.0, Some(weight), color));
   b.on_mouse_down_action(tab, Action::SetThemesSubTab(index))
}

/// Links to themes on the web, one in a line.
fn online_themes(b: &Builder, cfg: &PhencordConfig) -> RawDiv {
   let mut body = b.v_stack(12.0);
   body = b.push_div(
      body,
      b.text_area(
         InputField::OnlineThemeUrl,
         &cfg.online_themes.join("\n"),
         "Enter Theme Links...",
         160.0,
      ),
   );
   body = b.push_div(
      body,
      b.note("A link has to open the file itself, like a raw link on GitHub or github.io. @light and @dark do nothing."),
   );
   if !cfg.online_themes.is_empty() {
      let sync = b.button(
         "pc-on-sync",
         "Sync Online Themes",
         BtnVariant::Primary,
         BtnSize::Md,
         Action::SyncOnlineThemes,
      );
      let row = b.style_div(b.h_row(10.0, false, true), |s| s.margin(4.0, 0.0, 0.0, 0.0));
      body = b.push_div(body, b.push_button(row, sync));
   }
   b.page_section(
      "Themes from the web",
      "One link to a .theme.css file per line. Sync saves the files into Local Themes, where you can turn one on.",
      body,
   )
}
