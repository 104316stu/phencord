//! What decides whether Discord joins a voice channel, among the functions of
//! small programs shaped like Discord's.

use std::collections::BTreeSet;

use super::{
   audio_voice::locate_voice_join_guard,
   test_image::{
      Op::{
         self,
         Arm,
         Call,
         Elf,
         Jump,
         Pad,
         Pe,
         X64,
      },
      Prog,
      targets,
      with_image,
   },
};

// Saves all four register arguments `(window, channel_id, flag, app)` before
// the first call, matching Discord's prologue on every target.
const SAVE_FOUR_ARGS: [Op; 3] = [
   // mov x22, x0; mov x21, x1; mov w20, w2; mov x19, x3
   Arm(&[0xAA00_03F6, 0xAA01_03F5, 0x2A02_03F4, 0xAA03_03F3]),
   // mov r14, rcx; mov rdi, rdx; mov ebx, r8d; mov rsi, r9
   Pe(&[
      0x49, 0x89, 0xCE, 0x48, 0x89, 0xD7, 0x44, 0x89, 0xC3, 0x4C, 0x89, 0xCE,
   ]),
   // mov r15, rdi; mov r14, rsi; mov ebp, edx; mov rbx, rcx
   Elf(&[
      0x49, 0x89, 0xFF, 0x49, 0x89, 0xF6, 0x89, 0xD5, 0x48, 0x89, 0xCB,
   ]),
];
// Overwrites the fourth argument register before it could be saved.
const CLOBBER_ARG3: [Op; 3] = [
   Arm(&[0x5280_0023]),
   Pe(&[0x41, 0xB9, 0x01, 0x00, 0x00, 0x00]),
   Elf(&[0xB9, 0x01, 0x00, 0x00, 0x00]),
];
// Leaves early when the last call answered nothing.
const BRANCH: [Op; 2] = [Arm(&[0x3400_0040]), X64(&[0x84, 0xC0, 0x74, 0x01, 0x90])];

/// What each system's search takes for the guard. `reads_global` are the calls
/// of what belongs to the whole program, in every function that joins.
fn found(guard: &[Op], reads_global: &[Op]) -> Vec<Option<&'static str>> {
   let global = [&[Call("answer")], &BRANCH[..], &[Call("answer"), Pad(0x30)]].concat();
   let joins = |first: &[Op]| [&[Pad(8)], first, reads_global, &[Pad(0x140)]].concat();
   let program = vec![
      ("answer", vec![Pad(16)]),
      ("global", global),
      ("guard", guard.to_vec()),
      ("join 1", joins(&[Call("guard")])),
      ("join 2", joins(&[Call("guard")])),
      ("join 3", joins(&[])),
      ("join 4", joins(&[])),
   ];
   found_in(&program)
}

/// The same for a whole program, whose functions that join are called so.
fn found_in(program: &Prog) -> Vec<Option<&'static str>> {
   let found_on = |target| {
      let at = with_image(target, program, |_| ()).1;
      let (rva, at) = with_image(target, program, |img| {
         let joining = program.iter().filter(|(name, _)| name.starts_with("join"));
         let functions = joining.map(|(name, _)| {
            let function = img.find_function(at.at(name).unwrap()).unwrap();
            (function.start, function.end)
         });
         let rva = locate_voice_join_guard(img, &functions.collect::<BTreeSet<_>>());
         rva.map(|rva| img.base_va + rva)
      });
      let names = program.iter().map(|&(name, _)| name);
      names
         .into_iter()
         .find(|name| rva.is_some() && at.at(name) == rva)
   };
   targets().into_iter().map(found_on).collect()
}

fn all(found: &[Option<&str>], name: Option<&str>) -> bool {
   !found.is_empty() && found.iter().all(|&found| found == name)
}

/// Asks once and leaves early, then calls `more` times.
fn asks(more: usize) -> Vec<Op> {
   [
      &SAVE_FOUR_ARGS[..],
      &[Call("answer")],
      &BRANCH[..],
      &vec![Call("answer"); more],
      &[Pad(0x20)],
   ]
   .concat()
}

#[test]
fn the_guard_is_found_with_the_calls_it_got_later() {
   let answers = |count: usize| vec![Call("answer"); count];
   let before = [
      SAVE_FOUR_ARGS.to_vec(),
      answers(1),
      BRANCH.to_vec(),
      answers(1),
      vec![Pad(0x40)],
   ]
   .concat();
   let before = found(&before, &[]);
   assert!(all(&before, Some("guard")), "{before:?}");
   let since_102043 = [
      SAVE_FOUR_ARGS.to_vec(),
      vec![Call("global"), Call("answer")],
      BRANCH.to_vec(),
      vec![Call("global")],
      answers(3),
      vec![Pad(0x20)],
   ];
   let since_102043 = found(&since_102043.concat(), &[Call("global")]);
   assert!(all(&since_102043, Some("guard")), "{since_102043:?}");
}

