//! Synthetic cross-OS (AArch64 Mach-O, x86-64 PE, and x86-64 ELF64 RELA) unit
//! tests for `Window::dispatch_action` and `nav::UploadFile` locators in
//! `locate_plugins::wave4_actions`.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::wave3::{
   Wave3Anchors,
   Wave3HookSigs,
   locate_wave3,
};
use crate::{
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      PointerMode,
      RelativeReloc,
      Section,
   },
   locate::find_code_refs,
};

const TEXT_VA: u64 = 0x10_0000;
const RODATA_VA: u64 = 0x20_0000;
const DATA_VA: u64 = 0x30_0000;

const S_DISPATCH_FMT: &[u8] = b"\x1edispatching action for window \xc0\x00";
const S_DISPATCH_PLAIN: &[u8] = b"dispatching action for window ";
const S_UPLOAD_NAME: &[u8] = b"nav::UploadFile";
const S_UPLOAD_DOC: &[u8] = b"`UPLOAD_FILE`.";

const UPLOAD_TYPEID_KNOWN: [u8; 16] = [
   0x59, 0x86, 0x0D, 0x12, 0xD6, 0xEF, 0xBF, 0xB1, 0xB7, 0xB5, 0x36, 0x13, 0xA7, 0x2D, 0x66, 0x06,
];
const UPLOAD_TYPEID_ALT: [u8; 16] = [
   0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF, 0x01,
];

