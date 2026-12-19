//! Key formatting, lossless UTF-8 sharding, and `O(log N)` snapshot budget fitting.

use serde::{Deserialize, Serialize};

use crate::diff::RelationshipSnapshot;

pub(crate) const META_KEY: &str = "meta";
pub(crate) const MAX_ACCOUNTS: usize = 8;
pub(crate) const MAX_STORE_KEYS: usize = 128;
pub(crate) const MAX_SHARD_VALUE_BYTES: usize = 60 * 1024;
pub(crate) const MAX_SHARDS_PER_ACCOUNT: usize = 4;
pub(crate) const MAX_SINGLE_ACCOUNT_BUDGET: usize = 240 * 1024;
pub(crate) const MAX_STORE_TOTAL_BUDGET: usize = 248 * 1024;
pub(crate) const SAFE_HOST_TOTAL_BYTES: usize = 504 * 1024;
pub(crate) const META_VERSION: u32 = 2;
const MAX_FIT_SERIALIZATIONS: usize = 10;
const EMPTY_SNAPSHOT_JSON: &str =
    r#"{"friends":{},"incoming_requests":{},"outgoing_requests":{},"guilds":{},"groups":{}}"#;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AccountMeta {
    pub id: String,
    pub gen: u64,
    pub shards: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StoreMeta {
    pub v: u32,
    pub next_gen: u64,
    pub accounts: Vec<AccountMeta>,
}

/// Maps an account ID and generation to a bounded, namespace-separated shard key (`<= 128` B).
pub(crate) fn shard_key(account_id: &str, gen: u64, idx: usize) -> String {
    if account_id.len() <= 80
        && account_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return format!("g:{gen}:a:{account_id}:{idx}");
    }
    // Deterministic FNV-1a 64-bit hash keeps arbitrary IDs within key bounds in a distinct `h:` namespace.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in account_id.as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("g:{gen}:h:{hash:016x}:{idx}")
}

/// Splits UTF-8 text into chunks each at most `max_bytes.max(4)` long on scalar boundaries.
pub(crate) fn split_utf8_chunks(input: &str, max_bytes: usize) -> Vec<String> {
    if input.is_empty() {
        return vec![String::new()];
    }
    let cap = max_bytes.max(4);
    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < input.len() {
        let mut end = start.saturating_add(cap).min(input.len());
        while end > start && !input.is_char_boundary(end) {
            end -= 1;
        }
        if end == start {
            break;
        }
        chunks.push(input[start..end].to_owned());
        start = end;
    }
    chunks
}

pub(crate) fn shards_cost(account_id: &str, gen: u64, shards: &[String]) -> usize {
    shards
        .iter()
        .enumerate()
        .map(|(idx, chunk)| shard_key(account_id, gen, idx).len() + chunk.len())
        .sum()
}

pub(crate) fn encode_json_shards(json: &str) -> Vec<String> {
    split_utf8_chunks(json, MAX_SHARD_VALUE_BYTES)
}

/// Fits a snapshot within `byte_budget` and `MAX_SHARDS_PER_ACCOUNT` in `<= 10` serializations.
pub(crate) fn fit_snapshot_to_budget_counted(
    account_id: &str,
    gen: u64,
    snap: &RelationshipSnapshot,
    byte_budget: usize,
) -> (RelationshipSnapshot, Vec<String>, usize) {
    let mut serializations = 1usize;
    let first_json = serde_json::to_string(snap).unwrap_or_else(|_| EMPTY_SNAPSHOT_JSON.to_owned());
    let first_shards = encode_json_shards(&first_json);
    if first_shards.len() <= MAX_SHARDS_PER_ACCOUNT
        && shards_cost(account_id, gen, &first_shards) <= byte_budget
    {
        return (snap.clone(), first_shards, serializations);
    }

    let total = snap.total_entries();
    let effective_budget = byte_budget.min(MAX_SHARDS_PER_ACCOUNT * MAX_SHARD_VALUE_BYTES);
    let max_key_overhead: usize = (0..MAX_SHARDS_PER_ACCOUNT)
        .map(|idx| shard_key(account_id, gen, idx).len())
        .sum();
    let target_json_bytes = effective_budget.saturating_sub(max_key_overhead);
    let empty_len = EMPTY_SNAPSHOT_JSON.len();
    if total == 0 || target_json_bytes <= empty_len {
        let empty = RelationshipSnapshot::default();
        return (
            empty,
            encode_json_shards(EMPTY_SNAPSHOT_JSON),
            serializations,
        );
    }

    let mut lo = 0usize;
    let mut lo_bytes = empty_len;
    let mut hi = total;
    let mut hi_bytes = first_json.len();
    let mut best: Option<(RelationshipSnapshot, Vec<String>)> = None;
    let mut missed_interp = 0u32;

    while serializations < MAX_FIT_SERIALIZATIONS && hi > lo + 1 {
        let next_keep = if missed_interp >= 2 {
            lo + (hi - lo) / 2
        } else {
            let aim = if best.is_none() {
                target_json_bytes.saturating_mul(94) / 100
            } else {
                target_json_bytes.saturating_mul(97) / 100
            };
            let span_k = (hi - lo) as u128;
            let span_b = hi_bytes.saturating_sub(lo_bytes).max(1) as u128;
            let want_b = aim.saturating_sub(lo_bytes) as u128;
            let delta = (span_k.saturating_mul(want_b) / span_b) as usize;
            lo.saturating_add(delta).clamp(lo + 1, hi - 1)
        };

        let cand = snap.snapshot_with_kept(next_keep);
        serializations += 1;
        let cand_json =
            serde_json::to_string(&cand).unwrap_or_else(|_| EMPTY_SNAPSHOT_JSON.to_owned());
        let cand_json_len = cand_json.len();
        let cand_shards = encode_json_shards(&cand_json);
        let cand_cost = shards_cost(account_id, gen, &cand_shards);

        if cand_shards.len() <= MAX_SHARDS_PER_ACCOUNT && cand_cost <= byte_budget {
            best = Some((cand, cand_shards));
            lo = next_keep;
            lo_bytes = cand_json_len;
            missed_interp = 0;
            if cand_cost.saturating_mul(100) >= effective_budget.saturating_mul(90) {
                break;
            }
        } else {
            hi = next_keep;
            hi_bytes = cand_json_len;
            if best.is_none() {
                missed_interp = missed_interp.saturating_add(1);
            }
        }
    }

    match best {
        Some((kept, shards)) => (kept, shards, serializations),
        None => (
            RelationshipSnapshot::default(),
            encode_json_shards(EMPTY_SNAPSHOT_JSON),
            serializations,
        ),
    }
}
