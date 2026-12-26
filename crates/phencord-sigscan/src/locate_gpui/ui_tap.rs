//! Locators behind the live UI tap: the functions every `Div` and every text
//! element is laid out through, and the `Interactivity` fields that identify an
//! element.

mod alloc_fields;
mod fonts;
mod hover;
mod id_stack;
mod keep_boxes;
#[cfg(test)] mod keep_boxes_tests;
mod listeners;
mod node;
mod node_refine;
mod node_refine_x64;
mod node_svg;
mod paint;
mod paint_decode;
mod paint_x64;

use std::collections::HashSet;

use alloc_fields::{
   constant_stores,
   dealloc_after,
   interactivity_fields,
};
pub use fonts::ThemeFontSigs;
pub(crate) use fonts::locate_theme_fonts;
pub use node::{
   ResolvedStyleOffsets,
   ThemeNodeSigs,
};
pub(crate) use node::{
   ThemeNodeAnchors,
   locate_theme_node,
};
pub use paint::ThemePaintSigs;
pub(crate) use paint::locate_theme_paint;
use serde::{
   Deserialize,
   Serialize,
};

use crate::{
   func_decode::{
      self,
      Step,
      StepOp,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
   locate_plugins::CodePatch,
   locate_settings::resolve_real_call,
};

/// `Div` inside `Drawable<Div>` (`0x88`) plus `Div::children` (`0x40`).
const DRAWABLE_ELEMENT_OFF: i64 = 0x88;
const DIV_CHILDREN_OFF: i64 = 0x40;
const DRAWABLE_CHILDREN_OFF: i64 = DRAWABLE_ELEMENT_OFF + DIV_CHILDREN_OFF;
/// Vtable slot of `ElementObject::request_layout`.
const REQUEST_LAYOUT_SLOT: u64 = 0x20;
/// `__rust_alloc` returns its pointer in `x0` on arm64 and in `rax` on x64,
/// both decode as `0`.
const RET_REG: u8 = 0;

/// Addresses and field offsets used by `phencord-loader/src/ui_tap`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiTapSigs {
   /// `(window, &image_cache, &closure) -> LayoutId`: every `Div` passes here
   /// before its children.
   pub div_layout_rva:        u64,
   /// `(&mut model, &layout, &mut text, &mut runs, window)`: every text passes
   /// here. `None` when the model is not laid out the way the loader reads it.
   pub text_model_rva:        Option<u64>,
   /// Discord's own `__rust_alloc(size, align)` and `__rust_dealloc(ptr, size,
   /// align)`. Everything handed over to Discord's elements has to come from
   /// them, its allocator counts sizes.
   pub alloc_rva:             u64,
   pub dealloc_rva:           u64,
   /// `Interactivity::element_id` (`Option<ElementId>`).
   pub element_id_off:        usize,
   /// `Interactivity::base_style` (`Box<StyleRefinement>`).
   pub style_off:             usize,
   /// `Interactivity` automation id, `Option<SharedString>` (the accessibility
   /// label follows it).
   pub automation_id_off:     Option<usize>,
   /// `Interactivity::mouse_down_listeners` (`Vec<Box<dyn Fn(...)>>`).
   #[serde(default)]
   pub mouse_down_vec_off:    Option<usize>,
   /// `Interactivity::mouse_up_listeners` (`Vec<Box<dyn Fn(...)>>`).
   #[serde(default)]
   pub mouse_up_vec_off:      Option<usize>,
   /// `Interactivity::mouse_move_listeners` (`Vec<Box<dyn Fn(...)>>`).
   #[serde(default)]
   pub mouse_move_vec_off:    Option<usize>,
   /// `Interactivity::mouse_exit_listeners` (`Vec<Box<dyn Fn(...)>>`).
   #[serde(default)]
   pub mouse_exit_vec_off:    Option<usize>,
   /// `Interactivity::click_listeners` (`Vec<Rc<dyn Fn(...)>>`).
   #[serde(default)]
   pub click_vec_off:         Option<usize>,
   /// `Interactivity::aux_click_listeners` (`Vec<Rc<dyn Fn(...)>>`).
   #[serde(default)]
   pub aux_click_vec_off:     Option<usize>,
   /// `App::propagate_event` byte flag (`0` stops mouse event propagation).
   #[serde(default)]
   pub app_propagate_off:     Option<usize>,
   /// `Hitbox::is_hovered(&self, window: &Window) -> bool`.
   #[serde(default)]
   pub hitbox_is_hovered_rva: Option<u64>,
   /// `Window::element_id_stack` (`SmallVec<[ElementId; 32]>`).
   #[serde(default)]
   pub window_id_stack_off:   Option<usize>,
   /// Allocation size passed to `__rust_alloc` for `Box<StyleRefinement>`.
   #[serde(default)]
   pub style_alloc_size:      Option<usize>,
   /// `Interactivity::hover_style` (`Option<Box<StyleRefinement>>`).
   #[serde(default)]
   pub hover_style_off:       Option<usize>,
   /// Reversible patch keeping labeled (`automation_id`/label) boxes without a
   /// screen reader (`leyline`/`mana-html` `gpui_backend.rs`).
   #[serde(default)]
   pub keep_boxes_patch:      Option<CodePatch>,
}

