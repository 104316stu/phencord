use iced_x86::{
   Code,
   MemorySize,
   Register,
};

use super::*;

#[test]
fn relocates_rip_relative_lea_and_jcc_in_prologue() {
   // Matches `page_name` prologue on Windows Discord Phoenix:
   //   56                   push rsi
   //   48 83 ec 50          sub rsp, 0x50
   //   48 89 ce             mov rsi, rcx
   //   0f b6 c2             movzx eax, dl
   //   48 8d 0d 5f 24 a4 0c lea rcx, [rip + 0xca4245f]
   let base = 0x1_4823_B19Cu64;
   let probe: [u8; 32] = [
      0x56, 0x48, 0x83, 0xEC, 0x50, 0x48, 0x89, 0xCE, 0x0F, 0xB6, 0xC2, 0x48, 0x8D, 0x0D, 0x5F,
      0x24, 0xA4, 0x0C, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
      0x90, 0x90,
   ];
   let (stolen, tramp) = relocate_prologue(base, &probe).expect("relocate lea");
   assert_eq!(stolen, 18);
   // Should contain `movabs rcx, 0x154c7d60d` (0x48 0xb9 + abs64)
   let expected_abs = (base + 18).wrapping_add(0x0CA4_245F);
   let mut needle = vec![0x48u8, 0xB9];
   needle.extend_from_slice(&expected_abs.to_le_bytes());
   assert!(
      tramp.windows(needle.len()).any(|w| w == needle.as_slice()),
      "missing movabs rcx in relocated trampoline"
   );

   // Conditional short jump jumping past stolen window:
   //   48 83 ec 28   sub rsp, 0x28
   //   84 c9         test cl, cl
   //   74 20         je +0x20
   //   48 89 c8      mov rax, rcx
   //   48 83 c4 28   add rsp, 0x28
   //   c3            ret
   let jcc_probe: [u8; 32] = [
      0x48, 0x83, 0xEC, 0x28, 0x84, 0xC9, 0x74, 0x20, 0x48, 0x89, 0xC8, 0x48, 0x83, 0xC4, 0x28,
      0xC3, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
      0x90, 0x90,
   ];
   let (stolen2, tramp2) = relocate_prologue(0x1000, &jcc_probe).expect("relocate jcc");
   assert_eq!(stolen2, 15);
   assert!(tramp2.windows(4).any(|w| w == [0x74, 0x02, 0xEB, 0x0E]));
}

#[test]
fn relocates_got_indirect_call_and_jmp_both_near_and_far() {
   // Real Linux 2.0.101686 PIC ELF `active_theme` (`0x14e442c0`):
   //   41 57                push r15
   //   41 56                push r14
   //   53                   push rbx
   //   48 83 ec 60          sub rsp, 0x60
   //   48 89 fb             mov rbx, rdi
   //   ff 15 d6 96 08 06    call qword ptr [rip + 0x60896d6]  ; GOT slot
   // 0x1aecd9a8
   let target = 0x5555_14E4_42C0u64;
   let expected_slot = (target + 18).wrapping_add(0x0608_96D6);
   let probe: [u8; 32] = [
      0x41, 0x57, 0x41, 0x56, 0x53, 0x48, 0x83, 0xEC, 0x60, 0x48, 0x89, 0xFB, 0xFF, 0x15, 0xD6,
      0x96, 0x08, 0x06, 0x48, 0x85, 0xC0, 0x74, 0x24, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
      0x90, 0x90,
   ];

   // 1. Near trampoline (within ±2 GiB): re-encodes `ff 15 <new_disp32>`
   //    pointing at `expected_slot`.
   let near_base = target - 0x0200_0000;
   let (stolen_near, tramp_near) =
      relocate_prologue_at(target, &probe, Some(near_base)).expect("near ff 15");
   assert_eq!(stolen_near, 18);
   let mut dec = Decoder::with_ip(64, &tramp_near, near_base, DecoderOptions::NONE);
   let insns: Vec<_> = dec.iter().collect();
   let got_call = insns
      .iter()
      .find(|i| i.mnemonic() == Mnemonic::Call && i.is_ip_rel_memory_operand())
      .expect("near trampoline must re-encode RIP-relative call");
   assert_eq!(got_call.ip_rel_memory_address(), expected_slot);

   // 2. Far trampoline (>2 GiB away): emits 26-byte
   //    register/flag/stack-preserving call thunk.
   let far_base = target + 0x2_0000_0000;
   let (stolen_far, tramp_far) =
      relocate_prologue_at(target, &probe, Some(far_base)).expect("far ff 15");
   assert_eq!(stolen_far, 18);
   // Strip the trailing 8-byte `.quad` data word after the final `ff 25 00
   // 00 00 00` jump.
   let mut dec_far = Decoder::with_ip(
      64,
      &tramp_far[..tramp_far.len() - 8],
      far_base,
      DecoderOptions::NONE,
   );
   let far_insns: Vec<_> = dec_far.iter().collect();
   assert!(far_insns.iter().all(|i| !i.is_invalid()));
   // Verify `call +2; jmp short +0x13; push rax; movabs rax, expected_slot;
   // mov rax, [rax]; xchg [rsp], rax; ret`
   let call_i = far_insns
      .iter()
      .position(|i| i.mnemonic() == Mnemonic::Call)
      .expect("far call");
   assert_eq!(
      far_insns[call_i].near_branch64(),
      far_insns[call_i + 2].ip()
   );
   assert_eq!(far_insns[call_i + 1].mnemonic(), Mnemonic::Jmp);
   assert_eq!(
      far_insns[call_i + 1].near_branch64(),
      far_insns[call_i + 7].ip()
   );
   assert_eq!(far_insns[call_i + 2].mnemonic(), Mnemonic::Push);
   assert_eq!(far_insns[call_i + 3].immediate64(), expected_slot);
   assert_eq!(far_insns[call_i + 4].mnemonic(), Mnemonic::Mov);
   assert_eq!(far_insns[call_i + 5].mnemonic(), Mnemonic::Xchg);
   assert_eq!(far_insns[call_i + 6].mnemonic(), Mnemonic::Ret);

   // 3. Real Linux `parse_json_value` (`0x1a0e7d10`) also relocates cleanly.
   let pj_probe: [u8; 32] = [
      0x53, 0x48, 0x83, 0xEC, 0x40, 0x48, 0x89, 0xFB, 0x48, 0x89, 0xE7, 0xFF, 0x15, 0xEF, 0xD3,
      0xBD, 0x00, 0x83, 0x3C, 0x24, 0x01, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
      0x90, 0x90,
   ];
   let (stolen_pj, _) = relocate_prologue_at(0x5555_1A0E_7D10, &pj_probe, Some(0x5555_1900_0000))
      .expect("parse_json_value ff 15");
   assert_eq!(stolen_pj, 17);

   // 4. Indirect tail-jump `jmp qword ptr [rip+disp32]` (`ff 25`) relocates
   //    both near and far.
   let jmp_probe: [u8; 32] = [
      0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xF8, 0x48, 0x83, 0xC4, 0x28, 0xFF, 0x25, 0x10, 0x20,
      0x00, 0x00, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
      0x90, 0x90,
   ];
   let (_, jmp_near) =
      relocate_prologue_at(0x1_0000_0000, &jmp_probe, Some(0x1_0010_0000)).expect("near ff 25");
   assert!(jmp_near.windows(2).any(|w| w == [0xFF, 0x25]));
   let (_, jmp_far) = relocate_prologue_at(0x1_0000_0000, &jmp_probe, None).expect("far ff 25");
   assert!(jmp_far.windows(4).any(|w| w == [0x48, 0x87, 0x04, 0x24]));
}

