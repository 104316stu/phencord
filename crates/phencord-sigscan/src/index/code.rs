//! Single-pass `.text` indexer for calls and x86-64 RIP-relative references.

use std::{
   collections::{
      HashMap,
      HashSet,
   },
   ops::Range,
};

use super::TargetTable;
use crate::{
   arch_x64,
   func_decode::callers::{
      self,
      X64Call,
   },
   image::{
      Arch,
      BinaryImage,
      CodeRef,
   },
};

struct GotTable {
   map: HashMap<u64, u32>,
   min: u64,
   max: u64,
}

/// Builds the `.text` tables (`calls` and, on x64, `x64_refs`) in one pass.
pub(crate) fn build_code_indexes(
   img: &BinaryImage<'_>,
   va_range: Option<(u64, u64)>,
   relocs_unique_va: bool,
) -> (Option<TargetTable>, Option<TargetTable>) {
   let bytes = img.text.bytes;
   let text_va = img.text.va;
   let Ok(text_len_u32) = u32::try_from(bytes.len()) else {
      return (None, None);
   };
   let Some(text_end) = text_va.checked_add(text_len_u32 as u64) else {
      return (None, None);
   };
   let text_span = text_len_u32 as u64;

   match img.arch {
      Arch::Arm64 => {
         let words = bytes.as_chunks::<4>().0;
         let chunks = super::split_work(words.len(), bytes.len(), |range: Range<usize>| {
            let mut local = Vec::new();
            let first = range.start;
            for (i, word) in words[range].iter().enumerate() {
               let site_off = ((first + i) * 4) as u32;
               let pc = text_va + site_off as u64;
               if let Some(dst) = callers::arm64_branch_target(pc, u32::from_le_bytes(*word)) {
                  let dst_off = dst.wrapping_sub(text_va);
                  if dst_off < text_span {
                     local.push((dst_off as u32, site_off));
                  }
               }
            }
            local.sort_unstable();
            local.shrink_to_fit();
            local
         });
         (
            Some(TargetTable::new(text_va, text_end, text_va, chunks)),
            None,
         )
      },
      Arch::X64 => {
         build_x64_indexes(
            img,
            text_va,
            text_end,
            text_span,
            va_range,
            relocs_unique_va,
         )
      },
   }
}

fn build_x64_indexes(
   img: &BinaryImage<'_>,
   text_va: u64,
   text_end: u64,
   text_span: u64,
   va_range: Option<(u64, u64)>,
   relocs_unique_va: bool,
) -> (Option<TargetTable>, Option<TargetTable>) {
   let bytes = img.text.bytes;
   let index_calls = img.relocs.is_empty() || relocs_unique_va;
   let got: Option<GotTable> = if index_calls && !img.relocs.is_empty() {
      let mut map = HashMap::new();
      let mut min = u64::MAX;
      let mut max = 0u64;
      for r in &img.relocs {
         let dst_off = r.target_va.wrapping_sub(text_va);
         if dst_off < text_span {
            map.insert(r.va, dst_off as u32);
            min = min.min(r.va);
            max = max.max(r.va);
         }
      }
      (!map.is_empty()).then_some(GotTable { map, min, max })
   } else {
      None
   };

   let (ref_base, ref_span) = match va_range {
      Some((lo, hi)) => (lo, hi - lo),
      None => (0, 0),
   };
   let index_refs = va_range.is_some() && bytes.len() >= 7;
   let has_got = got.is_some();
   let scan_len = bytes.len().saturating_sub(4);

   let parts = super::split_work(scan_len, bytes.len(), |range: Range<usize>| {
      let mut calls = Vec::new();
      let mut refs = Vec::new();
      for i in range {
         if index_calls {
            if let Some(call) = callers::x64_call_at(bytes, text_va, i, has_got) {
               match call {
                  X64Call::Direct(dst) => {
                     let dst_off = dst.wrapping_sub(text_va);
                     if dst_off < text_span {
                        calls.push((dst_off as u32, i as u32));
                     }
                  },
                  X64Call::GotSlot(slot) => {
                     if let Some(got) = &got {
                        if slot >= got.min && slot <= got.max {
                           if let Some(&dst_off) = got.map.get(&slot) {
                              calls.push((dst_off, i as u32));
                           }
                        }
                     }
                  },
               }
               continue;
            }
         }
         if index_refs {
            if let Some((_, cand)) = arch_x64::reference_at(bytes, text_va, i) {
               let cand_off = cand.wrapping_sub(ref_base);
               if cand_off < ref_span {
                  refs.push((cand_off as u32, i as u32));
               }
            }
         }
      }
      if index_calls {
         calls.sort_unstable();
         calls.shrink_to_fit();
      }
      if index_refs {
         refs.sort_unstable();
         refs.shrink_to_fit();
      }
      (calls, refs)
   });

   let mut call_chunks = Vec::with_capacity(parts.len());
   let mut ref_chunks = Vec::with_capacity(parts.len());
   for (c, r) in parts {
      if index_calls {
         call_chunks.push(c);
      }
      if index_refs {
         ref_chunks.push(r);
      }
   }

   let call_table = index_calls.then(|| TargetTable::new(text_va, text_end, text_va, call_chunks));
   let refs_table =
      va_range.map(|(va_base, va_end)| TargetTable::new(va_base, va_end, text_va, ref_chunks));
   (call_table, refs_table)
}

