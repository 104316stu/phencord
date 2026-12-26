use std::{
   cell::Cell,
   ffi::c_void,
   panic::{
      AssertUnwindSafe,
      catch_unwind,
   },
   sync::{
      Arc,
      Mutex,
      MutexGuard,
      PoisonError,
      atomic::{
         AtomicUsize,
         Ordering,
      },
   },
};

use phencord_common::health;
use phencord_hook::HookError;
use phencord_sigscan::ThemePaintSigs;
use phencord_themes::{
   Color,
   CornerRadii,
   EdgeLengths,
   ElementRules,
   ElementStyle,
   LengthVal,
   ThemeMode,
   parse_theme_sheet,
};

use super::{
   ACTIVE_GLYPH,
   ACTIVE_IMAGE,
   ACTIVE_QUAD,
   ACTIVE_SVG,
   ATTACH_DEFERRED,
   ORIG_PAINT_GLYPH,
   ORIG_PAINT_IMAGE,
   ORIG_PAINT_QUAD,
   ORIG_PAINT_SVG,
   POISONED,
   PaintSyms,
   QuadHook,
   RULES,
   RestoreOpacityGuard,
   SYMS,
   Screen,
   Surface,
   attach_for_backdrop_with,
   backdrop,
   init,
   is_poisoned,
   on_ui_thread,
   paint_glyph_active,
   paint_glyph_detour,
   paint_glyph_handled,
   paint_image_detour,
   paint_quad_detour,
   paint_svg_detour,
   quad,
   read_rem_size,
   store_rules,
   store_syms,
   surface_enabled,
   sync_with,
   trip_breaker,
   with_paint_path,
};

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn compile_rules(css: &str) -> Arc<ElementRules> {
   let sheet = parse_theme_sheet(
      css,
      "test.theme.css",
      None,
      &std::collections::BTreeMap::new(),
   );
   Arc::new(sheet.for_mode(ThemeMode::Dark).elements.clone())
}

fn shared_static(s: &str) -> [u64; 3] {
   [0x18, s.as_ptr() as u64, s.len() as u64]
}

fn make_name_id(name: &str) -> [u64; 5] {
   let ss = shared_static(name);
   [2, ss[0], ss[1], ss[2], 0]
}

fn build_test_window(names: &[&str], opacity: f32, base_rem: f32, top_rem: f32) -> [u8; 0x600] {
   let mut window = [0u8; 0x600];
   window[0x10..0x14].copy_from_slice(&base_rem.to_ne_bytes());
   window[0x20..0x24].copy_from_slice(&opacity.to_ne_bytes());
   let stack_off = 0x40;
   for (i, name) in names.iter().enumerate() {
      let entry = make_name_id(name);
      let start = stack_off + i * 0x28;
      for (w, val) in entry.iter().enumerate() {
         let off = start + w * 8;
         window[off..off + 8].copy_from_slice(&val.to_ne_bytes());
      }
   }
   let cap_off = stack_off + 32 * 0x28;
   window[cap_off..cap_off + 8].copy_from_slice(&names.len().to_ne_bytes());
   let rem_stack_off = 0x560;
   window[rem_stack_off..rem_stack_off + 4].copy_from_slice(&top_rem.to_ne_bytes());
   window[rem_stack_off + 0x20..rem_stack_off + 0x28].copy_from_slice(&1usize.to_ne_bytes());
   window
}

fn make_quad(fill_tag: u32, solid_hsla: [f32; 4]) -> [u8; quad::PAINT_QUAD_SIZE] {
   let mut q = [0u8; quad::PAINT_QUAD_SIZE];
   q[0x04..0x08].copy_from_slice(&fill_tag.to_ne_bytes());
   // Non-zero sentinel bytes in the gradient/pattern tail so tests prove
   // `background` zeroes them and `background-tint` skips non-Solid fills.
   q[0x1C..0x4C].fill(0xAA);
   write_f32x4_at(&mut q, 0x0C, solid_hsla);
   q
}

fn read_f32_at(buf: &[u8], off: usize) -> f32 {
   f32::from_ne_bytes(buf[off..off + 4].try_into().unwrap())
}

fn read_f32x4_at(buf: &[u8], off: usize) -> [f32; 4] {
   [
      read_f32_at(buf, off),
      read_f32_at(buf, off + 4),
      read_f32_at(buf, off + 8),
      read_f32_at(buf, off + 12),
   ]
}

fn write_f32x4_at(buf: &mut [u8], off: usize, vals: [f32; 4]) {
   for (i, v) in vals.into_iter().enumerate() {
      let start = off + i * 4;
      buf[start..start + 4].copy_from_slice(&v.to_ne_bytes());
   }
}

struct TestGuard {
   _lock:       MutexGuard<'static, ()>,
   prev_health: Option<health::SubsystemStatus>,
}

impl TestGuard {
   fn acquire() -> Self {
      let lock = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
      let prev_health = health::snapshot().subsystems.get("element_rules").cloned();
      reset_global_state();
      Self {
         _lock: lock,
         prev_health,
      }
   }
}

impl Drop for TestGuard {
   fn drop(&mut self) {
      match self.prev_health.take() {
         Some(p) => health::set_subsystem("element_rules", p.state, p.detail),
         None => health::remove_subsystem("element_rules"),
      }
      reset_global_state();
   }
}

fn reset_global_state() {
   POISONED.store(false, Ordering::Release);
   ATTACH_DEFERRED.store(false, Ordering::Release);
   for surface in Surface::ALL {
      let (_, active, orig) = surface.spec();
      active.store(false, Ordering::Release);
      orig.store(0, Ordering::Release);
   }
   *SYMS.write().unwrap_or_else(PoisonError::into_inner) = None;
   store_rules(None);
}

fn sample_sigs() -> ThemePaintSigs {
   ThemePaintSigs {
      paint_svg_rva:             Some(0x1000),
      paint_image_rva:           Some(0x2000),
      paint_quad_rva:            Some(0x3000),
      paint_glyph_rva:           Some(0x4000),
      window_opacity_off:        Some(0x20),
      window_scale_factor_off:   Some(0x24),
      window_rem_size_off:       Some(0x10),
      window_rem_size_stack_off: Some(0x560),
   }
}

