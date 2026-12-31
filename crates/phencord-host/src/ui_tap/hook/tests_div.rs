//! Real-`Div` byte-buffer tests for `before_div_with`: raw `SmallVec` children
//! count wiring and per-ordinal `element_key` separation for learned `ParentOf`
//! containers.

use std::{
   ffi::c_void,
   ptr,
   sync::{
      Arc,
      PoisonError,
      atomic::Ordering,
   },
};

use super::{
   LOCAL,
   PopGuard,
   STACK,
   before_div_with,
   text_ancestors,
};
use crate::{
   plugins::{
      UiPlugin,
      api::UiTarget,
   },
   ui_tap::{
      GENERATION,
      TABLE,
      TapSyms,
      table::{
         Table,
         id_key,
         path_key,
      },
   },
};

unsafe extern "C" fn embedded_inter(div: *mut u8) -> *mut u8 {
   // SAFETY: test `Div` buffers store their fake `Interactivity` at `+0x90`.
   unsafe { div.add(0x90) }
}

static SYMS: TapSyms = TapSyms {
   div_layout:          0,
   text_model:          None,
   div_interactivity:   embedded_inter,
   element_id_off:      0,
   style_off:           0,
   automation_id_off:   Some(0x28),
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
   style_offsets:       None,
   hover_style_off:     None,
   style_alloc_size:    None,
};

fn make_div(name: Option<&str>, label: Option<&str>, children: usize) -> [u8; 0x100] {
   let mut buf = [0u8; 0x100];
   // SmallVec<[AnyElement; 2]> at +0x40: inline cap at +0x80 (<= 2), or heap
   // len at +0x48 with cap > 2. SAFETY: `buf` is 0x100 bytes; all writes stay
   // inside `+0x40..+0xf0`.
   unsafe {
      if children <= 2 {
         buf.as_mut_ptr()
            .add(0x80)
            .cast::<usize>()
            .write_unaligned(children);
      } else {
         buf.as_mut_ptr()
            .add(0x80)
            .cast::<usize>()
            .write_unaligned(8);
         buf.as_mut_ptr()
            .add(0x48)
            .cast::<usize>()
            .write_unaligned(children);
      }
      let inter = buf.as_mut_ptr().add(0x90);
      *inter = 0xFF;
      *inter.add(0x28) = 0xFF;
      *inter.add(0x40) = 0xFF;
      if let Some(n) = name {
         let words = inter.cast::<u64>();
         words.write_unaligned(2); // ElementId::Name
         words.add(1).write_unaligned(0x18);
         words.add(2).write_unaligned(n.as_ptr() as u64);
         words.add(3).write_unaligned(n.len() as u64);
      }
      if let Some(l) = label {
         let words = inter.add(0x40).cast::<u64>();
         words.write_unaligned(0x18);
         words.add(1).write_unaligned(l.as_ptr() as u64);
         words.add(2).write_unaligned(l.len() as u64);
      }
   }
   buf
}

fn enter(div: &mut [u8; 0x100]) -> PopGuard {
   let closure = [div.as_mut_ptr() as usize, 0, 0];
   // SAFETY: `div` holds a valid test `Div` + `Interactivity` and `closure` has
   // null global id.
   let pushed = unsafe { before_div_with(ptr::null_mut::<c_void>(), closure.as_ptr(), &SYMS) };
   assert!(pushed);
   PopGuard
}

#[test]
fn before_div_and_text_ancestors_wire_raw_children_len_into_text_context() {
   let _g = crate::ui_tap::refresh::tests::setup_with_theme_lock(Some(true), Some(true));
   let plugins = vec![UiPlugin {
      index:       1,
      id:          "irc",
      targets:     &[],
      text_scopes: &[UiTarget::Id("el"), UiTarget::Id("member")],
   }];
   *TABLE.write().unwrap_or_else(PoisonError::into_inner) =
      Some(Arc::new(Table::new(plugins, Arc::default())));
   GENERATION.fetch_add(1, Ordering::AcqRel);
   STACK.with_borrow_mut(Vec::clear);

   // Compact attachment reply: 5-child author at ordinal 2 matches, 1-child
   // button does not.
   let mut body = make_div(Some("el"), None, 5);
   let _g_body = enter(&mut body);
   let mut bg = make_div(None, None, 0);
   drop(enter(&mut bg));
   let mut erin = make_div(Some("el"), Some("Erin"), 5);
   {
      let _g_erin = enter(&mut erin);
      let (_, _, ctx) = text_ancestors();
      assert!(ctx.is_reply_author && ctx.div_ordinal == 2 && ctx.text_ordinal == 1);
   }
   drop(_g_body);

   // Grouped empty-content button (1 child at ordinal 2) must NOT be flagged as
   // reply author.
   let mut body2 = make_div(Some("el"), None, 2);
   let _g_body2 = enter(&mut body2);
   let mut bg2 = make_div(None, None, 0);
   drop(enter(&mut bg2));
   let mut btn = make_div(Some("el"), Some("EmptyBtn1"), 1);
   {
      let _g_btn = enter(&mut btn);
      let (_, _, ctx) = text_ancestors();
      assert!(!ctx.is_reply_author && ctx.div_ordinal == 2);
   }
   drop(_g_body2);

   // Compact text reply: 0-child spine at ordinal 2 followed by 5-child author
   // at ordinal 3.
   let mut body3 = make_div(Some("el"), None, 3);
   let _g_body3 = enter(&mut body3);
   let mut bg3 = make_div(None, None, 0);
   drop(enter(&mut bg3));
   let mut spine = make_div(Some("el"), Some("Jump To Reply"), 0);
   drop(enter(&mut spine));
   let mut ally = make_div(Some("el"), Some("@Ally"), 5);
   {
      let _g_ally = enter(&mut ally);
      let (_, _, ctx) = text_ancestors();
      assert!(ctx.is_reply_author && ctx.div_ordinal == 3);
   }
   drop(_g_body3);
}

