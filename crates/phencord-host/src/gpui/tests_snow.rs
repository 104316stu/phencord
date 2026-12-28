//! Unit tests for GPUI lying-snow rendering (full-width single image, clipped
//! `overflow: hidden` stretches, vertical compression toward the edge, falling
//! white grain circles, `-phencord-pick`, and non-blocking interactivity).

use std::{
   cell::{
      Cell,
      RefCell,
   },
   ffi::c_void,
   sync::Arc,
};

use phencord_backdrop::snow_stages::{
   self,
   Snow,
   texels_for,
};
use phencord_sigscan::{
   ImgObjectFitSigs,
   StyleOffsets,
};
use phencord_themes::{
   EdgeLengths,
   ElementStyle,
   LengthVal,
};

use super::{
   builder::Builder,
   file_img::{
      FILE_IMG_TEST_LOCK,
      reset_unknown_shape_for_tests,
   },
   pseudo_snow::{
      ROUND,
      texels_on,
   },
   pseudo_snowman::size_of,
   raw_div::{
      RawAnyElement,
      RawButton,
      RawDiv,
      RawImg,
      RawSwitch,
      SharedString,
   },
   style::{
      CURSOR_POINTER,
      OVERFLOW_HIDDEN,
      POSITION_ABSOLUTE,
      encode_length,
      gpui_frac,
      gpui_px,
   },
   symbols::GpuiSymbols,
};
use crate::{
   lying_snow::{
      ManPlan,
      SnowRenderPlan,
      SnowStretches,
      pictures::{
         Sheet,
         Stages,
      },
      snowman::Shape,
      style_geometry,
   },
   theme_paint::Screen,
};

/// Every frame goes on so far into the next one.
const OVERLAP: f32 = 1.0 / 32.0;

const STYLE: StyleOffsets = StyleOffsets {
   bytes:           0x200,
   font_weight:     0x00,
   font_size:       0x08,
   line_height:     0x10,
   text_color:      0x18,
   flex_grow:       0x30,
   flex_shrink:     0x38,
   opacity:         0x40,
   border_widths:   0x48,
   corner_radii:    0x68,
   background:      0x88,
   inset:           0xD0,
   size:            0xF0,
   padding:         0x100,
   margin:          0x120,
   gap:             0x140,
   min_size:        0x150,
   max_size:        0x160,
   border_color:    0x170,
   overflow:        0x188,
   position:        0x18C,
   flex_wrap:       0x18D,
   align_items:     0x18E,
   justify_content: 0x18F,
   mouse_cursor:    0x190,
   display:         Some(0x191),
   flex_direction:  None,
   align_self:      None,
};

const FIT_OFF: usize = 0x86;

#[derive(Default)]
struct MockCapture {
   div_styles:  Vec<[u8; 0x200]>,
   img_styles:  Vec<[u8; 0x200]>,
   img_paths:   Vec<String>,
   cur_div_idx: usize,
   handle:      ([u64; 17], Vec<u64>),
}

thread_local! {
   static CAP: RefCell<MockCapture> = RefCell::new(MockCapture::default());
   static FAKE_INTER: RefCell<[u8; 0x240]> = const { RefCell::new([0u8; 0x240]) };
   static INTER_CALLS: Cell<usize> = const { Cell::new(0) };
}

unsafe extern "C" fn m_div_new(out: *mut RawDiv, _: *const c_void) -> *mut RawDiv {
   let idx = CAP.with_borrow_mut(|c| {
      let i = c.div_styles.len();
      c.div_styles.push([0u8; 0x200]);
      c.cur_div_idx = i;
      i
   });
   unsafe {
      out.write(RawDiv::zeroed());
      (*out).as_mut_ptr().cast::<usize>().write_unaligned(idx);
   }
   out
}

unsafe extern "C" fn m_div_mut(out: *mut RawDiv, src: *mut RawDiv) -> *mut RawDiv {
   unsafe { out.write(src.read()) };
   out
}

unsafe extern "C" fn m_div_id(
   out: *mut RawDiv,
   src: *mut RawDiv,
   _: *const u8,
   _: usize,
) -> *mut RawDiv {
   unsafe { out.write(src.read()) };
   out
}

unsafe extern "C" fn m_div_style(d: *mut RawDiv) -> *mut u8 {
   let idx = unsafe { (*d).as_ptr().cast::<usize>().read_unaligned() };
   CAP.with_borrow_mut(|c| c.div_styles[idx].as_mut_ptr())
}

unsafe extern "C" fn m_div_inter(_: *mut RawDiv) -> *mut u8 {
   INTER_CALLS.set(INTER_CALLS.get() + 1);
   FAKE_INTER.with_borrow_mut(|buf| buf.as_mut_ptr())
}

unsafe extern "C" fn m_div_child(
   out: *mut RawDiv,
   parent: *mut RawDiv,
   _: *mut RawDiv,
) -> *mut RawDiv {
   unsafe { out.write(parent.read()) };
   out
}