fn sample_syms() -> PaintSyms {
   PaintSyms {
      paint_svg:            Some(0x1000),
      paint_image:          Some(0x2000),
      paint_quad:           Some(0x3000),
      paint_glyph:          Some(0x4000),
      window_id_stack_off:  0x40,
      window_opacity_off:   Some(0x20),
      window_scale_off:     Some(0x24),
      window_rem_size_off:  Some(0x10),
      window_rem_stack_off: None,
   }
}

fn install_fake_origs() {
   ORIG_PAINT_SVG.store(fake_orig_svg as *const () as usize, Ordering::Release);
   ORIG_PAINT_IMAGE.store(fake_orig_image as *const () as usize, Ordering::Release);
   ORIG_PAINT_QUAD.store(fake_orig_quad as *const () as usize, Ordering::Release);
   ORIG_PAINT_GLYPH.store(fake_orig_glyph as *const () as usize, Ordering::Release);
}

#[test]
fn paint_quad_background_sets_solid_and_zeroes_gradient_bytes() {
   let mut q = make_quad(1, [0.1, 0.2, 0.3, 0.4]);
   let style = ElementStyle {
      background: Some(Color::rgba(0xFF, 0x00, 0x00, 0xFF)),
      ..Default::default()
   };
   assert!(quad::apply_box_style(&mut q, &style, 16.0));
   assert_eq!(u32::from_ne_bytes(q[0x04..0x08].try_into().unwrap()), 0);
   assert_eq!(
      read_f32x4_at(&q, 0x0C),
      Color::rgba(0xFF, 0x00, 0x00, 0xFF).to_hsla_f32()
   );
   assert!(q[0x1C..0x4C].iter().all(|&b| b == 0));
}

#[test]
fn paint_quad_background_tint_respects_fill_tag_and_alpha() {
   let tint = Color::rgba(0x00, 0xFF, 0x00, 128);
   let style = ElementStyle {
      background_tint: Some(tint),
      ..Default::default()
   };

   // Solid with alpha > 0: multiplies alpha and replaces color.
   let mut solid = make_quad(0, [0.0, 0.0, 0.5, 0.5]);
   assert!(quad::apply_box_style(&mut solid, &style, 16.0));
   let expected = tint.to_hsla_f32();
   assert_eq!(read_f32x4_at(&solid, 0x0C)[..3], expected[..3]);
   assert!((read_f32_at(&solid, 0x18) - 0.5 * expected[3]).abs() < 1.0e-6);

   // Transparent solid (alpha == 0): untouched.
   let mut transparent = make_quad(0, [0.2, 0.3, 0.4, 0.0]);
   let before_transparent = transparent;
   assert!(!quad::apply_box_style(&mut transparent, &style, 16.0));
   assert_eq!(transparent, before_transparent);

   // LinearGradient (tag == 1): untouched.
   let mut gradient = make_quad(1, [0.2, 0.3, 0.4, 0.8]);
   let before_gradient = gradient;
   assert!(!quad::apply_box_style(&mut gradient, &style, 16.0));
   assert_eq!(gradient, before_gradient);

   // PatternSlash (tag == 2): untouched.
   let mut pattern = make_quad(2, [0.2, 0.3, 0.4, 0.8]);
   let before_pattern = pattern;
   assert!(!quad::apply_box_style(&mut pattern, &style, 16.0));
   assert_eq!(pattern, before_pattern);
}

#[test]
fn paint_quad_partial_border_and_radii_preserve_unspecified_slots() {
   let mut q = make_quad(0, [0.0, 0.0, 0.0, 1.0]);
   write_f32x4_at(&mut q, 0x5C, [1.0, 2.0, 3.0, 4.0]);
   write_f32x4_at(&mut q, 0x6C, [5.0, 6.0, 7.0, 8.0]);
   write_f32x4_at(&mut q, 0x7C, [0.1, 0.2, 0.3, 0.4]);

   let bc = Color::rgba(0x00, 0x00, 0xFF, 0xFF);
   let style = ElementStyle {
      border_color: Some(bc),
      border_widths: EdgeLengths {
         top: Some(LengthVal::DevicePx(2.0)),
         left: Some(LengthVal::Rem(0.25)),
         ..Default::default()
      },
      corner_radii: CornerRadii {
         top_right: Some(LengthVal::Rem(0.5)),
         bottom_left: Some(LengthVal::DevicePx(9.0)),
         ..Default::default()
      },
      ..Default::default()
   };
   assert!(quad::apply_box_style(&mut q, &style, 20.0));
   assert_eq!(read_f32x4_at(&q, 0x5C), [1.0, 10.0, 3.0, 9.0]);
   assert_eq!(read_f32x4_at(&q, 0x6C), [2.0, 6.0, 7.0, 5.0]);
   assert_eq!(read_f32x4_at(&q, 0x7C), bc.to_hsla_f32());
}

#[test]
fn image_corner_radii_partial_update_and_rem_scaling() {
   let mut radii = [1.0, 2.0, 3.0, 4.0];
   let spec = CornerRadii {
      top_left: Some(LengthVal::Rem(0.5)),
      bottom_right: Some(LengthVal::DevicePx(12.0)),
      ..Default::default()
   };
   assert!(quad::apply_corner_radii(&mut radii, &spec, 24.0));
   assert_eq!(radii, [12.0, 2.0, 12.0, 4.0]);

   // Fractions do not apply to painted radii.
   let frac_only = CornerRadii {
      top_right: Some(LengthVal::Fraction(0.5)),
      ..Default::default()
   };
   assert!(!quad::apply_corner_radii(&mut radii, &frac_only, 24.0));
   assert_eq!(radii, [12.0, 2.0, 12.0, 4.0]);
}

#[test]
fn restore_opacity_guard_multiplies_and_restores_across_panic() {
   let mut window = [0u8; 0x80];
   let off = 0x40;
   window[off..off + 4].copy_from_slice(&0.8f32.to_ne_bytes());

   let res = catch_unwind(AssertUnwindSafe(|| {
      // SAFETY: `window` is a valid buffer with an `f32` slot at `off`.
      let _guard =
         unsafe { RestoreOpacityGuard::apply(window.as_mut_ptr().cast(), Some(off), Some(0.5)) }
            .expect("guard");
      assert!((read_f32_at(&window, off) - 0.4).abs() < 1.0e-6);
      panic!("simulated unwind");
   }));
   assert!(res.is_err());
   assert!((read_f32_at(&window, off) - 0.8).abs() < 1.0e-6);
}