#[test]
fn relocates_is_guild_muted_prologue_near_and_far() {
   // Exact 17-byte Linux x86_64 ELF prologue of `State::is_guild_muted`
   // (`0x1988b2c0` -> `.got` slot `0x1aca15f8`).
   let target = 0x1988_B2C0u64;
   let expected_slot = 0x1ACA_15F8u64;
   let probe: [u8; 32] = [
      0x41, 0x57, // push r15
      0x41, 0x56, // push r14
      0x53, // push rbx
      0x49, 0x89, 0xF6, // mov r14, rsi
      0x49, 0x89, 0xFF, // mov r15, rdi
      0xFF, 0x15, 0x27, 0x63, 0x41, 0x01, // call qword ptr [rip + 0x1416327]
      0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
   ];

   // Verify the input prologue decodes to `0x1aca15f8`.
   let mut src_dec = Decoder::with_ip(64, &probe[..17], target, DecoderOptions::NONE);
   let src_insns: Vec<_> = src_dec.iter().collect();
   let src_call = src_insns.last().expect("source call");
   assert_eq!(src_call.code(), Code::Call_rm64);
   assert_eq!(src_call.memory_size(), MemorySize::QwordOffset);
   assert_eq!(src_call.ip_rel_memory_address(), expected_slot);

   // Far trampoline (>2 GiB away): 11 prefix + 26 thunk + 14 abs jump = 51 B.
   let far_base = target + 0x2_0000_0000;
   for base in [None, Some(far_base)] {
      let (stolen, tramp) = relocate_prologue_at(target, &probe, base).expect("is_guild_muted far");
      assert_eq!(stolen, 17);
      assert_eq!(&tramp[..11], &probe[..11]);
      assert_eq!(tramp.len(), 51);

      let mut expected_stub = vec![0xE8, 0x02, 0x00, 0x00, 0x00, 0xEB, 0x13, 0x50, 0x48, 0xB8];
      expected_stub.extend_from_slice(&expected_slot.to_le_bytes());
      expected_stub.extend_from_slice(&[0x48, 0x8B, 0x00, 0x48, 0x87, 0x04, 0x24, 0xC3]);
      assert_eq!(expected_stub.len(), 26);
      assert_eq!(&tramp[11..37], expected_stub.as_slice());

      let decode_ip = base.unwrap_or(0x3_0000_0000);
      let mut dec = Decoder::with_ip(
         64,
         &tramp[..tramp.len() - 8],
         decode_ip,
         DecoderOptions::NONE,
      );
      let insns: Vec<_> = dec.iter().collect();
      assert_eq!(insns.len(), 13);
      assert!(insns.iter().all(|i| !i.is_invalid()));
      assert_eq!(insns[5].mnemonic(), Mnemonic::Call);
      assert_eq!(insns[5].near_branch64(), insns[7].ip());
      assert_eq!(insns[6].mnemonic(), Mnemonic::Jmp);
      assert_eq!(insns[6].near_branch64(), insns[12].ip());
      assert_eq!(insns[7].mnemonic(), Mnemonic::Push);
      assert_eq!(insns[7].op0_register(), Register::RAX);
      assert_eq!(insns[8].mnemonic(), Mnemonic::Mov);
      assert_eq!(insns[8].op0_register(), Register::RAX);
      assert_eq!(insns[8].immediate64(), expected_slot);
      assert_eq!(insns[9].mnemonic(), Mnemonic::Mov);
      assert_eq!(insns[9].op0_register(), Register::RAX);
      assert_eq!(insns[9].memory_base(), Register::RAX);
      assert_eq!(insns[10].mnemonic(), Mnemonic::Xchg);
      assert_eq!(insns[10].memory_base(), Register::RSP);
      assert_eq!(insns[10].op1_register(), Register::RAX);
      assert_eq!(insns[11].mnemonic(), Mnemonic::Ret);
      assert_eq!(insns[12].code(), Code::Jmp_rm64);
      let resume = u64::from_le_bytes(tramp[tramp.len() - 8..].try_into().expect("resume quad"));
      assert_eq!(resume, target + 17);
   }

   // Near trampoline (within ±2 GiB): re-encodes `ff 15 <disp32>`.
   let near_base = 0x1980_0000u64;
   let (stolen_near, tramp_near) =
      relocate_prologue_at(target, &probe, Some(near_base)).expect("is_guild_muted near");
   assert_eq!(stolen_near, 17);
   assert_eq!(tramp_near.len(), 31);
   let mut dec_near = Decoder::with_ip(
      64,
      &tramp_near[..tramp_near.len() - 8],
      near_base,
      DecoderOptions::NONE,
   );
   let near_insns: Vec<_> = dec_near.iter().collect();
   assert_eq!(near_insns.len(), 7);
   assert_eq!(near_insns[5].code(), Code::Call_rm64);
   assert_eq!(near_insns[5].memory_size(), MemorySize::QwordOffset);
   assert_eq!(near_insns[5].ip_rel_memory_address(), expected_slot);
   let resume = u64::from_le_bytes(
      tramp_near[tramp_near.len() - 8..]
         .try_into()
         .expect("resume quad"),
   );
   assert_eq!(resume, target + 17);
}