#[test]
fn what_only_looks_like_the_guard_is_not_taken() {
   assert!(all(&found(&asks(7), &[Call("global")]), Some("guard")));
   let never_leaves = [SAVE_FOUR_ARGS.to_vec(), vec![
      Call("answer"),
      Call("answer"),
      Pad(0x40),
   ]]
   .concat();
   let clobbered = [CLOBBER_ARG3.to_vec(), asks(1)].concat();
   for (what, other) in [
      ("calls too much", asks(8)),
      ("leaves never", never_leaves),
      ("clobbers an argument before saving it", clobbered),
   ] {
      let found = found(&other, &[Call("global")]);
      assert!(all(&found, None), "{what}: {found:?}");
   }
   let join = vec![Pad(8), Call("guard"), Pad(0x140)];
   let found = found_in(&vec![
      ("answer", vec![Pad(16)]),
      ("guard", asks(1)),
      ("join", join),
   ]);
   assert!(all(&found, None), "one place that calls it: {found:?}");
}

/// Up to `2.0.101081` a function of two instructions stands in between.
#[test]
fn the_guard_is_found_behind_a_jump() {
   let to = |name| {
      vec![
         Arm(&[0x5280_0022]),
         X64(&[0x41, 0xB8, 1, 0, 0, 0]),
         Jump(name),
      ]
   };
   let found = found_in(&vec![
      ("answer", vec![Pad(16)]),
      ("other", vec![Call("answer"), Call("answer"), Pad(0x40)]),
      ("guard", asks(1)),
      ("to other", to("other")),
      ("to guard", to("guard")),
      ("join", vec![
         Pad(8),
         Call("to other"),
         Call("to guard"),
         Pad(0x140),
      ]),
   ]);
   assert!(all(&found, Some("guard")), "{found:?}");

   // Two distinct tail-jump targets are ambiguous and must fail closed.
   let two_thunks = found_in(&vec![
      ("answer", vec![Pad(16)]),
      ("guard", asks(1)),
      ("other_guard", asks(2)),
      ("to guard", to("guard")),
      ("to other", to("other_guard")),
      ("join 1", vec![Pad(8), Call("to guard"), Pad(0x140)]),
      ("join 2", vec![Pad(8), Call("to other"), Pad(0x140)]),
   ]);
   assert!(all(&two_thunks, None), "two tail thunks: {two_thunks:?}");

   // A single stray tail-jump thunk must not override direct callers.
   let direct_wins = found_in(&vec![
      ("answer", vec![Pad(16)]),
      ("guard", asks(1)),
      ("stray", asks(2)),
      ("to stray", to("stray")),
      ("join 1", vec![Pad(8), Call("guard"), Pad(0x140)]),
      ("join 2", vec![Pad(8), Call("guard"), Pad(0x140)]),
      ("join 3", vec![Pad(8), Call("to stray"), Pad(0x140)]),
   ]);
   assert!(
      all(&direct_wins, Some("guard")),
      "stray thunk: {direct_wins:?}"
   );
}