unsafe extern "C" fn m_from_url(p: *const u8, n: usize) -> *mut c_void {
   let bytes = unsafe { std::slice::from_raw_parts(p, n) };
   let text = unsafe { std::str::from_utf8_unchecked(bytes) };
   CAP.with_borrow_mut(|c| {
      c.img_paths.push(text.to_owned());
      let mut string = vec![0u64; 2 + n.div_ceil(8)];
      string[0] = 1;
      string[1] = 1;
      for (word, chunk) in string[2..].iter_mut().zip(bytes.chunks(8)) {
         let mut whole = [0u8; 8];
         whole[..chunk.len()].copy_from_slice(chunk);
         *word = u64::from_le_bytes(whole);
      }
      let mut words = [0u64; 17];
      words[..6].copy_from_slice(&[1, 1, 5, 0x19, string.as_ptr() as u64, n as u64]);
      unsafe { *words.as_mut_ptr().cast::<u8>().add(FIT_OFF) = 0x5A };
      c.handle = (words, string);
      c.handle.0.as_mut_ptr().cast()
   })
}

unsafe extern "C" fn m_into_elem(
   out: *mut RawImg,
   _: *mut c_void,
   _: *const u8,
   _: usize,
) -> *mut RawImg {
   unsafe { out.write(RawImg::zeroed()) };
   out
}

unsafe extern "C" fn m_child_img(
   out: *mut RawDiv,
   parent: *mut RawDiv,
   img: *mut RawImg,
) -> *mut RawDiv {
   let mut copy = [0u8; 0x200];
   unsafe {
      std::ptr::copy_nonoverlapping((*img).as_ptr(), copy.as_mut_ptr(), 0x200);
      out.write(parent.read());
   }
   CAP.with_borrow_mut(|c| c.img_styles.push(copy));
   out
}

unsafe extern "C" fn m_div_any(out: *mut RawAnyElement, _: *mut RawDiv) -> *mut RawAnyElement {
   out
}
unsafe extern "C" fn m_text(
   out: *mut RawDiv,
   _: *const SharedString,
   _: *const SharedString,
) -> *mut RawDiv {
   out
}
unsafe extern "C" fn m_switch_new(
   out: *mut RawSwitch,
   _: *const u8,
   _: usize,
   _: u8,
) -> *mut RawSwitch {
   out
}
unsafe extern "C" fn m_switch_div(out: *mut RawDiv, _: *mut RawSwitch) -> *mut RawDiv {
   out
}
unsafe extern "C" fn m_btn_new(
   out: *mut RawButton,
   _: *const u8,
   _: usize,
   _: *const SharedString,
) -> *mut RawButton {
   out
}
unsafe extern "C" fn m_action_row(
   out: *mut RawDiv,
   _: *const SharedString,
   _: *const SharedString,
   _: *mut RawButton,
) -> *mut RawDiv {
   out
}

static SYMS: GpuiSymbols = GpuiSymbols {
   caller_loc:                std::ptr::null(),
   div_new:                   m_div_new,
   div_flex:                  m_div_mut,
   div_flex_col:              m_div_mut,
   div_style_mut:             Some(m_div_style),
   div_id:                    Some(m_div_id),
   div_interactivity:         Some(m_div_inter),
   div_child_div:             m_div_child,
   div_child_button:          None,
   div_child_str:             None,
   img_from_url:              Some(m_from_url),
   img_into_element:          Some(m_into_elem),
   div_child_img:             Some(m_child_img),
   img_file_kind:             Some(1),
   img_object_fit:            Some(ImgObjectFitSigs {
      handle_off: FIT_OFF,
      fill:       3,
      contain:    0,
      cover:      1,
   }),
   select_new:                None,
   select_options:            None,
   select_options_takes_vec:  false,
   select_options_vec_off:    None,
   discord_alloc:             None,
   div_child_select:          None,
   select_selected_off:       None,
   select_placeholder_off:    None,
   select_on_change_off:      None,
   div_into_any:              m_div_any,
   stateful_into_any:         None,
   div_push_any:              None,
   interactivity_occlude_off: Some(0x10),
   mouse_down_vec_off:        Some(0x20),
   mouse_up_vec_off:          None,
   raw_vec_grow:              None,
   hitbox_is_hovered:         None,
   text_block:                m_text,
   switch_new:                m_switch_new,
   switch_into_div:           m_switch_div,
   switch_label_off:          0,
   switch_desc_off:           0,
   switch_on_change_off:      0,
   button_new:                m_btn_new,
   button_on_click_off:       0,
   button_variant_off:        None,
   button_scale_off:          None,
   button_icon_off:           None,
   button_icon_only_off:      None,
   button_icon_size_off:      None,
   button_tooltip_off:        None,
   button_tip_text_off:       None,
   button_label_off:          None,
   button_min_width_off:      None,
   button_bg_off:             None,
   button_border_off:         None,
   button_fg_off:             None,
   button_hover_fg_off:       None,
   button_height_off:         None,
   button_pad_x_off:          None,
   icons:                     None,
   action_row:                m_action_row,
   style:                     Some(STYLE),
   style_font_family_off:     None,
};

fn read_u64(buf: &[u8], off: usize) -> u64 {
   u64::from_ne_bytes(buf[off..off + 8].try_into().unwrap())
}

