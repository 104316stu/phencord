//! Line-free upload-slot request builder locators (`AnonymiseFileNames`).
//!
//! Locates the primary 6-field upload-slot builder (`{ id, filename, file_size, is_clip,
//! original_content_type, title }`), its optional compact sibling (`{ id, filename, file_size }`),
//! the `PendingUpload.filename` field offset, and the 4 Discord-allocator map helpers.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::func_decode::{
    decode_func_at, find_callers, func_calls, is_stack_reg, through_outlined, Step, StepOp,
};
use crate::image::BinaryImage;

#[derive(Default)]
pub(super) struct UploadSlotResolved {
    pub(super) primary_rva: Option<u64>,
    pub(super) alt_rva: Option<u64>,
    pub(super) filename_off: Option<usize>,
    pub(super) string_from_rva: Option<u64>,
    pub(super) value_from_str_rva: Option<u64>,
    pub(super) map_insert_rva: Option<u64>,
    pub(super) drop_opt_val_rva: Option<u64>,
}

pub(super) fn locate_upload_slot_builders(
    img: &BinaryImage<'_>,
    upload_hits: &BTreeMap<u64, u8>,
) -> UploadSlotResolved {
    let mut candidates: Vec<(u64, UploadSlotResolved)> = Vec::new();
    for (&fn_va, &mask) in upload_hits {
        // Require at least `original_content_type` (1) + `is_clip` (2) + `file_size` (4).
        if (mask & 0b0111) != 0b0111 {
            continue;
        }
        let Some(fr) = img.find_function(fn_va) else {
            continue;
        };
        let sz = fr.end.saturating_sub(fr.start);
        if !(0x180..=0x1200).contains(&sz) {
            continue;
        }
        if let Some(decoded) = decode_upload_builder(img, fn_va) {
            candidates.push((fn_va, decoded));
        }
    }
    if candidates.len() != 1 {
        return UploadSlotResolved::default();
    }
    let (primary_va, mut resolved) = candidates.into_iter().next().unwrap();
    resolved.alt_rva = locate_upload_slot_alt(img, primary_va, &resolved);
    resolved
}

fn decode_upload_builder(img: &BinaryImage<'_>, fn_va: u64) -> Option<UploadSlotResolved> {
    let steps = decode_func_at(img, fn_va);
    let mut id_idx = None;
    let mut filename_idx = None;
    for (idx, s) in steps.iter().enumerate() {
        let StepOp::Addr { target, .. } = s.op else {
            continue;
        };
        let Some(bytes) = img.read_va(target, 24) else {
            continue;
        };
        if id_idx.is_none() && matches_key_at(&steps[idx..], bytes, b"id") {
            id_idx = Some(idx);
        } else if id_idx.is_some()
            && filename_idx.is_none()
            && matches_key_at(&steps[idx..], bytes, b"filename")
        {
            filename_idx = Some(idx);
            break;
        }
    }
    let (id_i, fn_i) = (id_idx?, filename_idx?);

    let id_calls: Vec<u64> = steps[id_i..fn_i]
        .iter()
        .filter_map(|s| match s.op {
            StepOp::Call { target } => Some(through_outlined(img, target)),
            _ => None,
        })
        .collect();
    if id_calls.len() < 4 {
        return None;
    }
    let (str_from, val_from_str, map_insert, drop_opt_val) =
        (id_calls[0], id_calls[1], id_calls[2], id_calls[3]);

    // Cross-check the `"filename"` insertion uses the exact same `String::from_str`, `Map::insert`,
    // and `drop_in_place::<Option<Value>>`, and decode the non-stack `filename: String` field offset.
    let mut fn_calls_after = Vec::new();
    let mut filename_off = None;
    for s in &steps[fn_i + 1..] {
        match s.op {
            StepOp::Call { target } => {
                fn_calls_after.push(through_outlined(img, target));
                if fn_calls_after.len() >= 4 {
                    break;
                }
            }
            StepOp::AddImm { rn, imm, .. }
                if fn_calls_after.len() == 1
                    && filename_off.is_none()
                    && !is_stack_reg(img.arch, rn)
                    && (0x10..=0x1000).contains(&imm) =>
            {
                filename_off = Some(imm as usize);
            }
            _ => {}
        }
    }
    if fn_calls_after.len() < 4
        || fn_calls_after[0] != str_from
        || fn_calls_after[2] != map_insert
        || fn_calls_after[3] != drop_opt_val
    {
        return None;
    }

    Some(UploadSlotResolved {
        primary_rva: Some(img.va_to_rva(fn_va)),
        alt_rva: None,
        filename_off: Some(filename_off?),
        string_from_rva: Some(img.va_to_rva(str_from)),
        value_from_str_rva: Some(img.va_to_rva(val_from_str)),
        map_insert_rva: Some(img.va_to_rva(map_insert)),
        drop_opt_val_rva: Some(img.va_to_rva(drop_opt_val)),
    })
}