/// Catches H11: `before_div_with` must pass `meta.ordinal` (not `0`) into
/// `element_key` so a `ParentOf` container learned under unnamed child ordinal
/// 2 does not collide with ordinal 1.
#[test]
fn before_div_distinguishes_unnamed_siblings_by_ordinal_for_learned_containers() {
   const INNER: UiTarget = UiTarget::Id("target-child");
   const CONTAINER: UiTarget = UiTarget::ParentOf(&INNER);

   let _g = crate::ui_tap::refresh::tests::setup_with_theme_lock(Some(true), Some(true));
   let plugins = vec![UiPlugin {
      index:       1,
      id:          "parent-of-test",
      targets:     &[CONTAINER],
      text_scopes: &[],
   }];
   *TABLE.write().unwrap_or_else(PoisonError::into_inner) =
      Some(Arc::new(Table::new(plugins, Arc::default())));
   GENERATION.fetch_add(1, Ordering::AcqRel);
   STACK.with_borrow_mut(Vec::clear);
   LOCAL.with_borrow_mut(|l| l.learned = Default::default());

   let mut root = make_div(Some("root"), None, 2);
   let _g_root = enter(&mut root);
   let mut first = make_div(None, None, 0);
   drop(enter(&mut first));
   let mut second = make_div(None, None, 1);
   {
      let _g_second = enter(&mut second);
      let mut target = make_div(Some("target-child"), None, 0);
      drop(enter(&mut target));
   }
   drop(_g_root);

   let root_key = id_key("root", None);
   let (ord0, ord1, ord2) = LOCAL.with_borrow(|l| {
      (
         l.learned.get(path_key(root_key, 0)).is_some(),
         l.learned.get(path_key(root_key, 1)).is_some(),
         l.learned.get(path_key(root_key, 2)).is_some(),
      )
   });
   assert!(!ord0, "ordinal 0 must not be learned for child 2");
   assert!(
      !ord1,
      "unnamed sibling at ordinal 1 must not inherit ordinal 2's learned hit"
   );
   assert!(
      ord2,
      "unnamed container at ordinal 2 must be learned under its own ordinal"
   );
}

/// Lays out a `Div` called "root" with one unnamed child for each of `rows`,
/// which has the wanted element in it or not.
fn lay_out_rows(rows: &[bool]) {
   let mut root = make_div(Some("root"), None, rows.len());
   let _root = enter(&mut root);
   for &has_target in rows {
      let mut row = make_div(None, None, 1);
      let _row = enter(&mut row);
      if has_target {
         let mut target = make_div(Some("target-child"), None, 0);
         drop(enter(&mut target));
      }
   }
}

#[test]
fn a_container_that_moves_is_forgotten_at_its_old_place() {
   const INNER: UiTarget = UiTarget::Id("target-child");
   const CONTAINER: UiTarget = UiTarget::ParentOf(&INNER);

   let _g = crate::ui_tap::refresh::tests::setup_with_theme_lock(Some(true), Some(true));
   let plugins = vec![UiPlugin {
      index:       1,
      id:          "parent-of-test",
      targets:     &[CONTAINER],
      text_scopes: &[],
   }];
   *TABLE.write().unwrap_or_else(PoisonError::into_inner) =
      Some(Arc::new(Table::new(plugins, Arc::default())));
   GENERATION.fetch_add(1, Ordering::AcqRel);
   STACK.with_borrow_mut(Vec::clear);
   LOCAL.with_borrow_mut(|l| l.learned = Default::default());
   let root = id_key("root", None);
   let known = || {
      LOCAL.with_borrow(|l| [1, 2, 3].map(|place| l.learned.get(path_key(root, place)).is_some()))
   };

   lay_out_rows(&[true]);
   assert_eq!(known(), [true, false, false]);
   // Something new stands before it.
   lay_out_rows(&[false, true]);
   assert_eq!(known(), [false, true, false], "known at the old place");
   lay_out_rows(&[true, false]);
   assert_eq!(known(), [true, false, false], "known where it was before");
   // Nothing tells that it has moved when it is nowhere.
   lay_out_rows(&[false]);
   assert_eq!(known(), [true, false, false]);
   // There may be more than one.
   for _ in 0..2 {
      lay_out_rows(&[true, false, true]);
      assert_eq!(known(), [true, false, true]);
   }
}

#[test]
fn window_id_stack_reads_inline_and_heap_smallvec_and_rejects_corrupt_len() {
   use crate::ui_tap::raw::IdPath;

   let name = "leyline::hosted::role_dot::RoleDot";
   // Inline SmallVec<[ElementId; 32]> at offset 0x40 inside fake Window buffer.
   let mut win = vec![0u8; 0x600];
   let sv = win.as_mut_ptr().wrapping_add(0x40);
   // SAFETY: `win` is 0x600 bytes; writing 2 ElementIds (0x50 bytes) + cap=2 at
   // +0x500 stays inside.
   unsafe {
      let e0 = sv.cast::<u64>();
      e0.write_unaligned(5); // ElementId::NamedInteger("el", 42)
      e0.add(1).write_unaligned(42);
      e0.add(2).write_unaligned(0x18);
      e0.add(3).write_unaligned("el".as_ptr() as u64);
      e0.add(4).write_unaligned(2);

      let e1 = sv.add(0x28).cast::<u64>();
      e1.write_unaligned(2); // ElementId::Name(name)
      e1.add(1).write_unaligned(0x18);
      e1.add(2).write_unaligned(name.as_ptr() as u64);
      e1.add(3).write_unaligned(name.len() as u64);

      sv.add(0x500).cast::<usize>().write_unaligned(2);
   }
   // SAFETY: `win` holds a valid fake SmallVec at offset 0x40.
   let path = unsafe { IdPath::from_window_stack(win.as_ptr(), 0x40) }.expect("inline stack");
   assert_eq!(path.len(), 2);
   // SAFETY: `win` outlives `path`.
   let got = unsafe { path.get(1) }.expect("entry 1");
   assert_eq!(got.name, name);

   // Heap mode (`cap = 64 > 32`) with valid `len <= cap`, then corrupt `len >
   // cap`.
   let mut heap_buf = vec![0u8; 0x50];
   // SAFETY: copying the 2 synthetic ElementId entries into `heap_buf`.
   unsafe {
      ptr::copy_nonoverlapping(sv, heap_buf.as_mut_ptr(), 0x50);
      sv.cast::<*const u8>().write_unaligned(heap_buf.as_ptr());
      sv.add(8).cast::<usize>().write_unaligned(2);
      sv.add(0x500).cast::<usize>().write_unaligned(64);
   }
   // SAFETY: `win` and `heap_buf` are live.
   let heap_path = unsafe { IdPath::from_window_stack(win.as_ptr(), 0x40) }.expect("heap stack");
   assert_eq!(heap_path.len(), 2);
   // SAFETY: `heap_buf` outlives `heap_path`.
   assert_eq!(unsafe { heap_path.get(1) }.map(|e| e.name), Some(name));

   // Corrupt `len > cap` must be rejected.
   // SAFETY: writing `len = 99 > cap = 64` at `+8`.
   unsafe { sv.add(8).cast::<usize>().write_unaligned(99) };
   // SAFETY: `win` is live.
   assert!(unsafe { IdPath::from_window_stack(win.as_ptr(), 0x40) }.is_none());
}

