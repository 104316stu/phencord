//! `Builder` button, icon-button, modal header pill, and switch primitives.

use super::{
   actions::{
      Action,
      rc_for_action,
   },
   builder::Builder,
   callbacks::{
      BUTTON_FN_VTBL,
      SWITCH_FN_VTBL,
   },
   raw_div::{
      RawButton,
      RawDiv,
      RawSwitch,
      SharedString,
      intern,
   },
   style::{
      ALIGN_CENTER,
      BtnSize,
      BtnVariant,
      ICON_SIZE_CUSTOM_TAG,
      JUSTIFY_CENTER,
      JUSTIFY_END,
      POSITION_ABSOLUTE,
      POSITION_RELATIVE,
      gpui_px,
   },
   ui_kit::TooltipSide,
};

impl Builder {
   pub(super) fn button(
      &self,
      id: &str,
      label: &str,
      variant: BtnVariant,
      size: BtnSize,
      action: Action,
   ) -> RawButton {
      let id_s = intern(id);
      let label_ss = SharedString::from_interned(label);
      let mut btn = RawButton::zeroed();
      unsafe {
         (self.sym.button_new)(&raw mut btn, id_s.as_ptr(), id_s.len(), &raw const label_ss);
      }
      if let Some(v_off) = self.sym.button_variant_off {
         btn.put(v_off, variant as u8);
      }
      if let Some(s_off) = self.sym.button_scale_off {
         btn.put(s_off, size as u8);
      }
      let rc_ptr = rc_for_action(action);
      btn.put(self.sym.button_on_click_off, rc_ptr);
      btn.put(self.sym.button_on_click_off + 8, &raw const BUTTON_FN_VTBL);
      btn
   }

   /// Native `Mana::Button` with a left-aligned Discord icon beside the text
   /// label (matching Vencord's Quick Actions, Local Themes bar, and Cloud
   /// Upload/Download buttons).
   pub(super) fn button_with_icon(
      &self,
      id: &str,
      label: &str,
      icon: Option<u16>,
      variant: BtnVariant,
      size: BtnSize,
      action: Action,
   ) -> RawButton {
      let mut btn = self.button(id, label, variant, size, action);
      if let (Some(icon_off), Some(icon_id)) = (self.sym.button_icon_off, icon) {
         btn.put(icon_off, icon_id);
      }
      btn
   }

   /// Native Discord `Mana::IconButton` (`icon_only = 1` + native animated
   /// hover tooltip via `label`
   /// + native `(rest, hover)` RGBA icon tint via `+0x38` / `+0x40` and
   ///   optional 3-state bg).
   #[allow(clippy::too_many_arguments)]
   pub(super) fn icon_button_styled(
      &self,
      id: &str,
      icon: Option<u16>,
      fallback: &str,
      tooltip: &str,
      box_px: f32,
      bg_rgba: Option<[u32; 3]>,
      fg_rgba: Option<(u32, u32)>,
      action: Action,
   ) -> RawButton {
      let size = if box_px >= 28.0 {
         BtnSize::Md
      } else {
         BtnSize::Sm
      };
      let mut btn = if let (Some(icon_off), Some(icon_id)) = (self.sym.button_icon_off, icon) {
         if let Some(io_off) = self.sym.button_icon_only_off {
            let mut b = self.button(id, tooltip, BtnVariant::IconOnly, size, action);
            b.put(icon_off, icon_id);
            b.put(io_off, 1u8);
            if !tooltip.is_empty() {
               self.set_tooltip_side(&mut b, TooltipSide::Top);
            }
            b
         } else {
            let mut b = self.button(id, "", BtnVariant::IconOnly, size, action);
            b.put(icon_off, icon_id);
            if let Some(lbl_off) = self.sym.button_label_off {
               b.put(lbl_off, 0xFFu8);
            }
            b
         }
      } else {
         self.button(id, fallback, BtnVariant::IconOnly, size, action)
      };
      if let Some(off) = self.sym.button_min_width_off {
         btn.put(off, 1u32);
         btn.put(off + 4, box_px);
      }
      if let Some(off) = self.sym.button_height_off {
         btn.put(off, 1u32);
         btn.put(off + 4, box_px);
      }
      if let Some(off) = self.sym.button_pad_x_off {
         btn.put(off, 1u32);
         btn.put(off + 4, 0.0f32);
      }
      if let Some(off) = self.sym.button_bg_off {
         btn.put(off, 1u32);
         btn.put(off + 4, bg_rgba.unwrap_or([0u32; 3]));
      }
      if let Some(off) = self.sym.button_border_off {
         btn.put(off, 1u32);
         btn.put(off + 4, [0u32; 3]);
      }
      if let Some((rest_fg, hover_fg)) = fg_rgba {
         if let Some(off) = self.sym.button_fg_off {
            btn.put(off, 1u32);
            btn.put(off + 4, rest_fg);
         }
         if let Some(off) = self.sym.button_hover_fg_off {
            btn.put(off, 1u32);
            btn.put(off + 4, hover_fg);
         }
      }
      btn
   }

