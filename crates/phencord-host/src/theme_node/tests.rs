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
      PoisonError,
      atomic::{
         AtomicUsize,
         Ordering,
      },
   },
};

use phencord_common::health;
use phencord_sigscan::{
   ResolvedStyleOffsets,
   StyleOffsets,
};
use phencord_themes::{
   AlignVal,
   Color,
   CornerRadii,
   EdgeLengths,
   ElementRules,
   ElementStyle,
   FlexDir,
   FlexWrapVal,
   JustifyVal,
   LengthVal,
   OverflowVal,
   PositionVal,
   ThemeMode,
   parse_theme_sheet,
};

use super::{
   ACTIVE_NODE,
   ACTIVE_SVG,
   ATTACH_DEFERRED,
   AlignedStyleCopy,
   CURRENT_WINDOW,
   NodeSyms,
   ORIG_DIV_CHILDREN_LAYOUT,
   ORIG_DIV_EMIT_LAYOUT,
   ORIG_SVG_REQUEST_LAYOUT,
   ORIG_TAFFY_REQUEST_LAYOUT,
   POISONED,
   RULES,
   SKIP_DIV_TAFFY,
   SYMS,
   SkipGuard,
   div_children_layout_detour,
   div_emit_layout_detour,
   enter_window,
   is_poisoned,
   on_ui_thread,
   on_ui_thread_with,
   resolved_style::{
      DISPLAY_NONE,
      FILL_SOLID_TAG,
      apply_resolved_style,
   },
   store_rules,
   surface_enabled,
   svg_request_layout_detour,
   sync,
   sync_with,
   taffy_request_layout_detour,
   trip_breaker,
   wants_div_window,
};

static TEST_LOCK: Mutex<()> = Mutex::new(());

const STYLE_SIZE: usize = 0x278;
const MOCK_WIN_STACK_OFF: usize = 0x40;
const MOCK_SVG_ELEM_ID_OFF: usize = 0x3C8;
const MOCK_SVG_STYLE_OFF: usize = 0x448;

fn compile_rules(css: &str) -> Arc<ElementRules> {
   let sheet = parse_theme_sheet(
      css,
      "test.theme.css",
      None,
      &std::collections::BTreeMap::new(),
   );
   Arc::new(sheet.for_mode(ThemeMode::Dark).elements.clone())
}

fn verified_resolved_offsets() -> ResolvedStyleOffsets {
   ResolvedStyleOffsets {
      size_bytes:      STYLE_SIZE,
      border_widths:   Some(0x0F8),
      corner_radii:    Some(0x118),
      opacity:         Some(0x138),
      padding:         Some(0x140),
      gap:             Some(0x160),
      background:      Some(0x170),
      inset:           Some(0x1B8),
      size:            Some(0x1D8),
      min_size:        Some(0x1E8),
      max_size:        Some(0x1F8),
      margin:          Some(0x208),
      border_color:    Some(0x240),
      flex_grow:       Some(0x260),
      flex_shrink:     Some(0x264),
      overflow:        Some(0x268),
      position:        Some(0x26D),
      flex_wrap:       Some(0x26E),
      display:         Some(0x26F),
      flex_direction:  Some(0x270),
      align_items:     Some(0x271),
      align_self:      Some(0x272),
      justify_content: Some(0x274),
   }
}

fn mock_style_offsets() -> StyleOffsets {
   StyleOffsets {
      bytes:           0x288,
      font_weight:     0x30,
      font_size:       0x38,
      line_height:     0x58,
      text_color:      0x88,
      flex_grow:       0xF0,
      flex_shrink:     0xF8,
      opacity:         0x100,
      border_widths:   0x110,
      corner_radii:    0x130,
      background:      0x150,
      padding:         0x198,
      gap:             0x1B8,
      inset:           0x1C8,
      size:            0x1E8,
      min_size:        0x1F8,
      max_size:        0x208,
      margin:          0x218,
      border_color:    0x250,
      overflow:        0x270,
      position:        0x275,
      flex_wrap:       0x276,
      display:         Some(0x277),
      flex_direction:  Some(0x278),
      align_items:     0x279,
      align_self:      Some(0x27A),
      justify_content: 0x27C,
      mouse_cursor:    0x27D,
   }
}

