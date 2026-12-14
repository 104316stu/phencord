//! Patches for `NoSystemBadge` on Windows: the unread count on the taskbar button and the tray dot.
//!
//! The count is an overlay icon. Discord gets its `ITaskbarList3` from one function that passes
//! `CLSID_TaskbarList` to `CoCreateInstance`, and the badge updater, one of the callers of that
//! function, calls a small wrapper around `SetOverlayIcon(hwnd, icon, text)` (vtable slot 18).
//! The tray icon is chosen from an array of names that starts with `tray.png`, `tray-unread.png`.
//! Both patches exist for x86_64 Windows images only, every other image gets `None`.

use std::collections::HashSet;

use crate::func_decode;
use crate::image::{Arch, BinaryFormat, BinaryImage, CodeRef};

use super::CodePatch;

/// `CLSID_TaskbarList` {56FDF344-FD6D-11D0-958A-006097C9A090} as it is stored in memory.
const CLSID_TASKBAR_LIST: [u8; 16] = [
    0x44, 0xf3, 0xfd, 0x56, 0x6d, 0xfd, 0xd0, 0x11, 0x95, 0x8a, 0x00, 0x60, 0x97, 0xc9, 0xa0, 0x90,
];

/// String literals are stored back to back, so the plain icon name runs into the unread one.
const TRAY_ICON_NAMES: &[u8] = b"tray.pngtray-unread.png";

fn applies(img: &BinaryImage<'_>) -> bool {
    img.format == BinaryFormat::Pe && img.arch == Arch::X64
}

fn only<T: Copy>(items: &[T]) -> Option<T> {
    match items {
        [one] => Some(*one),
        _ => None,
    }
}

/// Read-only data addresses whose code references the two locators need.
pub(crate) fn anchor_vas(img: &BinaryImage<'_>) -> HashSet<u64> {
    if !applies(img) {
        return HashSet::new();
    }
    [CLSID_TASKBAR_LIST.as_slice(), TRAY_ICON_NAMES]
        .into_iter()
        .filter_map(|needle| only(&img.find_bytes_in_rodata(needle)))
        .collect()
}

/// Makes the overlay wrapper pass no icon, which removes the count from the taskbar button.
pub(super) fn locate_taskbar_overlay_patch(
    img: &BinaryImage<'_>,
    refs: &[CodeRef],
) -> Option<CodePatch> {
    if !applies(img) {
        return None;
    }
    let clsid = only(&img.find_bytes_in_rodata(&CLSID_TASKBAR_LIST))?;
    let getters: HashSet<u64> = refs
        .iter()
        .filter(|r| r.target_va == clsid)
        .filter_map(|r| img.find_function(r.insn_va))
        .map(|f| f.start)
        .collect();
    if getters.len() != 1 {
        return None;
    }

    let mut callers = HashSet::new();
    let mut callees = HashSet::new();
    let mut patches = Vec::new();
    for (site, _) in func_decode::find_callers(img, &getters) {
        let Some(caller) = img.find_function(site) else {
            continue;
        };
        if !callers.insert(caller.start) {
            continue;
        }
        for (_, callee) in func_decode::func_calls(img, caller.start, caller.end) {
            let Some(f) = img.find_function(callee) else {
                continue;
            };
            if f.start == callee && callees.insert(callee) {
                patches.extend(x64::overlay_icon_argument(img, f.start, f.end));
            }
        }
    }
    if patches.len() == 1 {
        patches.pop()
    } else {
        None
    }
}