   /// About how wide `text` is.
   pub(super) fn text_width(text: &str, px: f32) -> f32 {
      let ems: f32 = text
         .chars()
         .map(|c| {
            match c {
               ',' | '.' | ':' | ' ' | '\'' | 'i' | 'l' | 'j' | '(' | ')' => 0.28,
               'A'..='Z' | 'm' | 'w' => 0.72,
               _ => 0.56,
            }
         })
         .sum();
      ems * px
   }

   /// Shows `text` in Discord's own bubble while the mouse is over `d`, which
   /// is about `width` wide and `height` high. Only buttons have one, so one
   /// that cannot be seen lies over `d`.
   pub(super) fn with_tooltip(
      &self,
      d: RawDiv,
      id: &str,
      text: &str,
      width: f32,
      height: f32,
   ) -> RawDiv {
      if self.sym.button_icon_only_off.is_none() || self.sym.button_label_off.is_none() {
         return d;
      }
      let Some(icon) = super::ui_kit::icon_id("CircleInformation") else {
         return d;
      };
      // Without a click of its own, so that clicks go on to what is below.
      // With an icon only it is as wide as high, and says its label.
      let mut cover = match self.sym.button_tip_text_off {
         Some(off) => {
            let mut cover = self.icon_glyph(id, None, "");
            self.set_owned_text(&mut cover, off, text);
            cover
         },
         None => {
            let mut cover = self.icon_glyph(id, Some(icon), "");
            if let Some(off) = self.sym.button_icon_only_off {
               cover.put(off, 1u8);
            }
            self.set_owned_label(&mut cover, text);
            cover
         },
      };
      let colors = [self.sym.button_fg_off, self.sym.button_hover_fg_off];
      for off in colors.into_iter().flatten() {
         cover.put(off, 1u32);
         cover.put(off + 4, 0u32);
      }
      if let Some(off) = self.sym.button_height_off {
         cover.put(off, 1u32);
         cover.put(off + 4, height);
      }
      if let Some(off) = self.sym.button_min_width_off {
         cover.put(off, 1u32);
         cover.put(off + 4, width);
      }
      self.set_tooltip_side(&mut cover, TooltipSide::Bottom);
      let place = self.style_div(self.flex(self.raw_div()), |s| {
         s.position(POSITION_ABSOLUTE);
         s.inset(0.0, 0.0, 0.0, 0.0);
         s.align_items(ALIGN_CENTER);
         s.justify_content(JUSTIFY_CENTER);
      });
      let d = self.style_div(d, |s| s.position(POSITION_RELATIVE));
      self.push_div(d, self.push_button(place, cover))
   }