fn mock_syms() -> NodeSyms {
   NodeSyms {
      taffy_request_layout: Some(0x1000),
      div_emit_layout:      Some(0x2000),
      div_children_layout:  Some(0x3000),
      resolved_style:       Some(verified_resolved_offsets()),
      svg_request_layout:   Some(0x4000),
      style_offsets:        Some(mock_style_offsets()),
      window_id_stack_off:  Some(MOCK_WIN_STACK_OFF),
      element_id_off:       MOCK_SVG_ELEM_ID_OFF,
      style_off:            MOCK_SVG_STYLE_OFF,
   }
}

fn ensure_test_syms() {
   let _ = SYMS.set(mock_syms());
}

fn reset_state() {
   POISONED.store(false, Ordering::Release);
   ATTACH_DEFERRED.store(false, Ordering::Release);
   ACTIVE_NODE.store(false, Ordering::Release);
   ACTIVE_SVG.store(false, Ordering::Release);
   ORIG_DIV_EMIT_LAYOUT.store(0, Ordering::Release);
   ORIG_DIV_CHILDREN_LAYOUT.store(0, Ordering::Release);
   ORIG_TAFFY_REQUEST_LAYOUT.store(0, Ordering::Release);
   ORIG_SVG_REQUEST_LAYOUT.store(0, Ordering::Release);
   SKIP_DIV_TAFFY.with(|cell| cell.set(false));
   store_rules(None);
}

fn shared_static(s: &str) -> [u64; 3] {
   [0x18, s.as_ptr() as u64, s.len() as u64]
}

fn make_name_id(name: &str) -> [u64; 5] {
   let ss = shared_static(name);
   [2, ss[0], ss[1], ss[2], 0]
}

fn build_test_window(names: &[&str]) -> [u8; 0x600] {
   let mut window = [0u8; 0x600];
   for (i, name) in names.iter().enumerate() {
      let entry = make_name_id(name);
      let start = MOCK_WIN_STACK_OFF + i * 0x28;
      for (w, val) in entry.iter().enumerate() {
         let off = start + w * 8;
         window[off..off + 8].copy_from_slice(&val.to_ne_bytes());
      }
   }
   let cap_off = MOCK_WIN_STACK_OFF + 32 * 0x28;
   window[cap_off..cap_off + 8].copy_from_slice(&names.len().to_ne_bytes());
   window
}

fn read_u32(buf: &[u8], off: usize) -> u32 {
   u32::from_ne_bytes(buf[off..off + 4].try_into().unwrap())
}

fn read_f32(buf: &[u8], off: usize) -> f32 {
   f32::from_ne_bytes(buf[off..off + 4].try_into().unwrap())
}

fn read_len(buf: &[u8], off: usize) -> (u32, f32) {
   (read_u32(buf, off), read_f32(buf, off + 4))
}

fn write_f32x4(buf: &mut [u8], off: usize, vals: [f32; 4]) {
   for (i, v) in vals.into_iter().enumerate() {
      let start = off + i * 4;
      buf[start..start + 4].copy_from_slice(&v.to_ne_bytes());
   }
}

fn read_f32x4(buf: &[u8], off: usize) -> [f32; 4] {
   [
      read_f32(buf, off),
      read_f32(buf, off + 4),
      read_f32(buf, off + 8),
      read_f32(buf, off + 12),
   ]
}

