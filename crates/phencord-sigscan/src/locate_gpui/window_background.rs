//! The method that lets a wallpaper show through Discord's window.
//!
//! GPUI wipes every frame with a solid color unless the window was made with a
//! see-through background, and what lies behind the window stays hidden.
//! `PlatformWindow::set_background_appearance` changes that for a window that
//! is already open. It is known by the names its own body uses and by the
//! method table it stands in. The host looks for that table in a live window
//! before it calls the method.

use std::collections::{
   BTreeSet,
   HashSet,
};

use serde::{
   Deserialize,
   Serialize,
};

use crate::{
   func_decode::{
      self,
      Change,
      Step,
      StepOp,
   },
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      CodeRef,
   },
};

/// Everything the system needs is known or nothing is.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowBackgroundSigs {
   /// Method table of the window GPUI has for this system (`MacWindow`,
   /// `WindowsWindow`) as `dyn PlatformWindow`.
   pub window_vtable_rva:   Option<u64>,
   /// `set_background_appearance(&self, WindowBackgroundAppearance)` out of
   /// that table.
   pub set_background_rva:  Option<u64>,
   /// Windows only. Where the state a `WindowsWindow` points to keeps the
   /// window's handle.
   pub hwnd_off:            Option<u64>,
   /// Windows only. `(HWND, bool)`, takes the solid layer out of the window
   /// and keeps it out while the last call said `true`.
   pub hide_base_layer_rva: Option<u64>,
}

/// How far from a helper its caller is looked for. The two come from one source
/// file and end up tens of kilobytes apart.
const CALLER_REACH: u64 = 0x10_0000;
/// No method table is longer, the one of the window has about 140 methods.
const MAX_TABLE_BYTES: u64 = 0x1000;
/// Sizes in a method table are those of a struct, an address is far above.
const MAX_STRUCT_BYTES: u64 = 0x10_0000;

/// What Discord logs when the layer could not be taken away.
const LAYER_NOT_REMOVED: &[u8] = b"composition: backdrop not removed";
/// What it logs when the window's accent could not be reset, the other half of
/// making a window see-through.
const ACCENT_NOT_CLEARED: &[u8] = b"composition: the window's DWM accent wasn't cleared";

/// Where the names the functions use lie.
pub(crate) struct WindowBackgroundAnchors {
   /// Of the method, one set per name.
   names:      Vec<HashSet<u64>>,
   /// [`LAYER_NOT_REMOVED`] and [`ACCENT_NOT_CLEARED`], empty outside of
   /// Windows.
   base_layer: [HashSet<u64>; 2],
}