pub(crate) fn query_calls(table: &TargetTable, targets: &HashSet<u64>) -> Vec<(u64, u64)> {
   if targets.len() == 1 {
      let target = *targets.iter().next().unwrap();
      return table.places(target).map(|site| (site, target)).collect();
   }
   let mut pairs: Vec<(u32, u64)> = Vec::new();
   for &target in targets {
      pairs.extend(table.place_offs(target).map(|site_off| (site_off, target)));
   }
   pairs.sort_unstable_by_key(|&(site_off, _)| site_off);
   let base = table.place_base();
   pairs
      .into_iter()
      .map(|(site_off, target)| (base + site_off as u64, target))
      .collect()
}

pub(crate) fn query_x64_refs(
   table: &TargetTable,
   text_bytes: &[u8],
   targets: &HashSet<u64>,
) -> Vec<CodeRef> {
   if text_bytes.len() < 7 {
      return Vec::new();
   }
   let text_va = table.place_base();
   let op_to_ref = |op_off: u32, target_va: u64| -> CodeRef {
      let i = op_off as usize;
      let insn_start = if text_bytes[i] == 0x0F {
         arch_x64::sse_insn_start(text_bytes, i, text_bytes[i + 1]).unwrap_or(i)
      } else {
         i
      };
      CodeRef {
         insn_va: text_va + insn_start as u64,
         target_va,
      }
   };
   if targets.len() == 1 {
      let target = *targets.iter().next().unwrap();
      return table
         .place_offs(target)
         .map(|op_off| op_to_ref(op_off, target))
         .collect();
   }
   // Sort by `op_off` (the `0F` byte) rather than `insn_va` so SSE prefixes
   // never alter scan order.
   let mut hits: Vec<(u32, u64)> = Vec::new();
   for &target in targets {
      hits.extend(table.place_offs(target).map(|op_off| (op_off, target)));
   }
   hits.sort_unstable_by_key(|&(op_off, _)| op_off);
   hits
      .into_iter()
      .map(|(op_off, target)| op_to_ref(op_off, target))
      .collect()
}

pub(crate) fn query_x64_xmm_rip_refs(
   table: &TargetTable,
   text_bytes: &[u8],
   targets: &HashSet<u64>,
) -> Vec<u64> {
   let limit = text_bytes.len().saturating_sub(7);
   if limit == 0 {
      return Vec::new();
   }
   let mut ops: Vec<u32> = Vec::new();
   for &target in targets {
      for op_off in table.place_offs(target) {
         let i = op_off as usize;
         if i < limit && text_bytes[i] == 0x0F && text_bytes[i + 1] == 0x10 {
            ops.push(op_off);
         }
      }
   }
   ops.sort_unstable();
   let text_va = table.place_base();
   ops.into_iter()
      .map(|op_off| text_va + op_off as u64)
      .collect()
}

pub(crate) fn scan_x64_xmm_rip_refs(img: &BinaryImage<'_>, targets: &HashSet<u64>) -> Vec<u64> {
   let bytes = img.text.bytes;
   let base = img.text.va;
   let limit = bytes.len().saturating_sub(7);
   if targets.is_empty() || limit == 0 {
      return Vec::new();
   }
   let min_t = *targets.iter().min().unwrap();
   let max_t = *targets.iter().max().unwrap();
   let parts = super::split_work(limit, bytes.len(), |range: Range<usize>| {
      let mut local = Vec::new();
      for i in range {
         if bytes[i] == 0x0F && bytes[i + 1] == 0x10 {
            if let Some((_, dst)) = arch_x64::reference_at(bytes, base, i) {
               if dst >= min_t && dst <= max_t && targets.contains(&dst) {
                  local.push(base + i as u64);
               }
            }
         }
      }
      local
   });
   parts.into_iter().flatten().collect()
}