pub(super) struct UiTapAnchors<'a> {
   pub(super) div_new_va:               u64,
   pub(super) div_into_any_va:          u64,
   pub(super) stateful_into_any_va:     Option<u64>,
   pub(super) div_child_str_va:         Option<u64>,
   pub(super) div_id_va:                Option<u64>,
   pub(super) div_style_mut_va:         Option<u64>,
   pub(super) known_mouse_down_vec_off: Option<usize>,
   pub(super) hitbox_is_hovered_rva:    Option<u64>,
   pub(super) div_rs_slots:             &'a HashSet<u64>,
   pub(super) invalidation_rs_slots:    &'a HashSet<u64>,
   pub(super) gpui_backend_rs_slots:    &'a HashSet<u64>,
   pub(super) refs:                     &'a [CodeRef],
}

pub(super) fn locate_ui_tap(img: &BinaryImage<'_>, at: &UiTapAnchors<'_>) -> Option<UiTapSigs> {
   let div_layout_va = div_layout_from(img, at.div_into_any_va)?;
   // `Stateful<Div>` shares the function, a different answer means one of the
   // two is wrong.
   if let Some(stateful) = at.stateful_into_any_va {
      if div_layout_from(img, stateful) != Some(div_layout_va) {
         return None;
      }
   }
   let default_steps = interactivity_default(img, at.div_new_va)?;
   let element_id = element_id_off(img, at.div_id_va?)?;
   let style = last_load_offset(img, at.div_style_mut_va?)?;
   let (default_inter, alloc_va, style_alloc_size) =
      style_alloc_for_field(img, &default_steps, style)?;
   if !stores_none(img.arch, &default_steps, default_inter, element_id as i64) {
      return None;
   }
   let text_model_va = at
      .div_child_str_va
      .and_then(|va| text_model_from(img, va))
      .filter(|&va| alloc_call(img, &func_decode::decode_func_at(img, va)) == Some(alloc_va));
   let automation_id_off = interactivity_fields(img, &default_steps);
   let listener_offs = listeners::locate_listener_offsets(
      img,
      at.div_rs_slots,
      at.refs,
      style,
      element_id,
      at.known_mouse_down_vec_off,
   );
   let app_propagate_off =
      listeners::locate_app_propagate_off(img, at.invalidation_rs_slots, at.refs);
   let window_id_stack_off = id_stack::locate_window_id_stack_off(
      img,
      &request_layouts(img, at.div_into_any_va),
      div_layout_va,
   );
   let hover_style_off = hover::locate_hover_style_off(
      img,
      div_layout_va,
      &default_steps,
      Some(default_inter),
      style,
   );
   let keep_boxes_patch =
      keep_boxes::locate_keep_boxes_patch(img, at.gpui_backend_rs_slots, at.refs);
   Some(UiTapSigs {
      div_layout_rva: img.va_to_rva(div_layout_va),
      text_model_rva: text_model_va.map(|va| img.va_to_rva(va)),
      alloc_rva: img.va_to_rva(alloc_va),
      dealloc_rva: img.va_to_rva(dealloc_after(img, alloc_va)?),
      element_id_off: element_id,
      style_off: style,
      automation_id_off,
      mouse_down_vec_off: listener_offs.map(|l| l.mouse_down),
      mouse_up_vec_off: listener_offs.map(|l| l.mouse_up),
      mouse_move_vec_off: listener_offs.map(|l| l.mouse_move),
      mouse_exit_vec_off: listener_offs.map(|l| l.mouse_exit),
      click_vec_off: listener_offs.map(|l| l.click),
      aux_click_vec_off: listener_offs.map(|l| l.aux_click),
      app_propagate_off,
      hitbox_is_hovered_rva: at.hitbox_is_hovered_rva,
      window_id_stack_off,
      style_alloc_size: Some(style_alloc_size),
      hover_style_off,
      keep_boxes_patch,
   })
}

