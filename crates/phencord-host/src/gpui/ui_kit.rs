//! Builds the native elements `HookCaps::UI` plugins insert into Discord's
//! window (`plugins::api::Ui`), and hands clicks on them back to the plugin.
//!
//! Unlike the Settings pages, these elements are rebuilt for every frame
//! Discord lays the target out, so nothing in them may be pinned or interned
//! per call: strings and click closures are allocated by Discord's own
//! allocator and freed by Discord together with the element.

use std::{
   ffi::c_void,
   hash::{
      DefaultHasher,
      Hash as _,
      Hasher as _,
   },
   sync::OnceLock,
};

use super::{
   actions::Action,
   builder::{
      Builder,
      UI_IMG_ELEMENT_ID,
   },
   pseudo_snowman::Snowman,
   raw_div::{
      RawAnyElement,
      RawButton,
      RawDiv,
      RcFnVtbl,
      SharedString,
   },
   style::{
      ALIGN_CENTER,
      BtnSize,
      BtnVariant,
      JUSTIFY_CENTER,
      fg_icon,
      gpui_frac,
   },
   symbols::SYMBOLS,
};
use crate::{
   plugins::api::{
      Ui,
      UiAction,
      UiColor,
   },
   theme_hook::{
      Hsla,
      LivePalette,
      hsla_to_rgba_u32,
      rgba_u32_to_hsla,
   },
};

/// Prefix on `ElementId`s of decorative [`Ui::Icon`] elements so `ui_tap`
/// strips button mouse listeners and lets clicks fall through to their host
/// container.
pub(crate) const UI_ICON_ID_PREFIX: &str = "phencord-ui-icon-";
/// Of a text that brings no size.
const TEXT_PX: f32 = 14.0;
/// Prefix on `ElementId`s of theme-injected `::before` / `::after` pseudo
/// containers so `ui_tap` excludes them from `:nth-child` counts.
pub(crate) const THEME_PSEUDO_ID_PREFIX: &str = "phencord-theme-pseudo-";

/// Value of the `Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>` behind an
/// inserted button.
#[repr(C)]
#[derive(Clone, Copy)]
struct UiClick {
   plugin: u32,
   key:    u32,
   arg:    u64,
}

/// `drop_in_place` is a no-op (`UiClick` is plain data); Discord frees the
/// `RcBox` with the size and alignment given here, which is why the box comes
/// from Discord's allocator (`ui_tap::alloc`).
static UI_CLICK_VTBL: RcFnVtbl = RcFnVtbl::sized(
   ui_click_callback as *const c_void,
   std::mem::size_of::<UiClick>(),
   std::mem::align_of::<UiClick>(),
);

pub(crate) fn ui_button_element_id(plugin: usize, action: UiAction) -> String {
   if plugin == crate::wasm_v2_io::WASM_UI_PLUGIN_SLOT {
      format!("phencord-ui-wasm-{}-{:#x}", action.key, action.arg)
   } else {
      format!("phencord-ui-{plugin}-{}", action.key)
   }
}

pub(crate) fn dispatch_ui_click(plugin: u32, action: UiAction) {
   if plugin as usize == crate::wasm_v2_io::WASM_UI_PLUGIN_SLOT {
      let _ = crate::wasm_v2_io::dispatch_ui_action(action);
   } else {
      crate::plugins::call_on_ui_action(plugin as usize, action);
   }
}

unsafe extern "C" fn ui_click_callback(
   value: *const UiClick,
   event: *const c_void,
   window: *mut c_void,
   app: *mut c_void,
) {
   if value.is_null() {
      return;
   }
   // SAFETY: Discord calls the closure with the `UiClick` inside the live
   // `RcBox` built in `click_rc`, which it keeps alive for the duration of the
   // call, and `event` is null or a live GPUI `ClickEvent`.
   let (click, clicks, modifiers, button) = unsafe {
      let click = value.read();
      let (clicks, modifiers, button) = crate::ui_tap::decode_click_event(event);
      (click, clicks, modifiers, button)
   };
   let plugin_click = || {
      let _ = std::panic::catch_unwind(|| {
         dispatch_ui_click(click.plugin, UiAction {
            key: click.key,
            arg: click.arg,
            clicks,
            modifiers,
            trusted_pointer: button.is_some(),
         });
      });
   };
   // SAFETY: these are the arguments of the click that is handled right now.
   unsafe { crate::ui_tap::after_plugin_click(plugin_click, event, window, app) };
}