   pub(super) fn with_custom_icon_size(&self, mut btn: RawButton, px: f32) -> RawButton {
      if let Some(off) = self.sym.button_icon_size_off {
         btn.put(off, ICON_SIZE_CUSTOM_TAG);
         btn.put(off + 4, px);
      }
      btn
   }

   /// Bare compact icon button (`⚙` / `ⓘ` / `✕`) with no 60px box and native
   /// tooltip.
   #[allow(dead_code)]
   pub(super) fn icon_button(
      &self,
      id: &str,
      icon: Option<u16>,
      fallback: &str,
      action: Action,
   ) -> RawButton {
      self.icon_button_styled(
         id,
         icon,
         fallback,
         "",
         24.0,
         None,
         Some(self.icon_colors()),
         action,
      )
   }

   /// Bare non-interactive icon glyph (leaves `on_click` unset so clicks pass
   /// through to a parent row/trigger).
   pub(super) fn icon_glyph(&self, id: &str, icon: Option<u16>, fallback: &str) -> RawButton {
      let id_s = intern(id);
      let label_ss = SharedString::from_interned(if icon.is_some() { "" } else { fallback });
      let mut btn = RawButton::zeroed();
      unsafe {
         (self.sym.button_new)(&raw mut btn, id_s.as_ptr(), id_s.len(), &raw const label_ss);
      }
      if let Some(v_off) = self.sym.button_variant_off {
         btn.put(v_off, BtnVariant::IconOnly as u8);
      }
      if let Some(s_off) = self.sym.button_scale_off {
         btn.put(s_off, BtnSize::Sm as u8);
      }
      if let (Some(icon_off), Some(icon_id)) = (self.sym.button_icon_off, icon) {
         btn.put(icon_off, icon_id);
         if let Some(lbl_off) = self.sym.button_label_off {
            btn.put(lbl_off, 0xFFu8);
         }
      }
      if let Some(off) = self.sym.button_min_width_off {
         btn.put(off, 1u32);
         btn.put(off + 4, 24.0f32);
      }
      if let Some(off) = self.sym.button_height_off {
         btn.put(off, 1u32);
         btn.put(off + 4, 24.0f32);
      }
      if let Some(off) = self.sym.button_pad_x_off {
         btn.put(off, 1u32);
         btn.put(off + 4, 0.0f32);
      }
      if let Some(off) = self.sym.button_bg_off {
         btn.put(off, 1u32);
         btn.put(off + 4, [0u32; 3]);
      }
      if let Some(off) = self.sym.button_border_off {
         btn.put(off, 1u32);
         btn.put(off + 4, [0u32; 3]);
      }
      btn
   }

   /// An icon in the head of a window, as bare as Discord's own cross there.
   fn head_icon(
      &self,
      id: &str,
      icon: Option<u16>,
      fallback: &str,
      tooltip: &str,
      colors: (u32, u32),
      action: Action,
   ) -> RawButton {
      self.icon_button_styled(
         id,
         icon,
         fallback,
         tooltip,
         32.0,
         None,
         Some(colors),
         action,
      )
   }

   /// The upper right corner of a plugin's window: favorite, its own icons,
   /// close.
   pub(super) fn window_icons<'a>(
      &self,
      plugin_id: &str,
      is_favorite: bool,
      more: impl IntoIterator<Item = (&'a str, Option<u16>, &'a str, &'a str, Action)>,
   ) -> RawDiv {
      let icons = self.sym.icons.as_ref();
      let mut row = self.style_div(self.h_row_auto(4.0, false), |s| s.flex_shrink(0.0));
      let (star, fallback, tooltip) = if is_favorite {
         (icons.map(|i| i.star), "★", "Unfavorite plugin")
      } else {
         (
            icons.map(|i| i.star_outline),
            "☆",
            "Keep this plugin at the top of the list",
         )
      };
      row = self.push_button(
         row,
         self.head_icon(
            &format!("pc-mh-fav-{plugin_id}"),
            star,
            fallback,
            tooltip,
            self.star_colors(is_favorite),
            Action::ToggleFavoritePlugin(plugin_id.to_owned()),
         ),
      );
      for (id, icon, fallback, tooltip, action) in more {
         let id = format!("pc-mh-{id}-{plugin_id}");
         let colors = self.icon_colors();
         row = self.push_button(
            row,
            self.head_icon(&id, icon, fallback, tooltip, colors, action),
         );
      }
      self.push_button(row, self.window_cross(&format!("pc-mh-close-{plugin_id}")))
   }