/// Follows every vtable `into_any_va` loads to its `request_layout`.
fn request_layouts(img: &BinaryImage<'_>, into_any_va: u64) -> Vec<Vec<Step>> {
   func_decode::decode_func_at(img, into_any_va)
      .iter()
      .filter_map(|s| {
         match s.op {
            StepOp::Addr { target, .. } => img.read_ptr(target + REQUEST_LAYOUT_SLOT),
            _ => None,
         }
      })
      .filter(|&slot| img.text.contains_va(slot))
      .map(|slot| {
         let steps = func_decode::decode_func(img, slot, slot + 8);
         let real = match steps.first() {
            Some(&Step {
               op: StepOp::Jump { target },
               ..
            }) => target,
            _ => slot,
         };
         func_decode::decode_func_at(img, real)
      })
      .collect()
}

/// `Drawable<Div>::request_layout` passes `&self.element.children` to the
/// function we look for (directly at `+0xc8` when `<Div as
/// Element>::request_layout` is inlined, or via `+0x88` -> `+0x40` on Linux ELF
/// builds where it stays outlined).
fn div_layout_from(img: &BinaryImage<'_>, into_any_va: u64) -> Option<u64> {
   let first_call_after = |steps: &[Step], off: i64| -> Option<u64> {
      let at = steps.iter().position(|s| {
         matches!(s.op, StepOp::AddImm { rn, imm, .. }
                if imm == off && !func_decode::is_stack_reg(img.arch, rn))
      })?;
      steps[at + 1..].iter().find_map(|s| {
         match s.op {
            StepOp::Call { target } => resolve_real_call(img, target),
            _ => None,
         }
      })
   };
   request_layouts(img, into_any_va).iter().find_map(|steps| {
      first_call_after(steps, DRAWABLE_CHILDREN_OFF).or_else(|| {
         let elem_layout = first_call_after(steps, DRAWABLE_ELEMENT_OFF)?;
         let inner = func_decode::decode_func_at(img, elem_layout);
         first_call_after(&inner, DIV_CHILDREN_OFF)
      })
   })
}

/// `<SharedString as Element>::request_layout` allocates a `TextLayout` and
/// builds its model (2 call hops in `2.0.101081`, 3 on Mac/Win `2.0.101686`, 4
/// on Linux ELF `2.0.101686`).
fn text_model_from(img: &BinaryImage<'_>, div_child_str_va: u64) -> Option<u64> {
   let into_any = *real_calls(img, &func_decode::decode_func_at(img, div_child_str_va)).first()?;
   let mut visited = HashSet::new();
   for drawable in request_layouts(img, into_any) {
      let mut frontier: Vec<u64> = real_calls(img, &drawable).into_iter().take(2).collect();
      for _depth in 0..4 {
         let mut next = Vec::new();
         for va in frontier {
            if !visited.insert(va) {
               continue;
            }
            if is_text_model_builder(img, va) {
               return Some(va);
            }
            next.extend(
               real_calls(img, &func_decode::decode_func_at(img, va))
                  .into_iter()
                  .take(4),
            );
         }
         frontier = next;
      }
   }
   None
}