/// Builds `ui` for the plugin with registry index `plugin`. `None` when the
/// GPUI builders are not available or it could not be built. A part of a row or
/// a column that could not be built is missing from it.
pub(crate) fn build_ui(ui: &Ui, plugin: usize) -> Option<RawAnyElement> {
   let sym = SYMBOLS.get()?;
   let b = Builder::new(sym);
   let div = b.ui_div(ui, plugin)?;
   Some(b.div_into_any(div))
}

/// Builds a styled `::before` or `::after` pseudo container for theme element
/// rules, tagged with [`THEME_PSEUDO_ID_PREFIX`] so child-index counters ignore
/// it. `snow_key` is the instance of the snow on the other side of the same
/// element, a snowman stands on it.
pub(crate) fn build_pseudo_element(
   style: &phencord_themes::ElementStyle,
   is_before: bool,
   instance_key: Option<u64>,
   snow_key: Option<u64>,
) -> Option<RawAnyElement> {
   let sym = SYMBOLS.get()?;
   let b = Builder::new(sym);
   b.build_pseudo_div_for(style, is_before, instance_key, snow_key)
      .map(|div| b.div_into_any(div))
}

impl Builder {
   #[cfg(test)]
   pub(super) fn build_pseudo_div(
      &self,
      style: &phencord_themes::ElementStyle,
      is_before: bool,
   ) -> Option<RawDiv> {
      self.build_pseudo_div_for(style, is_before, None, None)
   }

   pub(super) fn build_pseudo_div_for(
      &self,
      style: &phencord_themes::ElementStyle,
      is_before: bool,
      instance_key: Option<u64>,
      snow_key: Option<u64>,
   ) -> Option<RawDiv> {
      let has_color = style.color.is_some();
      let tag = match (is_before, has_color) {
         (true, true) => "phencord-theme-pseudo-before-colored",
         (true, false) => "phencord-theme-pseudo-before",
         (false, true) => "phencord-theme-pseudo-after-colored",
         (false, false) => "phencord-theme-pseudo-after",
      };

      if let Some(image_path) = style.pick_image_path(instance_key) {
         if style.display_none {
            return None;
         }
         if style.effect == Some(phencord_themes::PseudoEffect::Snow) {
            let key = instance_key.unwrap_or(0);
            return self.build_snow_pseudo_div(style, tag, image_path, key);
         }
         if style.effect == Some(phencord_themes::PseudoEffect::Snowman) {
            match self.build_snowman_div(style, tag, instance_key, snow_key) {
               Snowman::Moves(div) => return Some(*div),
               Snowman::IsNotThereYet => return None,
               Snowman::IsAPicture => {},
            }
         }
         // Build `RawImg` before allocating `RawDiv` so missing symbols or a
         // rejected handle never leak a `RawDiv`.
         let (child_img, mut raw_img) = self.prepare_pseudo_file_img(image_path, style)?;
         let mut div = self.raw_div();
         div = self.with_id(div, tag);
         div = self.style_div(div, |s| {
            s.set_font_family_off(self.sym.style_font_family_off);
            s.apply_element_style(style);
            let has_h_span = style.width.is_some()
               || style.min_width.is_some()
               || style.flex_grow.is_some()
               || (style.inset.left.is_some() && style.inset.right.is_some());
            if !has_h_span {
               s.width(gpui_frac(1.0));
            }
            let has_v_span = style.height.is_some()
               || style.min_height.is_some()
               || style.flex_grow.is_some()
               || (style.inset.top.is_some() && style.inset.bottom.is_some());
            if !has_v_span {
               s.height(gpui_frac(1.0));
            }
         });
         let mut out = RawDiv::zeroed();
         // SAFETY: `div` and `raw_img` were initialized by Discord's builders
         // and `child_img` moves both into `out`.
         unsafe { child_img(&raw mut out, &raw mut div, &raw mut raw_img) };
         return Some(out);
      }

      let text = style.content.as_deref()?;
      let mut div = self.raw_div();
      div = self.with_id(div, tag);
      div = self.style_div(div, |s| {
         s.set_font_family_off(self.sym.style_font_family_off);
         s.apply_element_style(style);
      });
      if !text.is_empty() {
         div = self.push_owned_str(div, text)?;
      }
      Some(div)
   }
}

static DEFAULT_STYLE_TEMPLATE: OnceLock<Option<Vec<u8>>> = OnceLock::new();