   pub(super) fn window_cross(&self, id: &str) -> RawButton {
      let cross = self.sym.icons.as_ref().map(|i| i.close_large);
      let colors = self.icon_colors();
      self.head_icon(id, cross, "✕", "Close", colors, Action::ClosePluginModal)
   }

   /// The icons of a native plugin's window.
   pub(super) fn modal_header_actions(&self, plugin_id: &str, is_favorite: bool) -> RawDiv {
      let icons = self.sym.icons.as_ref();
      self.window_icons(plugin_id, is_favorite, [
         (
            "web",
            icons.map(|i| i.globe),
            "🌐",
            "Open plugin website",
            Action::PluginWebsite,
         ),
         (
            "src",
            icons.map(|i| i.code),
            "</>",
            "View plugin source code",
            Action::PluginSource,
         ),
      ])
   }

   pub(super) fn bare_switch(&self, id: &str, checked: bool, action: Action) -> RawDiv {
      let id_s = intern(id);
      let mut sw = RawSwitch::zeroed();
      unsafe {
         (self.sym.switch_new)(&raw mut sw, id_s.as_ptr(), id_s.len(), u8::from(checked));
      }
      let rc_ptr = rc_for_action(action);
      sw.put(self.sym.switch_on_change_off, rc_ptr);
      sw.put(self.sym.switch_on_change_off + 8, &raw const SWITCH_FN_VTBL);

      let mut out = RawDiv::zeroed();
      unsafe { (self.sym.switch_into_div)(&raw mut out, &raw mut sw) };
      let out = self.flex(out);
      self.style_div(out, |s| {
         s.size(gpui_px(44.0), gpui_px(24.0));
         s.min_height(gpui_px(24.0));
         s.padding(0.0, 0.0, 0.0, 0.0);
         s.gap(0.0, 0.0);
         s.flex_shrink(0.0);
         s.align_items(ALIGN_CENTER);
         s.justify_content(JUSTIFY_END);
      })
   }

   #[allow(dead_code)]
   pub(super) fn button_slot(
      &self,
      id: &str,
      label: &str,
      variant: BtnVariant,
      size: BtnSize,
      action: Action,
      fraction: f32,
   ) -> RawDiv {
      let wrap = self.make_flex_col_slot(self.v_stack(0.0), fraction, None);
      self.push_button(wrap, self.button(id, label, variant, size, action))
   }

   pub(super) fn switch_row(
      &self,
      id: &str,
      label: &str,
      description: &str,
      checked: bool,
      action: Action,
   ) -> RawDiv {
      let id_s = intern(id);
      let mut sw = RawSwitch::zeroed();
      unsafe {
         (self.sym.switch_new)(&raw mut sw, id_s.as_ptr(), id_s.len(), u8::from(checked));
      }
      sw.put(
         self.sym.switch_label_off,
         SharedString::from_interned(label),
      );
      if !description.is_empty() {
         sw.put(
            self.sym.switch_desc_off,
            SharedString::from_interned(description),
         );
      }
      let rc_ptr = rc_for_action(action);
      sw.put(self.sym.switch_on_change_off, rc_ptr);
      sw.put(self.sym.switch_on_change_off + 8, &raw const SWITCH_FN_VTBL);

      let mut out = RawDiv::zeroed();
      unsafe { (self.sym.switch_into_div)(&raw mut out, &raw mut sw) };
      out
   }
}