#[test]
fn with_paint_path_strips_trailing_pseudo_entries() {
   let pseudo_before = format!("{}before", crate::gpui::THEME_PSEUDO_ID_PREFIX);
   let pseudo_after = format!("{}after", crate::gpui::THEME_PSEUDO_ID_PREFIX);
   let window = build_test_window(
      &["app-body", "sidebar-nav", &pseudo_before, &pseudo_after],
      1.0,
      16.0,
      16.0,
   );

   // SAFETY: `window + 0x40` holds a valid inline `SmallVec<[ElementId; 32]>`.
   let names = unsafe {
      with_paint_path(window.as_ptr().cast(), 0x40, false, |nodes| {
         nodes
            .iter()
            .filter_map(|n| n.id.map(str::to_owned))
            .collect::<Vec<_>>()
      })
   }
   .expect("non-empty path");
   assert_eq!(names, vec!["app-body", "sidebar-nav"]);
}

#[test]
fn paint_quad_border_only_preserves_transparent_background() {
   // Post-children border pass emitted by `gpui::Style::paint`: solid tag 0,
   // non-zero `{h, s, l}` copied from `border_color`, `alpha == 0.0`, and
   // positive `border_widths`.
   let mut q = make_quad(0, [0.45, 1.0, 0.5, 0.0]);
   write_f32x4_at(&mut q, 0x5C, [4.0; 4]);
   write_f32x4_at(&mut q, 0x6C, [2.0; 4]);
   write_f32x4_at(
      &mut q,
      0x7C,
      Color::rgba(0x00, 0xFF, 0xC8, 0xFF).to_hsla_f32(),
   );
   let orig_bg = q[0x04..0x4C].to_vec();

   let style = ElementStyle {
      background: Some(Color::rgba(0x1A, 0x0F, 0x33, 0xFF)),
      background_tint: Some(Color::rgba(0xFF, 0x00, 0xFF, 0xFF)),
      border_color: Some(Color::rgba(0x00, 0xFF, 0xAA, 0xFF)),
      border_widths: EdgeLengths {
         top:    Some(LengthVal::DevicePx(3.0)),
         right:  Some(LengthVal::DevicePx(3.0)),
         bottom: Some(LengthVal::DevicePx(3.0)),
         left:   Some(LengthVal::DevicePx(3.0)),
      },
      corner_radii: CornerRadii {
         top_left:     Some(LengthVal::DevicePx(14.0)),
         top_right:    Some(LengthVal::DevicePx(14.0)),
         bottom_right: Some(LengthVal::DevicePx(14.0)),
         bottom_left:  Some(LengthVal::DevicePx(14.0)),
      },
      ..Default::default()
   };
   assert!(quad::apply_box_style(&mut q, &style, 16.0));
   assert_eq!(&q[0x04..0x4C], orig_bg.as_slice());
   assert_eq!(read_f32_at(&q, 0x18), 0.0);
   assert_eq!(
      read_f32x4_at(&q, 0x7C),
      Color::rgba(0x00, 0xFF, 0xAA, 0xFF).to_hsla_f32()
   );
   assert_eq!(read_f32x4_at(&q, 0x6C), [3.0; 4]);
   assert_eq!(read_f32x4_at(&q, 0x5C), [14.0; 4]);

   // Background-only style leaves a border-only quad completely untouched.
   let bg_only = ElementStyle {
      background: Some(Color::rgba(0x1A, 0x0F, 0x33, 0xFF)),
      ..Default::default()
   };
   let mut untouched = q;
   let before = untouched;
   assert!(!quad::apply_box_style(&mut untouched, &bg_only, 16.0));
   assert_eq!(untouched, before);
}

#[test]
fn paint_quad_normal_bg_and_combined_apply_background_and_border() {
   let bg = Color::rgba(0x1A, 0x0F, 0x33, 0xFF);
   let bc = Color::rgba(0x00, 0xFF, 0xAA, 0xFF);
   let style = ElementStyle {
      background: Some(bg),
      border_color: Some(bc),
      border_widths: EdgeLengths {
         top: Some(LengthVal::DevicePx(2.0)),
         ..Default::default()
      },
      corner_radii: CornerRadii {
         top_left: Some(LengthVal::DevicePx(8.0)),
         ..Default::default()
      },
      ..Default::default()
   };

   // Pre-child background-only quad (`border_widths == [0; 4]`).
   let mut bg_quad = make_quad(0, [0.0, 0.0, 0.0, 1.0]);
   assert!(quad::apply_box_style(&mut bg_quad, &style, 16.0));
   assert_eq!(read_f32x4_at(&bg_quad, 0x0C), bg.to_hsla_f32());
   assert_eq!(read_f32x4_at(&bg_quad, 0x7C), bc.to_hsla_f32());
   assert_eq!(read_f32x4_at(&bg_quad, 0x6C), [2.0, 0.0, 0.0, 0.0]);
   assert_eq!(read_f32x4_at(&bg_quad, 0x5C), [8.0, 0.0, 0.0, 0.0]);

   // Combined opaque background + non-zero border quad.
   let mut combined = make_quad(0, [0.2, 0.3, 0.4, 1.0]);
   write_f32x4_at(&mut combined, 0x6C, [1.0; 4]);
   assert!(quad::apply_box_style(&mut combined, &style, 16.0));
   assert_eq!(read_f32x4_at(&combined, 0x0C), bg.to_hsla_f32());
   assert_eq!(read_f32x4_at(&combined, 0x7C), bc.to_hsla_f32());
   assert_eq!(read_f32x4_at(&combined, 0x6C), [2.0, 1.0, 1.0, 1.0]);
}