/// Captures a POD byte snapshot of Discord's own `StyleRefinement::default()`
/// at most once per process by constructing a temporary `Div` and copying
/// `size` bytes from its `base_style`.
///
/// The temporary `Div` is intentionally NOT freed manually via `dealloc_raw`:
/// `RawDiv` holds `Interactivity` inline on the stack (not in `ELEMENT_ARENA`)
/// and `div_new` allocates `Box<StyleRefinement>` on Discord's heap; omitting
/// `dealloc_raw` avoids double-freeing if Discord's allocator or arena reclaims
/// it, and `DEFAULT_STYLE_TEMPLATE: OnceLock` bounds the un-dropped snapshot to
/// a single ~640 B capture per process.
pub(crate) fn capture_default_style_template(size: usize) -> Option<Vec<u8>> {
   if size == 0 || size > 0x2000 {
      return None;
   }
   let sym = SYMBOLS.get()?;
   let style_mut_fn = sym.div_style_mut?;
   let tpl = DEFAULT_STYLE_TEMPLATE
      .get_or_init(|| {
         let mut div = RawDiv::zeroed();
         // SAFETY: Guarded by `DEFAULT_STYLE_TEMPLATE.get_or_init`, so
         // `div_new` runs at most once per process even under concurrent calls.
         // `RawDiv` holds `Interactivity` inline on the stack, `div_new`
         // initializes it (allocating `Box<StyleRefinement>` on Discord's heap
         // via `StyleRefinement::default`) via sret, and `div_style_mut`
         // returns `&mut StyleRefinement`. Do NOT manually call `dealloc_raw`
         // on `ptr`, to avoid double-freeing if Discord's allocator / arena
         // reclaims it; the `OnceLock` bounds any un-dropped capture to a
         // single ~640 B allocation per process.
         let ptr = unsafe {
            (sym.div_new)(&raw mut div, sym.caller_loc);
            style_mut_fn(&raw mut div)
         };
         if ptr.is_null() {
            return None;
         }
         // SAFETY: `ptr` points to a freshly constructed `StyleRefinement` of
         // length `size` bytes verified by `Interactivity::default`'s
         // `__rust_alloc` call, and remains valid for the entire frame (or
         // process if allocated outside an arena).
         let template = unsafe { std::slice::from_raw_parts(ptr, size).to_vec() };
         Some(template)
      })
      .as_ref()?;
   (tpl.len() == size).then(|| tpl.clone())
}

/// Appends `elem` to the children of a live `Div` (`children` points at
/// `Div::children`).
///
/// # Safety
/// `children` must be the `SmallVec<[AnyElement; 2]>` of a `Div` that is not
/// being laid out yet, and `elem` must come from [`build_ui`] in the same
/// frame.
pub(crate) unsafe fn push_child(children: *mut c_void, mut elem: RawAnyElement) -> bool {
   let Some(push) = SYMBOLS.get().and_then(|s| s.div_push_any) else {
      return false;
   };
   // SAFETY: the caller upholds the contract above; `div_push_any` grows the
   // vector with Discord's allocator and takes ownership of `elem`.
   unsafe { push(children, &raw mut elem) };
   true
}

/// Looks a Mana icon up by name (`Language`, `Copy`, ...).
pub(crate) fn icon_id(name: &str) -> Option<u16> {
   let names = &SYMBOLS.get()?.icons.as_ref()?.names;
   u16::try_from(names.iter().position(|n| n == name)?).ok()
}

/// The name of a Mana icon as Discord has it, or `None` when it has none of
/// this name.
pub(crate) fn icon_name(name: &str) -> Option<&'static str> {
   let names = &SYMBOLS.get()?.icons.as_ref()?.names;
   names.iter().map(String::as_str).find(|n| *n == name)
}

/// The same for a text that counts, and one of a few, as ids are kept for good.
fn tooltip_id(text: &str) -> String {
   let mut hash = DefaultHasher::new();
   for c in text.chars().filter(|c| !c.is_ascii_digit()) {
      c.hash(&mut hash);
   }
   format!("{UI_ICON_ID_PREFIX}tip-{:03x}", hash.finish() & 0xFFF)
}

/// How high Discord's own second lines are, such as the status under a name:
/// 14 px for a text of 12 px. Otherwise a text is as high as those around it.
fn second_line(px: f32) -> f32 {
   (px * 7.0 / 6.0).round()
}

/// Of a button of Discord.
#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum TooltipSide {
   Top    = 0,
   Bottom = 1,
}