#[test]
fn relocates_ff25_tail_jump_with_full_decode() {
   let target = 0x1_0000_0000u64;
   let expected_slot = (target + 17).wrapping_add(0x2010);
   let probe: [u8; 32] = [
      0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xF8, 0x48, 0x83, 0xC4, 0x28, 0xFF, 0x25, 0x10, 0x20,
      0x00, 0x00, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
      0x90, 0x90,
   ];

   // Far tail-jump emits the 19-byte stub directly without `call +2; jmp
   // +0x13`.
   let far_base = 0x3_0000_0000u64;
   let (stolen, tramp) = relocate_prologue_at(target, &probe, Some(far_base)).expect("ff 25 far");
   assert_eq!(stolen, 17);
   assert_eq!(tramp.len(), 11 + 19 + 14);
   let mut dec = Decoder::with_ip(
      64,
      &tramp[..tramp.len() - 8],
      far_base,
      DecoderOptions::NONE,
   );
   let insns: Vec<_> = dec.iter().collect();
   assert_eq!(insns.len(), 9);
   assert!(insns.iter().all(|i| !i.is_invalid()));
   assert_eq!(insns[3].mnemonic(), Mnemonic::Push);
   assert_eq!(insns[3].op0_register(), Register::RAX);
   assert_eq!(insns[4].mnemonic(), Mnemonic::Mov);
   assert_eq!(insns[4].op0_register(), Register::RAX);
   assert_eq!(insns[4].immediate64(), expected_slot);
   assert_eq!(insns[5].mnemonic(), Mnemonic::Mov);
   assert_eq!(insns[5].op0_register(), Register::RAX);
   assert_eq!(insns[5].memory_base(), Register::RAX);
   assert_eq!(insns[6].mnemonic(), Mnemonic::Xchg);
   assert_eq!(insns[6].memory_base(), Register::RSP);
   assert_eq!(insns[6].op1_register(), Register::RAX);
   assert_eq!(insns[7].mnemonic(), Mnemonic::Ret);
   assert_eq!(insns[8].code(), Code::Jmp_rm64);

   // Near tail-jump re-encodes `ff 25 <disp32>` pointing at `expected_slot`.
   let near_base = 0x1_0010_0000u64;
   let (_, tramp_near) = relocate_prologue_at(target, &probe, Some(near_base)).expect("ff 25 near");
   let mut dec_near = Decoder::with_ip(
      64,
      &tramp_near[..tramp_near.len() - 8],
      near_base,
      DecoderOptions::NONE,
   );
   let near_insns: Vec<_> = dec_near.iter().collect();
   assert_eq!(near_insns[3].code(), Code::Jmp_rm64);
   assert_eq!(near_insns[3].memory_size(), MemorySize::QwordOffset);
   assert_eq!(near_insns[3].ip_rel_memory_address(), expected_slot);
}