fn write_name_id(dst: *mut u8, name: &str) {
   // SAFETY: caller provides a 40-byte `ElementId` slot at `dst`.
   unsafe {
      let w = dst.cast::<u64>();
      w.write_unaligned(2); // ElementId::Name
      w.add(1).write_unaligned(0x18);
      w.add(2).write_unaligned(name.as_ptr() as u64);
      w.add(3).write_unaligned(name.len() as u64);
   }
}

fn build_gid_arc(names: &[&str]) -> Vec<u64> {
   let mut inner = vec![0u64; 2 + names.len() * 5];
   for (idx, name) in names.iter().enumerate() {
      write_name_id(inner[2 + idx * 5..].as_mut_ptr().cast(), name);
   }
   inner
}

/// The picture of an attachment is laid out without the frames around it. What
/// is around it is learned from its path all the same.
#[test]
fn the_parent_of_a_div_without_frames_is_learned_from_its_path() {
   const PICTURE: UiTarget = UiTarget::Id("picture");
   const AROUND_PICTURE: UiTarget = UiTarget::ParentOf(&PICTURE);

   let _g = crate::ui_tap::refresh::tests::setup_with_theme_lock(Some(true), Some(true));
   let plugins = vec![UiPlugin {
      index:       1,
      id:          "around-a-picture",
      targets:     &[AROUND_PICTURE],
      text_scopes: &[],
   }];
   *TABLE.write().unwrap_or_else(PoisonError::into_inner) =
      Some(Arc::new(Table::new(plugins, Arc::default())));
   GENERATION.fetch_add(1, Ordering::AcqRel);
   STACK.with_borrow_mut(Vec::clear);
   LOCAL.with_borrow_mut(|l| l.learned = Default::default());

   let path = build_gid_arc(&["message", "frame", "picture"]);
   let gid = [path.as_ptr() as u64, 3];
   let gid_ptr = gid.as_ptr() as usize;
   let mut picture = make_div(Some("picture"), None, 0);
   let closure = [
      picture.as_mut_ptr() as usize,
      0,
      (&raw const gid_ptr) as usize,
   ];
   // SAFETY: the test buffers live across the call.
   assert!(unsafe { before_div_with(ptr::null_mut(), closure.as_ptr(), &SYMS) });
   drop(PopGuard);

   let learned = ["message", "frame", "picture"]
      .map(|name| LOCAL.with_borrow(|l| l.learned.get(id_key(name, None)).is_some()));
   assert_eq!(learned, [false, true, false]);
}