#[test]
fn paint_quad_transparent_gradient_and_pattern_with_border_preserve_bg() {
   let bg = Color::rgba(0x1A, 0x0F, 0x33, 0xFF);
   let bc = Color::rgba(0x00, 0xFF, 0xC8, 0xFF);
   let style = ElementStyle {
      background: Some(bg),
      border_color: Some(bc),
      ..Default::default()
   };

   // Transparent linear gradient (`tag == 1`, `stop0.a == 0`, `stop1.a == 0`).
   let mut grad = make_quad(1, [0.5, 0.5, 0.5, 1.0]);
   grad[0x2C..0x30].copy_from_slice(&0.0f32.to_ne_bytes());
   grad[0x40..0x44].copy_from_slice(&0.0f32.to_ne_bytes());
   write_f32x4_at(&mut grad, 0x6C, [2.0; 4]);
   let orig_grad_bg = grad[0x04..0x4C].to_vec();
   assert!(quad::apply_box_style(&mut grad, &style, 16.0));
   assert_eq!(&grad[0x04..0x4C], orig_grad_bg.as_slice());
   assert_eq!(read_f32x4_at(&grad, 0x7C), bc.to_hsla_f32());

   // Linear gradient with one visible stop still receives `background`.
   let mut visible_grad = grad;
   visible_grad[0x2C..0x30].copy_from_slice(&0.5f32.to_ne_bytes());
   assert!(quad::apply_box_style(&mut visible_grad, &style, 16.0));
   assert_eq!(
      u32::from_ne_bytes(visible_grad[0x04..0x08].try_into().unwrap()),
      0
   );
   assert_eq!(read_f32x4_at(&visible_grad, 0x0C), bg.to_hsla_f32());

   // Transparent pattern slash (`tag == 2`, `alpha == 0.0`) with border.
   let mut pat = make_quad(2, [0.5, 0.5, 0.5, 0.0]);
   write_f32x4_at(&mut pat, 0x6C, [2.0; 4]);
   let orig_pat_bg = pat[0x04..0x4C].to_vec();
   assert!(quad::apply_box_style(&mut pat, &style, 16.0));
   assert_eq!(&pat[0x04..0x4C], orig_pat_bg.as_slice());
   assert_eq!(read_f32x4_at(&pat, 0x7C), bc.to_hsla_f32());
}

#[test]
fn a_window_says_how_large_its_pixels_are() {
   let _lock = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   store_syms(sample_syms());
   let mut window = [0.0f32; 16];
   (window[0x10 / 4], window[0x24 / 4]) = (17.6, 1.5);
   assert_eq!(Screen::now(), None, "nothing is laid out now");
   {
      let _window = crate::theme_node::enter_window(window.as_mut_ptr().cast());
      let screen = Screen::now().expect("a window");
      assert_eq!((screen.scale, screen.rem), (1.5, 17.6));
      assert!(
         (screen.pixels() - 1.65).abs() < 1.0e-6,
         "{}",
         screen.pixels()
      );
      assert_eq!(screen.between_pixels(18.0), 18.0);
      assert!((screen.between_pixels(18.5) * 1.5 - 28.0).abs() < 1.0e-4);
   }
   for nonsense in [0.0, -1.0, 900.0, f32::NAN] {
      window[0x24 / 4] = nonsense;
      let _window = crate::theme_node::enter_window(window.as_mut_ptr().cast());
      assert_eq!(Screen::now(), None, "{nonsense}");
   }
}

#[test]
fn read_rem_size_handles_inline_heap_and_fallbacks() {
   let mut window = [0u8; 0x100];
   let base_off = 0x10;
   let stack_off = 0x40;
   window[base_off..base_off + 4].copy_from_slice(&18.0f32.to_ne_bytes());

   // SAFETY: `window` contains valid `rem_size` and `rem_size_stack` layouts.
   assert_eq!(
      unsafe { read_rem_size(window.as_ptr().cast(), Some(base_off), Some(stack_off)) },
      18.0
   );

   // Inline stack (`cap = 2` at `+0x20`).
   window[stack_off..stack_off + 4].copy_from_slice(&14.0f32.to_ne_bytes());
   window[stack_off + 4..stack_off + 8].copy_from_slice(&22.0f32.to_ne_bytes());
   window[stack_off + 0x20..stack_off + 0x28].copy_from_slice(&2usize.to_ne_bytes());
   assert_eq!(
      unsafe { read_rem_size(window.as_ptr().cast(), Some(base_off), Some(stack_off)) },
      22.0
   );

   // Spilled heap stack (`cap = 16 > 8`, `len = 3`).
   let heap = [12.0f32, 15.0f32, 24.0f32];
   window[stack_off..stack_off + 8].copy_from_slice(&(heap.as_ptr() as usize).to_ne_bytes());
   window[stack_off + 8..stack_off + 16].copy_from_slice(&3usize.to_ne_bytes());
   window[stack_off + 0x20..stack_off + 0x28].copy_from_slice(&16usize.to_ne_bytes());
   assert_eq!(
      unsafe { read_rem_size(window.as_ptr().cast(), Some(base_off), Some(stack_off)) },
      24.0
   );

   // Non-positive base_rem falls back to `16.0`.
   window[base_off..base_off + 4].copy_from_slice(&0.0f32.to_ne_bytes());
   window[stack_off + 0x20..stack_off + 0x28].copy_from_slice(&0usize.to_ne_bytes());
   assert_eq!(
      unsafe { read_rem_size(window.as_ptr().cast(), Some(base_off), Some(stack_off)) },
      16.0
   );
}

#[test]
fn rem_helpers_distinguish_rem_from_device_px_and_fraction() {
   let px_radii = CornerRadii {
      top_left: Some(LengthVal::DevicePx(8.0)),
      top_right: Some(LengthVal::Fraction(0.5)),
      ..Default::default()
   };
   assert!(!quad::radii_has_rem(&px_radii));
   let rem_radii = CornerRadii {
      bottom_left: Some(LengthVal::Rem(0.5)),
      ..px_radii
   };
   assert!(quad::radii_has_rem(&rem_radii));

   let px_style = ElementStyle {
      border_widths: EdgeLengths {
         top: Some(LengthVal::DevicePx(1.0)),
         ..Default::default()
      },
      corner_radii: px_radii,
      ..Default::default()
   };
   assert!(!quad::box_has_rem(&px_style));

   let rem_edge_style = ElementStyle {
      border_widths: EdgeLengths {
         right: Some(LengthVal::Rem(0.125)),
         ..Default::default()
      },
      ..Default::default()
   };
   assert!(quad::box_has_rem(&rem_edge_style));
}