impl WindowBackgroundAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      let names: &[&[u8]] = match (img.format, img.arch) {
         (BinaryFormat::MachO, Arch::Arm64) => &[b"setOpaque:\0", b"setBackgroundColor:\0"],
         (BinaryFormat::Pe, Arch::X64) => &[b"SetWindowCompositionAttribute\0"],
         // The host has no way to call into Discord's window on the others.
         _ => &[],
      };
      let places = |name: &[u8]| img.find_bytes_in_rodata(name).into_iter().collect();
      let has_base_layer = (img.format, img.arch) == (BinaryFormat::Pe, Arch::X64);
      Self {
         names:      names.iter().map(|name| places(name)).collect(),
         base_layer: [LAYER_NOT_REMOVED, ACCENT_NOT_CLEARED].map(|text| {
            if has_base_layer {
               places(text)
            } else {
               HashSet::new()
            }
         }),
      }
   }

   pub(crate) fn extend_targets(&self, targets: &mut HashSet<u64>) {
      targets.extend(self.names.iter().chain(&self.base_layer).flatten());
   }

   pub(crate) fn locate(&self, img: &BinaryImage<'_>, refs: &[CodeRef]) -> WindowBackgroundSigs {
      let mut funcs = self.naming_all(img, refs);
      if img.format == BinaryFormat::Pe {
         funcs = with_setter_shape(img, &funcs);
      }
      let found: BTreeSet<(u64, u64)> = slots_holding(img, &funcs)
         .into_iter()
         .filter_map(|(slot, func)| Some((table_start(img, slot)?, func)))
         .collect();
      let Some((table, func)) = only(found) else {
         return WindowBackgroundSigs::default();
      };
      let mut sigs = WindowBackgroundSigs {
         window_vtable_rva: Some(img.va_to_rva(table)),
         set_background_rva: Some(img.va_to_rva(func)),
         ..WindowBackgroundSigs::default()
      };
      if img.format == BinaryFormat::Pe {
         // Without the switch the solid layer would hide the wallpaper.
         let (Some(off), Some(hide)) = (handle_offset(img, func), self.layer_switch(img, refs))
         else {
            return WindowBackgroundSigs::default();
         };
         sigs.hwnd_off = Some(off);
         sigs.hide_base_layer_rva = Some(img.va_to_rva(hide));
      }
      sigs
   }

   /// Functions that use every one of the names.
   fn naming_all(&self, img: &BinaryImage<'_>, refs: &[CodeRef]) -> BTreeSet<u64> {
      self
         .names
         .iter()
         .map(|places| naming(img, refs, places))
         .reduce(|all, next| &all & &next)
         .unwrap_or_default()
   }

   /// The function that takes the solid layer away and then resets the accent.
   /// The linker keeps it next to the second of the two.
   fn layer_switch(&self, img: &BinaryImage<'_>, refs: &[CodeRef]) -> Option<u64> {
      let [removing, resetting] = &self.base_layer;
      let removing = naming(img, refs, removing);
      let is_switch = |func: u64| {
         let steps = func_decode::decode_func_at(img, func);
         let removes =
            |step: &Step| matches!(step.op, StepOp::Call { target } if removing.contains(&target));
         second_arg_store(img, &steps).is_some() && steps.iter().any(removes)
      };
      let switches = naming(img, refs, resetting)
         .into_iter()
         .flat_map(|reset| callers_near(img, reset))
         .filter(|&func| is_switch(func))
         .collect();
      only(switches)
   }
}

/// Functions that use one of `places`.
fn naming(img: &BinaryImage<'_>, refs: &[CodeRef], places: &HashSet<u64>) -> BTreeSet<u64> {
   refs
      .iter()
      .filter(|r| places.contains(&r.target_va))
      .filter_map(|r| img.find_function(r.insn_va))
      .map(|f| f.start)
      .collect()
}

/// Functions near `func` that call it or jump to it.
fn callers_near(img: &BinaryImage<'_>, func: u64) -> Vec<u64> {
   func_decode::find_callers_near(img, func, CALLER_REACH)
      .into_iter()
      .filter_map(|site| img.find_function(site))
      .map(|f| f.start)
      .collect()
}

/// The one member of a set that must not have more.
fn only<T: Ord>(set: BTreeSet<T>) -> Option<T> {
   let mut members = set.into_iter();
   match (members.next(), members.next()) {
      (Some(member), None) => Some(member),
      _ => None,
   }
}

/// On Windows the name is used by a helper, and the method is the one that
/// calls it. The helper itself counts too, in case a build has it inlined.
fn with_setter_shape(img: &BinaryImage<'_>, helpers: &BTreeSet<u64>) -> BTreeSet<u64> {
   let callers = helpers.iter().flat_map(|&helper| callers_near(img, helper));
   helpers
      .iter()
      .copied()
      .chain(callers)
      .filter(|&func| second_arg_store(img, &func_decode::decode_func_at(img, func)).is_some())
      .collect()
}