#[test]
fn resolved_style_applies_scalars_enums_and_partial_lengths() {
   let offs = verified_resolved_offsets();
   let mut buf = [0xAAu8; STYLE_SIZE];
   let style = ElementStyle {
      opacity: Some(0.5),
      display_none: true,
      flex_direction: Some(FlexDir::ColumnReverse),
      align_self: Some(AlignVal::Center),
      align_items: Some(AlignVal::Stretch),
      justify_content: Some(JustifyVal::SpaceBetween),
      flex_wrap: Some(FlexWrapVal::Wrap),
      position: Some(PositionVal::Absolute),
      overflow_x: Some(OverflowVal::Hidden),
      overflow_y: Some(OverflowVal::Clip),
      flex_grow: Some(2.0),
      flex_shrink: Some(0.0),
      border_color: Some(Color::rgba(0xFF, 0x00, 0x00, 0xFF)),
      border_widths: EdgeLengths {
         top: Some(LengthVal::DevicePx(2.0)),
         left: Some(LengthVal::Rem(0.25)),
         ..Default::default()
      },
      corner_radii: CornerRadii {
         top_right: Some(LengthVal::DevicePx(8.0)),
         bottom_left: Some(LengthVal::Fraction(0.5)), // invalid for AbsoluteLength
         ..Default::default()
      },
      padding: EdgeLengths {
         right: Some(LengthVal::Fraction(0.1)),
         ..Default::default()
      },
      margin: EdgeLengths {
         bottom: Some(LengthVal::Rem(1.0)),
         ..Default::default()
      },
      inset: EdgeLengths {
         top: Some(LengthVal::DevicePx(4.0)),
         ..Default::default()
      },
      column_gap: Some(LengthVal::DevicePx(6.0)),
      row_gap: Some(LengthVal::Rem(0.5)),
      width: Some(LengthVal::Fraction(1.0)),
      min_height: Some(LengthVal::DevicePx(20.0)),
      max_width: Some(LengthVal::Rem(30.0)),
      ..Default::default()
   };

   assert!(apply_resolved_style(&mut buf, &offs, &style));
   assert_eq!(read_u32(&buf, 0x138), 1);
   assert_eq!(read_f32(&buf, 0x13C), 0.5);
   assert_eq!(buf[0x26F], DISPLAY_NONE);
   assert_eq!(buf[0x270], 3);
   assert_eq!(buf[0x272], 4);
   assert_eq!(buf[0x271], 6);
   assert_eq!(buf[0x274], 6);
   assert_eq!(buf[0x26E], 1);
   assert_eq!(buf[0x26D], 1);
   assert_eq!(buf[0x268], 2);
   assert_eq!(buf[0x269], 1);
   assert_eq!(read_f32(&buf, 0x260), 2.0);
   assert_eq!(read_f32(&buf, 0x264), 0.0);
   assert_eq!(read_u32(&buf, 0x240), 1);
   assert_eq!(
      read_f32x4(&buf, 0x244),
      Color::rgba(0xFF, 0x00, 0x00, 0xFF).to_hsla_f32()
   );

   // Partial edges/corners preserve untouched sentinel bytes.
   assert_eq!(read_len(&buf, 0x0F8), (0, 2.0));
   assert_eq!(buf[0x100..0x110], [0xAA; 16]);
   assert_eq!(read_len(&buf, 0x110), (1, 0.25));
   assert_eq!(buf[0x118..0x120], [0xAA; 8]);
   assert_eq!(read_len(&buf, 0x120), (0, 8.0));
   assert_eq!(buf[0x128..0x138], [0xAA; 16]); // Fraction ignored on corner_radii
   assert_eq!(read_len(&buf, 0x148), (2, 0.1));
   assert_eq!(buf[0x140..0x148], [0xAA; 8]);
   assert_eq!(read_len(&buf, 0x218), (1, 1.0));
   assert_eq!(buf[0x208..0x218], [0xAA; 16]);
   assert_eq!(read_len(&buf, 0x1B8), (0, 4.0));
   assert_eq!(read_len(&buf, 0x160), (0, 6.0));
   assert_eq!(read_len(&buf, 0x168), (1, 0.5));
   assert_eq!(read_len(&buf, 0x1D8), (2, 1.0));
   assert_eq!(buf[0x1E0..0x1E8], [0xAA; 8]);
   assert_eq!(read_len(&buf, 0x1F0), (0, 20.0));
   assert_eq!(read_len(&buf, 0x1F8), (1, 30.0));
}