/// Makes the tray choose `tray.png` where it would choose `tray-unread.png`.
pub(super) fn locate_tray_unread_patch(
    img: &BinaryImage<'_>,
    refs: &[CodeRef],
) -> Option<CodePatch> {
    if !applies(img) {
        return None;
    }
    let names = only(&img.find_bytes_in_rodata(TRAY_ICON_NAMES))?;
    let sites: Vec<u64> = refs
        .iter()
        .filter(|r| r.target_va == names)
        .map(|r| r.insn_va)
        .collect();
    let site = only(&sites)?;
    let func = img.find_function(site)?;
    x64::unread_flag_load_before(img, func.start, site)
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
mod x64 {
    use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};

    use super::CodePatch;
    use crate::image::BinaryImage;

    /// Byte offset of `ITaskbarList3::SetOverlayIcon` in the interface's vtable.
    const SET_OVERLAY_ICON_SLOT: u64 = 18 * 8;

    fn decode<'a>(
        img: &BinaryImage<'a>,
        start: u64,
        end: u64,
    ) -> Option<(&'a [u8], Vec<Instruction>)> {
        let bytes = img.text.slice_at(start, end.checked_sub(start)? as usize)?;
        let mut dec = Decoder::with_ip(64, bytes, start, DecoderOptions::NONE);
        let mut insns = Vec::new();
        while dec.can_decode() {
            insns.push(dec.decode());
        }
        Some((bytes, insns))
    }

    fn patch(
        img: &BinaryImage<'_>,
        bytes: &[u8],
        start: u64,
        insn: &Instruction,
        new: Vec<u8>,
    ) -> CodePatch {
        let off = (insn.ip() - start) as usize;
        CodePatch {
            rva: img.va_to_rva(insn.ip()),
            orig_bytes: bytes[off..off + insn.len()].to_vec(),
            patch_bytes: new,
        }
    }

    /// `mov reg, [reg + 0x90]`: the `SetOverlayIcon` pointer read from the vtable.
    fn loads_overlay_slot(insn: &Instruction) -> bool {
        insn.mnemonic() == Mnemonic::Mov
            && insn.op0_kind() == OpKind::Register
            && insn.op0_register().is_gpr64()
            && insn.op1_kind() == OpKind::Memory
            && !matches!(insn.memory_base(), Register::None | Register::RIP)
            && insn.memory_index() == Register::None
            && insn.memory_displacement64() == SET_OVERLAY_ICON_SLOT
    }

    /// In a function that reads the `SetOverlayIcon` slot and then calls through a pointer, the
    /// last `mov r8, reg` before that call sets the icon argument. It becomes `xor r8d, r8d`.
    pub(super) fn overlay_icon_argument(
        img: &BinaryImage<'_>,
        start: u64,
        end: u64,
    ) -> Option<CodePatch> {
        let (bytes, insns) = decode(img, start, end)?;
        let mut slot_loaded = false;
        let mut icon = None;
        for insn in &insns {
            if loads_overlay_slot(insn) {
                slot_loaded = true;
                icon = None;
            } else if slot_loaded
                && insn.mnemonic() == Mnemonic::Mov
                && insn.len() == 3
                && insn.op0_kind() == OpKind::Register
                && insn.op0_register() == Register::R8
                && insn.op1_kind() == OpKind::Register
                && insn.op1_register().is_gpr64()
            {
                icon = Some(*insn);
            } else if slot_loaded
                && insn.mnemonic() == Mnemonic::Call
                && matches!(insn.op0_kind(), OpKind::Memory | OpKind::Register)
            {
                return icon.map(|i| patch(img, bytes, start, &i, vec![0x45, 0x31, 0xc0]));
            }
        }
        None
    }

    /// The instruction right before the reference to the icon names must load the unread flag as
    /// the array index (`mov al, [frame + disp]`). It becomes `xor eax, eax`, index 0 is
    /// `tray.png`.
    pub(super) fn unread_flag_load_before(
        img: &BinaryImage<'_>,
        start: u64,
        site: u64,
    ) -> Option<CodePatch> {
        let (bytes, insns) = decode(img, start, site)?;
        let pick = insns.last()?;
        let loads_flag = pick.next_ip() == site
            && pick.mnemonic() == Mnemonic::Mov
            && pick.op0_kind() == OpKind::Register
            && pick.op0_register() == Register::AL
            && pick.op1_kind() == OpKind::Memory
            && !matches!(pick.memory_base(), Register::None | Register::RIP)
            && pick.memory_index() == Register::None;
        if !loads_flag {
            return None;
        }
        let mut new = vec![0x31, 0xc0];
        new.resize(pick.len(), 0x90);
        Some(patch(img, bytes, start, pick, new))
    }
}

#[cfg(not(any(target_arch = "x86_64", feature = "all-targets")))]
mod x64 {
    use super::CodePatch;
    use crate::image::BinaryImage;

    pub(super) fn overlay_icon_argument(_: &BinaryImage<'_>, _: u64, _: u64) -> Option<CodePatch> {
        None
    }

    pub(super) fn unread_flag_load_before(
        _: &BinaryImage<'_>,
        _: u64,
        _: u64,
    ) -> Option<CodePatch> {
        None
    }
}

#[cfg(all(test, any(target_arch = "x86_64", feature = "all-targets")))]
mod tests;