#[test]
fn rejects_unsupported_rip_relative_memory_ops() {
   let cases: [(&str, &[u8]); 5] = [
      ("call fword ptr [rip+disp32]", &[
         0xFF, 0x1D, 0x00, 0x01, 0x00, 0x00,
      ]),
      ("jmp fword ptr [rip+disp32]", &[
         0xFF, 0x2D, 0x00, 0x01, 0x00, 0x00,
      ]),
      ("fs: call qword ptr [rip+disp32]", &[
         0x64, 0xFF, 0x15, 0x00, 0x01, 0x00, 0x00,
      ]),
      ("notrack jmp qword ptr [rip+disp32]", &[
         0x3E, 0xFF, 0x25, 0x00, 0x01, 0x00, 0x00,
      ]),
      ("bnd call qword ptr [rip+disp32]", &[
         0xF2, 0xFF, 0x15, 0x00, 0x01, 0x00, 0x00,
      ]),
   ];

   for (label, insn_bytes) in cases {
      let mut probe = [0x90u8; 32];
      probe[..insn_bytes.len()].copy_from_slice(insn_bytes);
      let err = relocate_prologue_at(0x1_0000_0000, &probe, Some(0x1_0001_0000))
         .expect_err(&format!("{label} must be rejected"));
      assert!(
         matches!(err, HookError::UnsupportedInstruction { .. }),
         "{label}: unexpected error {err:?}"
      );
   }
}

#[test]
fn rejects_rip_indirect_slot_overlapping_stolen_prologue() {
   let target = 0x1_0000_0000u64;
   // Case 1: `FF 25 00 00 00 00` / `FF 15 00 00 00 00` followed by 8 NOPs
   // (`slot_addr == target + 6`, overlaps `[target, target + 14)`).
   for (label, op) in [("ff 25 self-slot", 0x25u8), ("ff 15 self-slot", 0x15u8)] {
      let mut probe = [0x90u8; 32];
      probe[0] = 0xFF;
      probe[1] = op;
      probe[2..6].copy_from_slice(&0i32.to_le_bytes());
      let err = relocate_prologue_at(target, &probe, Some(target + 0x1000))
         .expect_err(&format!("{label} must be rejected"));
      assert!(
         matches!(err, HookError::UnsupportedInstruction { .. }),
         "{label}: unexpected error {err:?}"
      );
   }

   // Case 2: boundary-straddling overlaps at `target - 4` and
   // `target + stolen - 4` (`stolen == 14`, `next_rip == target + 6`).
   for (label, disp) in [
      ("slot at target - 4", -10i32),
      ("slot at target + stolen - 4", 4i32),
   ] {
      let mut probe = [0x90u8; 32];
      probe[0] = 0xFF;
      probe[1] = 0x25;
      probe[2..6].copy_from_slice(&disp.to_le_bytes());
      let err = relocate_prologue_at(target, &probe, Some(target + 0x1000))
         .expect_err(&format!("{label} must be rejected"));
      assert!(
         matches!(err, HookError::UnsupportedInstruction { .. }),
         "{label}: unexpected error {err:?}"
      );
   }

   // Case 3: `slot_addr + 8` overflowing `u64`.
   let high_target = u64::MAX - 0x1F;
   let mut overflow_probe = [0x90u8; 32];
   overflow_probe[0] = 0xFF;
   overflow_probe[1] = 0x25;
   overflow_probe[2..6].copy_from_slice(&0x15i32.to_le_bytes());
   let err = relocate_prologue_at(high_target, &overflow_probe, None)
      .expect_err("overflowing slot must be rejected");
   assert!(matches!(err, HookError::UnsupportedInstruction { .. }));

   // Case 4: adjacent non-overlapping slots (`target - 8` and `target + 14`)
   // remain accepted.
   for (label, disp) in [
      ("slot at target - 8", -14i32),
      ("slot at target + stolen", 8i32),
   ] {
      let mut probe = [0x90u8; 32];
      probe[0] = 0xFF;
      probe[1] = 0x25;
      probe[2..6].copy_from_slice(&disp.to_le_bytes());
      let (stolen, _) = relocate_prologue_at(target, &probe, Some(target + 0x1000))
         .unwrap_or_else(|e| panic!("{label} should be accepted: {e:?}"));
      assert_eq!(stolen, 14, "{label}");
   }
}