const SNOW_CARD_ABS: &str = "/Users/test/Phencord/backgrounds/new-year/snow-card.webp";
const SHEET_ABS: &str = "/Users/test/Phencord/cache/snow/0123456789abcdef.png";
const PICK_A_ABS: &str = "/Users/test/Phencord/backgrounds/new-year/snow-icon-a.webp";
const PICK_B_ABS: &str = "/Users/test/Phencord/backgrounds/new-year/snow-icon-b.webp";
const PICK_C_ABS: &str = "/Users/test/Phencord/backgrounds/new-year/snow-icon-c.webp";

fn snow_style() -> ElementStyle {
   ElementStyle {
      content_image: Some("backgrounds/new-year/snow-card.webp".to_owned()),
      content_image_path: Some(SNOW_CARD_ABS.to_owned()),
      inset: EdgeLengths {
         top:    Some(LengthVal::Rem(-16.0 / 16.0)),
         right:  Some(LengthVal::Rem(-4.0 / 16.0)),
         bottom: None,
         left:   Some(LengthVal::Rem(-4.0 / 16.0)),
      },
      height: Some(LengthVal::Rem(30.0 / 16.0)),
      ..ElementStyle::default()
   }
}

#[test]
fn snow_full_width_renders_one_img_compressed_toward_edge_without_clip_wrapper() {
   let _lock = FILE_IMG_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   reset_unknown_shape_for_tests();
   CAP.with_borrow_mut(|c| *c = MockCapture::default());
   FAKE_INTER.with_borrow_mut(|b| b.fill(0));
   INTER_CALLS.set(0);

   let st = snow_style();
   let geom = style_geometry(&st);
   let plan = SnowRenderPlan {
      stretches: SnowStretches::FullWidth { depth: 0.25 },
      grains:    Vec::new(),
      edge_px:   16.0,
   };
   let out = Builder::new(&SYMS).build_snow_pseudo_div_with_plan(
      &st,
      "phencord-theme-pseudo-after",
      SNOW_CARD_ABS,
      123,
      geom,
      &plan,
      &Stages::Never,
      None,
      true,
   );
   assert!(out.is_some());
   CAP.with_borrow(|c| {
      assert_eq!(c.div_styles.len(), 1, "single outer div, no clip wrapper");
      assert_eq!(c.img_styles.len(), 1);
      let img = &c.img_styles[0];
      assert_eq!(img[STYLE.position], POSITION_ABSOLUTE);
      assert_eq!(read_u64(img, STYLE.size), gpui_frac(1.0));
      assert_eq!(
         read_u64(img, STYLE.size + 8),
         encode_length(LengthVal::Rem(7.5 / 16.0))
      );
      assert_eq!(
         read_u64(img, STYLE.inset),
         encode_length(LengthVal::Rem(12.0 / 16.0))
      );
      assert_eq!(read_u64(img, STYLE.inset + 24), gpui_px(0.0));
   });
   // Never sets occlude or mouse_down!
   FAKE_INTER.with_borrow(|inter| {
      assert_eq!(inter[0x10], 0, "snow must never set occlude");
      assert_eq!(inter[0x20..0x38], [0u8; 24], "no mouse_down listeners");
   });
   reset_unknown_shape_for_tests();
}