#[test]
fn lazy_gating_attaches_only_needed_surfaces() {
   let _guard = TestGuard::acquire();

   let syms = sample_syms();
   let attached = std::cell::RefCell::new(Vec::new());
   let mut record = |surface: Surface, _addr: usize, _detour: usize, slot: &AtomicUsize| {
      attached.borrow_mut().push(surface);
      slot.store(0xDEAD_BEEF, Ordering::Release);
      Ok(())
   };

   // Token-only theme attaches 0 hooks across all 4 surfaces.
   assert!(!sync_with(
      Some(compile_rules(":root { --bg-base-low: #101010; }")),
      Some(syms),
      false,
      &mut record,
   ));
   assert!(attached.borrow().is_empty());
   assert!(!ACTIVE_SVG.load(Ordering::Acquire));
   assert!(!ACTIVE_IMAGE.load(Ordering::Acquire));
   assert!(!ACTIVE_QUAD.load(Ordering::Acquire));
   assert!(!ACTIVE_GLYPH.load(Ordering::Acquire));
   assert!(!paint_glyph_active());

   // `::box`-only theme attaches ONLY `paint_quad`.
   let box_rules = compile_rules("#card::box { background: #222222; }");
   assert!(sync_with(
      Some(Arc::clone(&box_rules)),
      Some(syms),
      false,
      &mut record,
   ));
   assert!(!sync_with(Some(box_rules), Some(syms), false, &mut record));
   assert_eq!(*attached.borrow(), vec![Surface::Quad]);
   assert!(ACTIVE_QUAD.load(Ordering::Acquire));
   assert!(!ACTIVE_SVG.load(Ordering::Acquire));
   assert!(!ACTIVE_IMAGE.load(Ordering::Acquire));
   assert!(!ACTIVE_GLYPH.load(Ordering::Acquire));
   assert!(!paint_glyph_active());

   // Missing symbols clear stale rules instead of retaining an unused `Arc`.
   assert!(sync_with(
      Some(compile_rules("#card::box { background: #222222; }")),
      None,
      false,
      &mut record,
   ));
   assert!(!ACTIVE_QUAD.load(Ordering::Acquire));
   assert!(
      RULES
         .read()
         .unwrap_or_else(PoisonError::into_inner)
         .is_none()
   );

   assert!(!sync_with(None, Some(syms), false, &mut record));
   assert_eq!(*attached.borrow(), vec![Surface::Quad]);
   assert!(!ACTIVE_QUAD.load(Ordering::Acquire));
}

#[test]
fn off_ui_thread_defers_attach_until_ui_thread_retry() {
   let _guard = TestGuard::acquire();

   let syms = sample_syms();
   let rules = compile_rules("#card::box { background: #222222; }");
   let attached = std::cell::RefCell::new(Vec::new());
   let mut record = |surface: Surface, _addr: usize, _detour: usize, slot: &AtomicUsize| {
      attached.borrow_mut().push(surface);
      slot.store(0xDEAD_BEEF, Ordering::Release);
      Ok(())
   };

   assert!(!sync_with(
      Some(Arc::clone(&rules)),
      Some(syms),
      true,
      &mut record
   ));
   assert!(attached.borrow().is_empty());
   assert!(!ACTIVE_QUAD.load(Ordering::Acquire));
   assert!(ATTACH_DEFERRED.load(Ordering::Acquire));

   assert!(sync_with(Some(rules), Some(syms), false, &mut record));
   assert_eq!(*attached.borrow(), vec![Surface::Quad]);
   assert!(ACTIVE_QUAD.load(Ordering::Acquire));
   assert!(!ATTACH_DEFERRED.load(Ordering::Acquire));

   // Clearing rules while deferred clears the pending flag and deactivates
   // active surfaces so `on_ui_thread` drains cleanly without attaching.
   ATTACH_DEFERRED.store(true, Ordering::Release);
   store_rules(None);
   assert!(on_ui_thread());
   assert!(!ATTACH_DEFERRED.load(Ordering::Acquire));
   assert!(!ACTIVE_QUAD.load(Ordering::Acquire));
   assert!(!on_ui_thread());
}

#[test]
fn paint_glyph_handled_tracks_deferred_and_poisoned_states() {
   let _guard = TestGuard::acquire();
   let syms = sample_syms();
   let text_rules = compile_rules("#text-box::text { color: #0000ff; }");
   let box_rules = compile_rules("#card::box { background: #222222; }");

   assert!(!paint_glyph_handled());
   store_syms(syms);
   store_rules(Some(Arc::clone(&text_rules)));
   ATTACH_DEFERRED.store(true, Ordering::Release);

   #[cfg(all(
      not(target_os = "windows"),
      not(all(target_os = "macos", target_arch = "x86_64"))
   ))]
   assert!(paint_glyph_handled());
   #[cfg(any(
      target_os = "windows",
      all(target_os = "macos", target_arch = "x86_64")
   ))]
   assert!(!paint_glyph_handled());

   // Non-text rules do not report `paint_glyph` as handled.
   store_rules(Some(box_rules));
   assert!(!paint_glyph_handled());

   // Missing `paint_glyph` symbol returns `false`.
   store_rules(Some(Arc::clone(&text_rules)));
   let mut no_glyph = syms;
   no_glyph.paint_glyph = None;
   store_syms(no_glyph);
   assert!(!paint_glyph_handled());

   // Poisoned breaker returns `false` even when `ACTIVE_GLYPH` is set.
   store_syms(syms);
   ACTIVE_GLYPH.store(true, Ordering::Release);
   POISONED.store(true, Ordering::Release);
   assert!(!paint_glyph_handled());
}