/// Regression test for wrapper-depth deduplication across an anonymous `Div` +
/// named child `Div`, and for `UiTarget::Within` inheritance onto anonymous
/// descendant `Div`s.
#[test]
fn wrapper_component_matches_anonymous_div_once_and_within_propagates_to_anonymous_children() {
   static SYMS_WITH_STACK: TapSyms = TapSyms {
      window_id_stack_off: Some(0x40),
      ..SYMS
   };
   const WRAPPER: UiTarget = UiTarget::Id("HostedWrapper");
   const PARENT_OF_WRAPPER: UiTarget = UiTarget::ParentOf(&WRAPPER);
   const WITHIN_WRAPPER: UiTarget = UiTarget::Within(&WRAPPER);

   let _g = crate::ui_tap::refresh::tests::setup_with_theme_lock(Some(true), Some(true));
   let plugins = vec![UiPlugin {
      index:       1,
      id:          "wrapper-test",
      targets:     &[PARENT_OF_WRAPPER, WITHIN_WRAPPER],
      text_scopes: &[],
   }];
   *TABLE.write().unwrap_or_else(PoisonError::into_inner) =
      Some(Arc::new(Table::new(plugins, Arc::default())));
   GENERATION.fetch_add(1, Ordering::AcqRel);
   STACK.with_borrow_mut(Vec::clear);
   LOCAL.with_borrow_mut(|l| l.learned = Default::default());

   let mut win = vec![0u8; 0x600];
   let sv = win.as_mut_ptr().wrapping_add(0x40);
   // Window stack holds `["outer", "HostedWrapper"]` while anonymous `B` is
   // laid out.
   write_name_id(sv, "outer");
   write_name_id(sv.wrapping_add(0x28), "HostedWrapper");
   // SAFETY: `win` is 0x600 bytes; `+0x40 + 0x500` is the inline cap field.
   unsafe { sv.add(0x500).cast::<usize>().write_unaligned(2) };

   // 1. Named `outer` Div (path = ["outer"], len = 1).
   let outer_arc = build_gid_arc(&["outer"]);
   let outer_gid = [outer_arc.as_ptr() as u64, 1];
   let outer_gid_ptr = outer_gid.as_ptr() as usize;
   let mut div_outer = make_div(Some("outer"), None, 1);
   let cl_outer = [
      div_outer.as_mut_ptr() as usize,
      0,
      (&raw const outer_gid_ptr) as usize,
   ];
   // SAFETY: test buffers live across the `before_div_with` call.
   assert!(unsafe {
      before_div_with(win.as_mut_ptr().cast(), cl_outer.as_ptr(), &SYMS_WITH_STACK)
   });
   let _g_outer = PopGuard;

   // 2. Anonymous `B` inside `HostedWrapper`: matches `HostedWrapper` via
   //    `window_id_stack`, learns `ParentOf(HostedWrapper)` on `outer`, and
   //    enters `Within(HostedWrapper)`.
   let mut div_anon = make_div(None, None, 1);
   let cl_anon = [div_anon.as_mut_ptr() as usize, 0, 0];
   // SAFETY: test buffers live across the call.
   assert!(unsafe { before_div_with(win.as_mut_ptr().cast(), cl_anon.as_ptr(), &SYMS_WITH_STACK) });
   let _g_anon = PopGuard;
   let anon_key = path_key(id_key("outer", None), 1);

   // 3. Named child `inner` inside anonymous `B` (path = ["outer",
   //    "HostedWrapper", "inner"]). Because `outer` and `outer_stack` are
   //    combined (`max(1, 2) = 2`), `HostedWrapper` MUST NOT match a second
   //    time on `inner` (so `div_anon` must NOT be learned as `ParentOf`).
   let inner_arc = build_gid_arc(&["outer", "HostedWrapper", "inner"]);
   let inner_gid = [inner_arc.as_ptr() as u64, 3];
   let inner_gid_ptr = inner_gid.as_ptr() as usize;
   let mut div_inner = make_div(Some("inner"), None, 1);
   let cl_inner = [
      div_inner.as_mut_ptr() as usize,
      0,
      (&raw const inner_gid_ptr) as usize,
   ];
   // SAFETY: test buffers live across the call.
   assert!(unsafe {
      before_div_with(win.as_mut_ptr().cast(), cl_inner.as_ptr(), &SYMS_WITH_STACK)
   });
   let _g_inner = PopGuard;

   // 4. Anonymous leaf `dot` inside `inner`: inherits `Within(HostedWrapper)`
   //    bit `1`!
   let mut div_dot = make_div(None, None, 0);
   let cl_dot = [div_dot.as_mut_ptr() as usize, 0, 0];
   // SAFETY: test buffers live across the call.
   assert!(unsafe { before_div_with(win.as_mut_ptr().cast(), cl_dot.as_ptr(), &SYMS_WITH_STACK) });
   let _g_dot = PopGuard;
   let dot_within = STACK.with_borrow(|s| s.last().map(|f| f.meta.within));
   assert_eq!(
      dot_within,
      Some(1),
      "anonymous descendant must inherit Within bit"
   );

   drop(_g_dot);
   drop(_g_inner);
   drop(_g_anon);
   drop(_g_outer);

   let (outer_learned, anon_learned) = LOCAL.with_borrow(|l| {
      (
         l.learned.get(id_key("outer", None)).is_some(),
         l.learned.get(anon_key).is_some(),
      )
   });
   assert!(
      outer_learned,
      "outer Div must learn ParentOf(HostedWrapper) from anonymous child"
   );
   assert!(
      !anon_learned,
      "anonymous Div must NOT spuriously learn ParentOf(HostedWrapper) from its named child"
   );
}

#[test]
fn better_search_target_matches_named_integer_search_result_row() {
   use crate::{
      plugins::ui_rendering_a::BetterSearchPlugin,
      ui_tap::node::{
         self,
         UiNode,
      },
   };

   const MSG_ID: u64 = 1_582_329_324_558_614_603;
   let mut div = make_div(None, None, 1);
   let name = "search-result-row";
   // SAFETY: `div + 0x90` is fake `Interactivity`; writing 40-byte
   // `ElementId::NamedInteger` (`tag = 5`, `number @ +0x08`, `SharedString @
   // +0x10`) stays within `+0x90..+0xb8`.
   unsafe {
      let inter = div.as_mut_ptr().add(0x90);
      *inter = 5; // ID_NAMED_INTEGER
      inter.add(8).cast::<u64>().write_unaligned(MSG_ID);
      let ss = inter.add(0x10).cast::<u64>();
      ss.write_unaligned(0x18); // SharedString static tag
      ss.add(1).write_unaligned(name.as_ptr() as u64);
      ss.add(2).write_unaligned(name.len() as u64);
      // Clear automation/label slots beyond the 40-byte NamedInteger.
      *inter.add(0x28) = 0xFF;
      *inter.add(0x40) = 0xFF;
   }

   let plugin = BetterSearchPlugin;
   let targets = plugin.ui_targets();
   assert_eq!(targets, &[UiTarget::Id("search-result-row")]);

   // SAFETY: `div + 0x90` holds a valid `ElementId::NamedInteger` for the
   // duration of this test.
   let (id, auto, label) = unsafe { node::names_of(div.as_ptr().add(0x90), &SYMS) };
   assert!(
      targets.iter().any(|&t| node::matches(t, id, auto, label)),
      "BetterSearchPlugin target must match ElementId::NamedInteger(\"search-result-row\", id)"
   );
   assert!(
      !node::matches(UiTarget::Id("search-result-row#{}"), id, auto, label),
      "literal `#{{}}` target must NOT match NamedInteger"
   );

   // Also prove the fast `Table::direct` lookup used by `before_div_with`
   // matches `NamedInteger`.
   let table = Table::new(
      vec![UiPlugin {
         index: 0,
         id: "betterSearch",
         targets,
         text_scopes: &[],
      }],
      Arc::default(),
   );
   let mut hits = Vec::new();
   table.direct.find(
      crate::ui_tap::table::Names {
         id: id.map(|i| i.name),
         automation: auto,
         label,
      },
      &mut hits,
   );
   assert_eq!(hits.len(), 1);
   assert_eq!(hits[0].slot, 0);
   assert_eq!(hits[0].target, 0);

   // SAFETY: `div` and its embedded `Interactivity` remain alive for `ui_node`.
   let ui_node = unsafe {
      UiNode::new(
         div.as_mut_ptr(),
         div.as_mut_ptr().add(0x90),
         targets[0],
         0,
         &SYMS,
         &[],
         None,
         None,
      )
   };
   assert_eq!(ui_node.id_name(), Some("search-result-row"));
   assert_eq!(ui_node.id_number(), Some(MSG_ID));
   assert_eq!(ui_node.len(), 1);
}