#[test]
fn live_executes_relocated_got_indirect_call_near_and_far() {
   let _serial = crate::memory::test_lock();
   extern "sysv64" fn helper(a: u64, b: u64) -> u64 {
      a.wrapping_mul(3).wrapping_add(b)
   }
   static HELPER_SLOT: AtomicUsize = AtomicUsize::new(0);
   HELPER_SLOT.store(helper as *const () as usize, Ordering::Release);
   let slot_addr = &raw const HELPER_SLOT as u64;

   // Synthetic executable target page containing a prologue with `call qword
   // ptr [rip + disp32]`:   push rbx; sub rsp, 0x20; mov rbx, rdi; call [rip
   // + disp32]; add rax, rbx; add rsp, 0x20; pop rbx; ret
   let synth = TrampolinePage::from_builder_near(slot_addr as usize, 128, |page_va| {
      let mut code = vec![
         0x53, // push rbx
         0x48, 0x83, 0xEC, 0x20, // sub rsp, 0x20
         0x48, 0x89,
         0xFB, // mov rbx, rdi (9 bytes so far -> ff 15 straddles 14-byte boundary!)
         0x90, 0x90, 0x90, // pad to +11 bytes
      ];
      let next_rip = (page_va as i128) + (code.len() as i128) + 6;
      let disp = i32::try_from((slot_addr as i128) - next_rip).expect("slot near synth");
      code.extend_from_slice(&[0xFF, 0x15]);
      code.extend_from_slice(&disp.to_le_bytes()); // +11..+17 (stolen=17)
      code.extend_from_slice(&[
         0x48, 0x01, 0xD8, // add rax, rbx
         0x48, 0x83, 0xC4, 0x20, // add rsp, 0x20
         0x5B, // pop rbx
         0xC3, // ret
      ]);
      Ok(code)
   })
   .expect("build synthetic ff 15 target");

   let target_addr = synth.as_ptr() as u64;
   // SAFETY: `synth` is a valid mapped executable page of >= 32 bytes.
   let probe = unsafe { std::slice::from_raw_parts(synth.as_ptr(), 32) };

   // Test BOTH near (re-encoded `ff 15`) and far (>2 GiB `call +2; jmp
   // +0x13; ...`) trampolines live!
   for force_far in [false, true] {
      let tramp = TrampolinePage::from_builder_near(target_addr as usize, 256, |va| {
         let base = if force_far { None } else { Some(va as u64) };
         let (_, code) = relocate_prologue_at(target_addr, probe, base)?;
         Ok(code)
      })
      .expect("build trampoline");
      // SAFETY: `tramp` is sealed RX code with the exact SysV/Win64 `extern
      // "C" fn(u64, u64) -> u64` ABI (using `rdi` -> `rbx` on SysV; on
      // Windows `a` is in `rcx`, so pass `rdi` via `sysv64`).
      let f: unsafe extern "sysv64" fn(u64, u64) -> u64 =
         unsafe { std::mem::transmute(tramp.as_ptr()) };
      // helper(10, 5) + 10 = (10*3 + 5) + 10 = 45.
      assert_eq!(unsafe { f(10, 5) }, 45, "force_far={force_far}");
   }
}

#[test]
fn live_far_indirect_call_and_jmp_preserve_rax_rflags_and_rsp() {
   let _serial = crate::memory::test_lock();
   // Raw SysV callee verifying:
   //   bit 0: entry rax == rdi
   //   bit 1: entry CF=1, ZF=1, SF=0, OF=0
   //   bit 2: entry rsp % 16 == 8
   let callee = TrampolinePage::from_builder_near(0, 128, |_| {
      Ok(vec![
         0x9C, // pushfq
         0x59, // pop rcx
         0x48, 0x89, 0xC2, // mov rdx, rax
         0x31, 0xC0, // xor eax, eax
         0x48, 0x39, 0xFA, // cmp rdx, rdi
         0x75, 0x03, // jne +3
         0x83, 0xC8, 0x01, // or eax, 1
         0x81, 0xE1, 0xC1, 0x08, 0x00, 0x00, // and ecx, 0x8c1 (OF|SF|ZF|CF)
         0x83, 0xF9, 0x41, // cmp ecx, 0x41 (ZF|CF)
         0x75, 0x03, // jne +3
         0x83, 0xC8, 0x02, // or eax, 2
         0x48, 0x89, 0xE2, // mov rdx, rsp
         0x83, 0xE2, 0x0F, // and edx, 0xf
         0x83, 0xFA, 0x08, // cmp edx, 8
         0x75, 0x03, // jne +3
         0x83, 0xC8, 0x04, // or eax, 4
         0xC3, // ret
      ])
   })
   .expect("build callee");

   static CALLEE_SLOT: AtomicUsize = AtomicUsize::new(0);
   CALLEE_SLOT.store(callee.as_ptr() as usize, Ordering::Release);
   let slot_addr = &raw const CALLEE_SLOT as u64;

   for is_call in [true, false] {
      let synth = TrampolinePage::from_builder_near(slot_addr as usize, 128, |page_va| {
         let mut code = if is_call {
            vec![
               0x53, // push rbx (aligns rsp to 16)
               0x48, 0x89, 0xFB, // mov rbx, rdi
               0x48, 0x89, 0xF8, // mov rax, rdi
               0x45, 0x31, 0xD2, // xor r10d, r10d (ZF=1, SF=0, OF=0)
               0xF9, // stc (CF=1)
            ]
         } else {
            vec![
               0x48, 0x89, 0xF8, // mov rax, rdi
               0x45, 0x31, 0xD2, // xor r10d, r10d (ZF=1, SF=0, OF=0)
               0xF9, // stc (CF=1)
               0x90, 0x90, 0x90, 0x90, // pad to +11
            ]
         };
         let next_rip = (page_va as i128) + (code.len() as i128) + 6;
         let disp = i32::try_from((slot_addr as i128) - next_rip).expect("slot near synth");
         code.extend_from_slice(&[0xFF, if is_call { 0x15 } else { 0x25 }]);
         code.extend_from_slice(&disp.to_le_bytes()); // +11..+17
         if is_call {
            code.extend_from_slice(&[0x5B, 0xC3]); // pop rbx; ret
         }
         Ok(code)
      })
      .expect("build synthetic wrapper");

      let target_addr = synth.as_ptr() as u64;
      // SAFETY: `synth` is a valid mapped executable page of >= 32 bytes.
      let probe = unsafe { std::slice::from_raw_parts(synth.as_ptr(), 32) };
      let tramp = TrampolinePage::from_builder_near(target_addr as usize, 256, |_| {
         let (_, code) = relocate_prologue_at(target_addr, probe, None)?;
         Ok(code)
      })
      .expect("build far trampoline");
      // SAFETY: `tramp` is sealed RX code matching `extern "sysv64" fn(u64) ->
      // u64`.
      let f: unsafe extern "sysv64" fn(u64) -> u64 = unsafe { std::mem::transmute(tramp.as_ptr()) };
      assert_eq!(
         unsafe { f(0xDEAD_BEEF_CAFE_BABE) },
         0b111,
         "is_call={is_call}: rax/rflags/rsp not preserved"
      );
   }
}