#[test]
fn snow_clipped_stretches_and_grains_place_frames_shifted_images_and_white_dots() {
   use crate::lying_snow::test_helpers::{
      make_stretch,
      sample_grains,
   };

   let _lock = FILE_IMG_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   reset_unknown_shape_for_tests();
   CAP.with_borrow_mut(|c| *c = MockCapture::default());
   FAKE_INTER.with_borrow_mut(|b| b.fill(0));

   let st = snow_style();
   let geom = style_geometry(&st);
   let grains = sample_grains();
   assert!(!grains.is_empty());
   let g0 = grains[0];
   let plan = SnowRenderPlan {
      stretches: SnowStretches::Clipped {
         total_width: 300.0,
         stretches:   vec![
            make_stretch(0.0, 90.0, 1.0),
            make_stretch(140.0, 300.0, 0.5),
         ],
      },
      grains:    vec![g0],
      edge_px:   16.0,
   };
   let out = Builder::new(&SYMS).build_snow_pseudo_div_with_plan(
      &st,
      "phencord-theme-pseudo-after",
      SNOW_CARD_ABS,
      456,
      geom,
      &plan,
      &Stages::Never,
      None,
      false,
   );
   assert!(out.is_some());
   CAP.with_borrow(|c| {
      // 1 outer div + 2 stretch frames + 1 grain dot = 4 divs, 2 imgs.
      assert_eq!(c.div_styles.len(), 4);
      assert_eq!(c.img_styles.len(), 2);

      // Frame 1: left=0, width=90, height=100%, overflow=hidden.
      let f1 = &c.div_styles[1];
      assert_eq!(f1[STYLE.position], POSITION_ABSOLUTE);
      assert_eq!(read_u64(f1, STYLE.inset + 24), gpui_px(0.0));
      assert_eq!(read_u64(f1, STYLE.size), gpui_px(90.0 + OVERLAP));
      assert_eq!(read_u64(f1, STYLE.size + 8), gpui_frac(1.0));
      assert_eq!(f1[STYLE.overflow], OVERFLOW_HIDDEN);
      assert_eq!(f1[STYLE.overflow + 1], OVERFLOW_HIDDEN);

      // Frame 2: left=140, width=160, overflow=hidden; inner img shifted left
      // by -140 with full width=300 and half depth (`top=8`, `height=15`).
      let f2 = &c.div_styles[2];
      assert_eq!(read_u64(f2, STYLE.inset + 24), gpui_px(140.0));
      assert_eq!(read_u64(f2, STYLE.size), gpui_px(160.0 + OVERLAP));
      assert_eq!(f2[STYLE.overflow], OVERFLOW_HIDDEN);
      let img2 = &c.img_styles[1];
      assert_eq!(read_u64(img2, STYLE.inset + 24), gpui_px(-140.0));
      assert_eq!(read_u64(img2, STYLE.size), gpui_px(300.0));
      assert_eq!(
         read_u64(img2, STYLE.inset),
         encode_length(LengthVal::Rem(8.0 / 16.0))
      );
      assert_eq!(
         read_u64(img2, STYLE.size + 8),
         encode_length(LengthVal::Rem(15.0 / 16.0))
      );

      // Grain dot: placed at (x - r, edge + y - r), size 2r x 2r, as round as
      // Discord makes it, white HSLA with `g0.alpha`.
      let r = g0.radius.clamp(0.4, 8.0);
      let dot = &c.div_styles[3];
      assert_eq!(dot[STYLE.position], POSITION_ABSOLUTE);
      assert_eq!(read_u64(dot, STYLE.inset + 24), gpui_px(g0.x - r));
      assert_eq!(read_u64(dot, STYLE.inset), gpui_px(16.0 + g0.y - r));
      assert_eq!(read_u64(dot, STYLE.size), gpui_px(r * 2.0));
      assert_eq!(read_u64(dot, STYLE.size + 8), gpui_px(r * 2.0));
      assert_eq!(read_u64(dot, STYLE.corner_radii), gpui_px(ROUND));
      let hsla = unsafe {
         dot.as_ptr()
            .add(STYLE.background + 8)
            .cast::<[f32; 4]>()
            .read_unaligned()
      };
      assert_eq!(hsla[2], 1.0);
      assert!((hsla[3] - g0.alpha.clamp(0.0, 1.0)).abs() < 1.0e-4);
   });
   reset_unknown_shape_for_tests();
}

/// The stages of a white block that lies on the edge of [`snow_style`], 12
/// points high, and hangs 10 points down.
fn a_sheet(is_straight: bool, texels: f32) -> snow_stages::Sheet {
   let wide = if is_straight { 400 } else { 92 };
   let line = |alpha: u8, count: usize| [255, 255, 255, alpha].repeat(wide * count);
   let picture = [line(0, 8), line(255, 44), line(0, 8)].concat();
   let snow = Snow::of(&picture, [wide as u32, 60], [30.0, 16.0], texels);
   snow.unwrap().sheet().unwrap()
}

fn stages_of(pictures: &snow_stages::Sheet) -> Stages {
   Stages::Here(Arc::new(Sheet {
      path:     SHEET_ABS.to_owned(),
      pictures: pictures.clone(),
   }))
}

fn rem(points: f32) -> u64 {
   encode_length(LengthVal::Rem(points / 16.0))
}

/// What Discord's builders were told for this snow, frames and pictures.
fn drawn(stretches: SnowStretches, stages: &Stages) -> MockCapture {
   drawn_on(None, stretches, stages)
}

fn drawn_on(screen: Option<Screen>, stretches: SnowStretches, stages: &Stages) -> MockCapture {
   CAP.with_borrow_mut(|c| *c = MockCapture::default());
   let st = snow_style();
   let plan = SnowRenderPlan {
      stretches,
      grains: Vec::new(),
      edge_px: 16.0,
   };
   let out = Builder::new(&SYMS).build_snow_pseudo_div_with_plan(
      &st,
      "phencord-theme-pseudo-after",
      SNOW_CARD_ABS,
      7,
      style_geometry(&st),
      &plan,
      stages,
      screen,
      false,
   );
   assert!(out.is_some());
   CAP.with_borrow_mut(std::mem::take)
}

/// How often every pixel from the first to the last one is seen in one of the
/// `frames`, that begin at a point and are so long. They lie in something that
/// begins `inside` of a pixel. This is how Discord rounds: a place where it is
/// in its parent, and a length by where both of its ends are in the window.
fn seen(frames: &[[f32; 2]], scale: f32, inside: f32) -> Vec<usize> {
   let covered: Vec<_> = frames
      .iter()
      .map(|[from, long]| {
         let (from, long) = (from * scale, long * scale);
         let there = 100.0 + inside + from;
         let first = from.round() as i32;
         first..first + ((there + long).round() - there.round()) as i32
      })
      .collect();
   let first = covered.iter().map(|part| part.start).min().unwrap();
   let last = covered.iter().map(|part| part.end).max().unwrap();
   (first..last)
      .map(|pixel| covered.iter().filter(|part| part.contains(&pixel)).count())
      .collect()
}

