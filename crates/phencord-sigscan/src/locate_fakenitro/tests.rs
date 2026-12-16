use super::*;
use crate::image::{BinaryFormat, PointerMode, Section};

fn synthetic_x64_image<'a>(text: &'a [u8], starts: Vec<u64>) -> BinaryImage<'a> {
    BinaryImage {
        format: BinaryFormat::Pe,
        arch: Arch::X64,
        base_va: 0x1_4000_0000,
        slide: 0,
        text: Section {
            name: ".text".to_owned(),
            va: 0x1_4000_1000,
            bytes: text,
            executable: true,
        },
        rodata: Vec::new(),
        data: Vec::new(),
        function_starts: starts,
        pointer_mode: PointerMode::Direct,
        relocs: Vec::new(),
    }
}

#[test]
fn x64_can_stream_core_recognizes_movzx_and_test_byte_loads() {
    // Real Win64 `can_stream_core` prologue:
    //   push rsi; push rdi; push rbp; push rbx
    //   movzx ebx, byte ptr [rcx + 0x4f]
    //   test byte ptr [rcx + 0x50], 1
    //   ret
    let code: [u8; 13] = [
        0x56, 0x57, 0x55, 0x53, 0x0f, 0xb6, 0x59, 0x4f, 0xf6, 0x41, 0x50, 0x01, 0xc3,
    ];
    let base = 0x1_4000_1000;
    let img = synthetic_x64_image(&code, vec![base, base + code.len() as u64]);
    assert!(looks_like_can_stream_core(&img, base));
    assert_eq!(detect_stream_t1_off(&img, base), Some(0x4f));

    let code_101686: [u8; 13] = [
        0x56, 0x57, 0x55, 0x53, 0x0f, 0xb6, 0x59, 0x50, 0xf6, 0x41, 0x51, 0x01, 0xc3,
    ];
    let img_101686 = synthetic_x64_image(&code_101686, vec![base, base + code_101686.len() as u64]);
    assert!(looks_like_can_stream_core(&img_101686, base));
    assert_eq!(detect_stream_t1_off(&img_101686, base), Some(0x50));
}

#[test]
fn x64_final_tail_jump_follows_win64_non_tail_forwarding_call() {
    // Wrapper at +0x00 calling helper at +0x30 then forwarding via non-tail `call` to +0x40:
    //   0x00: push rbx (1)
    //   0x01: sub rsp, 0x30 (4) -> 0x05
    //   0x05: call +0x30 (rel32 = 0x26) -> 0x0a
    //   0x0a: call +0x40 (rel32 = 0x31) -> 0x0f
    //   0x0f: nop (1) -> 0x10
    //   0x10: add rsp, 0x30 (4) -> 0x14
    //   0x14: pop rbx (1) -> 0x15
    //   0x15: ret (1) -> 0x16
    let mut code = vec![0x90u8; 0x50];
    let wrapper: [u8; 22] = [
        0x53, 0x48, 0x83, 0xec, 0x30, 0xe8, 0x26, 0x00, 0x00, 0x00, 0xe8, 0x31, 0x00, 0x00, 0x00,
        0x90, 0x48, 0x83, 0xc4, 0x30, 0x5b, 0xc3,
    ];
    code[..wrapper.len()].copy_from_slice(&wrapper);
    code[0x30] = 0xc3;
    code[0x40] = 0xc3;
    let base = 0x1_4000_1000;
    let img = synthetic_x64_image(&code, vec![base, base + 0x30, base + 0x40, base + 0x50]);
    assert_eq!(final_tail_jump(&img, base), Some(base + 0x40));
}

fn synthetic_arm64_image<'a>(text: &'a [u8], starts: Vec<u64>) -> BinaryImage<'a> {
    BinaryImage {
        format: BinaryFormat::MachO,
        arch: Arch::Arm64,
        base_va: 0x1_0000_0000,
        slide: 0,
        text: Section {
            name: "__text".to_owned(),
            va: 0x1_0000_1000,
            bytes: text,
            executable: true,
        },
        rodata: Vec::new(),
        data: Vec::new(),
        function_starts: starts,
        pointer_mode: PointerMode::Direct,
        relocs: Vec::new(),
    }
}

/// Win64 sticker check body: the sticker's `type` / `available` bytes and the context's
/// "stickers everywhere" / external-sticker permission bytes, as in Discord Phoenix 2.0.101081.
const X64_STICKER_CHECK: [u8; 27] = [
    0x44, 0x0f, 0xb6, 0x82, 0x19, 0x01, 0x00, 0x00, // movzx r8d, byte ptr [rdx + 0x119]
    0x80, 0xb9, 0x18, 0x01, 0x00, 0x00, 0x01, // cmp byte ptr [rcx + 0x118], 1
    0x0f, 0xb6, 0x48, 0x31, // movzx ecx, byte ptr [rax + 0x31]
    0x0f, 0xb6, 0x40, 0x30, // movzx eax, byte ptr [rax + 0x30]
    0xc3, 0x90, 0x90, 0x90, // ret
];

