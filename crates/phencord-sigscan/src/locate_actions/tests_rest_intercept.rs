//! Unit tests for cross-OS `RequestFuture` REST interception locators and
//! Linux ELF REST enablement.

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::{
   ActionAnchors,
   RestActionSigs,
   rest_intercept::locate_rest_intercept,
   test_fixture::{
      SyntheticArm64,
      arm64_add64,
      arm64_bl,
      arm64_movz,
      push_words,
   },
   tests_store::{
      add_fn_sized,
      arm64_mov_reg,
      emit_adrp_add_ref,
      finish_fn_sized,
   },
};
#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
use crate::image::{
   Arch,
   BinaryFormat,
   BinaryImage,
   CodeRef,
   PointerMode,
   RelativeReloc,
   Section,
};

const REQ_SIZE: u64 = 0x1EF8;
const REQ_ALIGN: u64 = 8;
const REQ_STATE_OFF: u64 = 0x1EF0;
const METHOD_TABLE: &[u8] = b"OPTIONSPUTDELETETRACECONNECTPATCHQUERY";

fn arm64_ldrb(rt: u32, rn: u32, off: u32) -> u32 {
   0x3940_0000 | ((off & 0xFFF) << 10) | (rn << 5) | rt
}

fn arm64_add_lsl12(rd: u32, rn: u32, page_imm: u32) -> u32 {
   0x9140_0000 | (((page_imm >> 12) & 0xFFF) << 10) | (rn << 5) | rd
}

fn arm64_cmn64(rn: u32, imm: u32) -> u32 {
   0xB100_001F | ((imm & 0xFFF) << 10) | (rn << 5)
}

fn arm64_b(pc: u64, target: u64) -> u32 {
   let imm26 = ((target as i64 - pc as i64) >> 2) as u32 & 0x03FF_FFFF;
   0x1400_0000 | imm26
}

#[derive(Clone, Copy)]
struct Arm64InterceptOpts {
   inlined_route:       bool,
   split_state_off:     bool,
   clobber_split_reg:   bool,
   drop_has_state:      bool,
   drop_is_poll_shaped: bool,
   poll_has_state:      bool,
   poll_has_pending:    bool,
   poll_has_err:        bool,
   poll_size:           usize,
   poll_eq_drop:        bool,
   vt_size:             u64,
   vt_align:            u64,
   add_decoy_vt:        bool,
   add_second_valid:    bool,
   packed_method_tbl:   bool,
   split_options_str:   bool,
   ambiguous_inner:     bool,
}

impl Default for Arm64InterceptOpts {
   fn default() -> Self {
      Self {
         inlined_route:       true,
         split_state_off:     false,
         clobber_split_reg:   false,
         drop_has_state:      true,
         drop_is_poll_shaped: false,
         poll_has_state:      true,
         poll_has_pending:    true,
         poll_has_err:        true,
         poll_size:           0x420,
         poll_eq_drop:        false,
         vt_size:             REQ_SIZE,
         vt_align:            REQ_ALIGN,
         add_decoy_vt:        false,
         add_second_valid:    false,
         packed_method_tbl:   true,
         split_options_str:   false,
         ambiguous_inner:     false,
      }
   }
}

struct Arm64InterceptFixture {
   b:           SyntheticArm64,
   alloc_rva:   u64,
   dealloc_rva: u64,
   box_va:      u64,
   vt_va:       u64,
   drop_va:     u64,
   poll_va:     u64,
   inner_va:    u64,
   request_va:  Option<u64>,
}

fn emit_state_read(b: &mut SyntheticArm64, opts: Arm64InterceptOpts) {
   if opts.split_state_off {
      push_words(&mut b.text, &[arm64_add_lsl12(9, 0, 0x1000)]);
      if opts.clobber_split_reg {
         push_words(&mut b.text, &[arm64_mov_reg(9, 0)]);
      }
      push_words(&mut b.text, &[arm64_ldrb(8, 9, 0x0EF0)]);
   } else {
      push_words(&mut b.text, &[arm64_movz(8, REQ_STATE_OFF as u32)]);
   }
}