#[test]
fn resolved_style_background_and_tint_rules_and_fits_in_guard() {
   let offs = verified_resolved_offsets();
   let mut truncated = [0u8; STYLE_SIZE - 1];
   let bg_style = ElementStyle {
      background: Some(Color::rgba(0x11, 0x22, 0x33, 0xFF)),
      ..Default::default()
   };
   assert!(!apply_resolved_style(&mut truncated, &offs, &bg_style));

   // Solid `background` zeroes gradient tail and writes tag 0 + Hsla at +0x08.
   let mut buf = [0u8; STYLE_SIZE];
   buf[0x170 + 0x04..0x170 + 0x08].copy_from_slice(&1u32.to_ne_bytes());
   buf[0x170 + 0x18..0x170 + 0x48].fill(0xCC);
   assert!(apply_resolved_style(&mut buf, &offs, &bg_style));
   assert_eq!(read_u32(&buf, 0x174), FILL_SOLID_TAG);
   assert_eq!(
      read_f32x4(&buf, 0x178),
      Color::rgba(0x11, 0x22, 0x33, 0xFF).to_hsla_f32()
   );
   assert!(buf[0x170 + 0x18..0x170 + 0x48].iter().all(|&b| b == 0));

   // `background-tint` applies on Solid alpha > 0.
   let tint = Color::rgba(0x00, 0xFF, 0x00, 0x80);
   let tint_style = ElementStyle {
      background_tint: Some(tint),
      ..Default::default()
   };
   let mut solid_buf = [0u8; STYLE_SIZE];
   solid_buf[0x174..0x178].copy_from_slice(&FILL_SOLID_TAG.to_ne_bytes());
   write_f32x4(&mut solid_buf, 0x178, [0.1, 0.2, 0.3, 0.5]);
   assert!(apply_resolved_style(&mut solid_buf, &offs, &tint_style));
   let mut expected = tint.to_hsla_f32();
   expected[3] *= 0.5;
   assert_eq!(read_f32x4(&solid_buf, 0x178), expected);

   // `background-tint` skips Solid alpha == 0 and LinearGradient (tag 1).
   let mut zero_a = [0u8; STYLE_SIZE];
   zero_a[0x174..0x178].copy_from_slice(&FILL_SOLID_TAG.to_ne_bytes());
   write_f32x4(&mut zero_a, 0x178, [0.1, 0.2, 0.3, 0.0]);
   assert!(!apply_resolved_style(&mut zero_a, &offs, &tint_style));

   let mut grad = [0u8; STYLE_SIZE];
   grad[0x174..0x178].copy_from_slice(&1u32.to_ne_bytes());
   write_f32x4(&mut grad, 0x178, [0.2, 0.3, 0.4, 1.0]);
   assert!(!apply_resolved_style(&mut grad, &offs, &tint_style));
   assert_eq!(read_u32(&grad, 0x174), 1);
}

#[test]
fn nested_div_skip_guard_styles_nodes_and_skips_divs() {
   let _guard = TEST_LOCK.lock().unwrap();
   ensure_test_syms();
   reset_state();

   thread_local! {
      static SEEN_DISPLAYS: Cell<[u8; 4]> = const { Cell::new([9, 9, 9, 9]) };
      static SEEN_COUNT: Cell<usize> = const { Cell::new(0) };
      static NEST_STEP: Cell<usize> = const { Cell::new(0) };
   }
   SEEN_DISPLAYS.with(|c| c.set([9, 9, 9, 9]));
   SEEN_COUNT.with(|c| c.set(0));
   NEST_STEP.with(|c| c.set(0));

   unsafe extern "C-unwind" fn fake_taffy(
      _engine: *mut c_void,
      _parent_id: usize,
      style: *const u8,
      _children_ptr: *const usize,
      _children_len: usize,
      _rem: f32,
      _scale: f32,
   ) -> usize {
      let disp = unsafe { *style.add(0x26F) };
      let idx = SEEN_COUNT.with(|c| {
         let i = c.get();
         c.set(i + 1);
         i
      });
      SEEN_DISPLAYS.with(|c| {
         let mut arr = c.get();
         arr[idx] = disp;
         c.set(arr);
      });
      idx + 1
   }

   unsafe extern "C-unwind" fn fake_children(out: *mut c_void, ctx: *const c_void) {
      let step = NEST_STEP.with(|c| {
         let s = c.get();
         c.set(s + 1);
         s
      });
      let style = [0u8; STYLE_SIZE];
      if step == 0 {
         // Parent Div children: node A -> nested Div B -> sibling node D.
         unsafe {
            taffy_request_layout_detour(out, 0, style.as_ptr(), std::ptr::null(), 0, 16.0, 1.0);
            div_emit_layout_detour(out, ctx.cast_mut());
            taffy_request_layout_detour(out, 0, style.as_ptr(), std::ptr::null(), 0, 16.0, 1.0);
         }
      }
   }

   unsafe extern "C-unwind" fn fake_emit(env: *mut c_void, win: *mut c_void) -> usize {
      let style = [0u8; STYLE_SIZE];
      unsafe {
         div_children_layout_detour(env, win);
         taffy_request_layout_detour(env, 0, style.as_ptr(), std::ptr::null(), 0, 16.0, 1.0)
      }
   }

   ORIG_TAFFY_REQUEST_LAYOUT.store(fake_taffy as *const () as usize, Ordering::Release);
   ORIG_DIV_CHILDREN_LAYOUT.store(fake_children as *const () as usize, Ordering::Release);
   ORIG_DIV_EMIT_LAYOUT.store(fake_emit as *const () as usize, Ordering::Release);
   store_rules(Some(compile_rules("#host node { display: none; }")));
   ACTIVE_NODE.store(true, Ordering::Release);

   let mut win = build_test_window(&["host"]);
   let _wg = enter_window(win.as_mut_ptr().cast());
   // SAFETY: mock detours accept the synthetic window buffer.
   unsafe { div_emit_layout_detour(std::ptr::null_mut(), win.as_mut_ptr().cast()) };

   // Order: node A (styled=3), nested Div B (skipped=0), sibling node D
   // (styled=3), parent Div (skipped=0).
   assert_eq!(SEEN_COUNT.with(Cell::get), 4);
   assert_eq!(SEEN_DISPLAYS.with(Cell::get), [
      DISPLAY_NONE,
      0,
      DISPLAY_NONE,
      0
   ]);
   reset_state();
}

