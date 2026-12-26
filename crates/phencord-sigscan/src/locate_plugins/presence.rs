//! Locators for Discord's presence loop (`ops/presence.rs`): the idle detection
//! task, the user activity report that spawns it, and the presence publisher.
//!
//! A spawn site references the future's vtable (`{drop, size, align, poll}`),
//! so `poll` is read from `vtable + 0x18`. Following these edges between
//! functions of one source file needs no line number, size or address. Every
//! result must be the only candidate, otherwise it stays `None`.

use std::collections::BTreeSet;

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
      BinaryFormat,
      BinaryImage,
   },
};

const FUTURE_POLL_SLOT: u64 = 0x18;
/// Bounds of a plausible idle threshold: whole seconds between one minute and
/// one day.
const MIN_IDLE_MS: u64 = 60_000;
const MAX_IDLE_MS: u64 = 86_400_000;

/// Discord's presence loop. Powers `CustomIdle` and the forced presence publish
/// of the activity filters.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PresenceLoopSigs {
   /// Idle detection task `Future::poll(state, cx) -> Poll<()>`. Its state
   /// holds the idle threshold in milliseconds, which the task reads again on
   /// every round.
   pub idle_task_poll_rva:   Option<u64>,
   /// Stock idle threshold (ms) that a new idle task gets.
   pub idle_threshold_ms:    Option<u64>,
   /// Byte offset of the threshold in that state: `0` up to `2.0.101991`,
   /// `0x20` on `2.0.102043`.
   pub idle_threshold_off:   usize,
   /// User activity report `note_activity(sret, client: &Arc<Client>) -> sret`,
   /// called for every signed-in account at most once per second while the user
   /// gives input.
   pub note_activity_rva:    Option<u64>,
   /// Presence publisher `publish(out, client: &Arc<Client>, force: bool, flag:
   /// bool)`.
   pub presence_publish_rva: Option<u64>,
}

/// `presence_funcs` are the functions with a `Location` in `ops/presence.rs`,
/// `select_funcs` those that reference the panic text of `tokio::select!` (the
/// idle task is the only one in both sets).
pub(super) fn locate_presence_loop(
   img: &BinaryImage<'_>,
   presence_funcs: &BTreeSet<(u64, u64)>,
   select_funcs: &BTreeSet<(u64, u64)>,
) -> PresenceLoopSigs {
   let decoded: Vec<((u64, u64), Vec<Step>)> = presence_funcs
      .iter()
      .map(|&(start, end)| ((start, end), func_decode::decode_func(img, start, end)))
      .collect();
   let is_presence_fn = |va: u64| presence_funcs.iter().any(|&(start, _)| start == va);

   // (spawning function, poll function of the spawned future, future byte size)
   let mut spawns: BTreeSet<((u64, u64), u64, Option<u64>)> = BTreeSet::new();
   for (func, steps) in &decoded {
      for step in steps {
         let StepOp::Addr { target, .. } = step.op else {
            continue;
         };
         let poll = target
            .checked_add(FUTURE_POLL_SLOT)
            .filter(|slot| slot.is_multiple_of(8))
            .and_then(|slot| img.read_ptr(slot));
         if let Some(poll) = poll.filter(|&va| va != func.0 && is_presence_fn(va)) {
            let fut_size = target.checked_add(8).and_then(|slot| img.read_u64(slot));
            spawns.insert((*func, poll, fut_size));
         }
      }
   }

   let idle_poll = only(
      spawns
         .iter()
         .map(|&(_, poll, _)| poll)
         .filter(|poll| select_funcs.iter().any(|(start, _)| start == poll)),
   );
   let idle_spawner = idle_poll.and_then(|idle| {
      only(
         spawns
            .iter()
            .filter(|&&(_, poll, _)| poll == idle)
            .map(|&(func, ..)| func),
      )
   });
   let idle_fut_size = idle_poll.and_then(|idle| {
      only(
         spawns
            .iter()
            .filter(|&&(_, poll, _)| poll == idle)
            .filter_map(|&(_, _, sz)| sz),
      )
   });
   // The publisher spawns a task that publishes later, and that task calls the
   // publisher again.
   let publisher = only(
      spawns
         .iter()
         .filter(|&&((start, _), poll, _)| {
            Some(poll) != idle_poll
               && decoded.iter().any(|((s, _), steps)| {
                  *s == poll
                     && steps
                        .iter()
                        .any(|st| matches!(st.op, StepOp::Call { target } if target == start))
               })
         })
         .map(|&(func, ..)| func),
   );

   let steps_of = |func: (u64, u64)| {
      decoded
         .iter()
         .find(|(f, _)| *f == func)
         .map(|(_, steps)| steps.as_slice())
         .unwrap_or_default()
   };
   let threshold_callers = |spawner: (u64, u64)| {
      decoded.iter().filter(move |(_, steps)| {
         steps
            .iter()
            .any(|st| matches!(st.op, StepOp::Call { target } if target == spawner.0))
      })
   };
   let has_threshold_caller = |spawner: (u64, u64)| {
      threshold_callers(spawner)
         .any(|(func, steps)| !idle_threshold_constants(img, *func, steps).is_empty())
   };
   let rva = |func: (u64, u64)| img.va_to_rva(func.0);
   // On x86-64 `sret_reg == arg0_reg`, so a 3-arg `spawn(client, threshold,
   // flag)` can satisfy `keeps_sret_and_client` if it saves `arg0` and `arg1`
   // in registers. Callers passing the threshold distinguish it from legacy
   // `note_activity(sret, client)`.
   let note_activity = idle_spawner
      .filter(|&func| !has_threshold_caller(func) && keeps_sret_and_client(img, steps_of(func)));
   let threshold = match note_activity {
      Some(func) => {
         only(idle_threshold_constants(img, func, steps_of(func)).into_iter()).map(|ms| (ms, 0))
      },
      // `spawn(client, threshold, flag)` since `2.0.102043`: its callers know
      // the number, it knows the place.
      None => {
         idle_spawner.and_then(|spawner| {
            let ms = only(
               threshold_callers(spawner)
                  .flat_map(|(func, steps)| idle_threshold_constants(img, *func, steps)),
            )?;
            let fut_size = idle_fut_size.and_then(|sz| i64::try_from(sz).ok())?;
            Some((
               ms,
               second_arg_offset_in_state(img, steps_of(spawner), fut_size)?,
            ))
         })
      },
   };
   PresenceLoopSigs {
      idle_task_poll_rva:   idle_poll.map(|va| img.va_to_rva(va)),
      idle_threshold_ms:    threshold.map(|(ms, _)| ms),
      idle_threshold_off:   threshold.map_or(0, |(_, off)| off),
      note_activity_rva:    note_activity.map(rva),
      presence_publish_rva: publisher
         .filter(|&func| keeps_publish_args(img, steps_of(func)))
         .map(rva),
   }
}