fn real_calls(img: &BinaryImage<'_>, steps: &[Step]) -> Vec<u64> {
   steps
      .iter()
      .filter_map(|s| {
         match s.op {
            StepOp::Call { target } => resolve_real_call(img, target),
            _ => None,
         }
      })
      .collect()
}

/// Checks the parts of the model and of `TextRun` the loader touches: the
/// default run is `0x90` bytes with its length at `+0x40`, the model keeps the
/// runs at `+0xc8` or `+0xd0` and the text right behind them. The loader sees
/// in every model which of the two it is.
fn is_text_model_builder(img: &BinaryImage<'_>, va: u64) -> bool {
   let Some(range) = img.find_function(va) else {
      return false;
   };
   if !(0x200..0x800).contains(&(range.end - range.start)) {
      return false;
   }
   let steps = func_decode::decode_func_at(img, va);
   // On Linux ELF (`-fomit-frame-pointer`), `rbp` (reg 5) is a callee-saved GPR
   // that often holds a live pointer; only exclude `rbp` when the prologue
   // establishes it from `rsp`.
   let has_fp = uses_rbp_fp(img, &steps);
   let is_local_stack = |reg: u8| {
      match img.arch {
         Arch::Arm64 => func_decode::is_stack_reg(Arch::Arm64, reg),
         Arch::X64 => reg == 4 || (has_fp && reg == 5),
      }
   };
   let stores = |offset: i64, size: u8| {
      steps.iter().any(|s| {
         matches!(s.op, StepOp::Store { base, offset: o, size: z, .. }
                if o == offset
                    && (z == size || (size == 8 && z == 16))
                    && !is_local_stack(base))
      })
   };
   // arm64 writes these words in pairs, a pair is reported by its first word.
   steps
      .iter()
      .any(|s| matches!(s.op, StepOp::MovImm { value: 0x90, .. }))
      && stores(0x40, 8)
      && (stores(0xC8, 8) || stores(0xD0, 8))
      && (stores(0xD8, 8) || stores(0xE0, 8))
      && (stores(0xF8, 8) || stores(0x100, 8))
}

/// `Div::id` writes `Some(id)` right after it asks for the `Interactivity`.
fn element_id_off(img: &BinaryImage<'_>, div_id_va: u64) -> Option<usize> {
   func_decode::decode_func_at(img, div_id_va)
      .iter()
      .find_map(|s| {
         match s.op {
            StepOp::AddImm { rn, imm, .. }
               if (0x100..0x800).contains(&imm) && !func_decode::is_stack_reg(img.arch, rn) =>
            {
               Some(imm as usize)
            },
            _ => None,
         }
      })
}

/// `Div::style` is `&mut self.interactivity.base_style`, its last load reads
/// the `Box`.
fn last_load_offset(img: &BinaryImage<'_>, div_style_mut_va: u64) -> Option<usize> {
   func_decode::decode_func_at(img, div_style_mut_va)
      .iter()
      .take_while(|s| !matches!(s.op, StepOp::Ret))
      .filter_map(|s| {
         match s.op {
            StepOp::Load {
               base,
               offset,
               size: 8,
               ..
            } if (0x100..0x800).contains(&offset) && !func_decode::is_stack_reg(img.arch, base) => {
               Some(offset as usize)
            },
            _ => None,
         }
      })
      .last()
}

/// `Div::id` and `Div::style` give one offset each, read from a single
/// instruction. The UI tap reads and writes `Interactivity` through them, so
/// `Interactivity::default` has to confirm both.
#[cfg(test)]
fn interactivity_offsets(
   img: &BinaryImage<'_>,
   default_steps: &[Step],
   alloc_va: u64,
   div_id_va: u64,
   div_style_mut_va: u64,
) -> Option<(usize, usize)> {
   let offsets = (
      element_id_off(img, div_id_va)?,
      last_load_offset(img, div_style_mut_va)?,
   );
   confirmed_by_default(img, default_steps, alloc_va, offsets).then_some(offsets)
}