#[test]
fn pieces_of_snow_leave_no_line_wherever_the_edge_begins() {
   use crate::lying_snow::test_helpers::make_stretch;

   let _lock = FILE_IMG_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   reset_unknown_shape_for_tests();
   // A slope: every half of a point has another depth, and then longer pieces.
   let ends = (0..24)
      .map(|i| i as f32 * 0.5)
      .chain([13.5, 17.0, 17.5, 30.0]);
   let ends: Vec<_> = ends.collect();
   let slope = || {
      SnowStretches::Clipped {
         total_width: 30.0,
         stretches:   ends
            .windows(2)
            .map(|at| make_stretch(at[0], at[1], 0.2 + at[0] / 50.0))
            .collect(),
      }
   };
   let points = |length: u64| {
      assert_eq!(length as u32, 0, "not in points");
      f32::from_bits((length >> 32) as u32)
   };
   for (scale, zoom) in SCREENS {
      let screen = Screen {
         scale,
         rem: 16.0 * zoom,
      };
      let pictures = a_sheet(true, texels_for(scale * zoom));
      let high = (scale * zoom / pictures.texels).round();
      let c = drawn_on(Some(screen), slope(), &stages_of(&pictures));
      let frames: Vec<_> = c.div_styles[1..]
         .iter()
         .map(|frame| {
            let long = [STYLE.inset + 24, STYLE.size, STYLE.inset, STYLE.size + 8];
            long.map(|at| points(read_u64(frame, at)))
         })
         .collect();
      // For every piece there is a frame above the edge and one below it.
      let across: Vec<_> = frames.iter().step_by(2).map(|f| [f[0], f[1]]).collect();
      let down: Vec<_> = frames[..2].iter().map(|f| [f[2], f[3]]).collect();
      let rows: usize = pictures.shown(0.2, true).map(|frame| frame.rows).sum();
      let rows = rows as f32 * high;
      for inside in [0.0, 0.25, 0.4, 0.5, 0.75] {
         for (way, frames, long) in [("across", &across, 30.0 * scale), ("down", &down, rows)] {
            let seen = seen(frames, scale, inside);
            assert!(
               seen.iter().all(|&times| times == 1),
               "{way} at {inside} with {scale} and {zoom}: {seen:?}"
            );
            assert!((seen.len() as f32 - long).abs() <= 1.0);
         }
      }
      // All of them show the same picture, moved by where they begin.
      for img in &c.img_styles {
         let left = points(read_u64(img, STYLE.inset + 24));
         assert!(across.iter().any(|[from, _]| *from == -left), "{left}");
      }
   }
   reset_unknown_shape_for_tests();
}

/// Scale of a screen, and Discord's own zoom.
const SCREENS: [(f32, f32); 12] = [
   (1.0, 1.0),
   (1.0, 0.8),
   (1.0, 1.1),
   (1.25, 1.0),
   (1.5, 1.0),
   (1.5, 0.9),
   (1.75, 1.0),
   (2.0, 0.67),
   (2.0, 1.0),
   (2.0, 1.25),
   (2.0, 2.0),
   (3.0, 1.0),
];

#[test]
fn pictures_are_drawn_for_the_pixels_of_the_screen() {
   let in_rem = snow_style();
   let in_points = ElementStyle {
      height: Some(LengthVal::DevicePx(30.0)),
      ..snow_style()
   };
   let screen = |scale: f32, rem: f32| Some(Screen { scale, rem });
   for (screen, texels) in [
      (None, [1.0, 1.0]),
      (screen(1.0, 16.0), [1.0, 1.0]),
      (screen(1.25, 16.0), [1.25, 1.25]),
      // Discord's zoom.
      (screen(1.0, 20.0), [1.25, 1.0]),
      (screen(2.0, 24.0), [3.0, 2.0]),
   ] {
      let shown = [&in_rem, &in_points].map(|style| texels_on(screen, style));
      assert_eq!(shown, texels, "{screen:?}");
   }
}

/// Otherwise the pictures of two stages would not lie over each other.
#[test]
fn every_row_of_the_pictures_is_as_high_as_a_pixel() {
   let _lock = FILE_IMG_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   reset_unknown_shape_for_tests();
   for (scale, zoom) in SCREENS {
      let screen = Screen {
         scale,
         rem: 16.0 * zoom,
      };
      for is_straight in [true, false] {
         let pictures = a_sheet(is_straight, texels_for(scale * zoom));
         let high = (scale * zoom / pictures.texels).round();
         assert!(high >= 1.0);
         let depth = 0.65;
         let whole = SnowStretches::FullWidth { depth };
         let c = drawn_on(Some(screen), whole, &stages_of(&pictures));
         let shown: Vec<_> = pictures
            .shown(depth, false)
            .flat_map(|frame| {
               let from = |picture: &snow_stages::Shown| (frame.top, picture.from);
               frame.pictures().map(from).collect::<Vec<_>>()
            })
            .collect();
         assert_eq!(shown.len(), c.img_styles.len());
         for ((top, from), img) in shown.into_iter().zip(&c.img_styles) {
            let [at, long] = [STYLE.inset, STYLE.size + 8].map(|at| {
               let length = read_u64(img, at);
               assert_eq!(length as u32, 0, "not in points");
               f32::from_bits((length >> 32) as u32) * scale
            });
            for inside in [0.0, 0.25, 0.4, 0.5, 0.75] {
               // See `seen`, it lies in a frame that begins at `top`. No number
               // of Discord is quite exact.
               let there = 100.0 + inside + top as f32 * high + at;
               for end in [-0.01, 0.0, 0.01].map(|off| there + long + off) {
                  let rows = end.round() - there.round();
                  let what = format!("{scale} {zoom} {is_straight} at {inside}");
                  assert_eq!(at.round(), -(from as f32) * high, "{what}");
                  assert_eq!(rows, pictures.rows as f32 * high, "{what}");
               }
            }
         }
      }
   }
   reset_unknown_shape_for_tests();
}