#[test]
fn svg_request_layout_strips_own_id_and_applies_home_face_rule() {
   let _guard = TEST_LOCK.lock().unwrap();
   ensure_test_syms();
   reset_state();

   unsafe extern "C-unwind" fn fake_svg_orig(
      _win: *mut c_void,
      _gid: *const c_void,
      _app: *mut c_void,
      _svg: *mut u8,
   ) -> usize {
      42
   }

   ORIG_SVG_REQUEST_LAYOUT.store(fake_svg_orig as *const () as usize, Ordering::Release);
   // Direct-child `#home-face > svg` proves BOTH `my-svg` (own ID) AND
   // `phencord-theme-pseudo-before` were stripped from the ancestor stack!
   store_rules(Some(compile_rules("#home-face > svg { display: none; }")));
   ACTIVE_SVG.store(true, Ordering::Release);

   let mut win = build_test_window(&["home-face", "phencord-theme-pseudo-before", "my-svg"]);
   let mut base_style = [0xFFu8; 0x288];
   let mut svg = [0u8; 0x460];
   let own_id = make_name_id("my-svg");
   for (w, val) in own_id.iter().enumerate() {
      let off = MOCK_SVG_ELEM_ID_OFF + w * 8;
      svg[off..off + 8].copy_from_slice(&val.to_ne_bytes());
   }
   let base_ptr = base_style.as_mut_ptr() as usize;
   svg[MOCK_SVG_STYLE_OFF..MOCK_SVG_STYLE_OFF + 8].copy_from_slice(&base_ptr.to_ne_bytes());

   // SAFETY: synthetic window and svg buffers match `mock_syms()`.
   let ret = unsafe {
      svg_request_layout_detour(
         win.as_mut_ptr().cast(),
         std::ptr::null(),
         std::ptr::null_mut(),
         svg.as_mut_ptr(),
      )
   };
   assert_eq!(ret, 42);
   assert_eq!(base_style[0x277], DISPLAY_NONE);
   reset_state();
}