#[test]
fn pseudo_element_pushes_non_counted_frame_and_preserves_text_color_and_ordinals() {
   use phencord_themes::{
      Color,
      ThemeMode,
      parse_theme_sheet,
   };

   use super::after_text;
   use crate::ui_tap::{
      THEME_GENERATION,
      THEME_RULES,
   };

   let _g = crate::ui_tap::refresh::tests::setup_with_theme_lock(Some(true), Some(true));
   let sheet = parse_theme_sheet(
      "#host { color: #ff0000; }",
      "pseudo.theme.css",
      None,
      &Default::default(),
   );
   *THEME_RULES.write().unwrap_or_else(PoisonError::into_inner) =
      Some(Arc::new(sheet.for_mode(ThemeMode::Dark).elements.clone()));
   THEME_GENERATION.fetch_add(1, Ordering::AcqRel);
   STACK.with_borrow_mut(Vec::clear);

   // Build a fake text model with 1 TextRun carrying its own green color.
   let green: [f32; 4] = [0.33, 1.0, 0.5, 1.0];
   let mut run = [0u8; 0x90];
   // SAFETY: `run` is 0x90 bytes; color `[f32; 4]` sits at +0 and byte len at
   // +0x40.
   unsafe {
      run.as_mut_ptr().cast::<[f32; 4]>().write_unaligned(green);
      run.as_mut_ptr()
         .add(0x40)
         .cast::<usize>()
         .write_unaligned(4);
   }
   let mut model = [0u8; 0x100];
   // SAFETY: `model` holds runs pointer at +0xD8 and len at +0xE0.
   unsafe {
      model
         .as_mut_ptr()
         .add(0xD8)
         .cast::<*mut u8>()
         .write_unaligned(run.as_mut_ptr());
      model
         .as_mut_ptr()
         .add(0xE0)
         .cast::<usize>()
         .write_unaligned(1);
   }

   let mut host = make_div(Some("host"), None, 1);
   let _g_host = enter(&mut host);
   let host_color = STACK.with_borrow(|s| s.last().and_then(|f| f.meta.theme_text_color));
   assert_eq!(host_color, Some(Color::rgba(0xFF, 0x00, 0x00, 0xFF)));

   let pseudo_id = format!("{}before", crate::gpui::THEME_PSEUDO_ID_PREFIX);
   let mut pseudo = make_div(Some(&pseudo_id), None, 0);
   {
      let _g_pseudo = enter(&mut pseudo);
      STACK.with_borrow(|s| {
         assert_eq!(s.len(), 2);
         let top = s.last().unwrap();
         assert!(!top.meta.counted);
         assert_eq!(top.meta.theme_text_color, None);
         assert_eq!(top.meta.scopes, 0);
         assert_eq!(
            s[0].meta.calls, 0,
            "pseudo-element must not increment host calls"
         );
      });
      // SAFETY: `model` keeps its runs at +0xD0 and points at live `run`.
      unsafe { after_text(model.as_mut_ptr().add(0xD0)) };
      // SAFETY: reading back the TextRun color at +0.
      let got = unsafe { run.as_ptr().cast::<[f32; 4]>().read_unaligned() };
      assert_eq!(
         got, green,
         "after_text must not clobber ::before pseudo text color with host color"
      );
   }

   // Exiting `::before` pops the pseudo frame cleanly, restoring host on top.
   STACK.with_borrow(|s| {
      assert_eq!(s.len(), 1);
      assert_eq!(
         s.last().and_then(|f| f.meta.theme_text_color),
         Some(Color::rgba(0xFF, 0x00, 0x00, 0xFF))
      );
   });

   // First real child `Div` still gets ordinal 1.
   let mut child = make_div(Some("child"), None, 0);
   let _g_child = enter(&mut child);
   STACK.with_borrow(|s| assert_eq!(s.last().unwrap().meta.ordinal, 1));
   drop(_g_child);
   drop(_g_host);
}

#[test]
fn rules_do_not_reach_into_a_pseudo_element() {
   use phencord_themes::{
      ThemeMode,
      parse_theme_sheet,
   };

   use crate::ui_tap::{
      THEME_GENERATION,
      THEME_RULES,
   };

   let _g = crate::ui_tap::refresh::tests::setup_with_theme_lock(Some(true), Some(true));
   let sheet = parse_theme_sheet(
      "* > * { color: #ff0000; }",
      "everything.theme.css",
      None,
      &Default::default(),
   );
   *THEME_RULES.write().unwrap_or_else(PoisonError::into_inner) =
      Some(Arc::new(sheet.for_mode(ThemeMode::Dark).elements.clone()));
   THEME_GENERATION.fetch_add(1, Ordering::AcqRel);
   STACK.with_borrow_mut(Vec::clear);
   let has_color = || STACK.with_borrow(|s| s.last().unwrap().meta.theme_text_color.is_some());

   let mut root = make_div(Some("root"), None, 1);
   let _g_root = enter(&mut root);
   let mut host = make_div(Some("host"), None, 1);
   let _g_host = enter(&mut host);
   assert!(has_color(), "the rule is for everything");

   // Snow has frames inside. A rule for everything with `::before` would put
   // snow into each of them, and frames into that snow, without an end.
   let pseudo_id = format!("{}before", crate::gpui::THEME_PSEUDO_ID_PREFIX);
   let mut pseudo = make_div(Some(&pseudo_id), None, 1);
   {
      let _g_pseudo = enter(&mut pseudo);
      let mut frame = make_div(None, None, 1);
      let _g_frame = enter(&mut frame);
      assert!(!has_color());
      let mut inner = make_div(Some("inner"), None, 0);
      let _g_inner = enter(&mut inner);
      assert!(!has_color());
      STACK.with_borrow(|s| {
         assert_eq!(s.len(), 5);
         assert!(s[2..].iter().all(|f| !f.meta.counted));
         assert_eq!(s[1].meta.calls, 0, "they are no children of the host");
      });
   }

   let mut child = make_div(None, None, 0);
   let _g_child = enter(&mut child);
   assert!(has_color(), "what comes after it has rules again");
   STACK.with_borrow(|s| assert_eq!(s.last().unwrap().meta.ordinal, 1));
}