#[test]
fn relocates_rip_relative_sse_and_avx_ops_near_and_far() {
   // Real Windows PE / Linux ELF `zoom_wheel_step` & `zoom_out_step`
   // RIP-relative SSE forms, plus REX.R (`xmm8`) and VEX (`vmovss`).
   let target = 0x5555_1882_0928u64;
   let far_base = target + 0x2_0000_0000;
   let near_base = target + 0x0100_0000;
   struct RipSseCase {
      label:     &'static str,
      bytes:     &'static [u8],
      mnemonic:  Mnemonic,
      reg:       Register,
      r11_bytes: &'static [u8],
   }
   let cases = [
      RipSseCase {
         label:     "mulss xmm1, [rip+disp32]",
         bytes:     &[0xF3, 0x0F, 0x59, 0x0D, 0x10, 0x20, 0x30, 0x00],
         mnemonic:  Mnemonic::Mulss,
         reg:       Register::XMM1,
         r11_bytes: &[0xF3, 0x41, 0x0F, 0x59, 0x0B],
      },
      RipSseCase {
         label:     "movss xmm1, [rip+disp32]",
         bytes:     &[0xF3, 0x0F, 0x10, 0x0D, 0x20, 0x30, 0x40, 0x00],
         mnemonic:  Mnemonic::Movss,
         reg:       Register::XMM1,
         r11_bytes: &[0xF3, 0x41, 0x0F, 0x10, 0x0B],
      },
      RipSseCase {
         label:     "ucomiss xmm0, [rip+disp32]",
         bytes:     &[0x0F, 0x2E, 0x05, 0x30, 0x40, 0x50, 0x00],
         mnemonic:  Mnemonic::Ucomiss,
         reg:       Register::XMM0,
         r11_bytes: &[0x41, 0x0F, 0x2E, 0x03],
      },
      RipSseCase {
         label:     "movss xmm8, [rip+disp32]",
         bytes:     &[0xF3, 0x44, 0x0F, 0x10, 0x05, 0x40, 0x50, 0x60, 0x00],
         mnemonic:  Mnemonic::Movss,
         reg:       Register::XMM8,
         r11_bytes: &[0xF3, 0x45, 0x0F, 0x10, 0x03],
      },
      RipSseCase {
         label:     "vmovss xmm2, [rip+disp32]",
         bytes:     &[0xC5, 0xFA, 0x10, 0x15, 0x10, 0x00, 0x00, 0x00],
         mnemonic:  Mnemonic::Vmovss,
         reg:       Register::XMM2,
         r11_bytes: &[0xC4, 0xC1, 0x7A, 0x10, 0x13],
      },
   ];

   for RipSseCase {
      label,
      bytes,
      mnemonic: expected_mn,
      reg: expected_reg,
      r11_bytes: expected_r11_bytes,
   } in cases
   {
      let mut probe = [0x90u8; 32];
      probe[..bytes.len()].copy_from_slice(bytes);
      let orig = Decoder::with_ip(64, bytes, target, DecoderOptions::NONE).decode();
      let expected_va = orig.ip_rel_memory_address();

      // Far path: `movabs r11, expected_va` followed by `<mnemonic> <xmm>,
      // [r11]`.
      let (stolen_far, tramp_far) =
         relocate_prologue_at(target, &probe, Some(far_base)).expect(label);
      assert!(stolen_far >= DETOUR_BYTES, "{label}");
      let mut dec_far = Decoder::with_ip(
         64,
         &tramp_far[..tramp_far.len() - 8],
         far_base,
         DecoderOptions::NONE,
      );
      let far_insns: Vec<_> = dec_far.iter().collect();
      assert!(far_insns.iter().all(|i| !i.is_invalid()), "{label}");
      assert_eq!(far_insns[0].mnemonic(), Mnemonic::Mov, "{label}");
      assert_eq!(far_insns[0].op0_register(), Register::R11, "{label}");
      assert_eq!(far_insns[0].immediate64(), expected_va, "{label}");
      assert_eq!(far_insns[1].mnemonic(), expected_mn, "{label}");
      assert_eq!(far_insns[1].op0_register(), expected_reg, "{label}");
      assert_eq!(far_insns[1].op1_kind(), OpKind::Memory, "{label}");
      assert_eq!(far_insns[1].memory_base(), Register::R11, "{label}");
      assert_eq!(far_insns[1].memory_index(), Register::None, "{label}");
      assert_eq!(far_insns[1].memory_displacement64(), 0, "{label}");
      assert!(!far_insns[1].is_ip_rel_memory_operand(), "{label}");
      assert_eq!(
         &tramp_far[10..10 + expected_r11_bytes.len()],
         expected_r11_bytes,
         "{label}"
      );

      // `tramp_base = None` also uses the safe far `r11` rewrite.
      let (_, tramp_none) = relocate_prologue(target, &probe).expect(label);
      assert_eq!(tramp_none, tramp_far, "{label}");

      // Near path: compact RIP-relative re-encoding pointing at `expected_va`.
      let (stolen_near, tramp_near) =
         relocate_prologue_at(target, &probe, Some(near_base)).expect(label);
      assert_eq!(stolen_near, stolen_far, "{label}");
      let mut dec_near = Decoder::with_ip(
         64,
         &tramp_near[..tramp_near.len() - 8],
         near_base,
         DecoderOptions::NONE,
      );
      let near_insn = dec_near.decode();
      assert!(!near_insn.is_invalid(), "{label}");
      assert_eq!(near_insn.mnemonic(), expected_mn, "{label}");
      assert_eq!(near_insn.op0_register(), expected_reg, "{label}");
      assert!(near_insn.is_ip_rel_memory_operand(), "{label}");
      assert_eq!(near_insn.ip_rel_memory_address(), expected_va, "{label}");
   }
}