#[test]
fn per_surface_lazy_gating_and_poison_breaker() {
   let _guard = TEST_LOCK.lock().unwrap();
   ensure_test_syms();
   reset_state();

   let syms = Some(mock_syms());
   let attached = std::cell::RefCell::new(Vec::new());
   let mut attach = |name: &'static str, _addr: usize, _detour: usize, orig: &AtomicUsize| {
      attached.borrow_mut().push(name);
      orig.store(0xDEAD, Ordering::Release);
      Ok(())
   };

   // Missing `div_children_layout` attaches zero node hooks (no Div
   // double-apply).
   let mut incomplete = mock_syms();
   incomplete.div_children_layout = None;
   sync_with(
      Some(compile_rules("#x node { padding: 4px; }")),
      Some(incomplete),
      false,
      &mut attach,
   );
   assert!(attached.borrow().is_empty());
   assert!(!ACTIVE_NODE.load(Ordering::Acquire));

   // Token-only theme attaches 0 hooks.
   sync_with(
      Some(compile_rules(":root { --a: #fff; }")),
      syms,
      false,
      &mut attach,
   );
   assert!(attached.borrow().is_empty());
   assert!(!ACTIVE_NODE.load(Ordering::Acquire));
   assert!(!ACTIVE_SVG.load(Ordering::Acquire));

   // `node`-only theme attaches ONLY the 3 `node` hooks (0 `svg`).
   sync_with(
      Some(compile_rules("#x node { padding: 4px; }")),
      syms,
      false,
      &mut attach,
   );
   assert_eq!(*attached.borrow(), vec![
      "div_emit_layout",
      "div_children_layout",
      "taffy_request_layout"
   ]);
   assert!(ACTIVE_NODE.load(Ordering::Acquire));
   assert!(!ACTIVE_SVG.load(Ordering::Acquire));

   // Switching to `svg`-only theme clears ACTIVE_NODE and attaches ONLY `Svg`.
   attached.borrow_mut().clear();
   sync_with(
      Some(compile_rules("#home-face svg { display: none; }")),
      syms,
      false,
      &mut attach,
   );
   assert_eq!(*attached.borrow(), vec!["svg_request_layout"]);
   assert!(!ACTIVE_NODE.load(Ordering::Acquire));
   assert!(ACTIVE_SVG.load(Ordering::Acquire));

   // Poison breaker disables both surfaces and blocks further attaches even
   // when ORIG slots are 0 or ACTIVE_* is manually forced true.
   trip_breaker("synthetic node panic");
   assert!(is_poisoned());
   assert!(!ACTIVE_NODE.load(Ordering::Acquire));
   assert!(!ACTIVE_SVG.load(Ordering::Acquire));
   assert!(health::snapshot().subsystems.contains_key("element_rules"));

   ORIG_DIV_EMIT_LAYOUT.store(0, Ordering::Release);
   ORIG_DIV_CHILDREN_LAYOUT.store(0, Ordering::Release);
   ORIG_TAFFY_REQUEST_LAYOUT.store(0, Ordering::Release);
   ORIG_SVG_REQUEST_LAYOUT.store(0, Ordering::Release);
   ACTIVE_NODE.store(true, Ordering::Release);
   ACTIVE_SVG.store(true, Ordering::Release);
   assert!(!surface_enabled(&ACTIVE_NODE, true));
   assert!(!surface_enabled(&ACTIVE_SVG, true));

   attached.borrow_mut().clear();
   sync_with(
      Some(compile_rules("#x node { padding: 4px; }")),
      syms,
      false,
      &mut attach,
   );
   assert!(attached.borrow().is_empty());
   assert!(!ACTIVE_NODE.load(Ordering::Acquire));
   assert!(RULES.read().unwrap().is_none());

   // Verify WindowGuard nesting & SkipGuard restore when entered with
   // SKIP_DIV_TAFFY == true.
   let outer_w = 0x1000usize as *mut c_void;
   let inner_w = 0x2000usize as *mut c_void;
   {
      let _w1 = enter_window(outer_w);
      assert_eq!(CURRENT_WINDOW.get(), outer_w);
      {
         let _w2 = enter_window(inner_w);
         assert_eq!(CURRENT_WINDOW.get(), inner_w);
      }
      assert_eq!(CURRENT_WINDOW.get(), outer_w);
   }
   assert!(CURRENT_WINDOW.get().is_null());

   SKIP_DIV_TAFFY.with(|f| f.set(true));
   {
      let prev = SKIP_DIV_TAFFY.with(|c| c.replace(false));
      let _sg = SkipGuard { prev };
      assert!(!SKIP_DIV_TAFFY.with(std::cell::Cell::get));
   }
   assert!(SKIP_DIV_TAFFY.with(std::cell::Cell::get));
   SKIP_DIV_TAFFY.with(|f| f.set(false));
   reset_state();
}