/// Moves its arguments into the model like Discord, to the place `layout`
/// points at.
unsafe extern "C-unwind" fn build_model(
   model: *mut u8,
   layout: *const c_void,
   text: *mut u8,
   runs: *mut c_void,
   _: *mut c_void,
) -> usize {
   // SAFETY: the test passes live buffers.
   unsafe {
      let at = model.add(layout.cast::<usize>().read()).cast::<[u64; 3]>();
      at.write_unaligned(runs.cast::<[u64; 3]>().read_unaligned());
      at.add(1)
         .write_unaligned(text.cast::<[u64; 3]>().read_unaligned());
      // They are gone after the call.
      runs.cast::<[u64; 3]>().write_unaligned([0; 3]);
      text.cast::<[u64; 3]>().write_unaligned([0; 3]);
   }
   0
}

#[test]
fn text_is_changed_at_either_place_and_left_alone_elsewhere() {
   use phencord_themes::{
      ThemeMode,
      parse_theme_sheet,
   };

   use super::{
      ACTIVE,
      ORIG_TEXT_MODEL,
      text_model_detour,
   };
   use crate::ui_tap::{
      THEME_GENERATION,
      THEME_RULES,
   };

   let _g = crate::ui_tap::refresh::tests::setup_with_theme_lock(Some(true), Some(true));
   let css = "#host { color: #ff0000; }";
   let sheet = parse_theme_sheet(css, "text.theme.css", None, &Default::default());
   *THEME_RULES.write().unwrap_or_else(PoisonError::into_inner) =
      Some(Arc::new(sheet.for_mode(ThemeMode::Dark).elements.clone()));
   THEME_GENERATION.fetch_add(1, Ordering::AcqRel);
   STACK.with_borrow_mut(Vec::clear);
   ACTIVE.store(true, Ordering::Release);
   ORIG_TEXT_MODEL.store(build_model as *const () as usize, Ordering::Release);

   let mut host = make_div(Some("host"), None, 1);
   let _g_host = enter(&mut host);
   let red: [f32; 4] = [0.0, 1.0, 0.5, 1.0];
   for (runs_at, expected) in [(0xC8usize, red), (0xD0, red), (0xC0, [0.0; 4])] {
      let mut run = [0u8; 0x90];
      // An `Arc<str>`. Read 8 bytes too far on, its tag is the number of runs
      // and the number of runs is where they are.
      let mut text = [0x19u64, 0x1000, 5];
      let mut runs = [1u64, run.as_mut_ptr() as u64, 1];
      let mut model = [0u8; 0x140];
      // SAFETY: all buffers live through the call.
      unsafe {
         text_model_detour(
            model.as_mut_ptr(),
            (&raw const runs_at).cast(),
            text.as_mut_ptr().cast(),
            runs.as_mut_ptr().cast(),
            ptr::null_mut(),
         );
      }
      // SAFETY: a run starts with its colour.
      let color = unsafe { run.as_ptr().cast::<[f32; 4]>().read_unaligned() };
      assert_eq!(color, expected, "runs at {runs_at:#x}");
   }
   ORIG_TEXT_MODEL.store(0, Ordering::Release);
}

#[test]
fn before_div_reconstructs_anonymous_ancestors_after_smallvec_spill() {
   use phencord_themes::{
      Color,
      ThemeMode,
      parse_theme_sheet,
   };

   use crate::ui_tap::{
      THEME_GENERATION,
      THEME_RULES,
   };

   static SYMS_WITH_STACK: TapSyms = TapSyms {
      window_id_stack_off: Some(0x40),
      ..SYMS
   };

   let _g = crate::ui_tap::refresh::tests::setup_with_theme_lock(Some(true), Some(true));
   let sheet = parse_theme_sheet(
      "#anc-32 #leaf { color: #00aa55; }",
      "spill.theme.css",
      None,
      &Default::default(),
   );
   *THEME_RULES.write().unwrap_or_else(PoisonError::into_inner) =
      Some(Arc::new(sheet.for_mode(ThemeMode::Dark).elements.clone()));
   THEME_GENERATION.fetch_add(1, Ordering::AcqRel);
   STACK.with_borrow_mut(Vec::clear);

   let names: Vec<String> = (0..35).map(|i| format!("anc-{i}")).collect();
   let fill = |buf: &mut Vec<u8>, count: usize| {
      for (i, name) in names.iter().take(count).enumerate() {
         write_name_id(buf[i * 0x28..].as_mut_ptr(), name);
      }
   };

   let mut old_buf = vec![0u8; 33 * 0x28];
   fill(&mut old_buf, 33);
   let mut win = vec![0u8; 0x560];
   // SAFETY: fake spilled `SmallVec<[ElementId; 32]>` at `win + 0x40`.
   unsafe {
      let sv = win.as_mut_ptr().add(0x40);
      sv.cast::<*const u8>().write_unaligned(old_buf.as_ptr());
      sv.add(8).cast::<usize>().write_unaligned(33);
      sv.add(0x500).cast::<usize>().write_unaligned(48);
   }

   // Enter anonymous parent while stack points to `old_buf` (len = 33).
   let mut anon_parent = make_div(None, None, 1);
   let cl_parent = [anon_parent.as_mut_ptr() as usize, 0, 0];
   // SAFETY: test buffers live for this call.
   assert!(unsafe {
      before_div_with(
         win.as_mut_ptr().cast(),
         cl_parent.as_ptr(),
         &SYMS_WITH_STACK,
      )
   });
   let _g_parent = PopGuard;

   // Reallocate the stack to a brand-new heap buffer (len = 35), poisoning
   // and dropping `old_buf` to guarantee `Frame` kept no stale pointer.
   let mut new_buf = vec![0u8; 35 * 0x28];
   fill(&mut new_buf, 35);
   // SAFETY: updating fake `SmallVec` to point at `new_buf`.
   unsafe {
      let sv = win.as_mut_ptr().add(0x40);
      sv.cast::<*const u8>().write_unaligned(new_buf.as_ptr());
      sv.add(8).cast::<usize>().write_unaligned(35);
   }
   old_buf.fill(0xDD);
   drop(old_buf);

   // Enter child `#leaf` (named `GlobalElementId` with anonymous ancestor
   // still on `STACK`) — must slice `new_buf` safely and match `#anc-32 #leaf`.
   let mut leaf = make_div(Some("leaf"), None, 0);
   let cl_leaf = [leaf.as_mut_ptr() as usize, 0, 0];
   // SAFETY: test buffers and `new_buf` live for this call.
   assert!(unsafe { before_div_with(win.as_mut_ptr().cast(), cl_leaf.as_ptr(), &SYMS_WITH_STACK) });
   let _g_leaf = PopGuard;
   let got = STACK.with_borrow(|s| s.last().and_then(|f| f.meta.theme_text_color));
   assert_eq!(got, Some(Color::rgba(0x00, 0xAA, 0x55, 0xFF)));
   drop(_g_leaf);
   drop(_g_parent);
}

