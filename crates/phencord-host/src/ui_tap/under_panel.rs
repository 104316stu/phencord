//! Ends Discord's lists above the panel with the user's name.
//!
//! The server rail and the channel list run on for a few points under that
//! panel, and it hides them. Over a wallpaper the panel is see-through, so
//! they have to end at its edge instead.

use super::{
   TapSyms,
   raw,
};
use crate::theme_paint::backdrop;

/// How far client 2.0.102043 lets its lists run on under the panel.
const LIST_RUNS_ON: f32 = 12.0;
const RAIL_RUNS_ON: f32 = 16.0;

/// Cuts the part under the panel off the list `name` and tells [`backdrop`]
/// where it ends now. Until both lists are cut, the panel stays solid.
///
/// # Safety
/// `inter` must be the live `Interactivity` of a `Div` that is about to be laid
/// out, `syms` must belong to the running Discord.
pub(super) unsafe fn cut_list(name: &str, inter: *mut u8, syms: &TapSyms) {
   let Some(style) = &syms.style_offsets else {
      return;
   };
   // SAFETY: forwarded contract; the offsets come from the same sigscan.
   let cut = |by| unsafe { raw::add_bottom_padding(inter, syms.style_off, style.padding, by) };
   match name {
      "channels" => {
         // Discord itself pads the list by the height of the panel.
         if let Some(before) = cut(LIST_RUNS_ON).filter(|before| *before > 0.0) {
            backdrop::list_ends_above_panel(before + LIST_RUNS_ON);
         }
      },
      "rail-nav" => {
         // SAFETY: as above.
         let width = unsafe { raw::width(inter, syms.style_off, style.size) };
         if let Some((_, width)) = cut(RAIL_RUNS_ON).zip(width) {
            backdrop::rail_ends_above_panel(width);
         }
      },
      _ => {},
   }
}

#[cfg(test)]
mod tests {
   use std::sync::PoisonError;

   use phencord_sigscan::StyleOffsets;

   use super::{
      LIST_RUNS_ON,
      RAIL_RUNS_ON,
      cut_list,
   };
   use crate::{
      theme_paint::backdrop::{
         WINDOW_TEST_LOCK,
         panel_bounds,
         show_in,
      },
      ui_tap::TapSyms,
   };

   const STYLE_OFF: usize = 8;
   const SIZE_OFF: usize = 0;
   const PADDING_OFF: usize = 32;
   const BOTTOM_OFF: usize = PADDING_OFF + 16;

   unsafe extern "C" fn dummy_inter(_div: *mut u8) -> *mut u8 {
      std::ptr::null_mut()
   }

   fn fake_syms(with_style: bool) -> TapSyms {
      TapSyms {
         div_layout:          0,
         text_model:          None,
         div_interactivity:   dummy_inter,
         element_id_off:      0,
         style_off:           STYLE_OFF,
         automation_id_off:   None,
         display_off:         None,
         background_off:      None,
         mouse_down_vec_off:  None,
         mouse_up_vec_off:    None,
         click_vec_off:       None,
         aux_click_vec_off:   None,
         app_propagate_off:   None,
         hitbox_is_hovered:   None,
         window_id_stack_off: None,
         occlude_off:         None,
         style_offsets:       with_style.then_some(StyleOffsets {
            bytes:           128,
            font_weight:     0,
            font_size:       0,
            line_height:     0,
            text_color:      0,
            flex_grow:       0,
            flex_shrink:     0,
            opacity:         0,
            border_widths:   0,
            corner_radii:    0,
            background:      0,
            padding:         PADDING_OFF,
            gap:             0,
            size:            SIZE_OFF,
            min_size:        0,
            max_size:        0,
            margin:          0,
            inset:           0,
            border_color:    0,
            overflow:        0,
            position:        0,
            flex_wrap:       0,
            align_items:     0,
            justify_content: 0,
            mouse_cursor:    0,
            display:         None,
            flex_direction:  None,
            align_self:      None,
         }),
         hover_style_off:     None,
         style_alloc_size:    None,
      }
   }

   fn set_len(buf: &mut [u8], off: usize, tag: u32, val: f32) {
      buf[off..off + 4].copy_from_slice(&tag.to_ne_bytes());
      buf[off + 4..off + 8].copy_from_slice(&val.to_ne_bytes());
   }

   fn get_len(buf: &[u8], off: usize) -> (u32, f32) {
      let tag = u32::from_ne_bytes(buf[off..off + 4].try_into().unwrap());
      let val = f32::from_ne_bytes(buf[off + 4..off + 8].try_into().unwrap());
      (tag, val)
   }