/// `Interactivity::default` moves the `Box` it allocates into `base_style` and
/// starts `element_id` as `None` (`0xff`), both through the pointer to the new
/// `Interactivity`.
#[cfg(test)]
fn confirmed_by_default(
   img: &BinaryImage<'_>,
   steps: &[Step],
   alloc_va: u64,
   (element_id, style): (usize, usize),
) -> bool {
   let Some((inter, boxed)) = boxed_field(img, steps, alloc_va) else {
      return false;
   };
   boxed == style as i64 && stores_none(img.arch, steps, inter, element_id as i64)
}

/// Whether an x64 prologue establishes `rbp` (reg 5) as a frame pointer from
/// `rsp` (reg 4).
pub(super) fn uses_rbp_fp(img: &BinaryImage<'_>, steps: &[Step]) -> bool {
   img.arch == Arch::X64
      && steps.iter().take(16).any(|s| {
         matches!(
            s.op,
            StepOp::MovReg { rd: 5, rm: 4 } | StepOp::AddImm { rd: 5, rn: 4, .. }
         )
      })
}

/// `(base, offset)` of the only field the pointer from the first call to
/// `alloc_va` is stored into.
#[cfg(test)]
fn boxed_field(img: &BinaryImage<'_>, steps: &[Step], alloc_va: u64) -> Option<(u8, i64)> {
   let call = steps.iter().position(|s| {
        matches!(s.op, StepOp::Call { target } if resolve_real_call(img, target) == Some(alloc_va))
    })?;
   boxed_field_from_call(img, steps, call)
}

/// `(base, offset)` of the only field the pointer returned by the call at
/// `call_idx` is stored into, tracking register copies and stack spills across
/// `StyleRefinement::default` / `memcpy` until no tracked register or stack
/// slot remains.
fn boxed_field_from_call(
   img: &BinaryImage<'_>,
   steps: &[Step],
   call_idx: usize,
) -> Option<(u8, i64)> {
   let has_fp = uses_rbp_fp(img, steps);
   let is_local_stack = |reg: u8| {
      match img.arch {
         Arch::Arm64 => func_decode::is_stack_reg(Arch::Arm64, reg),
         Arch::X64 => reg == 4 || (has_fp && reg == 5),
      }
   };
   let is_saved = |reg: u8| {
      listeners::is_callee_saved_for_abi(img, reg) || (img.arch == Arch::X64 && !has_fp && reg == 5)
   };
   let mut ptr_regs: HashSet<u8> = HashSet::from([RET_REG]);
   let mut ptr_slots: HashSet<(u8, i64)> = HashSet::new();
   let mut fields = Vec::new();
   for s in &steps[call_idx + 1..] {
      match s.op {
         StepOp::Store {
            reg: Some(r),
            base,
            offset,
            size: 8,
            ..
         } if ptr_regs.contains(&r) => {
            if is_local_stack(base) {
               ptr_slots.insert((base, offset));
            } else {
               fields.push((base, offset));
            }
         },
         StepOp::Store {
            base,
            offset,
            size: 8,
            ..
         } if is_local_stack(base) => {
            ptr_slots.remove(&(base, offset));
         },
         StepOp::Load {
            reg,
            base,
            offset,
            size: 8,
         } if is_local_stack(base) => {
            if ptr_slots.contains(&(base, offset)) {
               ptr_regs.insert(reg);
            } else {
               ptr_regs.remove(&reg);
            }
         },
         StepOp::MovReg { rd, rm } => {
            if ptr_regs.contains(&rm) {
               ptr_regs.insert(rd);
            } else {
               ptr_regs.remove(&rd);
            }
         },
         StepOp::MovImm { reg, .. } | StepOp::Load { reg, .. } | StepOp::Addr { reg, .. } => {
            ptr_regs.remove(&reg);
         },
         StepOp::AddImm { rd, .. } => {
            ptr_regs.remove(&rd);
         },
         StepOp::Call { .. } => {
            ptr_regs.retain(|&r| is_saved(r));
         },
         StepOp::Jump { .. } | StepOp::Ret => break,
         _ => {},
      }
      if ptr_regs.is_empty() && ptr_slots.is_empty() {
         break;
      }
   }
   match fields[..] {
      [field] => Some(field),
      _ => None,
   }
}

