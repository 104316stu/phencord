//! Single-pass `img.data` + `img.relocs` indexer for aligned 8-byte pointers
//! and `core::panic::Location` slots, plus direct fallback scans.

use std::{
   collections::{
      HashMap,
      HashSet,
   },
   ops::Range,
};

use super::TargetTable;
use crate::image::{
   BinaryImage,
   RelativeReloc,
   Section,
};

const MAX_SOURCE_PATH_LEN: u64 = 512;

/// An aligned 8-byte pointer slot inside `img.data[sec_idx]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PtrSlot {
   pub(crate) sec_idx:   usize,
   pub(crate) va:        u64,
   pub(crate) target_va: u64,
}

struct LocationGroup {
   ro_idx:   usize,
   end_off:  usize,
   path_len: u16,
   slots:    Vec<u64>,
}

/// Valid `core::panic::Location` slots whose path ends inside an `img.rodata`
/// section, grouped by `(ro_idx, end_off, path_len)`.
pub(crate) struct LocationIndex {
   groups: Vec<LocationGroup>,
}

impl LocationIndex {
   pub(crate) fn find_by_suffix(&self, img: &BinaryImage<'_>, suffix: &[u8]) -> HashSet<u64> {
      let slen = suffix.len();
      if slen == 0 || slen > MAX_SOURCE_PATH_LEN as usize {
         return HashSet::new();
      }
      let mut out = HashSet::new();
      for g in &self.groups {
         if slen <= g.path_len as usize && slen <= g.end_off {
            let bytes = img.rodata[g.ro_idx].bytes;
            if &bytes[g.end_off - slen..g.end_off] == suffix {
               out.extend(&g.slots);
            }
         }
      }
      out
   }
}