   fn make_inter(style: &mut [u8; 128]) -> [u8; 32] {
      let mut inter = [0u8; 32];
      inter[STYLE_OFF..STYLE_OFF + 8].copy_from_slice(&(style.as_mut_ptr() as usize).to_ne_bytes());
      inter
   }

   #[test]
   fn cut_list_pads_channels_and_rail_and_reports_panel_bounds() {
      let _guard = WINDOW_TEST_LOCK
         .lock()
         .unwrap_or_else(PoisonError::into_inner);
      show_in(0x4001);
      assert_eq!(panel_bounds(), None);

      let syms = fake_syms(true);

      // 1. `"channels"` with positive existing bottom padding pads by 12 and
      //    records `before + 12`; panel stays None until rail is also cut.
      let mut ch_style = [0u8; 128];
      set_len(&mut ch_style, BOTTOM_OFF, 0, 52.0);
      let mut ch_inter = make_inter(&mut ch_style);
      // SAFETY: `ch_inter` points to live `ch_style` matching `syms`.
      unsafe { cut_list("channels", ch_inter.as_mut_ptr(), &syms) };
      assert_eq!(get_len(&ch_style, BOTTOM_OFF), (0, 52.0 + LIST_RUNS_ON));
      assert_eq!(panel_bounds(), None);

      // 2. `"rail-nav"` with `None` bottom padding and points width pads by 16
      //    and reports width -> panel bounds become available.
      let mut rail_style = [0u8; 128];
      set_len(&mut rail_style, SIZE_OFF, 0, 72.0);
      set_len(&mut rail_style, BOTTOM_OFF, u32::MAX, 0.0);
      let mut rail_inter = make_inter(&mut rail_style);
      // SAFETY: `rail_inter` points to live `rail_style` matching `syms`.
      unsafe { cut_list("rail-nav", rail_inter.as_mut_ptr(), &syms) };
      assert_eq!(get_len(&rail_style, BOTTOM_OFF), (0, RAIL_RUNS_ON));
      assert_eq!(panel_bounds(), Some((52.0 + LIST_RUNS_ON, 72.0)));

      // 3. `"channels"` with zero/None bottom padding does NOT report top.
      show_in(0x4002);
      set_len(&mut rail_style, BOTTOM_OFF, u32::MAX, 0.0);
      unsafe { cut_list("rail-nav", rail_inter.as_mut_ptr(), &syms) };
      set_len(&mut ch_style, BOTTOM_OFF, u32::MAX, 0.0);
      unsafe { cut_list("channels", ch_inter.as_mut_ptr(), &syms) };
      assert_eq!(get_len(&ch_style, BOTTOM_OFF), (0, LIST_RUNS_ON));
      assert_eq!(
         panel_bounds(),
         None,
         "channels with zero prior padding must not report panel top"
      );

      // 4. `"rail-nav"` without points width OR without cuttable padding does
      //    NOT report rail width.
      show_in(0x4003);
      set_len(&mut ch_style, BOTTOM_OFF, 0, 52.0);
      unsafe { cut_list("channels", ch_inter.as_mut_ptr(), &syms) };
      set_len(&mut rail_style, SIZE_OFF, 1, 0.5);
      set_len(&mut rail_style, BOTTOM_OFF, u32::MAX, 0.0);
      unsafe { cut_list("rail-nav", rail_inter.as_mut_ptr(), &syms) };
      assert_eq!(panel_bounds(), None);

      set_len(&mut rail_style, SIZE_OFF, 0, 72.0);
      set_len(&mut rail_style, BOTTOM_OFF, 1, 0.5);
      unsafe { cut_list("rail-nav", rail_inter.as_mut_ptr(), &syms) };
      assert_eq!(panel_bounds(), None);

      // 5. Unrelated element names and missing `style_offsets` do nothing.
      let mut other_style = [0u8; 128];
      set_len(&mut other_style, BOTTOM_OFF, 0, 10.0);
      let mut other_inter = make_inter(&mut other_style);
      unsafe { cut_list("chat-pane", other_inter.as_mut_ptr(), &syms) };
      assert_eq!(get_len(&other_style, BOTTOM_OFF), (0, 10.0));

      let no_style = fake_syms(false);
      unsafe { cut_list("channels", other_inter.as_mut_ptr(), &no_style) };
      assert_eq!(get_len(&other_style, BOTTOM_OFF), (0, 10.0));

      show_in(0);
   }
}