#[test]
fn style_copy_is_8_byte_aligned_and_attach_defers_until_ui_thread() {
   assert!(std::mem::align_of::<AlignedStyleCopy>() >= 8);

   let _guard = TEST_LOCK.lock().unwrap();
   ensure_test_syms();
   reset_state();

   let syms = Some(mock_syms());
   let attached = std::cell::RefCell::new(Vec::new());
   let mut attach = |name: &'static str, _addr: usize, _detour: usize, orig: &AtomicUsize| {
      attached.borrow_mut().push(name);
      orig.store(0xDEAD, Ordering::Release);
      Ok(())
   };

   // Off UI thread: defer all unattached hooks without patching.
   sync_with(
      Some(compile_rules("#x node { padding: 4px; }")),
      syms,
      true,
      &mut attach,
   );
   assert!(attached.borrow().is_empty());
   assert!(!ACTIVE_NODE.load(Ordering::Acquire));
   assert!(ATTACH_DEFERRED.load(Ordering::Acquire));

   // Draining on the UI thread attaches once and activates the surface.
   on_ui_thread_with(|rules| sync_with(rules, syms, false, &mut attach));
   assert!(!ATTACH_DEFERRED.load(Ordering::Acquire));
   assert_eq!(*attached.borrow(), vec![
      "div_emit_layout",
      "div_children_layout",
      "taffy_request_layout"
   ]);
   assert!(ACTIVE_NODE.load(Ordering::Acquire));

   attached.borrow_mut().clear();
   on_ui_thread_with(|rules| sync_with(rules, syms, false, &mut attach));
   assert!(attached.borrow().is_empty());

   // Clearing rules cancels a pending deferred attach.
   sync_with(
      Some(compile_rules("#home-face svg { display: none; }")),
      syms,
      true,
      &mut attach,
   );
   assert!(ATTACH_DEFERRED.load(Ordering::Acquire));
   assert!(!ACTIVE_SVG.load(Ordering::Acquire));
   sync_with(None, syms, true, &mut attach);
   assert!(!ATTACH_DEFERRED.load(Ordering::Acquire));
   on_ui_thread_with(|rules| sync_with(rules, syms, false, &mut attach));
   assert!(attached.borrow().is_empty());

   // Poison breaker clears any pending deferred flag.
   sync_with(
      Some(compile_rules("#home-face svg { display: none; }")),
      syms,
      true,
      &mut attach,
   );
   assert!(ATTACH_DEFERRED.load(Ordering::Acquire));
   trip_breaker("synthetic defer panic");
   assert!(!ATTACH_DEFERRED.load(Ordering::Acquire));
   reset_state();
}

#[test]
fn div_emit_layout_skip_guard_clears_and_restores_across_calls_and_unwind() {
   let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   struct ResetGuard;
   impl Drop for ResetGuard {
      fn drop(&mut self) {
         reset_state();
      }
   }
   let _reset = ResetGuard;
   ensure_test_syms();
   reset_state();

   thread_local! {
      static SEEN_INSIDE: Cell<Option<bool>> = const { Cell::new(None) };
   }
   unsafe extern "C-unwind" fn fake_emit_check_skip(_env: *mut c_void, _win: *mut c_void) -> usize {
      SEEN_INSIDE.with(|c| c.set(Some(SKIP_DIV_TAFFY.with(Cell::get))));
      7
   }
   unsafe extern "C-unwind" fn fake_emit_toggle_and_panic(
      _env: *mut c_void,
      _win: *mut c_void,
   ) -> usize {
      ACTIVE_NODE.store(true, Ordering::Release);
      SKIP_DIV_TAFFY.with(|c| c.set(true));
      panic!("synthetic mid-frame unwind");
   }

   // Active path clears SKIP_DIV_TAFFY inside orig and restores `true` after.
   SEEN_INSIDE.with(|c| c.set(None));
   ORIG_DIV_EMIT_LAYOUT.store(
      fake_emit_check_skip as *const () as usize,
      Ordering::Release,
   );
   ACTIVE_NODE.store(true, Ordering::Release);
   SKIP_DIV_TAFFY.with(|c| c.set(true));
   // SAFETY: fake_emit_check_skip ignores both pointers.
   let ret = unsafe { div_emit_layout_detour(std::ptr::null_mut(), std::ptr::null_mut()) };
   assert_eq!(ret, 7);
   assert_eq!(SEEN_INSIDE.with(Cell::get), Some(false));
   assert!(SKIP_DIV_TAFFY.with(Cell::get));

   // Inactive path preserves caller's `true` inside orig and restores on exit.
   SEEN_INSIDE.with(|c| c.set(None));
   ACTIVE_NODE.store(false, Ordering::Release);
   // SAFETY: fake_emit_check_skip ignores both pointers.
   unsafe { div_emit_layout_detour(std::ptr::null_mut(), std::ptr::null_mut()) };
   assert_eq!(SEEN_INSIDE.with(Cell::get), Some(true));
   assert!(SKIP_DIV_TAFFY.with(Cell::get));

   // Mid-frame false -> true toggle plus unwind must not leak `true`.
   ORIG_DIV_EMIT_LAYOUT.store(
      fake_emit_toggle_and_panic as *const () as usize,
      Ordering::Release,
   );
   ACTIVE_NODE.store(false, Ordering::Release);
   SKIP_DIV_TAFFY.with(|c| c.set(false));
   // SAFETY: fake_emit_toggle_and_panic unwinds cleanly across C-unwind.
   let res = catch_unwind(AssertUnwindSafe(|| unsafe {
      div_emit_layout_detour(std::ptr::null_mut(), std::ptr::null_mut())
   }));
   assert!(res.is_err());
   assert!(!SKIP_DIV_TAFFY.with(Cell::get));
}