fn plausible_idle_ms(value: u64) -> bool {
   (MIN_IDLE_MS..=MAX_IDLE_MS).contains(&value) && value.is_multiple_of(1000)
}

/// Plausible idle thresholds the function writes as an immediate: `mov qword
/// [..], imm32` or `mov reg, imm` on x86-64, `movz` with an optional `movk lsl
/// #16` into the same register on arm64.
fn idle_threshold_constants(
   img: &BinaryImage<'_>,
   func: (u64, u64),
   steps: &[Step],
) -> BTreeSet<u64> {
   let mut found = BTreeSet::new();
   match img.arch {
      Arch::X64 => {
         for step in steps {
            let value = match step.op {
               StepOp::Store { imm: Some(v), .. } | StepOp::MovImm { value: v, .. } => v,
               _ => continue,
            };
            if plausible_idle_ms(value) {
               found.insert(value);
            }
         }
      },
      Arch::Arm64 => {
         let len = func.1.saturating_sub(func.0) as usize;
         let words: Vec<u32> = img
            .text
            .slice_at(func.0, len)
            .unwrap_or_default()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|w| u32::from_le_bytes(*w))
            .collect();
         for (i, &word) in words.iter().enumerate() {
            // MOVZ Wd/Xd, #imm16 (shift 0)
            if word & 0x7FE0_0000 != 0x5280_0000 {
               continue;
            }
            let rd = word & 0x1F;
            let mut value = u64::from((word >> 5) & 0xFFFF);
            // MOVK Wd/Xd, #imm16, LSL #16 into the same register within the
            // next few words.
            if let Some(&movk) = words[i + 1..]
               .iter()
               .take(4)
               .find(|&&w| w & 0x7FE0_0000 == 0x72A0_0000 && w & 0x1F == rd)
            {
               value |= u64::from((movk >> 5) & 0xFFFF) << 16;
            }
            if plausible_idle_ms(value) {
               found.insert(value);
            }
         }
      },
   }
   found
}