#[test]
fn colored_pseudo_tail_skips_glyph_but_not_other_surfaces() {
   let _guard = TestGuard::acquire();
   init(0x10_0000, &sample_sigs(), 0x40);
   install_fake_origs();
   let rules = compile_rules(
      "#card::icon { color: #ff0000; }
       #card::image { border-top-left-radius: 16px; }
       #card::box { background: #00ff00; }
       #text-box::text { color: #0000ff; }",
   );
   store_rules(Some(rules));
   for surface in Surface::ALL {
      surface.spec().1.store(true, Ordering::Release);
   }

   let orig_color = [0.1f32, 0.2, 0.3, 0.9];
   let orig_radii = [1.0f32, 2.0, 3.0, 4.0];
   let orig_quad = make_quad(0, [0.2, 0.2, 0.2, 1.0]);
   let pseudo_plain = format!("{}before", crate::gpui::THEME_PSEUDO_ID_PREFIX);
   let pseudo_colored = format!("{}after-colored", crate::gpui::THEME_PSEUDO_ID_PREFIX);

   let mut colored_text_win =
      build_test_window(&["root", "text-box", &pseudo_colored], 1.0, 16.0, 16.0);
   let mut plain_text_win =
      build_test_window(&["root", "text-box", &pseudo_plain], 1.0, 16.0, 16.0);
   let mut colored_card_win =
      build_test_window(&["root", "card", &pseudo_colored], 1.0, 16.0, 16.0);

   // SAFETY: fake originals inspect pointers synchronously during each call.
   unsafe {
      paint_glyph_detour(
         colored_text_win.as_mut_ptr().cast(),
         0.0,
         0.0,
         1,
         1,
         14.0,
         &orig_color,
      );
      assert_eq!(SEEN_COLOR.get(), orig_color);

      paint_glyph_detour(
         plain_text_win.as_mut_ptr().cast(),
         0.0,
         0.0,
         1,
         1,
         14.0,
         &orig_color,
      );
      assert_eq!(
         SEEN_COLOR.get(),
         Color::rgba(0x00, 0x00, 0xFF, 0xFF).to_hsla_f32()
      );

      paint_svg_detour(
         colored_card_win.as_mut_ptr().cast(),
         std::ptr::null(),
         std::ptr::null(),
         std::ptr::null(),
         0,
         std::ptr::null(),
         std::ptr::null(),
         &orig_color,
         std::ptr::null_mut(),
      );
      assert_eq!(
         SEEN_COLOR.get(),
         Color::rgba(0xFF, 0x00, 0x00, 0xFF).to_hsla_f32()
      );

      paint_image_detour(
         colored_card_win.as_mut_ptr().cast(),
         std::ptr::null(),
         std::ptr::null(),
         &orig_radii,
         std::ptr::null(),
         0,
         0,
      );
      assert_eq!(SEEN_RADII.get(), [16.0, 2.0, 3.0, 4.0]);

      paint_quad_detour(colored_card_win.as_mut_ptr().cast(), orig_quad.as_ptr());
      assert_eq!(
         read_f32x4_at(&SEEN_QUAD.get(), 0x0C),
         Color::rgba(0x00, 0xFF, 0x00, 0xFF).to_hsla_f32()
      );
   }
}

thread_local! {
   static SEEN_COLOR: Cell<[f32; 4]> = const { Cell::new([0.0; 4]) };
   static SEEN_RADII: Cell<[f32; 4]> = const { Cell::new([0.0; 4]) };
   static SEEN_QUAD: Cell<[u8; quad::PAINT_QUAD_SIZE]> =
      const { Cell::new([0u8; quad::PAINT_QUAD_SIZE]) };
   static SEEN_QUAD_ALIGNED: Cell<bool> = const { Cell::new(false) };
   static SEEN_OPACITY: Cell<f32> = const { Cell::new(0.0) };
   static SEEN_GLYPH_ARGS: Cell<(usize, u32, f32)> = const { Cell::new((0, 0, 0.0)) };
}

unsafe extern "C-unwind" fn fake_orig_svg(
   _w: *mut c_void,
   _b: *const [f32; 4],
   _p: *const u8,
   _dp: *const u8,
   _dl: usize,
   _t: *const [f32; 6],
   _tile: *const c_void,
   color: *const [f32; 4],
   _app: *mut c_void,
) -> usize {
   SEEN_COLOR.set(unsafe { *color });
   7
}

unsafe extern "C-unwind" fn fake_orig_image(
   w: *mut c_void,
   _b: *const [f32; 4],
   _ib: *const [f32; 4],
   radii: *const [f32; 4],
   _d: *const c_void,
   _fi: usize,
   _g: u8,
) -> usize {
   SEEN_RADII.set(unsafe { *radii });
   SEEN_OPACITY.set(unsafe { w.cast::<u8>().add(0x20).cast::<f32>().read_unaligned() });
   8
}

unsafe extern "C-unwind" fn fake_orig_quad(w: *mut c_void, q: *const u8) {
   SEEN_QUAD_ALIGNED.set((q as usize).is_multiple_of(4));
   SEEN_QUAD.set(unsafe { q.cast::<[u8; quad::PAINT_QUAD_SIZE]>().read_unaligned() });
   SEEN_OPACITY.set(unsafe { w.cast::<u8>().add(0x20).cast::<f32>().read_unaligned() });
}

unsafe extern "C-unwind" fn fake_orig_glyph(
   _w: *mut c_void,
   _ox: f32,
   _oy: f32,
   fid: usize,
   gid: u32,
   fs: f32,
   color: *const [f32; 4],
) -> usize {
   SEEN_GLYPH_ARGS.set((fid, gid, fs));
   SEEN_COLOR.set(unsafe { *color });
   9
}