fn build_arm64_fixture(opts: Arm64InterceptOpts) -> Arm64InterceptFixture {
   let mut b = SyntheticArm64::new();
   let s_users = b.add_rodata(b"/users/@me/meaningfully-online");
   let s_debug = b.add_rodata(b"/auth/sessions/debug/notifications");
   let s_methods = b.add_rodata(METHOD_TABLE);
   let s_options = b.add_rodata(b"OPTIONS\0");

   let alloc_va = add_fn_sized(&mut b, &[], 0x20);
   let dealloc_va = add_fn_sized(&mut b, &[], 0x20);

   let inner_va = b.begin_fn();
   if opts.packed_method_tbl {
      emit_adrp_add_ref(&mut b, 8, s_methods);
   } else if opts.split_options_str {
      emit_adrp_add_ref(&mut b, 8, s_options);
   }
   finish_fn_sized(&mut b, inner_va, 0x820);

   let inner_b_va = if opts.ambiguous_inner {
      let va = b.begin_fn();
      emit_adrp_add_ref(&mut b, 8, s_methods);
      finish_fn_sized(&mut b, va, 0x820);
      Some(va)
   } else {
      None
   };

   let drop_va = b.begin_fn();
   if opts.drop_has_state {
      emit_state_read(&mut b, opts);
   }
   if opts.drop_is_poll_shaped {
      push_words(&mut b.text, &[arm64_cmn64(8, 2), arm64_cmn64(8, 1)]);
      finish_fn_sized(&mut b, drop_va, 0x420);
   } else {
      finish_fn_sized(&mut b, drop_va, 0x60);
   }

   let poll_va = b.begin_fn();
   if opts.poll_has_state {
      emit_state_read(&mut b, opts);
   }
   if opts.poll_has_pending {
      push_words(&mut b.text, &[arm64_cmn64(8, 2)]);
   }
   if opts.poll_has_err {
      push_words(&mut b.text, &[arm64_cmn64(8, 1)]);
   }
   for _ in 0..3 {
      let pc = b.text_va + b.text.len() as u64;
      push_words(&mut b.text, &[arm64_bl(pc, inner_va)]);
   }
   if let Some(va) = inner_b_va {
      for _ in 0..3 {
         let pc = b.text_va + b.text.len() as u64;
         push_words(&mut b.text, &[arm64_bl(pc, va)]);
      }
   }
   finish_fn_sized(&mut b, poll_va, opts.poll_size);

   let vt_poll = if opts.poll_eq_drop { drop_va } else { poll_va };
   let vt_va = b.add_data_u64s(&[drop_va, opts.vt_size, opts.vt_align, vt_poll]);
   let decoy_size_vt = b.add_data_u64s(&[drop_va, REQ_SIZE + 8, 8, poll_va]);
   let decoy_align_vt = b.add_data_u64s(&[drop_va, REQ_SIZE, 16, poll_va]);
   let second_valid_vt = b.add_data_u64s(&[drop_va, REQ_SIZE, 8, poll_va]);

   let box_va = b.begin_fn();
   push_words(&mut b.text, &[arm64_movz(0, REQ_SIZE as u32)]);
   let apc = b.text_va + b.text.len() as u64;
   push_words(&mut b.text, &[arm64_bl(apc, alloc_va)]);
   if opts.add_decoy_vt {
      emit_adrp_add_ref(&mut b, 9, decoy_size_vt);
      emit_adrp_add_ref(&mut b, 10, decoy_align_vt);
   }
   if opts.add_second_valid {
      emit_adrp_add_ref(&mut b, 11, second_valid_vt);
   }
   emit_adrp_add_ref(&mut b, 1, vt_va);
   finish_fn_sized(&mut b, box_va, 0x74);

   let boxed_drop_va = b.begin_fn();
   let dpc = b.text_va + b.text.len() as u64;
   push_words(&mut b.text, &[arm64_bl(dpc, dealloc_va)]);
   finish_fn_sized(&mut b, boxed_drop_va, 0x50);
   let resp_drop_va = add_fn_sized(&mut b, &[], 0x40);
   let opts_drop_va = add_fn_sized(&mut b, &[], 0x1A0);
   let extra_shared_va = add_fn_sized(&mut b, &[], 0x40);
   let debug_only_va = add_fn_sized(&mut b, &[], 0x40);

   let (opts_default_va, request_va) = if opts.inlined_route {
      (None, None)
   } else {
      let od = add_fn_sized(&mut b, &[], 0x30);
      let req = b.begin_fn();
      let bpc = b.text_va + b.text.len() as u64;
      push_words(&mut b.text, &[arm64_bl(bpc, box_va)]);
      finish_fn_sized(&mut b, req, 0x5C);
      (Some(od), Some(req))
   };

   let users_route = b.begin_fn();
   if let (Some(od), Some(req)) = (opts_default_va, request_va) {
      for dst in [od, req, boxed_drop_va, resp_drop_va, opts_drop_va] {
         let pc = b.text_va + b.text.len() as u64;
         push_words(&mut b.text, &[arm64_bl(pc, dst)]);
      }
   } else {
      for dst in [
         box_va,
         boxed_drop_va,
         resp_drop_va,
         opts_drop_va,
         extra_shared_va,
      ] {
         let pc = b.text_va + b.text.len() as u64;
         push_words(&mut b.text, &[arm64_bl(pc, dst)]);
      }
   }
   finish_fn_sized(&mut b, users_route, 0x80);
   b.add_ref(users_route, s_users);

   let debug_route = b.begin_fn();
   if let (Some(od), Some(req)) = (opts_default_va, request_va) {
      for dst in [od, req, boxed_drop_va, debug_only_va, opts_drop_va] {
         let pc = b.text_va + b.text.len() as u64;
         push_words(&mut b.text, &[arm64_bl(pc, dst)]);
      }
   } else {
      for dst in [
         box_va,
         boxed_drop_va,
         debug_only_va,
         opts_drop_va,
         extra_shared_va,
      ] {
         let pc = b.text_va + b.text.len() as u64;
         push_words(&mut b.text, &[arm64_bl(pc, dst)]);
      }
   }
   finish_fn_sized(&mut b, debug_route, 0x80);
   b.add_ref(debug_route, s_debug);

   let alloc_rva = alloc_va - b.base;
   let dealloc_rva = dealloc_va - b.base;
   Arm64InterceptFixture {
      b,
      alloc_rva,
      dealloc_rva,
      box_va,
      vt_va,
      drop_va,
      poll_va,
      inner_va,
      request_va,
   }
}

fn scan_rest(fx: &Arm64InterceptFixture) -> RestActionSigs {
   let img = fx.b.image();
   ActionAnchors::collect(&img)
      .locate_all_actions(
         &img,
         &fx.b.refs,
         None,
         None,
         Some(fx.alloc_rva),
         Some(fx.dealloc_rva),
         None,
         None,
      )
      .expect("scan succeeds")
      .rest
}

fn assert_all_intercept_none(r: &RestActionSigs) {
   assert!(!r.has_rest_intercept());
   assert_eq!(r.box_request_future_rva, None);
   assert_eq!(r.request_future_vtable_rva, None);
   assert_eq!(r.request_future_drop_rva, None);
   assert_eq!(r.request_future_poll_rva, None);
   assert_eq!(r.inner_attempt_poll_rva, None);
   assert_eq!(r.request_future_size, None);
   assert_eq!(r.request_future_align, None);
   assert_eq!(r.request_future_state_off, None);
}

#[test]
fn macho_arm64_inlined_route_locates_all_8_fields_and_ignores_decoy_vtables() {
   let fx = build_arm64_fixture(Arm64InterceptOpts {
      add_decoy_vt: true,
      ..Default::default()
   });
   let img = fx.b.image();
   let r = scan_rest(&fx);
   assert!(r.has_rest_intercept());
   assert_eq!(r.box_request_future_rva, Some(img.va_to_rva(fx.box_va)));
   assert_eq!(r.request_future_vtable_rva, Some(img.va_to_rva(fx.vt_va)));
   assert_eq!(r.request_future_drop_rva, Some(img.va_to_rva(fx.drop_va)));
   assert_eq!(r.request_future_poll_rva, Some(img.va_to_rva(fx.poll_va)));
   assert_eq!(r.inner_attempt_poll_rva, Some(img.va_to_rva(fx.inner_va)));
   assert_eq!(r.request_future_size, Some(REQ_SIZE));
   assert_eq!(r.request_future_align, Some(REQ_ALIGN));
   assert_eq!(r.request_future_state_off, Some(REQ_STATE_OFF));
   assert!(r.boxed_future_drop_rva.is_some());
   assert!(r.response_drop_rva.is_some());
   assert!(r.options_drop_rva.is_some());
   assert_eq!(r.resolved_count(), 11);
}