/// Where the second argument ends up in the task state, which the function
/// builds on its stack and copies to the heap: `[frame + a] = arg1` and
/// `memcpy(heap, frame + b, fut_size)` give `a - b`.
fn second_arg_offset_in_state(
   img: &BinaryImage<'_>,
   steps: &[Step],
   fut_size: i64,
) -> Option<usize> {
   let (arg1, arg2) = (func_decode::arg1_reg(img), func_decode::arg2_reg(img));
   let (at, frame, stored) = steps.iter().enumerate().find_map(|(idx, step)| {
      let (base, offset) = stores_reg(img, step, arg1)?;
      Some((idx, base, offset))
   })?;
   let overwritten = steps[..at].iter().any(|step| {
      matches!(step.op, StepOp::Call { .. })
         || matches!(
            step.op,
            StepOp::MovReg { rd, .. }
               | StepOp::MovImm { reg: rd, .. }
               | StepOp::Load { reg: rd, .. }
               | StepOp::Addr { reg: rd, .. }
               | StepOp::AddImm { rd, .. }
               if rd == arg1
         )
   });
   let after = &steps[at + 1..];
   let copied = after.iter().enumerate().find_map(|(idx, step)| {
      let StepOp::AddImm { rd, rn, imm } = step.op else {
         return None;
      };
      if rd != arg1 || rn != frame {
         return None;
      }
      let len = after[idx + 1..].iter().take(3).find_map(|next| {
         match next.op {
            StepOp::MovImm { reg, value } if reg == arg2 => i64::try_from(value).ok(),
            _ => None,
         }
      })?;
      let frame_shifted = after[..idx].iter().any(|mid| {
         matches!(
            mid.op,
            StepOp::AddImm { rd: r, .. } | StepOp::MovReg { rd: r, .. } if r == frame
         )
      });
      (len == fut_size && !frame_shifted).then_some(imm)
   });
   let start = copied.filter(|_| !overwritten)?;
   let offset = stored.checked_sub(start)?;
   let end = offset.checked_add(8)?;
   (offset >= 0 && end <= fut_size && offset % 8 == 0)
      .then(|| usize::try_from(offset).ok())
      .flatten()
}

/// Frame register and offset of a store of the whole `reg` to the stack. On
/// arm64 it may be the second one of a pair.
fn stores_reg(img: &BinaryImage<'_>, step: &Step, reg: u8) -> Option<(u8, i64)> {
   let StepOp::Store {
      reg: stored,
      base,
      offset,
      size: 8,
      ..
   } = step.op
   else {
      return None;
   };
   if !func_decode::is_stack_reg(img.arch, base) {
      return None;
   }
   if stored == Some(reg) {
      return Some((base, offset));
   }
   let word = match img.arch {
      Arch::Arm64 => u32::from_le_bytes(img.read_va(step.va, 4)?.try_into().ok()?),
      Arch::X64 => return None,
   };
   let is_pair = word & 0xFFC0_0000 == 0xA900_0000 && (word >> 10) & 0x1F == u32::from(reg);
   is_pair.then_some((base, offset + 8))
}

fn only<T: PartialEq>(mut items: impl Iterator<Item = T>) -> Option<T> {
   let first = items.next()?;
   items.all(|item| item == first).then_some(first)
}

/// Steps before the first call or branch, where the arguments still sit in
/// their registers.
fn prologue(steps: &[Step]) -> &[Step] {
   let end = steps
      .iter()
      .position(|s| {
         matches!(
            s.op,
            StepOp::Call { .. } | StepOp::CondBranch { .. } | StepOp::Jump { .. } | StepOp::Ret
         )
      })
      .unwrap_or(steps.len());
   &steps[..end]
}

fn saves(steps: &[Step], reg: u8) -> bool {
   steps
      .iter()
      .any(|s| matches!(s.op, StepOp::MovReg { rm, rd } if rm == reg && rd != reg))
}

fn stores_byte(steps: &[Step], reg: u8) -> bool {
   steps
      .iter()
      .any(|s| matches!(s.op, StepOp::Store { reg: Some(r), size: 1, .. } if r == reg))
}

/// `note_activity(sret, client)`: both must be saved, on arm64 the result
/// pointer arrives in `x8`.
fn keeps_sret_and_client(img: &BinaryImage<'_>, steps: &[Step]) -> bool {
   let client = match img.arch {
      Arch::Arm64 => func_decode::arg0_reg(img),
      Arch::X64 => func_decode::arg1_reg(img),
   };
   let head = prologue(steps);
   saves(head, func_decode::sret_reg(img)) && saves(head, client)
}

/// `publish(out, client, force, flag)`: on every target `out` is an ordinary
/// first argument.
fn keeps_publish_args(img: &BinaryImage<'_>, steps: &[Step]) -> bool {
   let (force, flag) = match (img.arch, img.format) {
      (Arch::Arm64, _) => (2, 3),
      (Arch::X64, BinaryFormat::Pe) => (8, 9),
      (Arch::X64, _) => (2, 1),
   };
   let head = prologue(steps);
   saves(head, func_decode::arg0_reg(img))
      && saves(head, func_decode::arg1_reg(img))
      && stores_byte(head, force)
      && stores_byte(head, flag)
}

#[derive(Default)]
struct AbiRegState {
   x1_read:    bool,
   x1_written: bool,
   x8_read:    bool,
   x8_written: bool,
}

impl AbiRegState {
   fn note_read(&mut self, reg: u8) {
      if reg == 1 && !self.x1_written {
         self.x1_read = true;
      } else if reg == 8 && !self.x8_written {
         self.x8_read = true;
      }
   }