#[test]
fn rejects_unsupported_and_r11_conflicting_rip_relative_ops() {
   let target = 0x5555_1882_0928u64;
   let rejected: &[(&str, &[u8])] = &[
      ("mov r11, [rip+disp32]", &[
         0x4C, 0x8B, 0x1D, 0x10, 0x00, 0x00, 0x00,
      ]),
      ("cmp r11d, [rip+disp32]", &[
         0x44, 0x3B, 0x1D, 0x10, 0x00, 0x00, 0x00,
      ]),
      ("fs: movss xmm0, [rip+disp32]", &[
         0x64, 0xF3, 0x0F, 0x10, 0x05, 0x10, 0x00, 0x00, 0x00,
      ]),
      ("lock add dword [rip+disp32], 1", &[
         0xF0, 0x83, 0x05, 0x10, 0x00, 0x00, 0x00, 0x01,
      ]),
      ("push [rip+disp32]", &[0xFF, 0x35, 0x10, 0x00, 0x00, 0x00]),
      ("xchg rax, [rip+disp32]", &[
         0x48, 0x87, 0x05, 0x10, 0x00, 0x00, 0x00,
      ]),
   ];
   for &(label, bytes) in rejected {
      let mut probe = [0x90u8; 32];
      probe[..bytes.len()].copy_from_slice(bytes);
      let err_none = relocate_prologue(target, &probe);
      assert!(
         matches!(err_none, Err(HookError::UnsupportedInstruction { .. })),
         "expected rejection (far) for {label}, got {err_none:?}"
      );
      let err_near = relocate_prologue_at(target, &probe, Some(target + 0x1000));
      assert!(
         matches!(err_near, Err(HookError::UnsupportedInstruction { .. })),
         "expected rejection (near) for {label}, got {err_near:?}"
      );
   }
}

#[test]
fn rejects_far_r11_scratch_when_another_prologue_insn_touches_r11() {
   let target = 0x5555_1882_0928u64;
   let near_base = target + 0x0100_0000;
   let far_base = target + 0x2_0000_0000;

   // 1. `mov r11, rsp; sub rsp, 0x28; movss xmm0, [rip+disp32]` (Win64 frame
   //    save).
   let win64_probe: [u8; 32] = [
      0x4C, 0x8B, 0xDC, // mov r11, rsp
      0x48, 0x83, 0xEC, 0x28, // sub rsp, 0x28
      0xF3, 0x0F, 0x10, 0x05, 0x10, 0x20, 0x30, 0x00, // movss xmm0, [rip+disp32]
      0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
      0x90, 0x90,
   ];
   assert!(
      relocate_prologue_at(target, &win64_probe, Some(near_base)).is_ok(),
      "near RIP-relative rewrite must still succeed when r11 is live"
   );
   assert!(matches!(
      relocate_prologue_at(target, &win64_probe, Some(far_base)),
      Err(HookError::UnsupportedInstruction { .. })
   ));
   assert!(matches!(
      relocate_prologue(target, &win64_probe),
      Err(HookError::UnsupportedInstruction { .. })
   ));

   // 2. `mov r11, rsp; mulss xmm1, [rip+disp32]`.
   let mul_probe: [u8; 32] = [
      0x4C, 0x8B, 0xDC, // mov r11, rsp
      0xF3, 0x0F, 0x59, 0x0D, 0x10, 0x20, 0x30, 0x00, // mulss xmm1, [rip+disp32]
      0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
      0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
   ];
   assert!(relocate_prologue_at(target, &mul_probe, Some(near_base)).is_ok());
   assert!(matches!(
      relocate_prologue_at(target, &mul_probe, Some(far_base)),
      Err(HookError::UnsupportedInstruction { .. })
   ));

   // 3. `lea r11, [rip+table]; movss xmm0, [rip+const]`.
   let lea_probe: [u8; 32] = [
      0x4C, 0x8D, 0x1D, 0x40, 0x50, 0x60, 0x00, // lea r11, [rip+table]
      0xF3, 0x0F, 0x10, 0x05, 0x10, 0x20, 0x30, 0x00, // movss xmm0, [rip+const]
      0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
      0x90, 0x90,
   ];
   assert!(relocate_prologue_at(target, &lea_probe, Some(near_base)).is_ok());
   assert!(matches!(
      relocate_prologue_at(target, &lea_probe, Some(far_base)),
      Err(HookError::UnsupportedInstruction { .. })
   ));
}