/// The place where a function writes its second argument down as one byte
/// behind a pointer, before it calls anything. The method does so with the new
/// appearance. Returns its number in `steps` and the register with the pointer.
fn second_arg_store(img: &BinaryImage<'_>, steps: &[Step]) -> Option<(usize, u8)> {
   let mut copies = HashSet::from([func_decode::arg1_reg(img)]);
   for (i, step) in steps.iter().enumerate() {
      match step.op {
         StepOp::Store {
            reg: Some(reg),
            base,
            size: 1,
            ..
         } if copies.contains(&reg) && !func_decode::is_stack_reg(img.arch, base) => {
            return Some((i, base));
         },
         StepOp::MovReg { rd, rm } if copies.contains(&rm) => {
            copies.insert(rd);
         },
         // The argument registers belong to somebody else from here on.
         StepOp::Call { .. } | StepOp::IndirectBranch | StepOp::Ret => return None,
         _ => copies.retain(|&reg| func_decode::change_of(img, step, reg) != Change::Yes),
      }
   }
   None
}

/// Where the state of the window keeps the handle. The method takes the state
/// out of the window, writes the appearance there and then takes the handle for
/// its first call. The register with the state has to stay the same in between:
/// the offset counts from the state and from nothing else.
fn handle_offset(img: &BinaryImage<'_>, method: u64) -> Option<u64> {
   let steps = func_decode::decode_func_at(img, method);
   let (stored, state) = second_arg_store(img, &steps)?;
   let window = func_decode::arg0_reg(img);
   let takes_state = |step: &Step| matches!(step.op, StepOp::Load { reg, base, offset: 0, size: 8 } if reg == state && base == window);
   let taken = steps[..stored].iter().rposition(takes_state)?;
   let stays = |step: &Step, reg: u8| func_decode::change_of(img, step, reg) == Change::No;
   if !steps[..taken].iter().all(|step| stays(step, window)) {
      return None;
   }
   for (i, step) in steps.iter().enumerate().skip(taken + 1) {
      match step.op {
         StepOp::Load {
            reg,
            base,
            offset,
            size: 8,
         } if i > stored && base == state && reg == window => {
            return u64::try_from(offset)
               .ok()
               .filter(|offset| offset.is_multiple_of(8));
         },
         StepOp::Call { .. } | StepOp::Jump { .. } | StepOp::IndirectBranch | StepOp::Ret => break,
         _ if !stays(step, state) => break,
         _ => {},
      }
   }
   None
}

/// Every place in the data that holds the address of one of `funcs`, found in
/// one walk for all of them.
fn slots_holding(img: &BinaryImage<'_>, funcs: &BTreeSet<u64>) -> Vec<(u64, u64)> {
   let targets: HashSet<u64> = funcs.iter().copied().collect();
   crate::index::data_pointers(img, &targets)
      .into_iter()
      .map(|s| (s.va, s.target_va))
      .collect()
}

/// The start of the method table `slot` stands in: drop glue, size, alignment,
/// then the methods.
fn table_start(img: &BinaryImage<'_>, slot: u64) -> Option<u64> {
   let is_address =
      |va: u64| img.text.contains_va(va) || img.data.iter().any(|section| section.contains_va(va));
   // Going back from a method, the alignment is the first word that is neither
   // an address (of a method or of a supertrait's table) nor the zero of a
   // method that trait objects do not have.
   let align_va = (1..=MAX_TABLE_BYTES / 8)
      .map_while(|back| slot.checked_sub(8 * back))
      .find(|&va| {
         img.read_u64(va)
            .is_none_or(|raw| raw != 0 && !img.decode_pointer(raw).is_some_and(is_address))
      })?;
   let (size_va, drop_va) = (align_va.checked_sub(8)?, align_va.checked_sub(16)?);
   let (align, size) = (img.read_u64(align_va)?, img.read_u64(size_va)?);
   // Types without drop glue have a zero there.
   let drop_fits = img.read_u64(drop_va)? == 0
      || img
         .read_ptr(drop_va)
         .is_some_and(|va| img.text.contains_va(va));
   (align.is_power_of_two() && size < MAX_STRUCT_BYTES && size % align == 0 && drop_fits)
      .then_some(drop_va)
}

#[cfg(test)]
#[path = "window_background_tests.rs"]
mod tests;
