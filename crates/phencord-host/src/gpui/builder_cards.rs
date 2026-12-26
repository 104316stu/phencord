//! `Builder` typography, cards, grids, banners, and plugin card components.

use super::{
   actions::Action,
   builder::Builder,
   builder_page::faded,
   raw_div::RawDiv,
   style::{
      BtnSize,
      BtnVariant,
      CARD_ICON_PX,
      gpui_frac,
      gpui_px,
   },
};
use crate::{
   plugins::PluginSupport,
   theme_hook::Hsla,
};

impl Builder {
   pub(super) fn text_line(&self, text: &str, px: f32, weight: Option<f32>, color: Hsla) -> RawDiv {
      let d = self.style_div(self.raw_div(), |s| {
         s.font_size(px);
         s.line_height((px * 1.4).round());
         if let Some(w) = weight {
            s.font_weight(w);
         }
         s.text_color(color);
      });
      self.push_str(d, text)
   }

   pub(super) fn section_heading(&self, title: &str) -> RawDiv {
      self.text_line(title, 20.0, Some(600.0), self.pal.text_strong)
   }

   /// The name of a setting or of a card.
   pub(super) fn card_title(&self, title: &str) -> RawDiv {
      self.text_line(title, 16.0, Some(500.0), self.pal.text_strong)
   }

   pub(super) fn body_text(&self, text: &str) -> RawDiv {
      self.text_line(text, 14.0, None, self.pal.text_primary)
   }

   pub(super) fn link_text(&self, text: &str) -> RawDiv {
      self.text_line(text, 14.0, Some(500.0), self.pal.text_link)
   }

   pub(super) fn card(
      &self,
      gap_px: f32,
      pad_v: f32,
      pad_h: f32,
      bg: Hsla,
      border: Hsla,
   ) -> RawDiv {
      let d = self.v_stack(gap_px);
      self.style_div(d, |s| {
         s.padding(pad_v, pad_h, pad_v, pad_h);
         s.border_widths(1.0, 1.0, 1.0, 1.0);
         s.corner_radii(8.0, 8.0, 8.0, 8.0);
         s.bg(bg);
         s.border_color(border);
      })
   }

   pub(super) fn dark_card(&self, gap_px: f32) -> RawDiv {
      self.card(gap_px, 14.0, 16.0, self.pal.card_bg, self.pal.card_border)
   }

   pub(super) fn tag_pill(&self, label: &str) -> RawDiv {
      let d = self.style_div(self.raw_div(), |s| {
         s.padding(3.0, 10.0, 3.0, 10.0);
         s.border_widths(1.0, 1.0, 1.0, 1.0);
         s.corner_radii(999.0, 999.0, 999.0, 999.0);
         s.border_color(self.pal.modal_border);
         s.font_size(13.0);
         s.line_height(18.0);
         s.text_color(self.pal.text_primary);
      });
      self.push_str(d, label)
   }

   pub(super) fn warning_card(&self, title: Option<&str>, body: &str) -> RawDiv {
      let mut c = self.card(6.0, 14.0, 16.0, self.pal.warn_bg, self.pal.warn_border);
      if let Some(t) = title {
         c = self.push_div(c, self.card_title(t));
      }
      self.push_div(c, self.body_text(body))
   }

   pub(super) fn notice_card(&self, note: &str) -> RawDiv {
      let [bg, border] = [0.12, 0.45].map(|alpha| faded(self.pal.accent, alpha));
      let mut c = self.card(0.0, 10.0, 14.0, bg, border);
      let mut row = self.h_row(10.0, true, false);
      row = self.push_div(
         row,
         self.text_line(note, 14.0, Some(500.0), self.pal.text_primary),
      );
      row = self.push_button(
         row,
         self.icon_button_styled(
            "pc-notice-close",
            self.sym.icons.as_ref().map(|ic| ic.close),
            "✕",
            "Dismiss",
            24.0,
            None,
            Some(self.icon_colors()),
            Action::DismissNotice,
         ),
      );
      c = self.push_div(c, row);
      c
   }

   pub(super) fn make_flex_col_slot(
      &self,
      card: RawDiv,
      fraction: f32,
      opacity: Option<f32>,
   ) -> RawDiv {
      self.style_div(card, |s| {
         s.flex_grow(1.0);
         s.flex_shrink(1.0);
         s.width(gpui_frac(fraction));
         s.min_width(gpui_px(0.0));
         if let Some(op) = opacity {
            s.opacity(op);
         }
      })
   }

   pub(super) fn empty_slot(&self, fraction: f32) -> RawDiv {
      self.make_flex_col_slot(self.raw_div(), fraction, None)
   }