#[derive(Clone, Copy)]
enum DataRef {
   Bytes(&'static [u8]),
   Vtable(&'static str),
}

#[derive(Clone, Copy)]
enum Op {
   Call(&'static str),
   RoRef(DataRef),
   DataRef(DataRef),
   StoreByteNonStack,
   LoadOff18,
   Pad(usize),
   Ret,
}

#[derive(Clone, Copy)]
struct VtableSpec {
   name:      &'static str,
   drop_fn:   Option<&'static str>,
   size:      u64,
   align:     u64,
   call_once: &'static str,
   call_mut:  &'static str,
}

type Prog = Vec<(&'static str, Vec<Op>)>;
type BlobVas = Vec<(&'static [u8], u64)>;

fn targets() -> Vec<(BinaryFormat, Arch)> {
   if cfg!(any(target_arch = "x86_64", feature = "all-targets")) {
      vec![
         (BinaryFormat::MachO, Arch::Arm64),
         (BinaryFormat::Pe, Arch::X64),
         (BinaryFormat::Elf, Arch::X64),
      ]
   } else {
      vec![(BinaryFormat::MachO, Arch::Arm64)]
   }
}

fn words(ws: &[u32]) -> Vec<u8> {
   ws.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn rel32(pc: u64, len: u64, target: u64) -> [u8; 4] {
   ((target as i64 - (pc + len) as i64) as i32).to_le_bytes()
}

fn arm64_adrp(rd: u32, pc: u64, target: u64) -> u32 {
   let pages = ((target >> 12) as i64 - (pc >> 12) as i64) as u32;
   0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7_FFFF) << 5) | rd
}

fn encode_op(arch: Arch, op: Op, pc: u64, target: u64, got_call: bool) -> Vec<u8> {
   match (arch, op) {
      (Arch::Arm64, Op::Call(_)) => {
         words(&[0x9400_0000 | (((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF)])
      },
      (Arch::Arm64, Op::RoRef(_) | Op::DataRef(_)) => {
         words(&[
            arm64_adrp(9, pc, target),
            0x9100_0000 | (((target & 0xFFF) as u32) << 10) | (9 << 5) | 9,
         ])
      },
      // strb w8, [x19, #0x5f0]
      (Arch::Arm64, Op::StoreByteNonStack) => words(&[0x3917_C268]),
      // ldr x9, [x22, #0x18]
      (Arch::Arm64, Op::LoadOff18) => words(&[0xF940_0EC9]),
      (Arch::Arm64, Op::Pad(n)) => words(&vec![0xD503_201F; n / 4]),
      (Arch::Arm64, Op::Ret) => words(&[0xD65F_03C0]),

      (Arch::X64, Op::Call(_)) if got_call => [&[0xFF, 0x15][..], &rel32(pc, 6, target)].concat(),
      (Arch::X64, Op::Call(_)) => [&[0xE8][..], &rel32(pc, 5, target)].concat(),
      // lea rdx, [rip + disp]
      (Arch::X64, Op::RoRef(DataRef::Bytes(b))) if b.len() == 16 => {
         // movups xmm0, [rip + disp] (exercises SSE RIP-rel decoding)
         [&[0x0F, 0x10, 0x05][..], &rel32(pc, 7, target)].concat()
      },
      (Arch::X64, Op::RoRef(_) | Op::DataRef(_)) => {
         [&[0x48, 0x8D, 0x15][..], &rel32(pc, 7, target)].concat()
      },
      // mov byte ptr [rbx + 0x5f0], 1
      (Arch::X64, Op::StoreByteNonStack) => vec![0xC6, 0x83, 0xF0, 0x05, 0x00, 0x00, 0x01],
      // mov r9, qword ptr [r14 + 0x18]
      (Arch::X64, Op::LoadOff18) => vec![0x4D, 0x8B, 0x4E, 0x18],
      (Arch::X64, Op::Pad(n)) => vec![0x90; n],
      (Arch::X64, Op::Ret) => vec![0xC3],
   }
}

fn scan_fixture(
   format: BinaryFormat,
   arch: Arch,
   program: &Prog,
   vtables: &[VtableSpec],
   got_fns: &[&str],
) -> (Wave3HookSigs, impl Fn(&str) -> Option<u64>, BlobVas) {
   let is_got = |op: Op| -> bool {
      format == BinaryFormat::Elf
         && arch == Arch::X64
         && matches!(op, Op::Call(n) if got_fns.contains(&n))
   };

   let mut starts = Vec::new();
   let mut va = TEXT_VA;
   for (_, ops) in program {
      starts.push(va);
      for op in ops {
         va += encode_op(arch, *op, va, va, is_got(*op)).len() as u64;
      }
      va += encode_op(arch, Op::Ret, va, va, false).len() as u64;
   }
   let names: Vec<&'static str> = program.iter().map(|(n, _)| *n).collect();
   let fn_va = |name: &str| -> u64 {
      let idx = names.iter().position(|n| *n == name).unwrap();
      starts[idx]
   };

   let mut rodata = Vec::new();
   let mut blob_vas: Vec<(&'static [u8], u64)> = Vec::new();
   let mut data = Vec::new();
   let mut relocs = Vec::new();
   let mut vt_vas: Vec<(&'static str, u64)> = Vec::new();
   let mut got_vas: Vec<(&'static str, u64)> = Vec::new();

   let mut push_ptr = |data: &mut Vec<u8>, target: Option<u64>| {
      let slot_va = DATA_VA + data.len() as u64;
      if let Some(tva) = target {
         if format == BinaryFormat::Elf {
            data.extend_from_slice(&0u64.to_le_bytes());
            relocs.push(RelativeReloc {
               va:        slot_va,
               target_va: tva,
            });
         } else {
            data.extend_from_slice(&tva.to_le_bytes());
         }
      } else {
         data.extend_from_slice(&0u64.to_le_bytes());
      }
   };

   for vt in vtables {
      while !(DATA_VA + data.len() as u64).is_multiple_of(8) {
         data.push(0);
      }
      let vt_va = DATA_VA + data.len() as u64;
      push_ptr(&mut data, vt.drop_fn.map(fn_va));
      data.extend_from_slice(&vt.size.to_le_bytes());
      data.extend_from_slice(&vt.align.to_le_bytes());
      push_ptr(&mut data, Some(fn_va(vt.call_once)));
      push_ptr(&mut data, Some(fn_va(vt.call_mut)));
      vt_vas.push((vt.name, vt_va));
   }

   for (_, ops) in program {
      for op in ops {
         match *op {
            Op::RoRef(DataRef::Bytes(b)) if !blob_vas.iter().any(|(k, _)| *k == b) => {
               while !(RODATA_VA + rodata.len() as u64).is_multiple_of(16) {
                  rodata.push(0);
               }
               let bva = RODATA_VA + rodata.len() as u64;
               rodata.extend_from_slice(b);
               blob_vas.push((b, bva));
            },
            Op::Call(n) if is_got(*op) && !got_vas.iter().any(|(k, _)| *k == n) => {
               let slot_va = DATA_VA + data.len() as u64;
               data.extend_from_slice(&0u64.to_le_bytes());
               relocs.push(RelativeReloc {
                  va:        slot_va,
                  target_va: fn_va(n),
               });
               got_vas.push((n, slot_va));
            },
            _ => {},
         }
      }
   }

   let mut text = Vec::new();
   for (idx, (_, ops)) in program.iter().enumerate() {
      let mut pc = starts[idx];
      for op in ops {
         let target = match *op {
            Op::Call(n) if is_got(*op) => got_vas.iter().find(|(k, _)| *k == n).unwrap().1,
            Op::Call(n) => fn_va(n),
            Op::RoRef(DataRef::Bytes(b)) => blob_vas.iter().find(|(k, _)| *k == b).unwrap().1,
            Op::DataRef(DataRef::Vtable(n)) | Op::RoRef(DataRef::Vtable(n)) => {
               vt_vas.iter().find(|(k, _)| *k == n).unwrap().1
            },
            _ => pc,
         };
         let b = encode_op(arch, *op, pc, target, is_got(*op));
         pc += b.len() as u64;
         text.extend_from_slice(&b);
      }
      text.extend_from_slice(&encode_op(arch, Op::Ret, pc, pc, false));
   }

   relocs.sort_by_key(|r| r.va);
   let img = BinaryImage {
      format,
      arch,
      base_va: 0,
      slide: 0,
      pointer_mode: PointerMode::Direct,
      text: Section {
         name:       ".text".to_owned(),
         va:         TEXT_VA,
         bytes:      &text,
         executable: true,
      },
      rodata: vec![Section {
         name:       ".rodata".to_owned(),
         va:         RODATA_VA,
         bytes:      &rodata,
         executable: false,
      }],
      data: vec![Section {
         name:       ".data".to_owned(),
         va:         DATA_VA,
         bytes:      &data,
         executable: false,
      }],
      function_starts: starts.clone(),
      relocs,
      build_id: None,
   };

   let anchors = Wave3Anchors::collect(&img);
   let mut target_vas = HashSet::new();
   anchors.extend_targets(&mut target_vas);
   let refs = find_code_refs(&img, &target_vas);
   let sigs = locate_wave3(&img, &anchors, &refs);
   let lookup = move |name: &str| {
      let idx = names.iter().position(|n| *n == name)?;
      Some(starts[idx])
   };
   (sigs, lookup, blob_vas)
}

fn base_program(
   dispatch_str: &'static [u8],
   typeid: &'static [u8],
   include_doc: bool,
) -> (Prog, Vec<VtableSpec>) {
   let mut desc_ops = vec![Op::RoRef(DataRef::Bytes(S_UPLOAD_NAME))];
   if include_doc {
      desc_ops.push(Op::RoRef(DataRef::Bytes(S_UPLOAD_DOC)));
   }
   desc_ops.push(Op::RoRef(DataRef::Bytes(typeid)));

   let prog = vec![
      ("hash_seed", vec![Op::Pad(0x20)]),
      ("drop_action", vec![Op::Pad(0x280)]),
      ("decoy_large_no_off18", vec![
         Op::StoreByteNonStack,
         Op::Pad(0x580),
      ]),
      ("decoy_large_no_flag", vec![Op::LoadOff18, Op::Pad(0x580)]),
      ("dispatch_on_node", vec![
         Op::StoreByteNonStack,
         Op::LoadOff18,
         Op::Pad(0x600),
      ]),
      ("dispatch_window", vec![
         Op::Call("hash_seed"),
         Op::Call("decoy_large_no_off18"),
         Op::Call("decoy_large_no_flag"),
         Op::Call("dispatch_on_node"),
         Op::Call("drop_action"),
      ]),
      ("dispatch_call_once", vec![Op::Call("dispatch_window")]),
      ("dispatch_thunk", vec![
         Op::DataRef(DataRef::Vtable("vt_dispatch")),
         Op::RoRef(DataRef::Bytes(dispatch_str)),
      ]),
      ("upload_drop", vec![Op::Pad(0x18)]),
      ("upload_typeid_getter", vec![Op::RoRef(DataRef::Bytes(
         typeid,
      ))]),
      ("decoy_wrong_call_once", vec![Op::Call("hash_seed")]),
      ("decoy_tiny_handler", vec![Op::Pad(0x18)]),
      ("decoy_upload_reg_bad_co", vec![
         Op::RoRef(DataRef::Bytes(typeid)),
         Op::DataRef(DataRef::Vtable("vt_upload_bad_co")),
         Op::Pad(0x40),
      ]),
      ("decoy_upload_reg_tiny_cm", vec![
         Op::RoRef(DataRef::Bytes(typeid)),
         Op::DataRef(DataRef::Vtable("vt_upload_tiny_cm")),
         Op::Pad(0x40),
      ]),
      ("upload_desc", desc_ops),
      ("upload_handler", vec![Op::LoadOff18, Op::Pad(0x120)]),
      ("upload_call_once", vec![Op::Call("upload_handler")]),
      ("upload_reg", vec![
         Op::RoRef(DataRef::Bytes(typeid)),
         Op::DataRef(DataRef::Vtable("vt_upload")),
         Op::Pad(0x60),
      ]),
   ];

   let vtables = vec![
      VtableSpec {
         name:      "vt_dispatch",
         drop_fn:   None,
         size:      0x10,
         align:     8,
         call_once: "dispatch_call_once",
         call_mut:  "dispatch_window",
      },
      VtableSpec {
         name:      "vt_upload_bad_co",
         drop_fn:   Some("upload_drop"),
         size:      0x38,
         align:     8,
         call_once: "decoy_wrong_call_once",
         call_mut:  "upload_drop",
      },
      VtableSpec {
         name:      "vt_upload_tiny_cm",
         drop_fn:   Some("upload_drop"),
         size:      0x38,
         align:     8,
         call_once: "decoy_tiny_handler",
         call_mut:  "decoy_tiny_handler",
      },
      VtableSpec {
         name:      "vt_upload",
         drop_fn:   Some("upload_drop"),
         size:      0x38,
         align:     8,
         call_once: "upload_call_once",
         call_mut:  "upload_handler",
      },
   ];
   (prog, vtables)
}

#[test]
fn resolves_dispatch_action_and_upload_file_across_all_formats() {
   for (format, arch) in targets() {
      for dispatch_str in [S_DISPATCH_FMT, S_DISPATCH_PLAIN] {
         let (prog, vts) = base_program(dispatch_str, &UPLOAD_TYPEID_KNOWN, true);
         let (sigs, at, blobs) = scan_fixture(format, arch, &prog, &vts, &[]);
         let tid_va = blobs
            .iter()
            .find(|(b, _)| *b == UPLOAD_TYPEID_KNOWN)
            .map(|(_, va)| *va);
         assert_eq!(
            sigs.window_dispatch_action_rva,
            at("dispatch_on_node"),
            "{format:?}/{arch:?}"
         );
         assert_eq!(
            sigs.nav_upload_file_typeid_rva, tid_va,
            "{format:?}/{arch:?}"
         );
         assert_eq!(
            sigs.nav_upload_file_handler_rva,
            at("upload_handler"),
            "{format:?}/{arch:?}"
         );
         assert_eq!(sigs.resolved_count(), 3, "{format:?}/{arch:?}");
      }
   }
}

#[test]
fn supports_dynamic_typeid_and_known_const_fallback() {
   for (format, arch) in targets() {
      // Dynamic TypeId differing from the 2.0.101686 constant still resolves
      // via descriptor -> fallback targeted ref scan.
      let (prog_dyn, vts_dyn) = base_program(S_DISPATCH_FMT, &UPLOAD_TYPEID_ALT, true);
      let (sigs_dyn, at_dyn, blobs_dyn) = scan_fixture(format, arch, &prog_dyn, &vts_dyn, &[]);
      let alt_va = blobs_dyn
         .iter()
         .find(|(b, _)| *b == UPLOAD_TYPEID_ALT)
         .map(|(_, va)| *va);
      assert_eq!(sigs_dyn.nav_upload_file_typeid_rva, alt_va);
      assert_eq!(
         sigs_dyn.nav_upload_file_handler_rva,
         at_dyn("upload_handler")
      );

      // Missing doc string falls back cleanly to unique known TypeId constant.
      let (prog_fb, vts_fb) = base_program(S_DISPATCH_FMT, &UPLOAD_TYPEID_KNOWN, false);
      let (sigs_fb, at_fb, blobs_fb) = scan_fixture(format, arch, &prog_fb, &vts_fb, &[]);
      let known_va = blobs_fb
         .iter()
         .find(|(b, _)| *b == UPLOAD_TYPEID_KNOWN)
         .map(|(_, va)| *va);
      assert_eq!(sigs_fb.nav_upload_file_typeid_rva, known_va);
      assert_eq!(sigs_fb.nav_upload_file_handler_rva, at_fb("upload_handler"));
   }
}

#[test]
fn fails_closed_on_ambiguous_dispatch_or_upload_candidates() {
   for (format, arch) in targets() {
      let (mut amb_disp, vts) = base_program(S_DISPATCH_FMT, &UPLOAD_TYPEID_KNOWN, true);
      amb_disp.push(("dispatch_on_node_dup", vec![
         Op::StoreByteNonStack,
         Op::LoadOff18,
         Op::Pad(0x600),
      ]));
      if let Some((_, ops)) = amb_disp.iter_mut().find(|(n, _)| *n == "dispatch_window") {
         ops.push(Op::Call("dispatch_on_node_dup"));
      }
      let (sigs_d, at_d, _) = scan_fixture(format, arch, &amb_disp, &vts, &[]);
      assert_eq!(sigs_d.window_dispatch_action_rva, None);
      assert_eq!(sigs_d.nav_upload_file_handler_rva, at_d("upload_handler"));

      let (mut amb_up, mut vts_up) = base_program(S_DISPATCH_FMT, &UPLOAD_TYPEID_KNOWN, true);
      amb_up.push(("upload_handler_dup", vec![Op::LoadOff18, Op::Pad(0x120)]));
      amb_up.push(("upload_call_once_dup", vec![Op::Call("upload_handler_dup")]));
      amb_up.push(("upload_reg_dup", vec![
         Op::RoRef(DataRef::Bytes(&UPLOAD_TYPEID_KNOWN)),
         Op::DataRef(DataRef::Vtable("vt_upload_dup")),
         Op::Pad(0x60),
      ]));
      vts_up.push(VtableSpec {
         name:      "vt_upload_dup",
         drop_fn:   Some("upload_drop"),
         size:      0x38,
         align:     8,
         call_once: "upload_call_once_dup",
         call_mut:  "upload_handler_dup",
      });
      let (sigs_u, at_u, _) = scan_fixture(format, arch, &amb_up, &vts_up, &[]);
      assert_eq!(sigs_u.window_dispatch_action_rva, at_u("dispatch_on_node"));
      assert_eq!(sigs_u.nav_upload_file_handler_rva, None);
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn elf64_resolves_with_rela_vtables_and_got_calls() {
   let (prog, vts) = base_program(S_DISPATCH_FMT, &UPLOAD_TYPEID_KNOWN, true);
   let (sigs, at, blobs) = scan_fixture(BinaryFormat::Elf, Arch::X64, &prog, &vts, &[
      "dispatch_on_node",
      "upload_handler",
   ]);
   let tid_va = blobs
      .iter()
      .find(|(b, _)| *b == UPLOAD_TYPEID_KNOWN)
      .map(|(_, va)| *va);
   assert_eq!(sigs.window_dispatch_action_rva, at("dispatch_on_node"));
   assert_eq!(sigs.nav_upload_file_typeid_rva, tid_va);
   assert_eq!(sigs.nav_upload_file_handler_rva, at("upload_handler"));
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn elf64_rip_refs_x64_resolves_got_mov_loads_without_dereferencing_lea() {
   let tid_va = RODATA_VA;
   let got_slot_va = DATA_VA;
   let lea_target_va = RODATA_VA + 0x40;
   let fn_va = TEXT_VA;
   // mov rdx, qword ptr [rip + got_slot] ; lea rsi, [rip + lea_target] ; ret
   let mut text = Vec::new();
   text.extend_from_slice(&[0x48, 0x8B, 0x15]);
   text.extend_from_slice(&rel32(fn_va, 7, got_slot_va));
   text.extend_from_slice(&[0x48, 0x8D, 0x35]);
   text.extend_from_slice(&rel32(fn_va + 7, 7, lea_target_va));
   text.push(0xC3);
   let rodata = vec![0u8; 0x80];
   let data = vec![0u8; 0x10];
   let img = BinaryImage {
      format:          BinaryFormat::Elf,
      arch:            Arch::X64,
      base_va:         0,
      slide:           0,
      pointer_mode:    PointerMode::Direct,
      text:            Section {
         name:       ".text".to_owned(),
         va:         TEXT_VA,
         bytes:      &text,
         executable: true,
      },
      rodata:          vec![Section {
         name:       ".rodata".to_owned(),
         va:         RODATA_VA,
         bytes:      &rodata,
         executable: false,
      }],
      data:            vec![Section {
         name:       ".data".to_owned(),
         va:         DATA_VA,
         bytes:      &data,
         executable: false,
      }],
      function_starts: vec![fn_va],
      relocs:          vec![
         RelativeReloc {
            va:        lea_target_va,
            target_va: RODATA_VA + 0x60,
         },
         RelativeReloc {
            va:        got_slot_va,
            target_va: tid_va,
         },
      ],
      build_id:        None,
   };
   let refs = super::wave4_actions::rip_or_addr_refs(&img, (fn_va, fn_va + text.len() as u64));
   assert!(refs.contains(&tid_va), "mov [rip+got] must resolve reloc");
   assert!(!refs.contains(&got_slot_va));
   assert!(refs.contains(&lea_target_va), "lea must remain raw address");
   assert!(!refs.contains(&(RODATA_VA + 0x60)));
}

#[test]
fn wave4_actions_defaults_and_field_count_match() {
   let d = Wave3HookSigs::default();
   assert_eq!(d.all_fields().len(), Wave3HookSigs::TOTAL_FIELDS);
   assert_eq!(d.window_dispatch_action_rva, None);
   assert_eq!(d.nav_upload_file_typeid_rva, None);
   assert_eq!(d.nav_upload_file_handler_rva, None);
}
