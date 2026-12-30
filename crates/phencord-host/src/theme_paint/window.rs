#![cfg_attr(
   all(target_os = "macos", target_arch = "x86_64"),
   allow(dead_code, unused_imports)
)]

//! `gpui::Window` helpers shared by the Phase 2 paint detours: scoped
//! `element_opacity` restoration, `rem_size` resolution, and
//! `element_id_stack` path extraction.

use std::ffi::c_void;

use phencord_themes::PathNode;

use super::{
   backdrop::Place,
   quad::{
      self,
      PaintSyms,
   },
};
use crate::ui_tap::IdPath;

/// Inline stack capacity for `Window::element_id_stack` path snapshots.
const INLINE_PATH_SCRATCH: usize = 64;

/// RAII guard that multiplies `Window::element_opacity` for one paint call
/// and restores the previous value on drop (including stack unwind).
pub(super) struct RestoreOpacityGuard {
   slot: *mut f32,
   old:  f32,
}

impl RestoreOpacityGuard {
   /// # Safety
   /// `window` must point at a live `gpui::Window` whose `element_opacity`
   /// `f32` field sits at `opacity_off`, unaliased for the guard's lifetime.
   pub(super) unsafe fn apply(
      window: *mut c_void,
      opacity_off: Option<usize>,
      rule_opacity: Option<f32>,
   ) -> Option<Self> {
      let (off, rule_op) = (opacity_off?, rule_opacity?);
      if window.is_null() || off == 0 || !rule_op.is_finite() {
         return None;
      }
      // SAFETY: forwarded contract; `window + off` holds `element_opacity`.
      let slot = unsafe { window.cast::<u8>().add(off).cast::<f32>() };
      let old = unsafe { slot.read_unaligned() };
      unsafe { slot.write_unaligned(quad::effective_opacity(old, rule_op)) };
      Some(Self { slot, old })
   }
}

impl Drop for RestoreOpacityGuard {
   fn drop(&mut self) {
      // SAFETY: `self.slot` remains live for the synchronous paint call frame.
      unsafe { self.slot.write_unaligned(self.old) };
   }
}

/// Reads the live `rem_size` from `Window::rem_size_stack` (`cap` at `+0x20`),
/// falling back to `Window::rem_size` and then [`quad::DEFAULT_REM_SIZE`].
///
/// # Safety
/// `window` must be null or point at a live `gpui::Window` with verified
/// `rem_size_off` and `rem_stack_off`.
pub(super) unsafe fn read_rem_size(
   window: *const c_void,
   rem_size_off: Option<usize>,
   rem_stack_off: Option<usize>,
) -> f32 {
   if window.is_null() {
      return quad::DEFAULT_REM_SIZE;
   }
   let win = window.cast::<u8>();
   let base_rem = rem_size_off
      .filter(|&off| off != 0)
      // SAFETY: `win + off` holds `Window::rem_size: f32`.
      .map_or(quad::DEFAULT_REM_SIZE, |off| unsafe {
         win.add(off).cast::<f32>().read_unaligned()
      });
   let Some(stack_off) = rem_stack_off.filter(|&off| off != 0) else {
      return quad::sanitize_rem_size(base_rem);
   };
   // SAFETY: `win + stack_off` holds `SmallVec<[Pixels; 8]>`.
   let raw = unsafe {
      let sv = win.add(stack_off);
      let cap = sv
         .add(quad::REM_STACK_CAP_OFF)
         .cast::<usize>()
         .read_unaligned();
      if cap == 0 {
         base_rem
      } else if cap <= quad::REM_STACK_INLINE {
         sv.cast::<f32>().add(cap - 1).read_unaligned()
      } else {
         let (ptr, len) = (
            sv.cast::<*const f32>().read_unaligned(),
            sv.add(8).cast::<usize>().read_unaligned(),
         );
         if ptr.is_null() || len == 0 || len > cap || len > quad::MAX_REM_STACK_LEN {
            base_rem
         } else {
            ptr.add(len - 1).read_unaligned()
         }
      }
   };
   quad::sanitize_rem_size(raw)
}

/// Reads `rem_size` only when a matched style contains `LengthVal::Rem`.
pub(super) unsafe fn resolve_rem(window: *const c_void, syms: &PaintSyms, need_rem: bool) -> f32 {
   if !need_rem {
      return quad::DEFAULT_REM_SIZE;
   }
   // SAFETY: forwarded contract.
   unsafe { read_rem_size(window, syms.window_rem_size_off, syms.window_rem_stack_off) }
}