   /// Arranges cards into an evenly-aligned 2-column grid (matching Vencord
   /// `.vc-plugins-grid` `gap: 16px`).
   pub(super) fn two_col_grid(&self, items: Vec<RawDiv>, opacity: Option<f32>) -> RawDiv {
      let mut grid = self.v_stack(16.0);
      let mut iter = items.into_iter();
      while let Some(left) = iter.next() {
         let mut row = self.flex(self.raw_div());
         row = self.style_div(row, |s| {
            s.gap(16.0, 16.0);
            s.width(gpui_frac(1.0));
         });
         row = self.push_div(row, self.make_flex_col_slot(left, 0.5, opacity));
         if let Some(right) = iter.next() {
            row = self.push_div(row, self.make_flex_col_slot(right, 0.5, opacity));
         } else {
            row = self.push_div(row, self.empty_slot(0.5));
         }
         grid = self.push_div(grid, row);
      }
      grid
   }

   /// Says that Discord has to start again, with the button that does it.
   pub(super) fn restart_required_banner(&self) -> RawDiv {
      let card = self.card(0.0, 14.0, 16.0, self.pal.warn_bg, self.pal.warn_border);
      let mut words = self.style_div(self.v_stack(2.0), |s| {
         s.flex_grow(1.0);
         s.flex_shrink(1.0);
         s.min_width(gpui_px(0.0));
      });
      words = self.push_div(words, self.card_title("Restart required!"));
      words = self.push_div(
         words,
         self.body_text("What you changed takes effect once Discord has restarted"),
      );
      let mut row = self.h_row(16.0, true, false);
      row = self.push_div(row, words);
      row = self.push_button(
         row,
         self.button(
            "pc-pl-restart",
            "Restart",
            BtnVariant::Primary,
            BtnSize::Md,
            Action::RelaunchDiscord,
         ),
      );
      self.push_div(card, row)
   }

   pub(super) fn status_pill(&self, label: &str, bg: Hsla, border: Hsla, fg: Hsla) -> RawDiv {
      let pill = self.style_div(self.raw_div(), |s| {
         s.padding(2.0, 8.0, 2.0, 8.0);
         s.border_widths(1.0, 1.0, 1.0, 1.0);
         s.corner_radii(999.0, 999.0, 999.0, 999.0);
         s.bg(bg);
         s.border_color(border);
         s.font_size(11.5);
         s.line_height(16.0);
         s.font_weight(600.0);
         s.text_color(fg);
      });
      self.push_str(pill, label)
   }

   /// Something is broken.
   pub(super) fn error_pill(&self, label: &str) -> RawDiv {
      let [bg, border] = self.error_colors();
      self.status_pill(label, bg, border, self.pal.text_error)
   }

   /// Something to look at.
   pub(super) fn warning_pill(&self, label: &str) -> RawDiv {
      let [bg, border] = [self.pal.warn_bg, self.pal.warn_border];
      self.status_pill(label, bg, border, self.pal.text_primary)
   }

   pub(super) fn plain_pill(&self, label: &str) -> RawDiv {
      let [bg, border] = [self.pal.card_bg, self.pal.modal_border];
      self.status_pill(label, bg, border, self.pal.text_muted)
   }

   /// Ground and border of what is broken.
   pub(super) fn error_colors(&self) -> [Hsla; 2] {
      [0.14, 0.45].map(|alpha| faded(self.pal.text_error, alpha))
   }

   pub(super) fn support_badge_pill(&self, support: &PluginSupport) -> Option<RawDiv> {
      let label = support.card_badge()?;
      let pill = match support {
         PluginSupport::Native => return None,
         PluginSupport::UnavailableOnPlatform { .. } => self.error_pill(label),
      };
      Some(self.push_div(self.h_row_auto(0.0, false), pill))
   }

   /// Where a plugin comes from, unless it came with Phencord.
   pub(super) fn wasm_source_pill(
      &self,
      source: phencord_wasm_host::PluginSource,
   ) -> Option<RawDiv> {
      match source {
         phencord_wasm_host::PluginSource::Builtin => None,
         phencord_wasm_host::PluginSource::User => Some(self.plain_pill("User")),
         phencord_wasm_host::PluginSource::UserOverride => Some(self.warning_pill("Override")),
      }
   }

   /// What is unusual about a plugin, nothing for most of them.
   pub(super) fn wasm_card_badges(
      &self,
      health: &phencord_wasm_host::PluginHealth,
      source: phencord_wasm_host::PluginSource,
   ) -> Option<RawDiv> {
      let state = match health {
         phencord_wasm_host::PluginHealth::NeedsRestart => Some(self.warning_pill("Needs restart")),
         phencord_wasm_host::PluginHealth::Tripped { .. } => Some(self.error_pill("Tripped")),
         phencord_wasm_host::PluginHealth::Disabled | phencord_wasm_host::PluginHealth::Active => {
            None
         },
      };
      let pills: Vec<RawDiv> = self
         .wasm_source_pill(source)
         .into_iter()
         .chain(state)
         .collect();
      if pills.is_empty() {
         return None;
      }
      let row = self.h_row_auto(6.0, true);
      Some(
         pills
            .into_iter()
            .fold(row, |row, pill| self.push_div(row, pill)),
      )
   }