#[test]
fn mixed_svg_and_div_children_track_real_slot_ordinals_while_preserving_calls() {
   use phencord_themes::{
      Color,
      ThemeMode,
      parse_theme_sheet,
   };

   use crate::ui_tap::{
      THEME_GENERATION,
      THEME_RULES,
   };

   let _g = crate::ui_tap::refresh::tests::setup_with_theme_lock(Some(true), Some(true));
   let plugins = vec![UiPlugin {
      index:       1,
      id:          "ordinal-check",
      targets:     &[],
      text_scopes: &[UiTarget::Id("host")],
   }];
   *TABLE.write().unwrap_or_else(PoisonError::into_inner) =
      Some(Arc::new(Table::new(plugins, Arc::default())));
   GENERATION.fetch_add(1, Ordering::AcqRel);

   let css = r#"
      #host > #d1:first-child { color: #ff0000; }
      #host > #d1:nth-child(2) { color: #00aa00; }
      #host > #d2:last-child { color: #0000ff; }
      #host > div:nth-last-child(1) > #leaf { color: #ff00ff; }
   "#;
   let sheet = parse_theme_sheet(css, "mixed.theme.css", None, &Default::default());
   *THEME_RULES.write().unwrap_or_else(PoisonError::into_inner) =
      Some(Arc::new(sheet.for_mode(ThemeMode::Dark).elements.clone()));
   THEME_GENERATION.fetch_add(1, Ordering::AcqRel);
   STACK.with_borrow_mut(Vec::clear);

   // Build `Drawable<Div>` and `Drawable<Stateful<Div>>` mocks (`Div` at
   // +0x88).
   let mut drawable1 = vec![0u8; 0x88 + 0x100];
   drawable1[0x88..].copy_from_slice(&make_div(Some("d1"), None, 0));
   let mut drawable2 = vec![0u8; 0x88 + 0x100];
   drawable2[0x88..].copy_from_slice(&make_div(Some("d2"), None, 1));
   let mut leaf = make_div(Some("leaf"), None, 0);
   // Wire `drawable2`'s inline child slot 0 directly to `leaf`.
   // SAFETY: `drawable2` has inline `SmallVec` at `0x88 + 0x40`, `data` at
   // +0x08.
   unsafe {
      drawable2
         .as_mut_ptr()
         .add(0x88 + 0x40 + 0x08)
         .cast::<usize>()
         .write_unaligned(leaf.as_ptr() as usize);
   }

   // Spilled `SmallVec<[AnyElement; 2]>` holding `[svg, drawable1, drawable2]`.
   let mut children_buf = vec![0u8; 3 * 0x20];
   let slot_addrs = [
      0x1111_0000_usize,
      drawable1.as_ptr() as usize,
      drawable2.as_ptr() as usize,
   ];
   for (i, addr) in slot_addrs.into_iter().enumerate() {
      // SAFETY: `children_buf` holds 3 `0x20`-byte `AnyElement` entries.
      unsafe {
         children_buf
            .as_mut_ptr()
            .add(i * 0x20 + 0x08)
            .cast::<usize>()
            .write_unaligned(addr);
      }
   }
   let mut host = make_div(Some("host"), None, 3);
   // SAFETY: `host + 0x40` holds the spilled `SmallVec` header `(ptr, len)`.
   unsafe {
      host
         .as_mut_ptr()
         .add(0x40)
         .cast::<*const u8>()
         .write_unaligned(children_buf.as_ptr());
      host
         .as_mut_ptr()
         .add(0x48)
         .cast::<usize>()
         .write_unaligned(3);
      host
         .as_mut_ptr()
         .add(0x80)
         .cast::<usize>()
         .write_unaligned(4);
   }

   let enter_ptr = |div_ptr: *mut u8| -> PopGuard {
      let cl = [div_ptr as usize, 0, 0];
      // SAFETY: caller guarantees `div_ptr` points to a valid `0x100` mock
      // `Div`.
      assert!(unsafe { before_div_with(ptr::null_mut(), cl.as_ptr(), &SYMS) });
      PopGuard
   };

   let _g_host = enter(&mut host);

   // Injected `::before` pseudo-element must not touch `calls` or slot cursor.
   let pseudo_id = format!("{}before", crate::gpui::THEME_PSEUDO_ID_PREFIX);
   let mut pseudo = make_div(Some(&pseudo_id), None, 0);
   drop(enter(&mut pseudo));

   // `d1` is the 1st `Div` (`ordinal = 1`, `calls = 1`) but slot 2 of 3.
   {
      // SAFETY: `drawable1` has a valid mock `Div` at `+0x88`.
      let _g_d1 = enter_ptr(unsafe { drawable1.as_mut_ptr().add(0x88) });
      STACK.with_borrow(|s| {
         assert_eq!(s[0].meta.calls, 1);
         assert_eq!(s[0].meta.child_count, 3);
         assert_eq!(s[1].meta.ordinal, 1);
         assert_eq!(s[1].meta.child_index, 2);
         assert_eq!(
            s[1].meta.theme_text_color,
            Some(Color::rgba(0x00, 0xAA, 0x00, 0xFF))
         );
      });
      assert_eq!(text_ancestors().2.div_ordinal, 1);
   }

   // `d2` is the 2nd `Div` (`ordinal = 2`, `calls = 2`) and slot 3 of 3
   // (`:last-child` and `:nth-last-child(1)`).
   {
      // SAFETY: `drawable2` has a valid mock `Div` at `+0x88`.
      let _g_d2 = enter_ptr(unsafe { drawable2.as_mut_ptr().add(0x88) });
      STACK.with_borrow(|s| {
         assert_eq!(s[0].meta.calls, 2);
         assert_eq!(s[1].meta.ordinal, 2);
         assert_eq!(s[1].meta.child_index, 3);
         assert_eq!(
            s[1].meta.theme_text_color,
            Some(Color::rgba(0x00, 0x00, 0xFF, 0xFF))
         );
      });
      assert_eq!(text_ancestors().2.div_ordinal, 2);

      let _g_leaf = enter(&mut leaf);
      STACK.with_borrow(|s| {
         assert_eq!(
            s[2].meta.theme_text_color,
            Some(Color::rgba(0xFF, 0x00, 0xFF, 0xFF))
         );
      });
   }

   drop(_g_host);

   // Unmatched wrapper child falls back to `calls` without consuming `d2`.
   let _g_host2 = enter(&mut host);
   let mut wrapper_inner = make_div(Some("d1"), None, 0);
   {
      let _g_wrap = enter(&mut wrapper_inner);
      STACK.with_borrow(|s| {
         assert_eq!(s[0].meta.calls, 1);
         assert_eq!(s[1].meta.ordinal, 1);
         assert_eq!(s[1].meta.child_index, 1);
      });
   }
   {
      // SAFETY: `drawable2` has a valid mock `Div` at `+0x88`.
      let _g_d2 = enter_ptr(unsafe { drawable2.as_mut_ptr().add(0x88) });
      STACK.with_borrow(|s| {
         assert_eq!(s[0].meta.calls, 2);
         assert_eq!(s[1].meta.ordinal, 2);
         assert_eq!(s[1].meta.child_index, 3);
         assert_eq!(
            s[1].meta.theme_text_color,
            Some(Color::rgba(0x00, 0x00, 0xFF, 0xFF))
         );
      });
   }
   drop(_g_host2);
}