   fn note_write(&mut self, reg: u8) {
      if reg == 1 {
         self.x1_written = true;
      } else if reg == 8 {
         self.x8_written = true;
      }
   }
}

/// Returns `true` when the first 16 ARM64 instructions of `[start, end)` read
/// incoming `x1` (second argument, e.g. `serializer`) before overwriting it
/// and never read incoming `x8` (indirect `sret` pointer) before overwriting
/// it, distinguishing `Serialize::serialize(&self, serializer)` from `sret`
/// `to_value(sret, &self)`.
pub(super) fn arm64_reads_x1_before_x8(img: &BinaryImage<'_>, start: u64, end: u64) -> bool {
   let len = end.saturating_sub(start).min(16 * 4) as usize;
   let Some(bytes) = img.read_va(start, len) else {
      return false;
   };
   let mut st = AbiRegState::default();
   for chunk in bytes.as_chunks::<4>().0 {
      let word = u32::from_le_bytes(*chunk);
      let rd = (word & 0x1F) as u8;
      let rn = ((word >> 5) & 0x1F) as u8;
      let rm = ((word >> 16) & 0x1F) as u8;

      if (word & 0xFC00_0000) == 0x9400_0000
         || (word & 0xFC00_0000) == 0x1400_0000
         || (word & 0xFFFF_FC1F) == 0xD65F_0000
      {
         break;
      }
      if (word & 0xFFFF_FC1F) == 0xD63F_0000 || (word & 0xFFFF_FC1F) == 0xD61F_0000 {
         st.note_read(rn);
         break;
      }
      if (word & 0xFFFF_F01F) == 0xD503_201F {
         continue;
      }

      if (word & 0x1F00_0000) == 0x1000_0000 {
         st.note_write(rd);
      } else if (word & 0x1F00_0000) == 0x0A00_0000
         || (word & 0x1F00_0000) == 0x0B00_0000
         || (word & 0x1FE0_0000) == 0x1A80_0000
      {
         st.note_read(rn);
         st.note_read(rm);
         st.note_write(rd);
      } else if (word & 0x1F00_0000) == 0x1100_0000 || (word & 0x1F80_0000) == 0x1200_0000 {
         st.note_read(rn);
         st.note_write(rd);
      } else if (word & 0x1F80_0000) == 0x1280_0000 {
         if ((word >> 29) & 3) == 3 {
            st.note_read(rd);
         }
         st.note_write(rd);
      } else if (word & 0x1F80_0000) == 0x1300_0000 {
         st.note_read(rn);
         if ((word >> 29) & 3) == 1 {
            st.note_read(rd);
         }
         st.note_write(rd);
      } else if (word & 0x3F00_0000) == 0x3900_0000 {
         let size = (word >> 30) & 3;
         let opc = (word >> 22) & 3;
         st.note_read(rn);
         if opc == 0 {
            st.note_read(rd);
         } else if !(size == 3 && opc == 2) {
            st.note_write(rd);
         }
      } else if (word & 0x3F00_0000) == 0x3D00_0000 {
         st.note_read(rn);
      } else if (word & 0x3F20_0000) == 0x3800_0000 {
         let size = (word >> 30) & 3;
         let opc = (word >> 22) & 3;
         let wb = (word >> 10) & 3;
         st.note_read(rn);
         if opc == 0 {
            st.note_read(rd);
         } else if !(size == 3 && opc == 2) {
            st.note_write(rd);
         }
         if wb == 1 || wb == 3 {
            st.note_write(rn);
         }
      } else if (word & 0x3F20_0000) == 0x3C00_0000 {
         let wb = (word >> 10) & 3;
         st.note_read(rn);
         if wb == 1 || wb == 3 {
            st.note_write(rn);
         }
      } else if (word & 0x3E00_0000) == 0x2800_0000 {
         let rt2 = ((word >> 10) & 0x1F) as u8;
         let is_load = ((word >> 22) & 1) != 0;
         let wb = (word >> 23) & 3;
         st.note_read(rn);
         if is_load {
            st.note_write(rd);
            st.note_write(rt2);
         } else {
            st.note_read(rd);
            st.note_read(rt2);
         }
         if wb == 1 || wb == 3 {
            st.note_write(rn);
         }
      } else if (word & 0x3E00_0000) == 0x2C00_0000 {
         let wb = (word >> 23) & 3;
         st.note_read(rn);
         if wb == 1 || wb == 3 {
            st.note_write(rn);
         }
      } else if (word & 0x7E00_0000) == 0x3400_0000 || (word & 0x7E00_0000) == 0x3600_0000 {
         st.note_read(rd);
      }

      if st.x8_read {
         return false;
      }
   }
   st.x1_read && !st.x8_read
}