#[test]
fn only_narrow_pieces_do_without_pictures_that_are_hardly_there() {
   use crate::lying_snow::test_helpers::make_stretch;

   let _lock = FILE_IMG_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   reset_unknown_shape_for_tests();
   let sheet = a_sheet(true, 1.0);
   let pictures = |width: f32| {
      let swept = SnowStretches::Clipped {
         total_width: 90.0,
         stretches:   vec![make_stretch(0.0, width, 0.504)],
      };
      drawn(swept, &stages_of(&sheet)).img_styles.len()
   };
   let shown = |is_narrow: bool| {
      let frames = sheet.shown(0.504, is_narrow);
      frames.map(|frame| frame.pictures().count()).sum::<usize>()
   };
   let [few, all] = [shown(true), shown(false)];
   assert!(few < all, "the next stage has only begun");
   assert_eq!([1.0, 3.0, 4.0, 60.0].map(pictures), [few, few, all, all]);
   reset_unknown_shape_for_tests();
}

#[test]
fn growing_snow_is_shown_in_frames_for_what_lies_above_and_what_hangs_below() {
   let _lock = FILE_IMG_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   reset_unknown_shape_for_tests();
   let whole = |depth| SnowStretches::FullWidth { depth };

   // Straight snow has a frame above the edge and one below it.
   for is_straight in [true, false] {
      let sheet = a_sheet(is_straight, 2.0);
      let c = drawn(whole(0.65), &stages_of(&sheet));
      let frames: Vec<_> = sheet.shown(0.65, false).collect();
      assert_eq!(frames.len(), if is_straight { 2 } else { 1 });
      assert_eq!(c.div_styles.len(), 1 + frames.len());
      let mut images = c.img_styles.iter();
      // Two rows of these pictures are a point.
      let rows = |rows: f32| rem(rows / 2.0);
      for (wanted, frame) in frames.iter().zip(&c.div_styles[1..]) {
         assert_eq!(frame[STYLE.overflow], OVERFLOW_HIDDEN);
         assert_eq!(read_u64(frame, STYLE.inset), rows(wanted.top as f32));
         assert_eq!(read_u64(frame, STYLE.size), gpui_frac(1.0));
         let high = read_u64(frame, STYLE.size + 8);
         assert_eq!(high, rows(wanted.rows as f32 + OVERLAP));
         for (picture, img) in wanted.pictures().zip(&mut images) {
            let top = rows(1.0 / 16.0 - picture.from as f32);
            assert_eq!(read_u64(img, STYLE.inset), top);
            assert_eq!(read_u64(img, STYLE.size + 8), rows(sheet.rows as f32));
            assert_eq!(read_u64(img, STYLE.inset + 24), gpui_px(0.0));
         }
      }
      assert!(images.next().is_none());
   }
   let stages = stages_of(&a_sheet(true, 2.0));

   // A full pile is the picture of the theme, and until the stages are drawn
   // there is nothing.
   for stages in [&stages, &Stages::Soon] {
      let c = drawn(whole(1.0), stages);
      assert_eq!((c.div_styles.len(), c.img_styles.len()), (1, 1));
      assert_eq!(read_u64(&c.img_styles[0], STYLE.size + 8), rem(30.0));
   }
   let c = drawn(whole(0.65), &Stages::Soon);
   assert_eq!((c.div_styles.len(), c.img_styles.len()), (1, 0));

   // Swept snow: every piece goes on a bit into the next one.
   let c = drawn(
      SnowStretches::Clipped {
         total_width: 300.0,
         stretches:   vec![
            crate::lying_snow::test_helpers::make_stretch(0.0, 90.0, 0.8),
            crate::lying_snow::test_helpers::make_stretch(90.0, 300.0, 0.3),
         ],
      },
      &stages,
   );
   assert_eq!(c.div_styles.len(), 1 + 2 * 2);
   for (frame, (from, long)) in
      c.div_styles[1..]
         .iter()
         .zip([(0.0, 90.0), (0.0, 90.0), (90.0, 210.0), (90.0, 210.0)])
   {
      assert_eq!(read_u64(frame, STYLE.inset + 24), gpui_px(from));
      assert_eq!(read_u64(frame, STYLE.size), gpui_px(long + OVERLAP));
   }
   let last = c.img_styles.last().unwrap();
   assert_eq!(read_u64(last, STYLE.inset + 24), gpui_px(-90.0));
   assert_eq!(read_u64(last, STYLE.size), gpui_px(300.0));
   reset_unknown_shape_for_tests();
}