impl Builder {
   pub(super) fn ui_div(&self, ui: &Ui, plugin: usize) -> Option<RawDiv> {
      Some(match ui {
         Ui::Text {
            text,
            color,
            size,
            weight,
         } => {
            let color = color.map(|c| self.ui_color(c));
            let d = self.style_div(self.raw_div(), |s| {
               if let Some(hsla) = color {
                  s.text_color(hsla);
               }
               if let Some(px) = *size {
                  s.font_size(px);
               }
               if let Some(w) = *weight {
                  s.font_weight(w);
               }
            });
            self.push_owned_str(d, text)?
         },
         Ui::Icon { icon, size, color } => {
            let icon_num = icon_id(icon)?;
            let id = format!("{UI_ICON_ID_PREFIX}{plugin}-{icon}");
            let px = if size.is_finite() {
               size.clamp(4.0, 256.0)
            } else {
               20.0
            };
            // Non-interactive `icon_glyph` leaves `on_click` unset so clicks
            // fall through.
            let mut btn = self.icon_glyph(&id, Some(icon_num), "");
            if let Some(off) = self.sym.button_min_width_off {
               btn.put(off, 1u32);
               btn.put(off + 4, px);
            }
            if let Some(off) = self.sym.button_height_off {
               btn.put(off, 1u32);
               btn.put(off + 4, px);
            }
            btn = self.with_custom_icon_size(btn, px);
            if let Some(packed) = color.and_then(|c| hsla_to_rgba_u32(self.ui_color(c))) {
               if let Some(off) = self.sym.button_fg_off {
                  btn.put(off, 1u32);
                  btn.put(off + 4, packed);
               }
               if let Some(off) = self.sym.button_hover_fg_off {
                  btn.put(off, 1u32);
                  btn.put(off + 4, packed);
               }
            }
            let wrap = self.style_div(self.flex(self.raw_div()), |s| {
               s.size(gpui_frac(1.0), gpui_frac(1.0));
               s.align_items(ALIGN_CENTER);
               s.justify_content(JUSTIFY_CENTER);
            });
            self.push_button(wrap, btn)
         },
         Ui::Tooltip { ui, text } => {
            let [width, height] = match &**ui {
               Ui::Text { text, size, .. } => {
                  let px = size.unwrap_or(TEXT_PX);
                  [Self::text_width(text, px), second_line(px)]
               },
               Ui::Icon { size, .. } => [*size; 2],
               _ => return self.ui_div(ui, plugin),
            };
            let d = self.ui_div(ui, plugin)?;
            self.with_tooltip(d, &tooltip_id(text), text, width, height)
         },
         Ui::Picture { url, size, round } => {
            let px = if size.is_finite() {
               size.clamp(4.0, 256.0)
            } else {
               20.0
            };
            let radius = if *round { px / 2.0 } else { 0.0 };
            self.new_img_div(UI_IMG_ELEMENT_ID, url, px, radius)?
         },
         Ui::IconButton {
            icon,
            fallback,
            tooltip,
            size,
            color,
            action,
         } => {
            let id = ui_button_element_id(plugin, *action);
            let icon = icon_id(icon);
            let rgba = |color| hsla_to_rgba_u32(self.ui_color(color));
            let fg = color
               .and_then(|c| {
                  // A colour that tells a state stays under the mouse.
                  let hover = match c {
                     UiColor::Rgb(_) | UiColor::Clear => c,
                     _ => UiColor::Strong,
                  };
                  Some((rgba(c)?, rgba(hover)?))
               })
               .unwrap_or_else(fg_icon);
            // The box Discord's own icon buttons have under the mouse.
            let bg = hsla_to_rgba_u32(self.pal.item_bg_active).map(|lit| [0, lit, lit]);
            let mut btn =
               self.icon_button_styled(&id, icon, fallback, "", *size, bg, Some(fg), Action::Noop);
            // The label of an icon-only button is its tooltip; without an icon
            // it is the fallback text shown in place of the icon.
            if icon.is_some() && self.sym.button_icon_only_off.is_some() {
               self.set_owned_label(&mut btn, tooltip);
               if !tooltip.is_empty() {
                  self.set_tooltip_side(&mut btn, TooltipSide::Top);
               }
            }
            self.set_click(&mut btn, plugin, *action)?;
            self.push_button(self.raw_div(), btn)
         },
         Ui::Button { label, action } => {
            let id = ui_button_element_id(plugin, *action);
            let mut btn = self.button(&id, "", BtnVariant::Secondary, BtnSize::Sm, Action::Noop);
            self.set_owned_label(&mut btn, label);
            self.set_click(&mut btn, plugin, *action)?;
            self.push_button(self.raw_div(), btn)
         },
         Ui::Row {
            gap,
            padding,
            children,
         }
         | Ui::Column {
            gap,
            padding,
            children,
         } => {
            let column = matches!(ui, Ui::Column { .. });
            let base = self.flex(self.raw_div());
            let base = if column { self.flex_col(base) } else { base };
            let mut d = self.style_div(base, |s| {
               s.gap(*gap, *gap);
               if *padding > 0.0 {
                  s.padding(*padding, *padding, *padding, *padding);
               }
               if !column {
                  s.align_items(ALIGN_CENTER);
               }
            });
            for child in children {
               // A part that cannot be built is left out, a picture for
               // example. Giving up here would leak the parts before it, in
               // every frame.
               let Some(mut child_div) = self.ui_div(child, plugin) else {
                  continue;
               };
               let line = match child {
                  Ui::Tooltip { ui, .. } => ui,
                  _ => child,
               };
               if let Ui::Text { size: Some(px), .. } = line {
                  if column && *gap <= 0.0 {
                     child_div = self.style_div(child_div, |s| s.line_height(second_line(*px)));
                  }
               }
               d = self.push_div(d, child_div);
            }
            d
         },
      })
   }

