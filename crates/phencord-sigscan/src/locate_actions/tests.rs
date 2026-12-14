//! Synthetic arm64 (Mach-O) and x86-64 (PE) unit tests for `locate_actions`.

use super::*;
use crate::image::{Arch, BinaryFormat, BinaryImage, CodeRef, PointerMode, Section};

fn arm64_b(pc: u64, target: u64) -> u32 {
    0x1400_0000 | ((((target as i64 - pc as i64) >> 2) & 0x03ff_ffff) as u32)
}
fn arm64_bl(pc: u64, target: u64) -> u32 {
    0x9400_0000 | ((((target as i64 - pc as i64) >> 2) & 0x03ff_ffff) as u32)
}
fn arm64_ldr64(rt: u32, rn: u32, off: u32) -> u32 {
    0xf940_0000 | ((off / 8) << 10) | (rn << 5) | rt
}
fn arm64_str64(rt: u32, rn: u32, off: u32) -> u32 {
    0xf900_0000 | ((off / 8) << 10) | (rn << 5) | rt
}
fn arm64_add64(rd: u32, rn: u32, imm: u32) -> u32 {
    0x9100_0000 | (imm << 10) | (rn << 5) | rd
}
fn arm64_movz(rd: u32, imm: u32) -> u32 {
    0x5280_0000 | (imm << 5) | rd
}
fn arm64_ldp32(rt1: u32, rt2: u32, rn: u32, off: u32) -> u32 {
    0x2940_0000 | (((off / 4) & 0x7f) << 15) | (rt2 << 10) | (rn << 5) | rt1
}
fn arm64_ldp64(rt1: u32, rt2: u32, rn: u32, off: u32) -> u32 {
    0xa940_0000 | (((off / 8) & 0x7f) << 15) | (rt2 << 10) | (rn << 5) | rt1
}

const ARM64_RET: u32 = 0xd65f_03c0;
const ARM64_NOP: u32 = 0xd503_201f;
const ARM64_BR_X3: u32 = 0xd61f_0060;

fn push_words(buf: &mut Vec<u8>, words: &[u32]) {
    for &w in words {
        buf.extend_from_slice(&w.to_le_bytes());
    }
}

fn pad_to(buf: &mut Vec<u8>, len: usize) {
    while buf.len() < len {
        buf.extend_from_slice(&ARM64_NOP.to_le_bytes());
    }
}

struct SyntheticArm64 {
    base: u64,
    text_va: u64,
    text: Vec<u8>,
    rodata_va: u64,
    rodata: Vec<u8>,
    data_va: u64,
    data: Vec<u8>,
    starts: Vec<u64>,
    refs: Vec<CodeRef>,
}

impl SyntheticArm64 {
    fn new() -> Self {
        Self {
            base: 0x1_0000_0000,
            text_va: 0x1_0000_1000,
            text: Vec::new(),
            rodata_va: 0x1_0010_0000,
            rodata: Vec::new(),
            data_va: 0x1_0020_0000,
            data: Vec::new(),
            starts: Vec::new(),
            refs: Vec::new(),
        }
    }

    fn add_rodata(&mut self, bytes: &[u8]) -> u64 {
        let va = self.rodata_va + self.rodata.len() as u64;
        self.rodata.extend_from_slice(bytes);
        while !self.rodata.len().is_multiple_of(8) {
            self.rodata.push(0);
        }
        va
    }

    fn add_location(&mut self, path: &str, line: u32, col: u32) -> u64 {
        let str_va = self.add_rodata(path.as_bytes());
        let slot_va = self.data_va + self.data.len() as u64;
        self.data.extend_from_slice(&str_va.to_le_bytes());
        self.data.extend_from_slice(&(path.len() as u64).to_le_bytes());
        self.data.extend_from_slice(&line.to_le_bytes());
        self.data.extend_from_slice(&col.to_le_bytes());
        slot_va
    }

    fn begin_fn(&mut self) -> u64 {
        let va = self.text_va + self.text.len() as u64;
        self.starts.push(va);
        va
    }

    fn add_fn(&mut self, words: &[u32], min_size: usize) -> u64 {
        let va = self.begin_fn();
        let target_len = self.text.len() + min_size.max(words.len() * 4);
        push_words(&mut self.text, words);
        pad_to(&mut self.text, target_len);
        va
    }