/// Whether `steps` write `None` (`0xff`) into the byte at `base + offset`.
fn stores_none(arch: Arch, steps: &[Step], base: u8, offset: i64) -> bool {
   let through_base: Vec<Step> = steps
      .iter()
      .copied()
      .filter(|s| !matches!(s.op, StepOp::Store { base: b, .. } if b != base))
      .collect();
   constant_stores(arch, &through_base)
      .get(&(offset, 1))
      .is_some_and(|v| v & 0xFF == 0xFF)
}

/// `Div::new` calls `Interactivity::default`, the only callee that fills dozens
/// of fields.
fn interactivity_default(img: &BinaryImage<'_>, div_new_va: u64) -> Option<Vec<Step>> {
   func_decode::decode_func_at(img, div_new_va)
      .iter()
      .find_map(|s| {
         let StepOp::Call { target } = s.op else {
            return None;
         };
         let steps = func_decode::decode_func_at(img, resolve_real_call(img, target)?);
         (constant_stores(img.arch, &steps).len() >= 40).then_some(steps)
      })
}

/// Target and allocation size if `steps[call_idx]` is a call to
/// `__rust_alloc(size, 8)` with `size` in `0x40..0x1000`.
fn alloc_call_at(img: &BinaryImage<'_>, steps: &[Step], call_idx: usize) -> Option<(u64, usize)> {
   if call_idx < 2 {
      return None;
   }
   let (arg0, arg1) = (func_decode::arg0_reg(img), func_decode::arg1_reg(img));
   let (size, target) = match [
      steps[call_idx - 2].op,
      steps[call_idx - 1].op,
      steps[call_idx].op,
   ] {
      [
         StepOp::MovImm {
            reg: a,
            value: size,
         },
         StepOp::MovImm { reg: b, value: 8 },
         StepOp::Call { target },
      ] if a == arg0 && b == arg1 => (size, target),
      [
         StepOp::MovImm { reg: a, value: 8 },
         StepOp::MovImm {
            reg: b,
            value: size,
         },
         StepOp::Call { target },
      ] if a == arg1 && b == arg0 => (size, target),
      _ => return None,
   };
   (0x40..0x1000)
      .contains(&size)
      .then(|| resolve_real_call(img, target).map(|va| (va, size as usize)))
      .flatten()
}

/// Finds the unique `__rust_alloc(size, 8)` call in `steps` whose returned
/// pointer is traced by `boxed_field_from_call` into `dst + style_off`,
/// returning `(dst_reg, alloc_va, size)`.
fn style_alloc_for_field(
   img: &BinaryImage<'_>,
   steps: &[Step],
   style_off: usize,
) -> Option<(u8, u64, usize)> {
   let mut found: Option<(u8, u64, usize)> = None;
   for idx in 0..steps.len() {
      let Some((alloc_va, size)) = alloc_call_at(img, steps, idx) else {
         continue;
      };
      let Some((inter, off)) = boxed_field_from_call(img, steps, idx) else {
         continue;
      };
      if off != style_off as i64 {
         continue;
      }
      match found {
         None => found = Some((inter, alloc_va, size)),
         Some(prev) if prev == (inter, alloc_va, size) => {},
         Some(_) => return None,
      }
   }
   found
}

/// Target and allocation size of the first `__rust_alloc(size, 8)`.
fn alloc_call_with_size(img: &BinaryImage<'_>, steps: &[Step]) -> Option<(u64, usize)> {
   (0..steps.len()).find_map(|idx| alloc_call_at(img, steps, idx))
}

fn alloc_call(img: &BinaryImage<'_>, steps: &[Step]) -> Option<u64> {
   alloc_call_with_size(img, steps).map(|(va, _)| va)
}

/// Registers every supported ABI keeps across a call.
fn is_callee_saved(arch: Arch, reg: u8) -> bool {
   match arch {
      Arch::Arm64 => (19..=28).contains(&reg),
      Arch::X64 => matches!(reg, 3 | 12..=15),
   }
}

#[cfg(test)] mod node_tests;
#[cfg(test)] mod paint_tests;
#[cfg(test)] mod tests;
#[cfg(test)] mod tests_listeners;
