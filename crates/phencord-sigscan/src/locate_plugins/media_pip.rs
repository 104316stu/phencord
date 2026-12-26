//! Line-free locator of the questions Discord asks before it keeps a video in
//! its floating player (`pictureInPicture`).

#![forbid(unsafe_code)]

use std::collections::HashSet;

use super::{
   composer_decode::{
      Func,
      size,
   },
   wave3b_part2::{
      arg3_imm_before_call,
      func_calls_set,
      owner_funcs_all,
   },
};
use crate::{
   func_decode::{
      self,
      StepOp,
   },
   image::{
      BinaryImage,
      CodeRef,
   },
};

pub(super) struct MediaPipGates {
   pub(super) drawing:       u64,
   pub(super) floating:      u64,
   pub(super) settings_page: u64,
   /// The user-setting helper that both of the first two ask.
   pub(super) saved_values:  Option<u64>,
}

pub(super) fn locate_media_pip_gates(
   img: &BinaryImage<'_>,
   pip_slots: &HashSet<u64>,
   all_refs: &[CodeRef],
) -> Option<MediaPipGates> {
   let funcs: Vec<Func> = owner_funcs_all(img, all_refs, &[pip_slots])
      .into_iter()
      .filter(|f| (0x20..=0x160).contains(&size(*f)))
      .collect();
   if funcs.len() != 3 {
      return None;
   }

   let callee_sets: Vec<HashSet<u64>> = funcs.iter().map(|&f| func_calls_set(img, f)).collect();
   let g3_idxs: Vec<usize> = (0..3)
      .filter(|&i| {
         let others: Vec<usize> = (0..3).filter(|&j| j != i).collect();
         !callee_sets[i].is_empty()
            && others.iter().all(|&j| {
               callee_sets[i].is_subset(&callee_sets[j])
                  && callee_sets[i].len() < callee_sets[j].len()
            })
      })
      .collect();
   let [g3_idx] = g3_idxs[..] else {
      return None;
   };
   let g3_va = funcs[g3_idx].0;
   let pair: Vec<usize> = (0..3).filter(|&i| i != g3_idx).collect();
   let (a_idx, b_idx) = (pair[0], pair[1]);

   // Both remaining gates must share an extra user-setting helper absent from
   // the settings toggle gate.
   let extra_a: HashSet<u64> = callee_sets[a_idx]
      .difference(&callee_sets[g3_idx])
      .copied()
      .collect();
   let extra_b: HashSet<u64> = callee_sets[b_idx]
      .difference(&callee_sets[g3_idx])
      .copied()
      .collect();
   if extra_a.is_empty() || extra_a != extra_b {
      return None;
   }

   // Identify the shared evaluator call taking `track_exposure` (`arg3 = 1` vs
   // `arg3 = 0`).
   let mut gate_1 = None;
   let mut gate_2 = None;
   let mut eval_candidates: Vec<u64> = callee_sets[g3_idx].iter().copied().collect();
   eval_candidates.sort_unstable();
   for eval_va in eval_candidates {
      let arg_a = arg3_for_callee(img, funcs[a_idx], eval_va);
      let arg_b = arg3_for_callee(img, funcs[b_idx], eval_va);
      match (arg_a, arg_b) {
         (Some(1), Some(0)) => {
            gate_1 = Some(funcs[a_idx].0);
            gate_2 = Some(funcs[b_idx].0);
            break;
         },
         (Some(0), Some(1)) => {
            gate_1 = Some(funcs[b_idx].0);
            gate_2 = Some(funcs[a_idx].0);
            break;
         },
         _ => {},
      }
   }
   Some(MediaPipGates {
      drawing:       gate_1?,
      floating:      gate_2?,
      settings_page: g3_va,
      saved_values:  (extra_a.len() == 1)
         .then(|| extra_a.into_iter().next())
         .flatten(),
   })
}

fn arg3_for_callee(img: &BinaryImage<'_>, f: Func, callee_va: u64) -> Option<u64> {
   let steps = func_decode::decode_func(img, f.0, f.1);
   for (idx, step) in steps.iter().enumerate() {
      if let StepOp::Call { target } = step.op {
         if func_decode::through_outlined(img, target) == callee_va {
            return arg3_imm_before_call(img, &steps, idx);
         }
      }
   }
   None
}