#[test]
fn arm64_accepts_split_addimm_ldrb_and_rejects_clobbered_split_reg() {
   let ok_fx = build_arm64_fixture(Arm64InterceptOpts {
      split_state_off: true,
      ..Default::default()
   });
   assert!(scan_rest(&ok_fx).has_rest_intercept());

   let clobbered_fx = build_arm64_fixture(Arm64InterceptOpts {
      split_state_off: true,
      clobber_split_reg: true,
      ..Default::default()
   });
   assert_all_intercept_none(&scan_rest(&clobbered_fx));
}

#[test]
fn arm64_non_inlined_2_0_101081_route_fallback_locates_all_8_fields() {
   let fx = build_arm64_fixture(Arm64InterceptOpts {
      inlined_route: false,
      ..Default::default()
   });
   let img = fx.b.image();
   let r = scan_rest(&fx);
   assert_eq!(r.request_rva, fx.request_va.map(|va| img.va_to_rva(va)));
   assert!(r.has_rest_intercept());
   assert_eq!(r.box_request_future_rva, Some(img.va_to_rva(fx.box_va)));
   assert_eq!(r.inner_attempt_poll_rva, Some(img.va_to_rva(fx.inner_va)));
}

#[test]
fn arm64_inner_attempt_poll_fallback_and_ambiguity() {
   let split_fx = build_arm64_fixture(Arm64InterceptOpts {
      packed_method_tbl: false,
      split_options_str: true,
      ..Default::default()
   });
   let split_img = split_fx.b.image();
   let split_r = scan_rest(&split_fx);
   assert!(split_r.has_rest_intercept());
   assert_eq!(
      split_r.inner_attempt_poll_rva,
      Some(split_img.va_to_rva(split_fx.inner_va))
   );

   let amb_fx = build_arm64_fixture(Arm64InterceptOpts {
      ambiguous_inner: true,
      ..Default::default()
   });
   let amb_r = scan_rest(&amb_fx);
   assert!(amb_r.has_rest_intercept());
   assert_eq!(amb_r.inner_attempt_poll_rva, None);
}

#[test]
fn fails_closed_on_layout_vtable_and_poll_tag_mismatches() {
   let cases = [
      ("wrong_vtable_size", Arm64InterceptOpts {
         vt_size: REQ_SIZE + 8,
         ..Default::default()
      }),
      ("wrong_vtable_align", Arm64InterceptOpts {
         vt_align: 16,
         ..Default::default()
      }),
      ("ambiguous_valid_vtables", Arm64InterceptOpts {
         add_second_valid: true,
         ..Default::default()
      }),
      ("drop_misses_state_off", Arm64InterceptOpts {
         drop_has_state: false,
         ..Default::default()
      }),
      ("poll_misses_state_off", Arm64InterceptOpts {
         poll_has_state: false,
         ..Default::default()
      }),
      ("poll_misses_pending_tag", Arm64InterceptOpts {
         poll_has_pending: false,
         ..Default::default()
      }),
      ("poll_misses_err_tag", Arm64InterceptOpts {
         poll_has_err: false,
         ..Default::default()
      }),
      ("poll_too_small", Arm64InterceptOpts {
         poll_size: 0x3F0,
         ..Default::default()
      }),
      ("poll_eq_drop", Arm64InterceptOpts {
         drop_is_poll_shaped: true,
         poll_eq_drop: true,
         ..Default::default()
      }),
   ];
   for (name, opts) in cases {
      let fx = build_arm64_fixture(opts);
      let r = scan_rest(&fx);
      assert_all_intercept_none(&r);
      assert!(
         r.boxed_future_drop_rva.is_some(),
         "{name}: existing outbound REST sigs must remain intact"
      );
   }
}

#[test]
fn has_rest_intercept_validates_invariants() {
   let valid = RestActionSigs {
      box_request_future_rva: Some(0x100),
      request_future_vtable_rva: Some(0x200),
      request_future_drop_rva: Some(0x300),
      request_future_poll_rva: Some(0x400),
      request_future_size: Some(REQ_SIZE),
      request_future_align: Some(8),
      request_future_state_off: Some(REQ_STATE_OFF),
      ..RestActionSigs::default()
   };
   assert!(valid.has_rest_intercept());
   assert!(
      !RestActionSigs {
         request_future_drop_rva: None,
         ..valid.clone()
      }
      .has_rest_intercept()
   );
   assert!(
      !RestActionSigs {
         request_future_state_off: None,
         ..valid.clone()
      }
      .has_rest_intercept()
   );
   assert!(
      !RestActionSigs {
         request_future_poll_rva: valid.request_future_drop_rva,
         ..valid.clone()
      }
      .has_rest_intercept()
   );
   assert!(
      !RestActionSigs {
         request_future_size: Some(REQ_SIZE + 4),
         request_future_state_off: Some(REQ_SIZE - 4),
         ..valid.clone()
      }
      .has_rest_intercept()
   );
   assert!(
      !RestActionSigs {
         request_future_align: Some(16),
         ..valid.clone()
      }
      .has_rest_intercept()
   );
   assert!(
      !RestActionSigs {
         request_future_state_off: Some(REQ_STATE_OFF - 8),
         ..valid.clone()
      }
      .has_rest_intercept()
   );
   assert!(
      !RestActionSigs {
         request_future_size: Some(0x800),
         request_future_state_off: Some(0x7F8),
         ..valid
      }
      .has_rest_intercept()
   );
}