#[test]
fn wasm_parent_of_within_wrapper_and_deep_text_scopes_use_cached_table() {
   use phencord_sdk::types_v2_ui::{
      ParentTarget,
      UiLeafTarget,
      UiTarget as WitUiTarget,
   };

   let _wasm_lock = crate::wasm_v2_io::state::TEST_LOCK
      .lock()
      .unwrap_or_else(PoisonError::into_inner);
   crate::wasm_v2_io::backend::set_ui_targets("wp", &[
      WitUiTarget::Leaf(UiLeafTarget::Id("Hosted<RolesMsg>".into())),
      WitUiTarget::ParentOf(ParentTarget {
         child: UiLeafTarget::Label("Reply".into()),
         depth: 1,
      }),
      WitUiTarget::Within(UiLeafTarget::Id("deep-root".into())),
   ])
   .unwrap();
   crate::wasm_v2_io::backend::set_ui_text_scopes("wp", &[WitUiTarget::Leaf(UiLeafTarget::Id(
      "message-row-1".into(),
   ))])
   .unwrap();

   let wtable = super::wasm_tap::wasm_table().expect("wasm table");
   let mut local = super::Local::default();

   // Frame 1 learns parent key 10 when child label "Reply" is laid out.
   let up = [Some(10), None, None, None];
   let (_, _, hits1, overflow1) = super::wasm_tap::eval_wasm_div(
      &mut local,
      &wtable,
      crate::ui_tap::table::Names {
         id:         None,
         automation: None,
         label:      Some("Reply"),
      },
      None,
      None,
      None,
      20,
      &up,
      Some(0),
      Some(0),
   );
   assert!(hits1.is_empty());
   assert!(!overflow1);

   // Frame 2 hits learned container key 10!
   let (_, _, hits2, _) = super::wasm_tap::eval_wasm_div(
      &mut local,
      &wtable,
      crate::ui_tap::table::Names::default(),
      None,
      None,
      None,
      10,
      &[None; 4],
      Some(0),
      Some(0),
   );
   assert_eq!(hits2.len(), 1);
   assert_eq!(hits2[0].target_idx, 1);

   // Text scope and Within propagate across >16 Divs without truncation.
   let (mut s_mask, mut w_mask) = (0u64, 0u64);
   let (s0, w0, ..) = super::wasm_tap::eval_wasm_div(
      &mut local,
      &wtable,
      crate::ui_tap::table::Names {
         id:         Some("message-row-1"),
         automation: None,
         label:      None,
      },
      None,
      None,
      None,
      100,
      &[None; 4],
      Some(0),
      Some(0),
   );
   s_mask |= s0;
   w_mask |= w0;
   let (s1, w1, ..) = super::wasm_tap::eval_wasm_div(
      &mut local,
      &wtable,
      crate::ui_tap::table::Names {
         id:         Some("deep-root"),
         automation: None,
         label:      None,
      },
      None,
      None,
      None,
      101,
      &[Some(100), None, None, None],
      Some(s_mask),
      Some(w_mask),
   );
   s_mask |= s1;
   w_mask |= w1;
   let mut last_hits = Vec::new();
   for depth in 0..24u64 {
      let (sd, wd, hd, _) = super::wasm_tap::eval_wasm_div(
         &mut local,
         &wtable,
         crate::ui_tap::table::Names::default(),
         None,
         None,
         None,
         200 + depth,
         &[None; 4],
         Some(s_mask),
         Some(w_mask),
      );
      s_mask = sd;
      w_mask = wd;
      last_hits = hd;
   }
   assert_eq!(s_mask, 1, "ui_text_scopes must survive 24 Div levels");
   assert_eq!(w_mask, 1, "Within must survive 24 Div levels");
   assert_eq!(last_hits.len(), 1);
   assert_eq!(last_hits[0].target_idx, 2);

   crate::wasm_v2_io::state::revoke_plugin("wp");
}