#[test]
fn the_guard_accepts_spills_early_branches_movzx_stp_and_outlined_stubs() {
   let tail = [vec![Call("answer")], BRANCH.to_vec(), vec![
      Call("answer"),
      Pad(0x20),
   ]]
   .concat();

   // 1. Fourth argument spilled directly to the stack instead of a register.
   let stack_spill = [
      vec![
         // mov x22, x0; mov x21, x1; mov w20, w2; str x3, [sp, #0x10]
         Arm(&[0xAA00_03F6, 0xAA01_03F5, 0x2A02_03F4, 0xF900_0BE3]),
         // mov r14, rcx; mov rdi, rdx; mov ebx, r8d; mov [rbp-0x18], r9
         Pe(&[
            0x49, 0x89, 0xCE, 0x48, 0x89, 0xD7, 0x44, 0x89, 0xC3, 0x4C, 0x89, 0x4D, 0xE8,
         ]),
         // mov r15, rdi; mov r14, rsi; mov ebx, edx; mov [rbp-0x18], rcx
         Elf(&[
            0x49, 0x89, 0xFF, 0x49, 0x89, 0xF6, 0x89, 0xD3, 0x48, 0x89, 0x4D, 0xE8,
         ]),
      ],
      tail.clone(),
   ]
   .concat();
   assert!(
      all(&found(&stack_spill, &[Call("global")]), Some("guard")),
      "stack spill"
   );

   // 2. Early conditional branch before saving remaining arguments.
   let early_branch = [
      vec![
         Arm(&[0xAA00_03F6, 0xAA01_03F5]),
         Pe(&[0x49, 0x89, 0xCE, 0x48, 0x89, 0xD7]),
         Elf(&[0x49, 0x89, 0xFF, 0x49, 0x89, 0xF6]),
      ],
      BRANCH.to_vec(),
      vec![
         // stp x2, x3, [sp, #0x10] (covers rt2 = x3 as well)
         Arm(&[0xA901_0FE2]),
         // movzx ebx, r8b; mov rsi, r9
         Pe(&[0x41, 0x0F, 0xB6, 0xD8, 0x4C, 0x89, 0xCE]),
         // movzx r13d, dl; mov rbx, rcx
         Elf(&[0x44, 0x0F, 0xB6, 0xEA, 0x48, 0x89, 0xCB]),
      ],
      tail.clone(),
   ]
   .concat();
   assert!(
      all(&found(&early_branch, &[Call("global")]), Some("guard")),
      "early branch + movzx + stp rt2"
   );

   // 3. ARM64 outlined leaf prologue stub saving all four arguments.
   let outlined_prog = vec![
      ("answer", vec![Pad(16)]),
      ("outlined_save", vec![
         Arm(&[0xAA00_03F6, 0xAA01_03F5, 0xA901_0FE2]),
         Pe(&[
            0x49, 0x89, 0xCE, 0x48, 0x89, 0xD7, 0x44, 0x89, 0xC3, 0x4C, 0x89, 0xCE,
         ]),
         Elf(&[
            0x49, 0x89, 0xFF, 0x49, 0x89, 0xF6, 0x89, 0xD5, 0x48, 0x89, 0xCB,
         ]),
      ]),
      (
         "guard",
         [
            vec![
               // On ARM64 save via outlined leaf stub; on x64 save directly.
               Arm(&[]),
               Pe(&[
                  0x49, 0x89, 0xCE, 0x48, 0x89, 0xD7, 0x44, 0x89, 0xC3, 0x4C, 0x89, 0xCE,
               ]),
               Elf(&[
                  0x49, 0x89, 0xFF, 0x49, 0x89, 0xF6, 0x89, 0xD5, 0x48, 0x89, 0xCB,
               ]),
               Call("outlined_save"),
            ],
            BRANCH.to_vec(),
            vec![Call("answer"), Pad(0x20)],
         ]
         .concat(),
      ),
      ("join 1", vec![Pad(8), Call("guard"), Pad(0x140)]),
      ("join 2", vec![Pad(8), Call("guard"), Pad(0x140)]),
   ];
   assert!(
      all(&found_in(&outlined_prog), Some("guard")),
      "outlined stub"
   );

   // 4. Indirect branch before saving arg3 must still be rejected.
   let indirect_before_save = [
      vec![
         // mov x22, x0; mov x21, x1; mov w20, w2; blr x16; mov x19, x3
         Arm(&[
            0xAA00_03F6,
            0xAA01_03F5,
            0x2A02_03F4,
            0xD63F_0200,
            0xAA03_03F3,
         ]),
         // mov r14, rcx; mov rdi, rdx; mov ebx, r8d; call rax; mov rsi, r9
         Pe(&[
            0x49, 0x89, 0xCE, 0x48, 0x89, 0xD7, 0x44, 0x89, 0xC3, 0xFF, 0xD0, 0x4C, 0x89, 0xCE,
         ]),
         // mov r15, rdi; mov r14, rsi; mov ebp, edx; call rax; mov rbx, rcx
         Elf(&[
            0x49, 0x89, 0xFF, 0x49, 0x89, 0xF6, 0x89, 0xD5, 0xFF, 0xD0, 0x48, 0x89, 0xCB,
         ]),
      ],
      tail.clone(),
   ]
   .concat();
   assert!(
      all(&found(&indirect_before_save, &[Call("global")]), None),
      "indirect branch before save"
   );

   // 5. ARM64 pre-indexed load updating `x3` before `mov x19, x3` clobbers
   //    `x3`.
   let preidx_clobber = [
      vec![
         // ldr x9, [x3, #8]!; mov x22, x0; mov x21, x1; mov w20, w2; mov x19,
         // x3
         Arm(&[
            0xF840_8C69,
            0xAA00_03F6,
            0xAA01_03F5,
            0x2A02_03F4,
            0xAA03_03F3,
         ]),
         // x64: clobber arg3 via `inc r9` / `inc ecx` (`StepOp::Other`)
         Pe(&[
            0x49, 0xFF, 0xC1, 0x49, 0x89, 0xCE, 0x48, 0x89, 0xD7, 0x44, 0x89, 0xC3, 0x4C, 0x89,
            0xCE,
         ]),
         Elf(&[
            0xFF, 0xC1, 0x49, 0x89, 0xFF, 0x49, 0x89, 0xF6, 0x89, 0xD5, 0x48, 0x89, 0xCB,
         ]),
      ],
      tail,
   ]
   .concat();
   assert!(
      all(&found(&preidx_clobber, &[Call("global")]), None),
      "preidx / other clobber before save"
   );
}