#[test]
fn a_snowman_is_drawn_in_the_place_of_his_picture() {
   let _lock = FILE_IMG_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   reset_unknown_shape_for_tests();
   CAP.with_borrow_mut(|c| *c = MockCapture::default());
   let man = crate::lying_snow::snowman::Snowman::new();
   let mut plan = ManPlan {
      shapes:         man.shapes(),
      grains:         Vec::new(),
      is_under_mouse: false,
   };
   let style = |height: f32| {
      ElementStyle {
         content_image_path: Some(SNOW_CARD_ABS.to_owned()),
         width: Some(LengthVal::Rem(46.0 / 16.0)),
         height: Some(LengthVal::Rem(height / 16.0)),
         ..ElementStyle::default()
      }
   };
   let pictures = plan
      .shapes
      .iter()
      .filter(|shape| matches!(shape, Shape::Picture { .. }))
      .count();
   let b = Builder::new(&SYMS);
   let draw = |plan: &ManPlan, height: f32| {
      let style = style(height);
      let (size, unit) = size_of(&style).unwrap();
      let div = b.draw_snowman(
         &style,
         "phencord-theme-pseudo-after",
         SHEET_ABS,
         plan,
         size,
         unit,
      );
      assert!(div.is_some());
      CAP.with_borrow_mut(std::mem::take)
   };
   let c = draw(&plan, 63.0);
   assert_eq!(c.img_styles.len(), pictures);
   // The element and a frame or a dot for everything that is on him.
   assert_eq!(c.div_styles.len(), 1 + plan.shapes.len());
   assert_eq!(c.div_styles[0][STYLE.mouse_cursor], 0);
   // His body comes first. Its middle is 18 points from the left side of its
   // cell, and stands in the middle of the picture.
   let body = &c.div_styles[1];
   assert_eq!(body[STYLE.overflow], OVERFLOW_HIDDEN);
   assert_eq!(read_u64(body, STYLE.inset + 24), rem(23.0 - 18.0));
   assert_eq!(read_u64(body, STYLE.size), rem(36.5));
   assert_eq!(read_u64(&c.img_styles[0], STYLE.size), rem(100.0));
   assert_eq!(read_u64(&c.img_styles[0], STYLE.inset + 24), rem(-0.5));

   // Twice as large in the theme, and with the mouse on him.
   plan.is_under_mouse = true;
   let c = draw(&plan, 126.0);
   assert_eq!(c.div_styles[0][STYLE.mouse_cursor], CURSOR_POINTER);
   assert_eq!(read_u64(&c.div_styles[1], STYLE.size), rem(73.0));
   assert_eq!(read_u64(&c.img_styles[0], STYLE.size), rem(200.0));

   // So is the snow that flies off him, and it is round however large he is.
   let grain = crate::lying_snow::test_helpers::sample_grains()[0];
   let r = grain.radius;
   plan.grains = vec![grain];
   for scale in [2.0, 12.0] {
      let c = draw(&plan, 63.0 * scale);
      let dot = c.div_styles.last().unwrap();
      let left = 23.0 + (grain.x - r) * scale;
      assert_eq!(read_u64(dot, STYLE.inset + 24), rem(left));
      assert_eq!(read_u64(dot, STYLE.size), rem(r * 2.0 * scale));
      assert_eq!(read_u64(dot, STYLE.size + 8), rem(r * 2.0 * scale));
      let corner = f32::from_bits((read_u64(dot, STYLE.corner_radii) >> 32) as u32);
      // Discord may show it three times as large.
      assert!(corner >= r * scale * 3.0, "{corner} at {scale}");
   }

   // Without a size there is no place for him.
   assert!(size_of(&ElementStyle::default()).is_none());
   assert!(
      size_of(&ElementStyle {
         width: Some(LengthVal::Fraction(1.0)),
         ..style(63.0)
      })
      .is_none()
   );
   assert!(size_of(&style(0.0)).is_none());
   reset_unknown_shape_for_tests();
}

#[test]
fn phencord_pick_selects_picture_by_instance_key_and_falls_back_without_key() {
   let _lock = FILE_IMG_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   reset_unknown_shape_for_tests();
   CAP.with_borrow_mut(|c| *c = MockCapture::default());

   let st = ElementStyle {
      content_image: Some("backgrounds/a.webp".to_owned()),
      content_image_path: Some(PICK_A_ABS.to_owned()),
      content_picks: vec![
         "backgrounds/a.webp".to_owned(),
         "backgrounds/b.webp".to_owned(),
         "backgrounds/c.webp".to_owned(),
      ],
      content_pick_paths: vec![
         PICK_A_ABS.to_owned(),
         PICK_B_ABS.to_owned(),
         PICK_C_ABS.to_owned(),
      ],
      ..ElementStyle::default()
   };

   // Without instance key -> uses `content` (`PICK_A_ABS`).
   assert!(
      Builder::new(&SYMS)
         .build_pseudo_div_for(&st, false, None, None)
         .is_some()
   );
   CAP.with_borrow(|c| assert_eq!(c.img_paths, vec![PICK_A_ABS]));

   // Across distinct guild keys -> picks from the 3 candidates
   // deterministically.
   CAP.with_borrow_mut(|c| c.img_paths.clear());
   for k in 100..130u64 {
      assert!(
         Builder::new(&SYMS)
            .build_pseudo_div_for(&st, false, Some(k), None)
            .is_some()
      );
   }
   CAP.with_borrow(|c| {
      let uniq: std::collections::HashSet<&str> = c.img_paths.iter().map(String::as_str).collect();
      assert_eq!(uniq.len(), 3, "expected all 3 pick variants, got {uniq:?}");
   });
   reset_unknown_shape_for_tests();
}