/// How a window shows lengths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Screen {
   /// Pixels of a point.
   pub(crate) scale: f32,
   /// Points of a `rem`, more of them the larger Discord's zoom is.
   pub(crate) rem:   f32,
}

impl Screen {
   /// Pixels of a length of one point in Discord's own unit, which grows with
   /// the zoom.
   pub(crate) fn pixels(self) -> f32 {
      self.scale * self.rem / 16.0
   }

   /// How much larger than usual Discord's zoom shows everything.
   pub(crate) fn zoom(self) -> f32 {
      self.rem / 16.0
   }

   /// The nearest place between two pixels, in points like `at`.
   pub(crate) fn between_pixels(self, at: f32) -> f32 {
      (at * self.scale).round() / self.scale
   }

   /// Of the window that is laid out on this thread now. `None` when the
   /// scanner has not found where Discord keeps it.
   pub(crate) fn now() -> Option<Self> {
      let syms = super::current_syms()?;
      let scale_off = syms.window_scale_off.filter(|&off| off != 0)?;
      let window = crate::theme_node::current_window();
      if window.is_null() {
         return None;
      }
      // SAFETY: the window is live during its layout, and the scanner has found
      // `Window::scale_factor: f32` and the `rem` fields at these offsets.
      let (scale, rem) = unsafe {
         (
            window
               .cast::<u8>()
               .add(scale_off)
               .cast::<f32>()
               .read_unaligned(),
            read_rem_size(window, syms.window_rem_size_off, syms.window_rem_stack_off),
         )
      };
      (0.5..=8.0).contains(&scale).then_some(Self { scale, rem })
   }
}

/// Tells where on the screen Discord paints now. Without a path nothing tells
/// the main screen from a menu, so the answer is [`Place::Above`].
///
/// # Safety
/// `window` must be null or point at a live `gpui::Window` whose
/// `element_id_stack` sits at `id_stack_off`.
pub(super) unsafe fn place(window: *const c_void, id_stack_off: usize) -> Place {
   // SAFETY: forwarded contract.
   let Some(path) = (unsafe { IdPath::from_window_stack(window.cast(), id_stack_off) }) else {
      return Place::Above;
   };
   Place::from_ids((0..path.len()).map(|i| {
      // SAFETY: `path` stays live for the detour call frame and `i < len`.
      unsafe { path.get(i) }.map(|id| id.name)
   }))
}

/// Reads `Window::element_id_stack` into a stack-local slice (heap fallback
/// only past 64 entries), strips trailing pseudo entries (or returns `None`
/// for colored pseudo tails when `skip_colored_pseudo` is set), and runs `f`.
///
/// # Safety
/// `window` must be null or point at a live `gpui::Window` whose
/// `element_id_stack` sits at `id_stack_off`.
pub(super) unsafe fn with_paint_path<R>(
   window: *const c_void,
   id_stack_off: usize,
   skip_colored_pseudo: bool,
   f: impl FnOnce(&[PathNode<'_>]) -> R,
) -> Option<R> {
   // SAFETY: forwarded contract.
   let id_path = unsafe { IdPath::from_window_stack(window.cast(), id_stack_off) }?;
   let raw_len = id_path.len();
   let node_at = |i: usize| {
      // SAFETY: `id_path` stays live for the detour call frame and `i <
      // raw_len`.
      let el = unsafe { id_path.get(i) }?;
      (!el.name.is_empty()).then_some(PathNode {
         id: Some(el.name),
         ..Default::default()
      })
   };
   let finish = |nodes: &[PathNode<'_>]| {
      let prefix = crate::gpui::THEME_PSEUDO_ID_PREFIX;
      if skip_colored_pseudo && quad::has_colored_pseudo_tail(nodes, prefix) {
         return None;
      }
      let end = quad::strip_pseudo_tail_len(nodes, prefix);
      (end > 0).then(|| f(&nodes[..end]))
   };
   if raw_len <= INLINE_PATH_SCRATCH {
      let mut buf = [PathNode::default(); INLINE_PATH_SCRATCH];
      let mut n = 0usize;
      for i in 0..raw_len {
         if let Some(node) = node_at(i) {
            buf[n] = node;
            n += 1;
         }
      }
      return finish(&buf[..n]);
   }
   let buf: Vec<PathNode<'_>> = (0..raw_len).filter_map(node_at).collect();
   finish(&buf)
}