    fn add_ref(&mut self, fn_va: u64, target_va: u64) {
        self.refs.push(CodeRef { insn_va: fn_va, target_va });
    }

    fn image(&self) -> BinaryImage<'_> {
        BinaryImage {
            format: BinaryFormat::MachO,
            arch: Arch::Arm64,
            base_va: self.base,
            slide: 0,
            text: Section { name: "__text".to_owned(), va: self.text_va, bytes: &self.text, executable: true },
            rodata: vec![Section { name: "__const".to_owned(), va: self.rodata_va, bytes: &self.rodata, executable: false }],
            data: vec![Section { name: "__data".to_owned(), va: self.data_va, bytes: &self.data, executable: false }],
            function_starts: self.starts.clone(),
            pointer_mode: PointerMode::Direct,
            relocs: Vec::new(),
        }
    }
}

#[test]
fn locates_all_core_actions_on_synthetic_arm64_image() {
    let mut b = SyntheticArm64::new();

    let loc_deep_links = b.add_location("desktop/src/deep_links.rs", 127, 30);
    let loc_app_2372 = b.add_location("desktop/vendor/gpui-pre/src/app.rs", 2372, 61);
    let loc_async_178 = b.add_location("desktop/vendor/gpui-pre/src/app/async_context.rs", 178, 28);
    let loc_entity_303 = b.add_location("desktop/vendor/gpui-pre/src/app/entity_map.rs", 303, 14);
    let loc_bridge_1201 = b.add_location("desktop/discord-desktop-shared/src/bridge.rs", 1201, 14);
    let str_nothing = b.add_rodata(b"deep link: nothing in the app");
    let loc_win_ws = b.add_location("desktop/src/window_workspaces.rs", 174, 8);
    let loc_overlay = b.add_location("desktop/src/nav/overlay_cover.rs", 121, 45);
    let loc_mfa = b.add_location("desktop/src/account_security/mfa.rs", 670, 34);
    let str_okcancel = b.add_rodata(b"OKCANCEL");
    let loc_copy = b.add_location("desktop/src/chat/pane_message_actions.rs", 176, 14);
    let loc_ext_url = b.add_location("desktop/mana-foundation/src/external_url.rs", 110, 35);

    // 1. App update wrapper targets.
    let flush_va = b.add_fn(&[ARM64_RET], 0x80);
    b.add_ref(flush_va, loc_app_2372);
    let borrow_mut_va = b.add_fn(
        &[arm64_str64(9, 0, 0x68), arm64_movz(9, 7), arm64_add64(0, 0, 0x70), ARM64_RET],
        0x60,
    );
    let finish_va = b.begin_fn();
    push_words(&mut b.text, &[
        arm64_ldr64(8, 0, 0x5e0),
        arm64_bl(finish_va + 4, flush_va),
        arm64_str64(8, 19, 0x5e0),
        ARM64_RET,
    ]);
    pad_to(&mut b.text, (finish_va - b.text_va) as usize + 0x38);
    let guard_drop_va = b.add_fn(&[arm64_ldr64(8, 19, 8), ARM64_RET], 0x30);
    let handoff_va = b.begin_fn();
    push_words(&mut b.text, &[
        arm64_bl(handoff_va, borrow_mut_va),
        arm64_bl(handoff_va + 4, finish_va),
        arm64_bl(handoff_va + 8, guard_drop_va),
        ARM64_RET,
    ]);
    pad_to(&mut b.text, (handoff_va - b.text_va) as usize + 0x80);
    b.add_ref(handoff_va, loc_deep_links);

    // 2. EntityMap::read.
    let entity_read_va = b.add_fn(&[ARM64_RET], 0x40);
    b.add_ref(entity_read_va, loc_entity_303);

    // 3. Accounts & first_account.
    let try_global_va = b.add_fn(&[ARM64_RET], 0x44);
    let first_acct_va = b.add_fn(&[arm64_ldp64(1, 8, 0, 0x40), ARM64_RET], 0x44);
    let bridge_va = b.begin_fn();
    push_words(&mut b.text, &[
        arm64_bl(bridge_va, try_global_va),
        arm64_bl(bridge_va + 4, first_acct_va),
        arm64_bl(bridge_va + 8, first_acct_va),
        ARM64_RET,
    ]);
    pad_to(&mut b.text, (bridge_va - b.text_va) as usize + 0x40);
    b.add_ref(bridge_va, loc_bridge_1201);

    // 4. Deep link, shared_client, account_key.
    let key_inner_va = b.add_fn(&[ARM64_RET], 0x20);
    let shared_client_va = b.add_fn(&[arm64_add64(0, 0, 0x20), ARM64_RET], 8);
    let account_key_va = b.begin_fn();
    push_words(&mut b.text, &[
        arm64_ldr64(8, 0, 0x30),
        arm64_add64(1, 0, 0x20),
        arm64_b(account_key_va + 8, key_inner_va),
    ]);
    pad_to(&mut b.text, (account_key_va - b.text_va) as usize + 0x10);
    let nothing_va = b.begin_fn();
    push_words(&mut b.text, &[
        arm64_bl(nothing_va, account_key_va),
        arm64_bl(nothing_va + 4, shared_client_va),
        ARM64_RET,
    ]);
    pad_to(&mut b.text, (nothing_va - b.text_va) as usize + 0x40);
    b.add_ref(nothing_va, str_nothing);
    let deep_link_va = b.begin_fn();
    push_words(&mut b.text, &[arm64_bl(deep_link_va, nothing_va), ARM64_RET]);
    pad_to(&mut b.text, (deep_link_va - b.text_va) as usize + 0x68);
    let small_deep_variant = b.begin_fn();
    push_words(&mut b.text, &[arm64_b(small_deep_variant, nothing_va)]);
    pad_to(&mut b.text, (small_deep_variant - b.text_va) as usize + 0x10);

    // 5. Composer: PlatformState, window_workspace, mention.
    let plat_state_va = b.add_fn(&[ARM64_RET], 0x50);
    let ws_tail_va = b.add_fn(&[ARM64_RET], 0x34);
    let win_ws_leaf_va = b.begin_fn();
    push_words(&mut b.text, &[arm64_ldp32(9, 1, 0, 0xe8), arm64_b(win_ws_leaf_va + 4, ws_tail_va)]);
    pad_to(&mut b.text, (win_ws_leaf_va - b.text_va) as usize + 0x10);
    let win_ws_fn_va = b.begin_fn();
    push_words(&mut b.text, &[arm64_bl(win_ws_fn_va, plat_state_va), arm64_b(win_ws_fn_va + 4, win_ws_leaf_va)]);
    pad_to(&mut b.text, (win_ws_fn_va - b.text_va) as usize + 0x40);
    b.add_ref(win_ws_fn_va, loc_win_ws);
    let overlay_va = b.add_fn(&[ARM64_RET], 0x40);
    b.add_ref(overlay_va, loc_overlay);
    let small_overlay_caller = b.begin_fn();
    push_words(&mut b.text, &[arm64_bl(small_overlay_caller, overlay_va), ARM64_RET]);
    pad_to(&mut b.text, (small_overlay_caller - b.text_va) as usize + 0x40);
    let mention_va = b.begin_fn();
    push_words(&mut b.text, &[
        arm64_ldr64(0, 0, 0xd28),
        arm64_ldr64(8, 21, 0xd30),
        arm64_bl(mention_va + 8, overlay_va),
        ARM64_RET,
    ]);
    pad_to(&mut b.text, (mention_va - b.text_va) as usize + 0x14c);

    // 6. Notice: toast + confirm.
    let toast_va = b.add_fn(&[ARM64_RET], 0x30);
    let mfa_va = b.begin_fn();
    push_words(&mut b.text, &[arm64_bl(mfa_va, toast_va), ARM64_RET]);
    pad_to(&mut b.text, (mfa_va - b.text_va) as usize + 0x40);
    b.add_ref(mfa_va, loc_mfa);
    let confirm_va = b.add_fn(&[ARM64_RET], 0x300);
    b.add_ref(confirm_va, str_okcancel);

    // 7. Clipboard & open_url.
    let clip_new_va = b.add_fn(&[ARM64_RET], 0x80);
    let clip_write_va = b.add_fn(&[arm64_ldr64(2, 10, 0x240), ARM64_BR_X3], 0x24);
    let detach_va = b.add_fn(&[ARM64_RET], 0x70);
    let copy_va = b.begin_fn();
    push_words(&mut b.text, &[
        arm64_bl(copy_va, clip_new_va),
        arm64_bl(copy_va + 4, clip_write_va),
        arm64_bl(copy_va + 8, detach_va),
        ARM64_RET,
    ]);
    pad_to(&mut b.text, (copy_va - b.text_va) as usize + 0x60);
    b.add_ref(copy_va, loc_copy);
    let open_url_va = b.add_fn(&[arm64_ldr64(3, 9, 0xe0), ARM64_BR_X3], 0x24);
    let ext_url_va = b.begin_fn();
    push_words(&mut b.text, &[arm64_bl(ext_url_va, open_url_va), ARM64_RET]);
    pad_to(&mut b.text, (ext_url_va - b.text_va) as usize + 0x60);
    b.add_ref(ext_url_va, loc_ext_url);

    let img = b.image();
    let anchors = ActionAnchors::collect(&img);
    let sigs = anchors
        .locate(&img, &b.refs, Some(0x9999), None, Some(0x1111), Some(0x2222))
        .expect("synthetic arm64 scan succeeds");

    assert_eq!(sigs.app_borrow_mut_rva, Some(img.va_to_rva(borrow_mut_va)));
    assert_eq!(sigs.app_finish_update_rva, Some(img.va_to_rva(finish_va)));
    assert_eq!(sigs.app_guard_drop_rva, Some(img.va_to_rva(guard_drop_va)));
    assert_eq!(sigs.pending_updates_off, Some(0x5e0));
    assert_eq!(sigs.location_rva, Some(img.va_to_rva(loc_async_178)));
    assert_eq!(sigs.entity_map_read_rva, Some(img.va_to_rva(entity_read_va)));
    assert_eq!(sigs.app_notify_rva, Some(0x9999));
    assert_eq!(sigs.try_global_accounts_rva, Some(img.va_to_rva(try_global_va)));
    assert_eq!(sigs.first_account_rva, Some(img.va_to_rva(first_acct_va)));
    assert_eq!(sigs.shared_client_rva, Some(img.va_to_rva(shared_client_va)));
    assert_eq!(sigs.account_key_rva, Some(img.va_to_rva(account_key_va)));
    assert_eq!(sigs.deep_link_rva, Some(img.va_to_rva(deep_link_va)));
    assert_eq!(sigs.platform_state_rva, Some(img.va_to_rva(plat_state_va)));
    assert_eq!(sigs.window_workspace_rva, Some(img.va_to_rva(win_ws_leaf_va)));
    assert_eq!(sigs.entry_window_off, Some(0xe8));
    assert_eq!(sigs.composer_mention_rva, Some(img.va_to_rva(mention_va)));
    assert_eq!(sigs.workspace_panes_off, Some(0xd28));
    assert_eq!(sigs.toast_rva, Some(img.va_to_rva(toast_va)));
    assert_eq!(sigs.confirm_rva, Some(img.va_to_rva(confirm_va)));
    assert_eq!(sigs.clipboard_new_string_rva, Some(img.va_to_rva(clip_new_va)));
    assert_eq!(sigs.write_to_clipboard_rva, Some(img.va_to_rva(clip_write_va)));
    assert_eq!(sigs.task_detach_rva, Some(img.va_to_rva(detach_va)));
    assert_eq!(sigs.open_url_rva, Some(img.va_to_rva(open_url_va)));
    assert_eq!(sigs.alloc_rva, Some(0x1111));
    assert_eq!(sigs.dealloc_rva, Some(0x2222));
    assert_eq!(sigs.resolved_count(), 25);
}