#[test]
fn lying_snow_row_visibility_and_backup_export_import_preserve_setting() {
   use phencord_common::{
      PhencordConfig,
      PhencordPaths,
      config::BackdropChange,
   };
   use phencord_themes::{
      ThemeEngine,
      ThemeMode,
   };

   use super::{
      cache::{
         invalidate_ui_caches,
         update_cached_config,
      },
      net_backup::{
         apply_settings_json,
         build_settings_bundle,
      },
      page_gallery::should_show_lying_snow_row,
   };

   let _theme_lock = crate::plugins::api::THEME_TEST_LOCK
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   let dir = std::env::temp_dir().join(format!("phencord-lying-snow-ui-{}", std::process::id()));
   let _ = std::fs::remove_dir_all(&dir);
   let paths = PhencordPaths::from_root(dir.clone());
   paths.ensure_dirs().unwrap();

   fn valid_png() -> Vec<u8> {
      fn crc32(data: &[u8]) -> u32 {
         let mut crc = 0xFFFF_FFFFu32;
         for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
               let mask = (crc & 1).wrapping_neg();
               crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
         }
         !crc
      }
      fn chunk(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
         let mut out = Vec::with_capacity(12 + payload.len());
         out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
         out.extend_from_slice(kind);
         out.extend_from_slice(payload);
         let mut crc_in = Vec::with_capacity(4 + payload.len());
         crc_in.extend_from_slice(kind);
         crc_in.extend_from_slice(payload);
         out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
         out
      }
      let mut buf = b"\x89PNG\r\n\x1a\n".to_vec();
      let mut ihdr = Vec::new();
      ihdr.extend_from_slice(&4u32.to_be_bytes());
      ihdr.extend_from_slice(&4u32.to_be_bytes());
      ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
      buf.extend_from_slice(&chunk(b"IHDR", &ihdr));
      buf.extend_from_slice(&chunk(b"IDAT", &[]));
      buf.extend_from_slice(&chunk(b"IEND", &[]));
      buf
   }
   std::fs::write(paths.backgrounds_dir.join("cap.png"), valid_png()).unwrap();
   std::fs::write(
      paths.themes_dir.join("plain.theme.css"),
      ":root { --accent: #55aaff; }\n",
   )
   .unwrap();
   std::fs::write(
      paths.themes_dir.join("decorated.theme.css"),
      "#user-panels::after { content: url(\"backgrounds/cap.png\"); top: -10px; height: 20px; }\n",
   )
   .unwrap();
   std::fs::write(
      paths.themes_dir.join("snowy.theme.css"),
      "#user-panels::after { content: url(\"backgrounds/cap.png\"); top: -10px; height: 20px; -phencord-effect: snow; }\n",
   )
   .unwrap();

   let eng = ThemeEngine::global();
   eng.set_active_mode(ThemeMode::Dark);

   // Plain theme and theme with non-snow element rules both hide the Lying snow
   // row.
   let mut cfg = PhencordConfig {
      active_theme: Some("plain.theme.css".to_owned()),
      ..PhencordConfig::default()
   };
   eng.reload_from_config(&paths, &cfg).unwrap();
   assert!(!should_show_lying_snow_row());

   cfg.active_theme = Some("decorated.theme.css".to_owned());
   eng.reload_from_config(&paths, &cfg).unwrap();
   assert!(eng.active_element_rules().is_some());
   assert!(!should_show_lying_snow_row());

   // Theme with `-phencord-effect: snow` shows the Lying snow row even with no
   // wallpaper (such as on Linux or wallpaper-less snow themes).
   cfg.active_theme = Some("snowy.theme.css".to_owned());
   eng.reload_from_config(&paths, &cfg).unwrap();
   assert!(should_show_lying_snow_row());

   // Export and import round-trip preserves both global and per-theme
   // `lying_snow` settings.
   cfg.backdrop.lying_snow = false;
   cfg.change_backdrop(BackdropChange::LyingSnow(false));
   cfg.save(&paths.config_file).unwrap();
   update_cached_config(&cfg);
   let exported = serde_json::to_string(&build_settings_bundle(&paths)).unwrap();

   let reset = PhencordConfig::default();
   reset.save(&paths.config_file).unwrap();
   update_cached_config(&reset);
   apply_settings_json(&paths, &exported).unwrap();

   let imported = PhencordConfig::load_or_default(&paths.config_file).unwrap();
   assert!(!imported.backdrop.lying_snow);
   assert_eq!(
      imported
         .theme_backdrops
         .get("snowy.theme.css")
         .and_then(|t| t.lying_snow),
      Some(false)
   );

   let _ = eng.reload_from_config(&paths, &PhencordConfig::default());
   invalidate_ui_caches();
   let _ = std::fs::remove_dir_all(&dir);
}