#[test]
fn wants_div_window_respects_platform_surface_and_breaker() {
   let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   ensure_test_syms();
   reset_state();

   #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
   {
      ACTIVE_NODE.store(true, Ordering::Release);
      ATTACH_DEFERRED.store(true, Ordering::Release);
      store_rules(Some(compile_rules("#x node { padding: 4px; }")));
      assert!(!wants_div_window());
   }

   #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
   {
      assert!(!wants_div_window());

      ACTIVE_NODE.store(true, Ordering::Release);
      assert!(wants_div_window());

      POISONED.store(true, Ordering::Release);
      assert!(!wants_div_window());

      POISONED.store(false, Ordering::Release);
      ACTIVE_NODE.store(false, Ordering::Release);
      ATTACH_DEFERRED.store(true, Ordering::Release);
      assert!(!wants_div_window());

      store_rules(Some(compile_rules("#home-face svg { display: none; }")));
      assert!(!wants_div_window());

      store_rules(Some(compile_rules("#x node { padding: 4px; }")));
      assert!(wants_div_window());

      POISONED.store(true, Ordering::Release);
      assert!(!wants_div_window());
   }
   reset_state();
}

#[test]
fn sync_and_on_ui_thread_report_change_precisely() {
   let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   ensure_test_syms();
   reset_state();

   assert!(!sync(None));
   assert!(!on_ui_thread());

   let syms = Some(mock_syms());
   let mut attach = |_name: &'static str, _addr: usize, _detour: usize, orig: &AtomicUsize| {
      orig.store(0xDEAD, Ordering::Release);
      Ok(())
   };

   // Idle / token-only / inactive div-rule edits report false.
   assert!(!sync_with(None, syms, false, &mut attach));
   assert!(!sync_with(
      Some(compile_rules(":root { --a: #fff; }")),
      syms,
      false,
      &mut attach,
   ));
   assert!(!sync_with(
      Some(compile_rules("#a { padding: 2px; }")),
      syms,
      false,
      &mut attach,
   ));
   assert!(!sync_with(
      Some(compile_rules("#b { padding: 6px; }")),
      syms,
      false,
      &mut attach,
   ));

   // Deferral reports false until the UI thread actually attaches.
   assert!(!sync_with(
      Some(compile_rules("#x node { padding: 4px; }")),
      syms,
      true,
      &mut attach,
   ));
   assert!(on_ui_thread_with(|r| {
      sync_with(r, syms, false, &mut attach)
   }));
   assert!(!on_ui_thread_with(|r| {
      sync_with(r, syms, false, &mut attach)
   }));

   // Identical active rules report false; changed rules report true.
   assert!(!sync_with(
      Some(compile_rules("#x node { padding: 4px; }")),
      syms,
      false,
      &mut attach,
   ));
   assert!(sync_with(
      Some(compile_rules("#x node { padding: 8px; }")),
      syms,
      false,
      &mut attach,
   ));

   // Surface switch reports true; identical svg rules report false; clear
   // reports true.
   assert!(sync_with(
      Some(compile_rules("#home-face svg { display: none; }")),
      syms,
      false,
      &mut attach,
   ));
   assert!(!sync_with(
      Some(compile_rules("#home-face svg { display: none; }")),
      syms,
      false,
      &mut attach,
   ));
   assert!(sync_with(None, syms, false, &mut attach));
   assert!(!sync_with(None, syms, false, &mut attach));

   // Failing attach while another surface is active clears it and reports true.
   assert!(sync_with(
      Some(compile_rules("#home-face svg { display: none; }")),
      syms,
      false,
      &mut attach,
   ));
   ORIG_DIV_EMIT_LAYOUT.store(0, Ordering::Release);
   let mut fail_attach = |_: &'static str, _: usize, _: usize, _: &AtomicUsize| Err("boom".into());
   assert!(sync_with(
      Some(compile_rules("#x node { padding: 4px; }")),
      syms,
      false,
      &mut fail_attach,
   ));
   assert!(is_poisoned());
   assert!(!ACTIVE_NODE.load(Ordering::Acquire));
   assert!(!ACTIVE_SVG.load(Ordering::Acquire));
   reset_state();
}