#[test]
fn live_executes_relocated_rip_rel_sse_near_and_far() {
   let _serial = crate::memory::test_lock();
   static SCALE: f32 = 2.5;
   static FACTOR: f32 = 1.25;
   static LIMIT: f32 = 10.0;
   let scale_addr = &raw const SCALE as u64;
   let factor_addr = &raw const FACTOR as u64;
   let limit_addr = &raw const LIMIT as u64;

   // Synthetic `synth_mul`: `movss xmm1, [rip+&FACTOR]; mulss xmm0,
   // [rip+&SCALE]` Synthetic `synth_cmp`: `movss xmm8, [rip+&SCALE]; ucomiss
   // xmm8, [rip+&LIMIT]`
   let synth_mul = TrampolinePage::from_builder_near(scale_addr as usize, 128, |page_va| {
      let mut code = Vec::new();
      let d1 = i32::try_from((factor_addr as i128) - ((page_va as i128) + 8)).expect("near");
      code.extend_from_slice(&[0xF3, 0x0F, 0x10, 0x0D]); // movss xmm1, [rip + &FACTOR]
      code.extend_from_slice(&d1.to_le_bytes());
      let d2 = i32::try_from((scale_addr as i128) - ((page_va as i128) + 16)).expect("near");
      code.extend_from_slice(&[0xF3, 0x0F, 0x59, 0x05]); // mulss xmm0, [rip + &SCALE]
      code.extend_from_slice(&d2.to_le_bytes());
      code.extend_from_slice(&[0xF3, 0x0F, 0x59, 0xC1]); // mulss xmm0, xmm1
      code.push(0xC3); // ret
      Ok(code)
   })
   .expect("build synthetic sse mul target");

   let synth_cmp = TrampolinePage::from_builder_near(scale_addr as usize, 128, |page_va| {
      let mut code = Vec::new();
      let d1 = i32::try_from((scale_addr as i128) - ((page_va as i128) + 9)).expect("near");
      code.extend_from_slice(&[0xF3, 0x44, 0x0F, 0x10, 0x05]); // movss xmm8, [rip + &SCALE]
      code.extend_from_slice(&d1.to_le_bytes());
      let d2 = i32::try_from((limit_addr as i128) - ((page_va as i128) + 17)).expect("near");
      code.extend_from_slice(&[0x44, 0x0F, 0x2E, 0x05]); // ucomiss xmm8, [rip + &LIMIT]
      code.extend_from_slice(&d2.to_le_bytes());
      code.extend_from_slice(&[0x0F, 0x92, 0xC0]); // setb al (2.5 < 10.0 => 1)
      code.extend_from_slice(&[0x0F, 0xB6, 0xC0]); // movzx eax, al
      code.push(0xC3); // ret
      Ok(code)
   })
   .expect("build synthetic sse cmp target");

   // SAFETY: Both synthetic pages are valid mapped RX code >= 32 bytes.
   let probe_mul = unsafe { std::slice::from_raw_parts(synth_mul.as_ptr(), 32) };
   let probe_cmp = unsafe { std::slice::from_raw_parts(synth_cmp.as_ptr(), 32) };

   for force_far in [false, true] {
      let t_mul = synth_mul.as_ptr() as u64;
      let tramp_mul = TrampolinePage::from_builder_near(t_mul as usize, 256, |va| {
         let base = if force_far { None } else { Some(va as u64) };
         Ok(relocate_prologue_at(t_mul, probe_mul, base)?.1)
      })
      .expect("tramp_mul");
      let f_mul: unsafe extern "sysv64" fn(f32) -> f32 =
         unsafe { std::mem::transmute(tramp_mul.as_ptr()) };
      assert_eq!(unsafe { f_mul(4.0) }, 12.5, "mul force_far={force_far}");

      let t_cmp = synth_cmp.as_ptr() as u64;
      let tramp_cmp = TrampolinePage::from_builder_near(t_cmp as usize, 256, |va| {
         let base = if force_far { None } else { Some(va as u64) };
         Ok(relocate_prologue_at(t_cmp, probe_cmp, base)?.1)
      })
      .expect("tramp_cmp");
      let f_cmp: unsafe extern "sysv64" fn() -> u8 =
         unsafe { std::mem::transmute(tramp_cmp.as_ptr()) };
      assert_eq!(unsafe { f_cmp() }, 1, "cmp force_far={force_far}");
   }
}