fn has_overlapping_sections(secs: &[Section<'_>]) -> bool {
   if secs.len() <= 1 {
      return false;
   }
   let mut spans: Vec<(u64, u64)> = secs
      .iter()
      .filter(|s| !s.bytes.is_empty())
      .map(|s| (s.va, s.end_va()))
      .collect();
   spans.sort_unstable_by_key(|&(va, _)| va);
   spans.windows(2).any(|w| w[0].1 > w[1].0)
}

/// Builds `(data_ptrs, reloc_ptrs, locations)` in one parallel pass.
pub(crate) fn build_data_indexes(
   img: &BinaryImage<'_>,
   va_range: Option<(u64, u64)>,
) -> (Option<TargetTable>, Option<TargetTable>, LocationIndex) {
   let index_ptrs = va_range.is_some() && !has_overlapping_sections(&img.data);
   let (va_base, va_span) = match va_range {
      Some((lo, hi)) => (lo, hi - lo),
      None => (0, 0),
   };
   let rodata_ranges: Vec<(u64, u64)> = img
      .rodata
      .iter()
      .filter(|s| !s.bytes.is_empty())
      .map(|s| (s.va, s.end_va()))
      .collect();
   let ro_bounds: Option<(u64, u64)> = rodata_ranges.iter().fold(None, |acc, &(lo, hi)| {
      let lo_guard = lo.saturating_sub(MAX_SOURCE_PATH_LEN);
      Some(match acc {
         None => (lo_guard, hi),
         Some((a_lo, a_hi)) => (a_lo.min(lo_guard), a_hi.max(hi)),
      })
   });

   let mut data_chunks: Vec<Vec<(u32, u32)>> = Vec::new();
   let mut raw_locs: Vec<(u64, u16, u64)> = Vec::new();

   for sec in &img.data {
      let align_pad = ((8 - (sec.va % 8)) % 8) as usize;
      if sec.bytes.len() < align_pad + 8 {
         continue;
      }
      let word_count = (sec.bytes.len() - align_pad) / 8;
      let parts = super::split_work(word_count, sec.bytes.len(), |range: Range<usize>| {
         let mut ptrs = Vec::new();
         let mut locs = Vec::new();
         let bytes = sec.bytes;
         let len = bytes.len();
         for w_idx in range {
            let off = align_pad + w_idx * 8;
            let raw = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
            let Some(decoded) = img.decode_pointer(raw) else {
               continue;
            };
            let slot_va = sec.va + off as u64;
            if index_ptrs {
               let t_off = decoded.wrapping_sub(va_base);
               if t_off < va_span {
                  ptrs.push((t_off as u32, (slot_va - va_base) as u32));
               }
            }
            if let Some((ro_lo, ro_hi)) = ro_bounds {
               if decoded >= ro_lo && decoded < ro_hi && off + 16 <= len {
                  let len_val = u64::from_le_bytes(bytes[off + 8..off + 16].try_into().unwrap());
                  if (4..=MAX_SOURCE_PATH_LEN).contains(&len_val) {
                     if let Some(end_va) = decoded.checked_add(len_val) {
                        if rodata_ranges
                           .iter()
                           .any(|&(lo, hi)| end_va > lo && end_va <= hi)
                           && img.is_location_at(slot_va)
                        {
                           locs.push((slot_va, len_val as u16, end_va));
                        }
                     }
                  }
               }
            }
         }
         if index_ptrs {
            ptrs.sort_unstable();
            ptrs.shrink_to_fit();
         }
         (ptrs, locs)
      });
      for (ptrs, locs) in parts {
         if index_ptrs && !ptrs.is_empty() {
            data_chunks.push(ptrs);
         }
         raw_locs.extend(locs);
      }
   }

   let mut reloc_chunks: Vec<Vec<(u32, u32)>> = Vec::new();
   if !img.relocs.is_empty() {
      let work_bytes = img.relocs.len() * std::mem::size_of::<RelativeReloc>();
      let parts = super::split_work(img.relocs.len(), work_bytes, |range: Range<usize>| {
         let mut ptrs = Vec::new();
         let mut locs = Vec::new();
         for rel in &img.relocs[range] {
            if index_ptrs {
               let t_off = rel.target_va.wrapping_sub(va_base);
               let v_off = rel.va.wrapping_sub(va_base);
               if t_off < va_span && v_off < va_span {
                  ptrs.push((t_off as u32, v_off as u32));
               }
            }
            if !rodata_ranges.is_empty() && rel.va.is_multiple_of(8) {
               if let Some(len_va) = rel.va.checked_add(8) {
                  if let Some(len_bytes) = img.read_va(len_va, 8) {
                     let len_val = u64::from_le_bytes(len_bytes.try_into().unwrap());
                     if (4..=MAX_SOURCE_PATH_LEN).contains(&len_val) {
                        if let Some(end_va) = rel.target_va.checked_add(len_val) {
                           if rodata_ranges
                              .iter()
                              .any(|&(lo, hi)| end_va > lo && end_va <= hi)
                              && img.is_location_at(rel.va)
                           {
                              locs.push((rel.va, len_val as u16, end_va));
                           }
                        }
                     }
                  }
               }
            }
         }
         if index_ptrs {
            ptrs.sort_unstable();
            ptrs.shrink_to_fit();
         }
         (ptrs, locs)
      });
      for (ptrs, locs) in parts {
         if index_ptrs && !ptrs.is_empty() {
            reloc_chunks.push(ptrs);
         }
         raw_locs.extend(locs);
      }
   }

   let data_ptrs = va_range
      .filter(|_| index_ptrs)
      .map(|(lo, hi)| TargetTable::new(lo, hi, lo, data_chunks));
   let reloc_ptrs = va_range
      .filter(|_| index_ptrs)
      .map(|(lo, hi)| TargetTable::new(lo, hi, lo, reloc_chunks));
   (data_ptrs, reloc_ptrs, build_location_groups(img, raw_locs))
}

fn build_location_groups(img: &BinaryImage<'_>, raw_locs: Vec<(u64, u16, u64)>) -> LocationIndex {
   let mut map: HashMap<(usize, usize, u16), Vec<u64>> = HashMap::new();
   for (slot_va, path_len, end_va) in raw_locs {
      for (ro_idx, ro) in img.rodata.iter().enumerate() {
         if end_va > ro.va && end_va <= ro.end_va() {
            let end_off = (end_va - ro.va) as usize;
            map.entry((ro_idx, end_off, path_len))
               .or_default()
               .push(slot_va);
         }
      }
   }
   let groups = map
      .into_iter()
      .map(|((ro_idx, end_off, path_len), mut slots)| {
         slots.sort_unstable();
         slots.dedup();
         LocationGroup {
            ro_idx,
            end_off,
            path_len,
            slots,
         }
      })
      .collect();
   LocationIndex { groups }
}

pub(crate) fn scan_data_pointers(img: &BinaryImage<'_>, targets: &HashSet<u64>) -> Vec<PtrSlot> {
   let (Some(&min_t), Some(&max_t)) = (targets.iter().min(), targets.iter().max()) else {
      return Vec::new();
   };
   let mut out = Vec::new();
   for (sec_idx, sec) in img.data.iter().enumerate() {
      let align_pad = ((8 - (sec.va % 8)) % 8) as usize;
      let bytes = sec.bytes;
      let mut off = align_pad;
      while off + 8 <= bytes.len() {
         let raw = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
         if let Some(decoded) = img.decode_pointer(raw) {
            if decoded >= min_t && decoded <= max_t && targets.contains(&decoded) {
               out.push(PtrSlot {
                  sec_idx,
                  va: sec.va + off as u64,
                  target_va: decoded,
               });
            }
         }
         off += 8;
      }
   }
   out
}

pub(crate) fn scan_relocated_pointers(img: &BinaryImage<'_>, targets: &HashSet<u64>) -> Vec<u64> {
   if targets.is_empty() {
      return Vec::new();
   }
   let mut out = Vec::new();
   for rel in &img.relocs {
      if rel.va.is_multiple_of(8) && targets.contains(&rel.target_va) {
         out.push(rel.va);
      }
   }
   out
}

pub(crate) fn scan_location_slots_by_suffix(img: &BinaryImage<'_>, suffix: &[u8]) -> HashSet<u64> {
   let suffix_len = suffix.len() as u64;
   if suffix_len == 0 || suffix_len > MAX_SOURCE_PATH_LEN {
      return HashSet::new();
   }
   let end_vas: HashSet<u64> = super::rodata::find_all_bytes_in_rodata(img, suffix)
      .into_iter()
      .filter_map(|hit_va| hit_va.checked_add(suffix_len))
      .collect();
   if end_vas.is_empty() {
      return HashSet::new();
   }

   let mut out = HashSet::new();
   for sec in &img.data {
      let align_pad = ((8 - (sec.va % 8)) % 8) as usize;
      let bytes = sec.bytes;
      if bytes.len() < align_pad + 16 {
         continue;
      }
      let mut off = align_pad;
      while off + 16 <= bytes.len() {
         let len_val = u64::from_le_bytes(bytes[off + 8..off + 16].try_into().unwrap());
         if (suffix_len..=MAX_SOURCE_PATH_LEN).contains(&len_val) {
            let raw_ptr = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
            if let Some(decoded) = img.decode_pointer(raw_ptr) {
               if decoded
                  .checked_add(len_val)
                  .is_some_and(|end_va| end_vas.contains(&end_va))
               {
                  let slot = sec.va + off as u64;
                  if img.is_location_at(slot) {
                     out.insert(slot);
                  }
               }
            }
         }
         off += 8;
      }
   }

   for rel in &img.relocs {
      if !rel.va.is_multiple_of(8) {
         continue;
      }
      let Some(len_va) = rel.va.checked_add(8) else {
         continue;
      };
      let Some(len_bytes) = img.read_va(len_va, 8) else {
         continue;
      };
      let len_val = u64::from_le_bytes(len_bytes.try_into().unwrap());
      if (suffix_len..=MAX_SOURCE_PATH_LEN).contains(&len_val)
         && rel
            .target_va
            .checked_add(len_val)
            .is_some_and(|end_va| end_vas.contains(&end_va))
         && img.is_location_at(rel.va)
      {
         out.insert(rel.va);
      }
   }
   out
}