   /// What a person has to know about a plugin here, in its window.
   pub(super) fn plugin_modal_notice(&self, plugin_id: &str) -> Option<RawDiv> {
      let (title, note) = crate::plugins::plugin_modal_notice(plugin_id)?;
      Some(self.warning_card(Some(&title), &note))
   }

   /// The card of a plugin: its name, the way to its settings and its switch in
   /// one row, two lines about it, and what is unusual about it.
   #[allow(clippy::too_many_arguments)]
   pub(super) fn vencord_plugin_card(
      &self,
      id: &str,
      title: &str,
      description: &str,
      switch: Option<(bool, Action)>,
      has_settings: bool,
      open_action: Action,
      support: &PluginSupport,
      error: Option<&str>,
   ) -> RawDiv {
      self.vencord_plugin_card_inner(
         id,
         title,
         description,
         switch,
         has_settings,
         open_action,
         support,
         None,
         error,
      )
   }

   #[allow(clippy::too_many_arguments)]
   pub(super) fn vencord_wasm_plugin_card(
      &self,
      id: &str,
      title: &str,
      description: &str,
      switch: Option<(bool, Action)>,
      has_settings: bool,
      open_action: Action,
      support: &PluginSupport,
      health: &phencord_wasm_host::PluginHealth,
      source: phencord_wasm_host::PluginSource,
      error: Option<&str>,
   ) -> RawDiv {
      self.vencord_plugin_card_inner(
         id,
         title,
         description,
         switch,
         has_settings,
         open_action,
         support,
         Some((health, source)),
         error,
      )
   }

   #[allow(clippy::too_many_arguments)]
   fn vencord_plugin_card_inner(
      &self,
      id: &str,
      title: &str,
      description: &str,
      switch: Option<(bool, Action)>,
      has_settings: bool,
      open_action: Action,
      support: &PluginSupport,
      wasm_meta: Option<(
         &phencord_wasm_host::PluginHealth,
         phencord_wasm_host::PluginSource,
      )>,
      error: Option<&str>,
   ) -> RawDiv {
      let mut card = self.card(6.0, 14.0, 16.0, self.pal.card_bg, self.pal.card_border);

      let mut top = self.h_row(8.0, true, false);
      let title_div = self.style_div(
         self.text_line(title, 16.0, Some(600.0), self.pal.text_strong),
         |s| {
            s.flex_grow(1.0);
            s.flex_shrink(1.0);
            s.min_width(gpui_px(0.0));
         },
      );
      top = self.push_div(top, title_div);

      let mut right = self.style_div(self.h_row_auto(12.0, false), |s| {
         s.flex_shrink(0.0);
      });
      let icon_id = self
         .sym
         .icons
         .as_ref()
         .map(|ic| if has_settings { ic.settings } else { ic.info });
      let ico_btn = self.with_custom_icon_size(
         self.icon_button_styled(
            &format!("pc-ico-{id}"),
            icon_id,
            if has_settings { "⚙" } else { "ⓘ" },
            if has_settings {
               "Plugin settings"
            } else {
               "Plugin info"
            },
            24.0,
            None,
            Some(self.icon_colors()),
            open_action,
         ),
         CARD_ICON_PX,
      );
      right = self.push_button(right, ico_btn);
      if let Some((checked, toggle_action)) = switch {
         right = self.push_div(
            right,
            self.bare_switch(&format!("pc-sw-{id}"), checked, toggle_action),
         );
      }
      top = self.push_div(top, right);
      card = self.push_div(card, top);

      let desc_div = self.style_div(self.raw_div(), |s| {
         s.font_size(14.0);
         s.line_height(18.0);
         s.text_color(self.pal.text_muted);
         s.min_height(gpui_px(36.0));
      });
      card = self.push_div(card, self.push_str(desc_div, description));
      let badges = wasm_meta.and_then(|(health, source)| self.wasm_card_badges(health, source));
      if let Some(badges) = badges {
         card = self.push_div(card, badges);
      }
      if let Some(badge) = self.support_badge_pill(support) {
         card = self.push_div(card, badge);
      }
      if let Some(err) = error {
         card = self.push_div(
            card,
            self.text_line(&format!("Error: {err}"), 12.0, None, self.pal.text_error),
         );
      }
      card
   }
}