#[test]
fn detours_apply_overrides_without_mutating_caller_inputs() {
   let _guard = TestGuard::acquire();
   init(0x10_0000, &sample_sigs(), 0x40);
   install_fake_origs();
   let rules = compile_rules(
      "#card::icon { color: #ff0000; }
       #card::image { border-top-left-radius: 16px; opacity: 0.5; }
       #card::box { background: #00ff00; opacity: 0.25; }
       #hover-btn { color: #ff0000; }
       #hover-btn:hover { color: #00ff00; }
       #text-box::text { color: #0000ff; }",
   );
   store_rules(Some(rules));
   for surface in Surface::ALL {
      surface.spec().1.store(true, Ordering::Release);
   }

   let orig_color = [0.1f32, 0.2, 0.3, 0.9];
   let orig_radii = [1.0f32, 2.0, 3.0, 4.0];
   let orig_quad = make_quad(0, [0.2, 0.2, 0.2, 1.0]);
   // Offset by +1 byte inside an aligned buffer to prove the detour's stack
   // copy forwarded to `paint_quad` is 4-byte aligned.
   #[repr(C, align(4))]
   struct Pad([u8; quad::PAINT_QUAD_SIZE + 4]);
   let mut unaligned = Pad([0u8; quad::PAINT_QUAD_SIZE + 4]);
   unaligned.0[1..1 + quad::PAINT_QUAD_SIZE].copy_from_slice(&orig_quad);
   let pseudo = format!("{}after", crate::gpui::THEME_PSEUDO_ID_PREFIX);
   let mut win = build_test_window(&["root", "card", &pseudo], 0.8, 16.0, 32.0);
   // SAFETY: fake originals inspect pointers synchronously during each call.
   unsafe {
      assert_eq!(
         paint_svg_detour(
            win.as_mut_ptr().cast(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            std::ptr::null(),
            std::ptr::null(),
            &orig_color,
            std::ptr::null_mut()
         ),
         7
      );
      assert_eq!(
         SEEN_COLOR.get(),
         Color::rgba(0xFF, 0x00, 0x00, 0xFF).to_hsla_f32()
      );

      assert_eq!(
         paint_image_detour(
            win.as_mut_ptr().cast(),
            std::ptr::null(),
            std::ptr::null(),
            &orig_radii,
            std::ptr::null(),
            0,
            0
         ),
         8
      );
      assert_eq!(SEEN_RADII.get(), [32.0, 2.0, 3.0, 4.0]);
      assert!((SEEN_OPACITY.get() - 0.4).abs() < 1.0e-6);
      assert!((read_f32_at(&win, 0x20) - 0.8).abs() < 1.0e-6);

      paint_quad_detour(win.as_mut_ptr().cast(), unaligned.0[1..].as_ptr());
      assert!(SEEN_QUAD_ALIGNED.get());
      assert_eq!(
         read_f32x4_at(&SEEN_QUAD.get(), 0x0C),
         Color::rgba(0x00, 0xFF, 0x00, 0xFF).to_hsla_f32()
      );
      assert!((SEEN_OPACITY.get() - 0.2).abs() < 1.0e-6);
      assert!((read_f32_at(&win, 0x20) - 0.8).abs() < 1.0e-6);
      assert_eq!(unaligned.0[1 + 0x1C..1 + 0x4C], [0xAA; 0x30]);

      let mut hover_win = build_test_window(&["root", "hover-btn"], 1.0, 16.0, 16.0);
      assert_eq!(
         paint_glyph_detour(
            hover_win.as_mut_ptr().cast(),
            0.0,
            0.0,
            1,
            42,
            14.0,
            &orig_color
         ),
         9
      );
      assert_eq!(SEEN_GLYPH_ARGS.get(), (1, 42, 14.0));
      assert_eq!(SEEN_COLOR.get(), orig_color);

      let mut text_win = build_test_window(&["root", "text-box", &pseudo], 1.0, 16.0, 16.0);
      assert_eq!(
         paint_glyph_detour(
            text_win.as_mut_ptr().cast(),
            0.0,
            0.0,
            7,
            99,
            18.5,
            &orig_color
         ),
         9
      );
      assert_eq!(SEEN_GLYPH_ARGS.get(), (7, 99, 18.5));
      assert_eq!(
         SEEN_COLOR.get(),
         Color::rgba(0x00, 0x00, 0xFF, 0xFF).to_hsla_f32()
      );
   }
   assert_eq!(orig_color, [0.1f32, 0.2, 0.3, 0.9]);
   assert_eq!(orig_radii, [1.0f32, 2.0, 3.0, 4.0]);
}

/// The hue, saturation, lightness and alpha `paint_quad` got in the end.
fn quad_after_detour(window: &mut [u8; 0x600], quad: &[u8; quad::PAINT_QUAD_SIZE]) -> [f32; 4] {
   // SAFETY: `window` has the layout of `sample_syms` and `quad` is whole.
   unsafe { paint_quad_detour(window.as_mut_ptr().cast(), quad.as_ptr()) };
   read_f32x4_at(&SEEN_QUAD.get(), 0x0C)
}

#[test]
fn quad_detour_lets_the_wallpaper_through_in_its_window_only() {
   let _guard = TestGuard::acquire();
   let _turn = backdrop::WINDOW_TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   store_syms(sample_syms());
   ORIG_PAINT_QUAD.store(fake_orig_quad as *const () as usize, Ordering::Release);
   let mark = f32::from(phencord_themes::BACKDROP_MARKS[1].1) / 255.0;
   let mut pane = make_quad(quad::FILL_SOLID_TAG, [0.6, 0.1, 0.2, mark]);
   write_f32x4_at(&mut pane, 0x4C, [375.0, 34.0, 905.0, 766.0]);
   let frame = ["workspace", "app-body", "pane"];
   let mut main = build_test_window(&frame, 1.0, 16.0, 16.0);
   let mut other = build_test_window(&frame, 1.0, 16.0, 16.0);
   let mut menu = build_test_window(&["workspace", "menu"], 1.0, 16.0, 16.0);
   let marked = [0.6, 0.1, 0.2, mark];

   backdrop::show_in(0);
   backdrop::set_opacity(0.72);
   assert_eq!(quad_after_detour(&mut main, &pane), marked);
   backdrop::show_in(main.as_ptr() as usize);
   let [h, s, l, alpha] = quad_after_detour(&mut main, &pane);
   assert_eq!([h, s, l], [0.6, 0.1, 0.2]);
   assert!(alpha > 0.2 && alpha < 0.4, "{alpha}");
   assert_eq!(quad_after_detour(&mut other, &pane), marked);
   assert_eq!(read_f32_at(&pane, 0x18), mark, "Discord's own copy");
   backdrop::set_opacity(1.0);
   assert_eq!(quad_after_detour(&mut main, &pane)[3], 1.0);

   // What a theme paints over a background stays as the theme wants it.
   backdrop::set_opacity(0.72);
   store_rules(Some(compile_rules("#pane::box { background: #00ff00; }")));
   ACTIVE_QUAD.store(true, Ordering::Release);
   assert_eq!(
      quad_after_detour(&mut main, &pane),
      Color::rgba(0x00, 0xFF, 0x00, 0xFF).to_hsla_f32()
   );
   ACTIVE_QUAD.store(false, Ordering::Release);

   backdrop::show_in(menu.as_ptr() as usize);
   assert_eq!(quad_after_detour(&mut menu, &pane)[3], 1.0);
   // Without the path nothing tells the main screen from a menu.
   let window_mark = f32::from(phencord_themes::BACKDROP_MARKS[0].1) / 255.0;
   let mut behind = make_quad(quad::FILL_SOLID_TAG, [0.6, 0.1, 0.2, window_mark]);
   write_f32x4_at(&mut behind, 0x4C, [0.0, 0.0, 1280.0, 800.0]);
   backdrop::show_in(main.as_ptr() as usize);
   assert_eq!(quad_after_detour(&mut main, &behind)[3], 0.0);
   *SYMS.write().unwrap() = None;
   assert_eq!(quad_after_detour(&mut main, &behind)[3], 1.0);
   backdrop::show_in(0);
}

#[test]
fn the_wallpaper_attaches_the_quad_hook_once_and_without_rules() {
   let _guard = TestGuard::acquire();
   let never = |_: usize, _: usize, _: &AtomicUsize| panic!("attached");
   assert_eq!(
      attach_for_backdrop_with(never),
      QuadHook::Missing,
      "no address in this build"
   );

   store_syms(sample_syms());
   let busy = |addr: usize, _: usize, _: &AtomicUsize| Err(HookError::Busy { addr });
   for _ in 0..2 {
      assert_eq!(attach_for_backdrop_with(busy), QuadHook::Busy);
      assert!(!is_poisoned(), "a busy function is not a broken one");
   }

   let attached = attach_for_backdrop_with(|addr, detour, slot| {
      assert_eq!(Some(addr), sample_syms().paint_quad);
      assert_eq!(detour, paint_quad_detour as *const () as usize);
      slot.store(0x1234, Ordering::Release);
      Ok(())
   });
   assert_eq!(attached, QuadHook::Attached);
   assert!(
      !ACTIVE_QUAD.load(Ordering::Acquire),
      "no element rules came with it"
   );
   assert_eq!(attach_for_backdrop_with(never), QuadHook::Attached);

   ORIG_PAINT_QUAD.store(0, Ordering::Release);
   let denied = |addr: usize, _: usize, _: &AtomicUsize| Err(HookError::InvalidTarget { addr });
   assert_eq!(attach_for_backdrop_with(denied), QuadHook::Missing);
   assert!(is_poisoned());
   assert_eq!(
      attach_for_backdrop_with(never),
      QuadHook::Missing,
      "not tried again"
   );
}

#[test]
fn panic_breaker_disables_detours_and_preserves_caller_color() {
   let _guard = TestGuard::acquire();

   init(0x10_0000, &sample_sigs(), 0x40);
   install_fake_origs();
   let matching_rules = compile_rules(
      "#card::icon { color: #ff0000; }
       #card::image { border-top-left-radius: 16px; opacity: 0.5; }
       #card::box { background: #00ff00; opacity: 0.25; }
       #text-box::text { color: #0000ff; }",
   );
   store_rules(Some(matching_rules));
   for surface in Surface::ALL {
      surface.spec().1.store(true, Ordering::Release);
   }
   POISONED.store(true, Ordering::Release);

   // MP10: `paint_glyph_active` must return `false` when `POISONED` even if
   // `ACTIVE_GLYPH` is still `true`.
   assert!(is_poisoned());
   assert!(!paint_glyph_active());

   let orig_color = [0.1f32, 0.2, 0.3, 0.9];
   let orig_radii = [1.0f32, 2.0, 3.0, 4.0];
   let orig_quad = make_quad(0, [0.2, 0.2, 0.2, 1.0]);
   let mut win = build_test_window(&["root", "card"], 0.8, 16.0, 32.0);
   let mut text_win = build_test_window(&["root", "text-box"], 1.0, 16.0, 16.0);

   // MP9: `surface_enabled` and every detour must ignore matching rules and
   // `ACTIVE_* == true` while `POISONED == true`.
   for surface in Surface::ALL {
      assert!(!surface_enabled(
         surface.spec().1,
         win.as_ptr().cast(),
         true
      ));
   }
   // SAFETY: fake originals inspect pointers synchronously during each call.
   unsafe {
      assert_eq!(
         paint_svg_detour(
            win.as_mut_ptr().cast(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            std::ptr::null(),
            std::ptr::null(),
            &orig_color,
            std::ptr::null_mut()
         ),
         7
      );
      assert_eq!(SEEN_COLOR.get(), orig_color);

      assert_eq!(
         paint_image_detour(
            win.as_mut_ptr().cast(),
            std::ptr::null(),
            std::ptr::null(),
            &orig_radii,
            std::ptr::null(),
            0,
            0
         ),
         8
      );
      assert_eq!(SEEN_RADII.get(), orig_radii);
      assert!((SEEN_OPACITY.get() - 0.8).abs() < 1.0e-6);

      paint_quad_detour(win.as_mut_ptr().cast(), orig_quad.as_ptr());
      assert_eq!(SEEN_QUAD.get(), orig_quad);
      assert!((SEEN_OPACITY.get() - 0.8).abs() < 1.0e-6);

      assert_eq!(
         paint_glyph_detour(
            text_win.as_mut_ptr().cast(),
            0.0,
            0.0,
            1,
            42,
            14.0,
            &orig_color
         ),
         9
      );
      assert_eq!(SEEN_COLOR.get(), orig_color);
   }

   // MP9b: `sync_with` with valid `syms` must refuse to attach and clear
   // `RULES` while `POISONED == true`.
   ORIG_PAINT_QUAD.store(0, Ordering::Release);
   let mut calls = 0usize;
   sync_with(
      Some(compile_rules("#card::box { background: #222222; }")),
      Some(sample_syms()),
      false,
      |_, _, _, _| {
         calls += 1;
         Ok(())
      },
   );
   assert_eq!(calls, 0);
   assert!(!ACTIVE_QUAD.load(Ordering::Acquire));
   assert!(
      RULES
         .read()
         .unwrap_or_else(PoisonError::into_inner)
         .is_none()
   );

   // `trip_breaker` clears all active flags and records health failure.
   POISONED.store(false, Ordering::Release);
   ACTIVE_SVG.store(true, Ordering::Release);
   ACTIVE_GLYPH.store(true, Ordering::Release);
   trip_breaker("unit test failure");
   assert!(is_poisoned());
   assert!(!ACTIVE_SVG.load(Ordering::Acquire));
   assert!(!ACTIVE_GLYPH.load(Ordering::Acquire));
   assert!(!paint_glyph_active());
}