#[test]
fn arm64_reads_state_off_handles_add_add_load_and_clobbers() {
   let run_drop = |build_drop: fn(&mut SyntheticArm64, u64)| -> bool {
      let mut b = SyntheticArm64::new();
      let alloc_va = add_fn_sized(&mut b, &[], 0x20);
      let helper_va = add_fn_sized(&mut b, &[], 0x20);
      let drop_va = b.begin_fn();
      build_drop(&mut b, helper_va);
      finish_fn_sized(&mut b, drop_va, 0x60);
      let poll_va = add_fn_sized(
         &mut b,
         &[
            arm64_movz(8, REQ_STATE_OFF as u32),
            arm64_cmn64(8, 2),
            arm64_cmn64(8, 1),
         ],
         0x420,
      );
      let vt_va = b.add_data_u64s(&[drop_va, REQ_SIZE, REQ_ALIGN, poll_va]);
      let box_va = b.begin_fn();
      push_words(&mut b.text, &[arm64_movz(0, REQ_SIZE as u32)]);
      let apc = b.text_va + b.text.len() as u64;
      push_words(&mut b.text, &[arm64_bl(apc, alloc_va)]);
      emit_adrp_add_ref(&mut b, 1, vt_va);
      finish_fn_sized(&mut b, box_va, 0x60);
      let img = b.image();
      locate_rest_intercept(
         &img,
         Some(box_va),
         None,
         Some(img.va_to_rva(alloc_va)),
         &HashSet::new().into_iter().collect(),
      )
      .request_future_drop_rva
      .is_some()
   };

   // `add x20, x0, #0x1000; add x20, x20, #0xef0; ldrb w8, [x20]` succeeds.
   assert!(run_drop(|b, _| {
      push_words(&mut b.text, &[
         arm64_add_lsl12(20, 0, 0x1000),
         arm64_add64(20, 20, 0x0EF0),
         arm64_ldrb(8, 20, 0),
      ]);
   }));
   // Non-matching 1-byte load into `x9` clears tracked split offset.
   assert!(!run_drop(|b, _| {
      push_words(&mut b.text, &[
         arm64_add_lsl12(9, 0, 0x1000),
         arm64_ldrb(9, 1, 0x10),
         arm64_ldrb(8, 9, 0x0EF0),
      ]);
   }));
   // Call clears caller-saved `x9` while callee-saved `x20` survives.
   assert!(!run_drop(|b, helper_va| {
      push_words(&mut b.text, &[arm64_add_lsl12(9, 0, 0x1000)]);
      let pc = b.text_va + b.text.len() as u64;
      push_words(&mut b.text, &[arm64_bl(pc, helper_va)]);
      push_words(&mut b.text, &[arm64_ldrb(8, 9, 0x0EF0)]);
   }));
   assert!(run_drop(|b, helper_va| {
      push_words(&mut b.text, &[arm64_add_lsl12(20, 0, 0x1000)]);
      let pc = b.text_va + b.text.len() as u64;
      push_words(&mut b.text, &[arm64_bl(pc, helper_va)]);
      push_words(&mut b.text, &[arm64_ldrb(8, 20, 0x0EF0)]);
   }));
}

#[test]
fn arm64_vtable_entry_rejects_mid_function_and_preserves_intra_jump() {
   let build = |mid_fn: bool, early_jump: bool, use_thunk: bool| {
      let mut b = SyntheticArm64::new();
      let alloc_va = add_fn_sized(&mut b, &[], 0x20);
      let drop_va = b.begin_fn();
      if early_jump {
         let pc = b.text_va + b.text.len() as u64;
         push_words(&mut b.text, &[0xD503_201F, arm64_b(pc + 4, drop_va + 0x18)]);
         while (b.text_va + b.text.len() as u64) < drop_va + 0x18 {
            push_words(&mut b.text, &[0xD503_201F]);
         }
      }
      push_words(&mut b.text, &[arm64_movz(8, REQ_STATE_OFF as u32)]);
      finish_fn_sized(&mut b, drop_va, 0x60);

      let vt_drop = if mid_fn {
         drop_va + 4
      } else if use_thunk {
         let thunk = b.begin_fn();
         push_words(&mut b.text, &[arm64_b(thunk, drop_va)]);
         finish_fn_sized(&mut b, thunk, 0x10);
         thunk
      } else {
         drop_va
      };

      let poll_va = add_fn_sized(
         &mut b,
         &[
            arm64_movz(8, REQ_STATE_OFF as u32),
            arm64_cmn64(8, 2),
            arm64_cmn64(8, 1),
         ],
         0x420,
      );
      let vt_va = b.add_data_u64s(&[vt_drop, REQ_SIZE, REQ_ALIGN, poll_va]);
      let box_va = b.begin_fn();
      push_words(&mut b.text, &[arm64_movz(0, REQ_SIZE as u32)]);
      let apc = b.text_va + b.text.len() as u64;
      push_words(&mut b.text, &[arm64_bl(apc, alloc_va)]);
      emit_adrp_add_ref(&mut b, 1, vt_va);
      finish_fn_sized(&mut b, box_va, 0x60);
      let img = b.image();
      let got = locate_rest_intercept(
         &img,
         Some(box_va),
         None,
         Some(img.va_to_rva(alloc_va)),
         &HashSet::new().into_iter().collect(),
      );
      (got.request_future_drop_rva, img.va_to_rva(drop_va))
   };

   let (mid_got, _) = build(true, false, false);
   assert_eq!(mid_got, None);

   let (intra_got, drop_rva) = build(false, true, false);
   assert_eq!(intra_got, Some(drop_rva));

   let (thunk_got, drop_rva) = build(false, false, true);
   assert_eq!(thunk_got, Some(drop_rva));
}