#[test]
fn x64_sticker_send_reason_needs_all_four_byte_reads() {
    let base = 0x1_4000_1000;
    let img = synthetic_x64_image(&X64_STICKER_CHECK, vec![base, base + 0x1b]);
    assert!(stickers::looks_like_sticker_send_reason(&img, base));

    // Without the `+0x30` read ("stickers everywhere") it is some other sticker helper.
    let mut code = X64_STICKER_CHECK;
    code[22] = 0x2f;
    let img = synthetic_x64_image(&code, vec![base, base + 0x1b]);
    assert!(!stickers::looks_like_sticker_send_reason(&img, base));
}

#[test]
fn arm64_sticker_send_reason_matches_macos_ldrb_reads() {
    let words: [u32; 5] = [
        0x3944_6428, // ldrb w8, [x1, #0x119]
        0x3944_6009, // ldrb w9, [x0, #0x118]
        0x3940_c00a, // ldrb w10, [x0, #0x30]
        0x3940_c40b, // ldrb w11, [x0, #0x31]
        0xd65f_03c0, // ret
    ];
    let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let base = 0x1_0000_1000;
    let img = synthetic_arm64_image(&code, vec![base, base + code.len() as u64]);
    assert!(stickers::looks_like_sticker_send_reason(&img, base));
}

#[test]
fn x64_sticker_send_reason_is_found_through_the_caps_wrapper_and_fails_closed() {
    // 0x00 wrapper: call caps (+0x40); call check (+0x60); ret
    // 0x40 build_user_caps: ret     0x60 check     0x80 second check (only called in the 2nd image)
    let mut code = vec![0x90u8; 0xa0];
    code[0x00] = 0xe8;
    code[0x01..0x05].copy_from_slice(&(0x40i32 - 0x05).to_le_bytes());
    code[0x05] = 0xe8;
    code[0x06..0x0a].copy_from_slice(&(0x60i32 - 0x0a).to_le_bytes());
    code[0x0a] = 0xc3;
    code[0x40] = 0xc3;
    code[0x60..0x60 + X64_STICKER_CHECK.len()].copy_from_slice(&X64_STICKER_CHECK);
    code[0x80..0x80 + X64_STICKER_CHECK.len()].copy_from_slice(&X64_STICKER_CHECK);
    let base = 0x1_4000_1000;
    let starts = vec![base, base + 0x20, base + 0x40, base + 0x60, base + 0x80, base + 0xa0];
    let caps = base + 0x40;
    let hits = vec![(base, caps)];

    let img = synthetic_x64_image(&code, starts.clone());
    let mut sigs = FakeNitroSigs::default();
    stickers::locate_sticker_send_reason(&img, Some(caps), &hits, &mut sigs);
    assert_eq!(sigs.sticker_send_reason_rva, Some(img.va_to_rva(base + 0x60)));

    // A second wrapper reaching another matching function: ambiguous, so nothing is hooked.
    code[0x20] = 0xe8;
    code[0x21..0x25].copy_from_slice(&(0x40i32 - 0x25).to_le_bytes());
    code[0x25] = 0xe8;
    code[0x26..0x2a].copy_from_slice(&(0x80i32 - 0x2a).to_le_bytes());
    code[0x2a] = 0xc3;
    let img = synthetic_x64_image(&code, starts);
    let mut sigs = FakeNitroSigs::default();
    let hits = vec![(base, caps), (base + 0x20, caps)];
    stickers::locate_sticker_send_reason(&img, Some(caps), &hits, &mut sigs);
    assert_eq!(sigs.sticker_send_reason_rva, None);
}

#[test]
fn x64_sticker_send_reason_is_found_through_split_ctx_builder_wrapper() {
    // 0x00 parent wrapper (<= 0x100): call ctx_builder (+0x20); call check (+0x60); ret
    // 0x20 ctx_builder (<= 0x180):    call caps (+0x40); ret
    // 0x40 build_user_caps: ret       0x60 check
    let mut code = vec![0x90u8; 0xa0];
    code[0x00] = 0xe8;
    code[0x01..0x05].copy_from_slice(&(0x20i32 - 0x05).to_le_bytes());
    code[0x05] = 0xe8;
    code[0x06..0x0a].copy_from_slice(&(0x60i32 - 0x0a).to_le_bytes());
    code[0x0a] = 0xc3;
    code[0x20] = 0xe8;
    code[0x21..0x25].copy_from_slice(&(0x40i32 - 0x25).to_le_bytes());
    code[0x25] = 0xc3;
    code[0x40] = 0xc3;
    code[0x60..0x60 + X64_STICKER_CHECK.len()].copy_from_slice(&X64_STICKER_CHECK);

    let base = 0x1_4000_1000;
    let starts = vec![base, base + 0x20, base + 0x40, base + 0x60, base + 0xa0];
    let caps = base + 0x40;
    let hits = vec![(base + 0x20, caps)];

    let img = synthetic_x64_image(&code, starts);
    let mut sigs = FakeNitroSigs::default();
    stickers::locate_sticker_send_reason(&img, Some(caps), &hits, &mut sigs);
    assert_eq!(sigs.sticker_send_reason_rva, Some(img.va_to_rva(base + 0x60)));
}
