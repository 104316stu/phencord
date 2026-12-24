//! Locates what adds a document script to a web view before it is built
//! (Windows `x86_64`).
//!
//! Discord plays YouTube, Spotify and other embeds in a page of its own with
//! the provider in an iframe. Before that page loads, it adds one script of its
//! own, which reports a refused `play()`. The only function that names this
//! script passes it to
//! `with_document_script(sret, builder, text: &'static str) -> sret`, which
//! pushes the text as a borrowed `Cow<'static, str>`.

#![forbid(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashSet,
};

use crate::{
   func_decode::{
      Step,
      StepOp,
      arg0_reg,
      arg1_reg,
      arg2_reg,
      arg3_reg,
      decode_func,
   },
   image::{
      Arch,
      BinaryFormat,
      BinaryImage,
      CodeRef,
   },
};

/// How Discord's own script starts, and a text further down in it.
const SCRIPT_START: &[u8] =
   b"(function () {\n  if (!/(^|\\.)tiktok\\.com$/.test(location.hostname)";
const SCRIPT_PART: &[u8] = b"discordEmbedDiag: 'play() rejected";
const SCRIPT_END: &[u8] = b"\n})();";
const MAX_SCRIPT_LEN: usize = 0x1000;
/// Instructions from naming the script to passing it on.
const MAX_STEPS_TO_CALL: usize = 6;
const TARGET_SIZE_RANGE: std::ops::RangeInclusive<u64> = 0x40..=0x200;
/// `mov qword ptr [base+index*8], -1`, the tag of a borrowed text, without the
/// byte that names the registers.
const BORROWED_TAG: ([u8; 3], [u8; 4]) = ([0x48, 0xC7, 0x04], [0xFF; 4]);

pub(crate) struct EmbedScriptAnchors {
   script: HashSet<u64>,
}

impl EmbedScriptAnchors {
   pub(crate) fn collect(img: &BinaryImage<'_>) -> Self {
      let script = if img.arch == Arch::X64 && img.format == BinaryFormat::Pe {
         img.find_bytes_in_rodata(SCRIPT_START).into_iter().collect()
      } else {
         HashSet::new()
      };
      Self { script }
   }

   pub(crate) fn extend_targets(&self, out: &mut HashSet<u64>) {
      out.extend(&self.script);
   }
}

fn only<T: Ord>(mut set: BTreeSet<T>) -> Option<T> {
   set.pop_first().filter(|_| set.is_empty())
}

/// Length of the script at `va`, if it is the one Discord adds to the player.
fn script_len(img: &BinaryImage<'_>, va: u64) -> Option<u64> {
   let text = img
      .rodata
      .iter()
      .find(|s| s.contains_va(va))
      .and_then(|s| s.bytes.get(usize::try_from(va - s.va).ok()?..))?;
   let text = &text[..text.len().min(MAX_SCRIPT_LEN)];
   let len = memchr::memmem::find(text, SCRIPT_END)? + SCRIPT_END.len();
   memchr::memmem::find(&text[..len], SCRIPT_PART)?;
   Some(len as u64)
}

/// The function that gets the script and its length as third and fourth
/// argument.
fn receiver(img: &BinaryImage<'_>, steps: &[Step], script: u64, len: u64) -> Option<u64> {
   let (text_reg, len_reg) = (arg2_reg(img), arg3_reg(img));
   let named = |s: &Step| {
      s.op
         == StepOp::Addr {
            reg:    text_reg,
            target: script,
         }
   };
   let at = steps.iter().position(named)?;
   if steps.iter().filter(|s| named(s)).count() != 1 {
      return None;
   }
   let after = &steps[at + 1..];
   let call = after
      .iter()
      .take(MAX_STEPS_TO_CALL)
      .position(|s| matches!(s.op, StepOp::Call { .. }))?;
   let passes_len = after[..call].iter().any(|s| {
      s.op
         == StepOp::MovImm {
            reg:   len_reg,
            value: len,
         }
   });
   match after[call].op {
      StepOp::Call { target } if passes_len => Some(target),
      _ => None,
   }
}

/// Whether the function at `start` keeps the text and its length, reads the
/// builder, stores the tag of a borrowed text once and returns its first
/// argument.
fn adds_borrowed_text(img: &BinaryImage<'_>, start: u64) -> bool {
   let Some(range) = img.find_function(start).filter(|r| r.start == start) else {
      return false;
   };
   let size = range.end - range.start;
   if !TARGET_SIZE_RANGE.contains(&size) {
      return false;
   }
   let Some(code) = img.text.slice_at(start, size as usize) else {
      return false;
   };
   let (head, tail) = BORROWED_TAG;
   let tags = code
      .windows(head.len() + 1 + tail.len())
      .filter(|w| w.starts_with(&head) && w.ends_with(&tail))
      .count();

   let steps = decode_func(img, range.start, range.end);
   let kept = |arg: u8| {
      steps.iter().find_map(|s| {
         match s.op {
            StepOp::MovReg { rd, rm } if rm == arg => Some(rd),
            _ => None,
         }
      })
   };
   let reads_builder = steps
      .iter()
      .any(|s| matches!(s.op, StepOp::Load { base, size: 8, .. } if base == arg1_reg(img)));
   let returns_first = kept(arg0_reg(img)).is_some_and(|saved| {
      steps
         .iter()
         .any(|s| s.op == StepOp::MovReg { rd: 0, rm: saved })
   });
   tags == 1
      && reads_builder
      && returns_first
      && kept(arg2_reg(img)).is_some()
      && kept(arg3_reg(img)).is_some()
}

/// RVA of `with_document_script`. `None` unless there is one such script, one
/// function that names it, and what gets it has the expected shape.
pub(crate) fn locate_document_script(
   img: &BinaryImage<'_>,
   anchors: &EmbedScriptAnchors,
   all_refs: &[CodeRef],
) -> Option<u64> {
   let script = only(anchors.script.iter().copied().collect())?;
   let len = script_len(img, script)?;
   let (start, end) = only(
      all_refs
         .iter()
         .filter(|r| r.target_va == script)
         .filter_map(|r| img.find_function(r.insn_va))
         .map(|f| (f.start, f.end))
         .collect(),
   )?;
   let target = receiver(img, &decode_func(img, start, end), script, len)?;
   adds_borrowed_text(img, target).then(|| img.va_to_rva(target))
}

#[cfg(all(test, any(target_arch = "x86_64", feature = "all-targets")))]
#[path = "embed_script_tests.rs"]
mod tests;