   fn ui_color(&self, color: UiColor) -> Hsla {
      color_from(&self.pal, color)
   }

   /// Like `push_str`, but the string belongs to Discord instead of Phencord's
   /// intern table.
   pub(super) fn push_owned_str(&self, mut parent: RawDiv, text: &str) -> Option<RawDiv> {
      let child_str = self.sym.div_child_str?;
      let ss = crate::ui_tap::owned_shared_string(text)?;
      let mut out = RawDiv::zeroed();
      // SAFETY: `div_child_str` takes ownership of `ss`, a string Discord's
      // allocator owns.
      unsafe { child_str(&raw mut out, &raw mut parent, &raw const ss) };
      Some(out)
   }

   /// Replaces the interned label `button_new` got with a string Discord owns.
   /// Without a known label field the (empty) interned one stays.
   pub(super) fn set_owned_label(&self, btn: &mut RawButton, label: &str) {
      let Some(off) = self.sym.button_label_off else {
         return;
      };
      self.set_owned_text(btn, off, label);
   }

   /// Puts `label` at `off`, one of the texts of a button that are still empty.
   pub(super) fn set_owned_text(&self, btn: &mut RawButton, off: usize, label: &str) {
      if let Some(ss) = crate::ui_tap::owned_shared_string(label) {
         // The replaced label is an inline or static string, nothing to free.
         btn.put::<SharedString>(off, ss);
      }
   }

   /// Lets Discord show the label of an icon-only button as its tooltip.
   pub(super) fn set_tooltip_side(&self, btn: &mut RawButton, side: TooltipSide) {
      if let Some(off) = self.sym.button_tooltip_off {
         btn.put(off, side as u8);
      }
   }

   /// Points the button's `on_click` at a fresh `Rc` that reports `action` to
   /// `plugin`.
   fn set_click(&self, btn: &mut RawButton, plugin: usize, action: UiAction) -> Option<()> {
      let click = UiClick {
         plugin: u32::try_from(plugin).ok()?,
         key:    action.key,
         arg:    action.arg,
      };
      let rc = crate::ui_tap::rc_box(click)?;
      btn.put(self.sym.button_on_click_off, rc);
      btn.put(self.sym.button_on_click_off + 8, &raw const UI_CLICK_VTBL);
      Some(())
   }
}

/// A plugin colour in Discord's live theme.
pub(crate) fn ui_color(color: UiColor) -> Hsla {
   color_from(&crate::theme_hook::live_palette(), color)
}

/// How strongly Discord draws the icons of the chat bar.
const ICON_ALPHA: f32 = 0.84;

fn color_from(pal: &LivePalette, color: UiColor) -> Hsla {
   match color {
      UiColor::Normal => pal.text_primary,
      UiColor::Strong => pal.text_strong,
      UiColor::Muted => pal.text_muted,
      UiColor::Link => pal.text_link,
      UiColor::Error => pal.text_error,
      UiColor::Icon => {
         let [h, s, l, a] = pal.text_primary;
         [h, s, l, a * ICON_ALPHA]
      },
      UiColor::Clear => [0.0; 4],
      UiColor::Rgb(rgb) => rgba_u32_to_hsla((rgb << 8) | 0xFF),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_text_that_counts_keeps_its_bubble() {
      let id = tooltip_id("alice has 2h 3m remaining in timeout.");
      assert_eq!(id, tooltip_id("alice has 1h 59m remaining in timeout."));
      assert_ne!(id, tooltip_id("5 servers"));
      // Clicks go through elements with such an id.
      assert!(id.starts_with(UI_ICON_ID_PREFIX));
   }
}