#[test]
fn locate_rest_intercept_direct_requires_unique_box_size() {
   let mut b = SyntheticArm64::new();
   let alloc_va = add_fn_sized(&mut b, &[], 0x20);
   let drop_va = add_fn_sized(&mut b, &[arm64_movz(8, REQ_STATE_OFF as u32)], 0x40);
   let poll_va = add_fn_sized(
      &mut b,
      &[
         arm64_movz(8, REQ_STATE_OFF as u32),
         arm64_cmn64(8, 2),
         arm64_cmn64(8, 1),
      ],
      0x420,
   );
   let vt_va = b.add_data_u64s(&[drop_va, REQ_SIZE, REQ_ALIGN, poll_va]);
   let box_va = b.begin_fn();
   push_words(&mut b.text, &[
      arm64_movz(0, REQ_SIZE as u32),
      arm64_movz(1, 0x2000),
   ]);
   let apc = b.text_va + b.text.len() as u64;
   push_words(&mut b.text, &[arm64_bl(apc, alloc_va)]);
   emit_adrp_add_ref(&mut b, 1, vt_va);
   push_words(&mut b.text, &[arm64_add64(0, 0, 0)]);
   finish_fn_sized(&mut b, box_va, 0x60);

   let img = b.image();
   let got = locate_rest_intercept(
      &img,
      Some(box_va),
      None,
      Some(img.va_to_rva(alloc_va)),
      &HashSet::new().into_iter().collect(),
   );
   assert_eq!(got.box_request_future_rva, None);
   assert_eq!(got.request_future_vtable_rva, None);
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
struct X64InterceptFixture {
   base_va:    u64,
   text_va:    u64,
   rodata_va:  u64,
   data_va:    u64,
   text:       Vec<u8>,
   rodata:     Vec<u8>,
   data:       Vec<u8>,
   starts:     Vec<u64>,
   relocs:     Vec<RelativeReloc>,
   refs:       Vec<CodeRef>,
   alloc_va:   u64,
   dealloc_va: u64,
   box_va:     u64,
   vt_va:      u64,
   drop_va:    u64,
   poll_va:    u64,
   inner_va:   u64,
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn build_x64_fixture(format: BinaryFormat, use_relocs: bool) -> X64InterceptFixture {
   let (base_va, text_va, rodata_va, data_va) = match format {
      BinaryFormat::Pe => {
         (
            0x1_4000_0000u64,
            0x1_4000_1000u64,
            0x1_4010_0000u64,
            0x1_4020_0000u64,
         )
      },
      _ => (0x0u64, 0x1000u64, 0x10_0000u64, 0x20_0000u64),
   };
   let mut rodata = Vec::new();
   let mut add_ro = |bytes: &[u8]| -> u64 {
      while !rodata.len().is_multiple_of(8) {
         rodata.push(0);
      }
      let va = rodata_va + rodata.len() as u64;
      rodata.extend_from_slice(bytes);
      va
   };
   let s_users = add_ro(b"/users/@me/meaningfully-online");
   let s_debug = add_ro(b"/auth/sessions/debug/notifications");
   let s_methods = add_ro(METHOD_TABLE);
   let _s_ignored = add_ro(b"OKCANCEL\0COPIED_TEXT\0DISCORD_DESKTOP_STRICT_SCOPES\0");

   let mut text = Vec::new();
   let mut starts = Vec::new();
   let mut refs = Vec::new();
   let push_rel = |buf: &mut Vec<u8>, op: u8, target: u64| {
      let next = text_va + buf.len() as u64 + 5;
      buf.push(op);
      buf.extend_from_slice(&((target as i64 - next as i64) as i32).to_le_bytes());
   };
   let push_lea_rip = |buf: &mut Vec<u8>, modrm: u8, target: u64| {
      let next = text_va + buf.len() as u64 + 7;
      buf.extend_from_slice(&[0x48, 0x8D, modrm]);
      buf.extend_from_slice(&((target as i64 - next as i64) as i32).to_le_bytes());
   };
   let begin = |buf: &Vec<u8>, st: &mut Vec<u64>| -> u64 {
      let va = text_va + buf.len() as u64;
      st.push(va);
      va
   };
   let finish = |buf: &mut Vec<u8>, va: u64, total: usize| {
      let want = (va - text_va) as usize + total.saturating_sub(1);
      while buf.len() < want {
         buf.push(0x90);
      }
      buf.push(0xC3);
   };

   let alloc_va = begin(&text, &mut starts);
   finish(&mut text, alloc_va, 0x20);
   let dealloc_va = begin(&text, &mut starts);
   finish(&mut text, dealloc_va, 0x20);

   let inner_va = begin(&text, &mut starts);
   let inner_ref_pc = text_va + text.len() as u64;
   push_lea_rip(&mut text, 0x05, s_methods);
   refs.push(CodeRef {
      insn_va:   inner_ref_pc,
      target_va: s_methods,
   });
   finish(&mut text, inner_va, 0x820);

   // drop: movzx eax, byte ptr [rcx + 0x1ef0]
   let drop_va = begin(&text, &mut starts);
   let base_modrm = if use_relocs { 0x87 } else { 0x81 }; // rdi (SysV) vs rcx (Win64)
   text.extend_from_slice(&[0x0F, 0xB6, base_modrm, 0xF0, 0x1E, 0x00, 0x00]);
   finish(&mut text, drop_va, 0x60);

   // poll: cmp byte ptr [rdi + 0x1ef0], 3; cmp qword ptr [rax], -2; cmp qword
   // ptr [rax], -1
   let poll_va = begin(&text, &mut starts);
   let cmp_modrm = if use_relocs { 0xBF } else { 0xB9 };
   text.extend_from_slice(&[0x80, cmp_modrm, 0xF0, 0x1E, 0x00, 0x00, 0x03]);
   text.extend_from_slice(&[0x48, 0x83, 0x38, 0xFE]);
   text.extend_from_slice(&[0x48, 0x83, 0x38, 0xFF]);
   for _ in 0..3 {
      push_rel(&mut text, 0xE8, inner_va);
   }
   finish(&mut text, poll_va, 0x420);

   let vt_va = data_va;
   let mut data = Vec::new();
   let mut relocs = Vec::new();
   if use_relocs {
      // Zero pointer slots so the test proves `read_ptr` resolves via
      // `img.relocs`.
      data.extend_from_slice(&0u64.to_le_bytes());
      data.extend_from_slice(&REQ_SIZE.to_le_bytes());
      data.extend_from_slice(&REQ_ALIGN.to_le_bytes());
      data.extend_from_slice(&0u64.to_le_bytes());
      relocs.push(RelativeReloc {
         va:        vt_va,
         target_va: drop_va,
      });
      relocs.push(RelativeReloc {
         va:        vt_va + 0x18,
         target_va: poll_va,
      });
   } else {
      for w in [drop_va, REQ_SIZE, REQ_ALIGN, poll_va] {
         data.extend_from_slice(&w.to_le_bytes());
      }
   }

   let box_va = begin(&text, &mut starts);
   text.extend_from_slice(&[0xB9, 0xF8, 0x1E, 0x00, 0x00]); // mov ecx, 0x1ef8
   push_rel(&mut text, 0xE8, alloc_va);
   push_lea_rip(&mut text, 0x15, vt_va); // lea rdx, [rip + vt_va]
   finish(&mut text, box_va, 0x60);

   let boxed_drop_va = begin(&text, &mut starts);
   push_rel(&mut text, 0xE8, dealloc_va);
   finish(&mut text, boxed_drop_va, 0x50);
   let resp_drop_va = begin(&text, &mut starts);
   finish(&mut text, resp_drop_va, 0x40);
   let opts_drop_va = begin(&text, &mut starts);
   finish(&mut text, opts_drop_va, 0x1A0);
   let extra_shared_va = begin(&text, &mut starts);
   finish(&mut text, extra_shared_va, 0x40);
   let debug_only_va = begin(&text, &mut starts);
   finish(&mut text, debug_only_va, 0x40);

   let users_route = begin(&text, &mut starts);
   for dst in [
      box_va,
      boxed_drop_va,
      resp_drop_va,
      opts_drop_va,
      extra_shared_va,
   ] {
      push_rel(&mut text, 0xE8, dst);
   }
   finish(&mut text, users_route, 0x60);
   refs.push(CodeRef {
      insn_va:   users_route,
      target_va: s_users,
   });

   let debug_route = begin(&text, &mut starts);
   for dst in [
      box_va,
      boxed_drop_va,
      debug_only_va,
      opts_drop_va,
      extra_shared_va,
   ] {
      push_rel(&mut text, 0xE8, dst);
   }
   finish(&mut text, debug_route, 0x60);
   refs.push(CodeRef {
      insn_va:   debug_route,
      target_va: s_debug,
   });

   X64InterceptFixture {
      base_va,
      text_va,
      rodata_va,
      data_va,
      text,
      rodata,
      data,
      starts,
      relocs,
      refs,
      alloc_va,
      dealloc_va,
      box_va,
      vt_va,
      drop_va,
      poll_va,
      inner_va,
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn pe_x64_and_elf_x64_data_rel_ro_resolve_all_8_rest_intercept_fields() {
   for (format, use_relocs, data_name) in [
      (BinaryFormat::Pe, false, ".rdata"),
      (BinaryFormat::Elf, true, ".data.rel.ro"),
   ] {
      let fx = build_x64_fixture(format, use_relocs);
      let img = BinaryImage {
         format,
         arch: Arch::X64,
         base_va: fx.base_va,
         slide: 0,
         text: Section {
            name:       ".text".to_owned(),
            va:         fx.text_va,
            bytes:      &fx.text,
            executable: true,
         },
         rodata: vec![Section {
            name:       ".rodata".to_owned(),
            va:         fx.rodata_va,
            bytes:      &fx.rodata,
            executable: false,
         }],
         data: vec![Section {
            name:       data_name.to_owned(),
            va:         fx.data_va,
            bytes:      &fx.data,
            executable: false,
         }],
         function_starts: fx.starts.clone(),
         pointer_mode: PointerMode::Direct,
         relocs: fx.relocs.clone(),
         build_id: None,
      };

      let anchors = ActionAnchors::collect(&img);
      let mut targets = HashSet::new();
      anchors.extend_targets(&mut targets);
      if format == BinaryFormat::Elf {
         let okcancel_va = img.find_bytes_in_rodata(b"OKCANCEL")[0];
         let copied_va = img.find_bytes_in_rodata(b"COPIED_TEXT")[0];
         let strict_va = img.find_bytes_in_rodata(b"DISCORD_DESKTOP_STRICT_SCOPES")[0];
         assert!(!targets.contains(&okcancel_va));
         assert!(!targets.contains(&copied_va));
         assert!(!targets.contains(&strict_va));
         assert!(targets.contains(&img.find_bytes_in_rodata(b"/users/@me/meaningfully-online")[0]));
         assert!(targets.contains(&img.find_bytes_in_rodata(METHOD_TABLE)[0]));
      }

      let sigs = anchors
         .locate_all_actions(
            &img,
            &fx.refs,
            None,
            None,
            Some(img.va_to_rva(fx.alloc_va)),
            Some(img.va_to_rva(fx.dealloc_va)),
            None,
            None,
         )
         .expect("x64 scan succeeds");

      if format == BinaryFormat::Elf {
         assert_eq!(sigs.store.resolved_count(), 0);
         assert_eq!(sigs.ops.resolved_count(), 0);
         assert_eq!(sigs.core_and_layout_resolved_count(), 2);
      }
      let r = &sigs.rest;
      assert!(r.has_rest_intercept());
      assert_eq!(r.box_request_future_rva, Some(img.va_to_rva(fx.box_va)));
      assert_eq!(r.request_future_vtable_rva, Some(img.va_to_rva(fx.vt_va)));
      assert_eq!(r.request_future_drop_rva, Some(img.va_to_rva(fx.drop_va)));
      assert_eq!(r.request_future_poll_rva, Some(img.va_to_rva(fx.poll_va)));
      assert_eq!(r.inner_attempt_poll_rva, Some(img.va_to_rva(fx.inner_va)));
      assert_eq!(r.request_future_size, Some(REQ_SIZE));
      assert_eq!(r.request_future_align, Some(REQ_ALIGN));
      assert_eq!(r.request_future_state_off, Some(REQ_STATE_OFF));
   }
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
fn run_custom_x64_intercept(drop_code: &[u8], poll_code: &[u8]) -> Option<u64> {
   let (base_va, text_va, data_va) = (0x0u64, 0x1000u64, 0x20_0000u64);
   let mut text = Vec::new();
   let mut starts = Vec::new();
   let begin = |buf: &Vec<u8>, st: &mut Vec<u64>| -> u64 {
      let va = text_va + buf.len() as u64;
      st.push(va);
      va
   };
   let finish = |buf: &mut Vec<u8>, va: u64, total: usize| {
      let want = (va - text_va) as usize + total.saturating_sub(1);
      while buf.len() < want {
         buf.push(0x90);
      }
      buf.push(0xC3);
   };
   let alloc_va = begin(&text, &mut starts);
   finish(&mut text, alloc_va, 0x20);
   let drop_va = begin(&text, &mut starts);
   text.extend_from_slice(drop_code);
   finish(&mut text, drop_va, 0x60);
   let poll_va = begin(&text, &mut starts);
   text.extend_from_slice(poll_code);
   finish(&mut text, poll_va, 0x420);
   let mut data = Vec::new();
   for w in [drop_va, REQ_SIZE, REQ_ALIGN, poll_va] {
      data.extend_from_slice(&w.to_le_bytes());
   }
   let box_va = begin(&text, &mut starts);
   text.extend_from_slice(&[0xB9, 0xF8, 0x1E, 0x00, 0x00]); // mov ecx, 0x1ef8
   let call_next = text_va + text.len() as u64 + 5;
   text.push(0xE8);
   text.extend_from_slice(&((alloc_va as i64 - call_next as i64) as i32).to_le_bytes());
   let lea_next = text_va + text.len() as u64 + 7;
   text.extend_from_slice(&[0x48, 0x8D, 0x15]);
   text.extend_from_slice(&((data_va as i64 - lea_next as i64) as i32).to_le_bytes());
   finish(&mut text, box_va, 0x60);

   let img = BinaryImage {
      format: BinaryFormat::Elf,
      arch: Arch::X64,
      base_va,
      slide: 0,
      text: Section {
         name:       ".text".to_owned(),
         va:         text_va,
         bytes:      &text,
         executable: true,
      },
      rodata: vec![],
      data: vec![Section {
         name:       ".data.rel.ro".to_owned(),
         va:         data_va,
         bytes:      &data,
         executable: false,
      }],
      function_starts: starts,
      pointer_mode: PointerMode::Direct,
      relocs: vec![],
      build_id: None,
   };
   locate_rest_intercept(
      &img,
      Some(box_va),
      None,
      Some(img.va_to_rva(alloc_va)),
      &HashSet::new().into_iter().collect(),
   )
   .request_future_poll_rva
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn x64_rbp_omit_fp_lea_load_and_iced_poll_tag_checks() {
   // `movzx eax, byte ptr [rbp + 0x1ef0]` with no frame pointer setup.
   let rbp_fut_drop = [0x0F, 0xB6, 0x85, 0xF0, 0x1E, 0x00, 0x00];
   // `lea r14, [rbp + 0x1ef0]; movzx eax, byte ptr [r14]`
   let lea_load_drop = [
      0x4C, 0x8D, 0xB5, 0xF0, 0x1E, 0x00, 0x00, 0x41, 0x0F, 0xB6, 0x06,
   ];
   // `mov rbp, rsp; movzx eax, byte ptr [rbp + 0x1ef0]` (real frame pointer).
   let fp_local_drop = [0x48, 0x89, 0xE5, 0x0F, 0xB6, 0x85, 0xF0, 0x1E, 0x00, 0x00];
   // `cmp byte ptr [rbp + 0x1ef0], 3; cmp qword ptr [rsp+0x10], -2; cmp qword
   // ptr [rsp+0x18], -1`
   let poll_rsp_disp = [
      0x80, 0xBD, 0xF0, 0x1E, 0x00, 0x00, 0x03, 0x48, 0x83, 0x7C, 0x24, 0x10, 0xFE, 0x48, 0x83,
      0x7C, 0x24, 0x18, 0xFF,
   ];
   // `cmp qword ptr [rsp], -2; cmp qword ptr [rbp - 8], -1`
   let poll_rsp_rbp = [
      0x80, 0xB9, 0xF0, 0x1E, 0x00, 0x00, 0x03, 0x48, 0x83, 0x3C, 0x24, 0xFE, 0x48, 0x83, 0x7D,
      0xF8, 0xFF,
   ];
   // `cmp qword ptr [rip + 0xfe], 0; cmp qword ptr [rip + 0xff], 0` (must NOT
   // match -2/-1).
   let poll_rip_false_pos = [
      0x80, 0xB9, 0xF0, 0x1E, 0x00, 0x00, 0x03, 0x48, 0x83, 0x3D, 0xFE, 0x00, 0x00, 0x00, 0x00,
      0x48, 0x83, 0x3D, 0xFF, 0x00, 0x00, 0x00, 0x00,
   ];

   assert!(run_custom_x64_intercept(&rbp_fut_drop, &poll_rsp_disp).is_some());
   assert!(run_custom_x64_intercept(&lea_load_drop, &poll_rsp_disp).is_some());
   assert!(run_custom_x64_intercept(&fp_local_drop, &poll_rsp_disp).is_none());
   assert!(run_custom_x64_intercept(&rbp_fut_drop, &poll_rsp_rbp).is_some());
   assert!(run_custom_x64_intercept(&rbp_fut_drop, &poll_rip_false_pos).is_none());
}

#[cfg(any(target_arch = "x86_64", feature = "all-targets"))]
#[test]
fn elf_x64_got_indirect_three_shared_and_cse_call_reg() {
   for (extra_before_box, cse_poll) in [(false, false), (true, true)] {
      let (base_va, text_va, rodata_va, data_va) = (0x0u64, 0x1000u64, 0x10_0000u64, 0x20_0000u64);
      let mut rodata = Vec::new();
      let mut add_ro = |bytes: &[u8]| -> u64 {
         while !rodata.len().is_multiple_of(8) {
            rodata.push(0);
         }
         let va = rodata_va + rodata.len() as u64;
         rodata.extend_from_slice(bytes);
         va
      };
      let s_users = add_ro(b"/users/@me/meaningfully-online");
      let s_debug = add_ro(b"/auth/sessions/debug/notifications");
      let s_methods = add_ro(METHOD_TABLE);

      let mut data = Vec::new();
      let mut relocs = Vec::new();
      let add_got = |data: &mut Vec<u8>, relocs: &mut Vec<RelativeReloc>, target_va: u64| -> u64 {
         let va = data_va + data.len() as u64;
         data.extend_from_slice(&0u64.to_le_bytes());
         relocs.push(RelativeReloc { va, target_va });
         va
      };

      let mut text = Vec::new();
      let mut starts = Vec::new();
      let push_lea_rip = |buf: &mut Vec<u8>, modrm: u8, target: u64| {
         let next = text_va + buf.len() as u64 + 7;
         buf.extend_from_slice(&[0x48, 0x8D, modrm]);
         buf.extend_from_slice(&((target as i64 - next as i64) as i32).to_le_bytes());
      };
      let push_mov_got = |buf: &mut Vec<u8>, rex: u8, modrm: u8, slot: u64| {
         let next = text_va + buf.len() as u64 + 7;
         buf.extend_from_slice(&[rex, 0x8B, modrm]);
         buf.extend_from_slice(&((slot as i64 - next as i64) as i32).to_le_bytes());
      };
      let push_call_got = |buf: &mut Vec<u8>, slot: u64| {
         let next = text_va + buf.len() as u64 + 6;
         buf.extend_from_slice(&[0xFF, 0x15]);
         buf.extend_from_slice(&((slot as i64 - next as i64) as i32).to_le_bytes());
      };
      let begin = |buf: &Vec<u8>, st: &mut Vec<u64>| -> u64 {
         let va = text_va + buf.len() as u64;
         st.push(va);
         va
      };
      let finish = |buf: &mut Vec<u8>, va: u64, total: usize| {
         let want = (va - text_va) as usize + total.saturating_sub(1);
         while buf.len() < want {
            buf.push(0x90);
         }
         buf.push(0xC3);
      };

      let alloc_va = begin(&text, &mut starts);
      finish(&mut text, alloc_va, 0x20);
      let dealloc_va = begin(&text, &mut starts);
      finish(&mut text, dealloc_va, 0x20);
      let got_alloc = add_got(&mut data, &mut relocs, alloc_va);

      let inner_va = begin(&text, &mut starts);
      push_lea_rip(&mut text, 0x05, s_methods);
      finish(&mut text, inner_va, 0x820);
      let got_inner = add_got(&mut data, &mut relocs, inner_va);

      let drop_va = begin(&text, &mut starts);
      text.extend_from_slice(&[0x0F, 0xB6, 0x87, 0xF0, 0x1E, 0x00, 0x00]);
      finish(&mut text, drop_va, 0x60);

      let poll_va = begin(&text, &mut starts);
      text.extend_from_slice(&[0x80, 0xBF, 0xF0, 0x1E, 0x00, 0x00, 0x03]);
      text.extend_from_slice(&[0x48, 0x83, 0x38, 0xFE]);
      text.extend_from_slice(&[0x48, 0x83, 0x38, 0xFF]);
      if cse_poll {
         // `mov r14, [rip + got_inner]; call r14` x3
         push_mov_got(&mut text, 0x4C, 0x35, got_inner);
         for _ in 0..3 {
            text.extend_from_slice(&[0x41, 0xFF, 0xD6]);
         }
      } else {
         for _ in 0..3 {
            push_call_got(&mut text, got_inner);
         }
      }
      finish(&mut text, poll_va, 0x420);

      let vt_va = data_va + data.len() as u64;
      data.extend_from_slice(&0u64.to_le_bytes());
      data.extend_from_slice(&REQ_SIZE.to_le_bytes());
      data.extend_from_slice(&REQ_ALIGN.to_le_bytes());
      data.extend_from_slice(&0u64.to_le_bytes());
      relocs.push(RelativeReloc {
         va:        vt_va,
         target_va: drop_va,
      });
      relocs.push(RelativeReloc {
         va:        vt_va + 0x18,
         target_va: poll_va,
      });
      let got_vt = add_got(&mut data, &mut relocs, vt_va);

      let box_va = begin(&text, &mut starts);
      text.extend_from_slice(&[0xB9, 0xF8, 0x1E, 0x00, 0x00]); // mov ecx, 0x1ef8
      push_call_got(&mut text, got_alloc);
      push_mov_got(&mut text, 0x48, 0x15, got_vt); // mov rdx, [rip + got_vt]
      finish(&mut text, box_va, 0x60);
      let got_box = add_got(&mut data, &mut relocs, box_va);

      let boxed_drop_va = begin(&text, &mut starts);
      let d_next = text_va + text.len() as u64 + 5;
      text.push(0xE8);
      text.extend_from_slice(&((dealloc_va as i64 - d_next as i64) as i32).to_le_bytes());
      finish(&mut text, boxed_drop_va, 0x50);
      let resp_drop_va = begin(&text, &mut starts);
      finish(&mut text, resp_drop_va, 0x40);
      let opts_drop_va = begin(&text, &mut starts);
      finish(&mut text, opts_drop_va, 0x1A0);
      let extra_before_va = begin(&text, &mut starts);
      finish(&mut text, extra_before_va, 0x40);
      let debug_only_va = begin(&text, &mut starts);
      finish(&mut text, debug_only_va, 0x40);
      let got_boxed_drop = add_got(&mut data, &mut relocs, boxed_drop_va);
      let got_resp_drop = add_got(&mut data, &mut relocs, resp_drop_va);
      let got_opts_drop = add_got(&mut data, &mut relocs, opts_drop_va);
      let got_extra_before = add_got(&mut data, &mut relocs, extra_before_va);
      let got_debug_only = add_got(&mut data, &mut relocs, debug_only_va);

      let users_route = begin(&text, &mut starts);
      push_lea_rip(&mut text, 0x05, s_users);
      if extra_before_box {
         push_call_got(&mut text, got_extra_before);
      }
      for slot in [got_box, got_boxed_drop, got_resp_drop, got_opts_drop] {
         push_call_got(&mut text, slot);
      }
      finish(&mut text, users_route, 0x80);

      let debug_route = begin(&text, &mut starts);
      push_lea_rip(&mut text, 0x05, s_debug);
      if extra_before_box {
         push_call_got(&mut text, got_extra_before);
      }
      for slot in [got_box, got_boxed_drop, got_debug_only, got_opts_drop] {
         push_call_got(&mut text, slot);
      }
      finish(&mut text, debug_route, 0x80);

      relocs.sort_by_key(|r| r.va);
      let img = BinaryImage {
         format: BinaryFormat::Elf,
         arch: Arch::X64,
         base_va,
         slide: 0,
         text: Section {
            name:       ".text".to_owned(),
            va:         text_va,
            bytes:      &text,
            executable: true,
         },
         rodata: vec![Section {
            name:       ".rodata".to_owned(),
            va:         rodata_va,
            bytes:      &rodata,
            executable: false,
         }],
         data: vec![Section {
            name:       ".data.rel.ro".to_owned(),
            va:         data_va,
            bytes:      &data,
            executable: false,
         }],
         function_starts: starts,
         pointer_mode: PointerMode::Direct,
         relocs,
         build_id: None,
      };
      let anchors = ActionAnchors::collect(&img);
      let mut targets = HashSet::new();
      anchors.extend_targets(&mut targets);
      let refs = crate::locate::find_code_refs(&img, &targets);
      let sigs = anchors
         .locate_all_actions(
            &img,
            &refs,
            None,
            None,
            Some(img.va_to_rva(alloc_va)),
            Some(img.va_to_rva(dealloc_va)),
            None,
            None,
         )
         .expect("elf got scan succeeds");
      let r = &sigs.rest;
      assert!(r.has_rest_intercept());
      assert_eq!(r.box_request_future_rva, Some(img.va_to_rva(box_va)));
      assert_eq!(r.request_future_vtable_rva, Some(img.va_to_rva(vt_va)));
      assert_eq!(r.request_future_drop_rva, Some(img.va_to_rva(drop_va)));
      assert_eq!(r.request_future_poll_rva, Some(img.va_to_rva(poll_va)));
      assert_eq!(r.inner_attempt_poll_rva, Some(img.va_to_rva(inner_va)));
      assert_eq!(r.response_drop_rva, Some(img.va_to_rva(resp_drop_va)));
   }
}