#[test]
fn elf_returns_empty_action_sigs_without_error() {
    let img = BinaryImage {
        format: BinaryFormat::Elf,
        arch: Arch::X64,
        base_va: 0,
        slide: 0,
        text: Section { name: ".text".to_owned(), va: 0x1000, bytes: &[], executable: true },
        rodata: Vec::new(),
        data: Vec::new(),
        function_starts: Vec::new(),
        pointer_mode: PointerMode::Direct,
        relocs: Vec::new(),
    };
    let sigs = ActionAnchors::collect(&img)
        .locate(&img, &[], Some(0x100), None, Some(0x200), Some(0x300))
        .expect("ELF returns empty Ok");
    assert_eq!(sigs, ActionSigs::default());
}

#[test]
fn ambiguous_deep_link_callers_leave_field_none() {
    let mut b = SyntheticArm64::new();
    let str_nothing = b.add_rodata(b"deep link: nothing in the app");
    let nothing_va = b.add_fn(&[ARM64_RET], 0x40);
    b.add_ref(nothing_va, str_nothing);
    for _ in 0..2 {
        let caller = b.begin_fn();
        push_words(&mut b.text, &[arm64_bl(caller, nothing_va), ARM64_RET]);
        pad_to(&mut b.text, (caller - b.text_va) as usize + 0x60);
    }
    let img = b.image();
    let sigs = ActionAnchors::collect(&img)
        .locate(&img, &b.refs, Some(0x1), None, None, None)
        .expect("at least app_notify_rva is set");
    assert_eq!(sigs.deep_link_rva, None);
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn pe_x64_handles_mixed_slash_locations_and_leaf_thunks() {
    let (base, text_va, rodata_va, data_va) = (0x1_4000_0000u64, 0x1_4000_1000u64, 0x1_4010_0000u64, 0x1_4020_0000u64);
    let (mut rodata, mut data, mut text, mut starts) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());

    let push_rel = |buf: &mut Vec<u8>, op: u8, target: u64| {
        let next = text_va + buf.len() as u64 + 5;
        buf.push(op);
        buf.extend_from_slice(&((target as i64 - next as i64) as i32).to_le_bytes());
    };
    let path = b"desktop/mana-foundation/src\\external_url.rs";
    let path_va = rodata_va;
    rodata.extend_from_slice(path);
    while !rodata.len().is_multiple_of(8) {
        rodata.push(0);
    }
    let loc_ext = data_va;
    data.extend_from_slice(&path_va.to_le_bytes());
    data.extend_from_slice(&(path.len() as u64).to_le_bytes());
    data.extend_from_slice(&110u32.to_le_bytes());
    data.extend_from_slice(&35u32.to_le_bytes());
    let str_nothing_va = rodata_va + rodata.len() as u64;
    rodata.extend_from_slice(b"deep link: nothing in the app");

    let shared_va = text_va;
    starts.push(shared_va);
    text.extend_from_slice(&[0x48, 0x8d, 0x41, 0x20, 0xc3]); // lea rax,[rcx+0x20]; ret
    let key_va = text_va + text.len() as u64;
    starts.push(key_va);
    text.extend_from_slice(&[0x48, 0x8b, 0x41, 0x30, 0x48, 0x8d, 0x51, 0x20, 0x48, 0x89, 0xc1]);
    starts.push(text_va + text.len() as u64); // simulated mid-leaf gap split
    push_rel(&mut text, 0xe9, text_va + 0x200);
    text.resize(0x40, 0x90);

    let open_url_va = text_va + text.len() as u64;
    starts.push(open_url_va);
    text.extend_from_slice(&[0x48, 0x8b, 0x80, 0xe0, 0x00, 0x00, 0x00, 0xff, 0xe0]);
    text.resize(0x80, 0x90);

    let nothing_va = text_va + text.len() as u64;
    starts.push(nothing_va);
    push_rel(&mut text, 0xe8, key_va);
    push_rel(&mut text, 0xe8, shared_va);
    text.push(0xc3);
    text.resize(0xc0, 0x90);

    let ext_va = text_va + text.len() as u64;
    starts.push(ext_va);
    push_rel(&mut text, 0xe8, open_url_va);
    text.push(0xc3);
    text.resize(0x210, 0x90);

    let img = BinaryImage {
        format: BinaryFormat::Pe,
        arch: Arch::X64,
        base_va: base,
        slide: 0,
        text: Section { name: ".text".to_owned(), va: text_va, bytes: &text, executable: true },
        rodata: vec![Section { name: ".rdata".to_owned(), va: rodata_va, bytes: &rodata, executable: false }],
        data: vec![Section { name: ".rdata".to_owned(), va: data_va, bytes: &data, executable: false }],
        function_starts: starts,
        pointer_mode: PointerMode::Direct,
        relocs: Vec::new(),
    };
    let refs = vec![
        CodeRef { insn_va: nothing_va, target_va: str_nothing_va },
        CodeRef { insn_va: ext_va, target_va: loc_ext },
    ];
    let sigs = ActionAnchors::collect(&img)
        .locate(&img, &refs, None, None, None, None)
        .expect("PE x64 scan succeeds");
    assert_eq!(sigs.shared_client_rva, Some(img.va_to_rva(shared_va)));
    assert_eq!(sigs.account_key_rva, Some(img.va_to_rva(key_va)));
    assert_eq!(sigs.open_url_rva, Some(img.va_to_rva(open_url_va)));
}