/// Checks that `bytes` begins with `key` and either has a matching length immediate before the
/// following call or is standalone/merged with the adjacent upload-slot key literal.
fn matches_key_at(tail: &[Step], bytes: &[u8], key: &[u8]) -> bool {
    if !bytes.starts_with(key) {
        return false;
    }
    let want_len = key.len() as u64;
    let has_len_imm = tail
        .iter()
        .skip(1)
        .take(6)
        .take_while(|s| !matches!(s.op, StepOp::Call { .. }))
        .any(|s| matches!(s.op, StepOp::MovImm { value, .. } if value == want_len));
    if has_len_imm {
        return true;
    }
    let rest = &bytes[key.len()..];
    match key {
        b"id" => rest.is_empty() || rest[0] == 0 || rest.starts_with(b"filename"),
        b"filename" => rest.is_empty() || rest[0] == 0 || rest.starts_with(b"file_size"),
        _ => true,
    }
}

fn is_filename_key_literal(bytes: &[u8]) -> bool {
    let key = b"filename";
    if !bytes.starts_with(key) {
        return false;
    }
    let rest = &bytes[key.len()..];
    rest.is_empty() || rest[0] == 0 || rest.starts_with(b"file_size")
}

fn locate_upload_slot_alt(
    img: &BinaryImage<'_>,
    primary_va: u64,
    primary: &UploadSlotResolved,
) -> Option<u64> {
    let str_from_va = img.base_va.checked_add(primary.string_from_rva?)?;
    let map_insert_va = img.base_va.checked_add(primary.map_insert_rva?)?;
    let drop_opt_va = img.base_va.checked_add(primary.drop_opt_val_rva?)?;
    let expected_off = primary.filename_off? as i64;

    let mut caller_funcs: BTreeSet<u64> = BTreeSet::new();
    for (site_va, _) in find_callers(img, &HashSet::from([primary_va])) {
        if let Some(fr) = img.find_function(site_va) {
            caller_funcs.insert(fr.start);
        }
    }
    let mut alts: BTreeSet<u64> = BTreeSet::new();
    for caller in caller_funcs {
        let Some(fr) = img.find_function(caller) else {
            continue;
        };
        for (_, dst) in func_calls(img, fr.start, fr.end) {
            if dst == primary_va {
                continue;
            }
            let Some(dfr) = img.find_function(dst) else {
                continue;
            };
            let sz = dfr.end.saturating_sub(dfr.start);
            if !(0x100..=0x800).contains(&sz) {
                continue;
            }
            let steps = decode_func_at(img, dst);
            let mut has_str = false;
            let mut has_ins = false;
            let mut has_drop = false;
            let mut has_fn_off = false;
            let mut has_fn_key = false;
            for s in &steps {
                match s.op {
                    StepOp::Call { target } => {
                        let resolved = through_outlined(img, target);
                        has_str |= resolved == str_from_va;
                        has_ins |= resolved == map_insert_va;
                        has_drop |= resolved == drop_opt_va;
                    }
                    StepOp::Addr { target, .. } => {
                        if let Some(b) = img.read_va(target, 24) {
                            if is_filename_key_literal(b) {
                                has_fn_key = true;
                            }
                        }
                    }
                    StepOp::AddImm { rn, imm, .. }
                        if !is_stack_reg(img.arch, rn) && imm == expected_off =>
                    {
                        has_fn_off = true;
                    }
                    _ => {}
                }
            }
            if has_str && has_ins && has_drop && has_fn_off && has_fn_key {
                alts.insert(dst);
            }
        }
    }
    (alts.len() == 1)
        .then(|| alts.into_iter().next())
        .flatten()
        .map(|va| img.va_to_rva(va))
}
