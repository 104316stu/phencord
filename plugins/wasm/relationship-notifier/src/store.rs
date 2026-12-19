//! Atomic generation-tagged `host-store` persistence within Phencord host KV limits.

use std::collections::{BTreeMap, BTreeSet};

use phencord_sdk::StoreHandle;

use crate::diff::RelationshipSnapshot;
use crate::store_codec::{
    fit_snapshot_to_budget_counted, shard_key, shards_cost, AccountMeta, StoreMeta, MAX_ACCOUNTS,
    MAX_SHARDS_PER_ACCOUNT, MAX_SINGLE_ACCOUNT_BUDGET, MAX_STORE_KEYS, MAX_STORE_TOTAL_BUDGET,
    META_KEY, META_VERSION, SAFE_HOST_TOTAL_BYTES,
};

pub(crate) use crate::store_codec::MAX_ACCOUNTS as STORE_MAX_ACCOUNTS;

/// Compact metadata for one committed account generation (avoids keeping duplicate JSON in RAM).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PersistedAccount {
    pub gen: u64,
    pub shard_count: usize,
    pub byte_cost: usize,
}

/// Generation-tagged shard bookkeeping persisted alongside in-memory snapshots.
#[derive(Debug)]
pub(crate) struct StoreBookkeeping {
    pub persisted: BTreeMap<String, PersistedAccount>,
    pub persisted_meta: Option<String>,
    pub next_gen: u64,
    pub dirty_accounts: BTreeSet<String>,
    pub pending_removals: BTreeSet<String>,
}

impl Default for StoreBookkeeping {
    fn default() -> Self {
        Self {
            persisted: BTreeMap::new(),
            persisted_meta: None,
            next_gen: 1,
            dirty_accounts: BTreeSet::new(),
            pending_removals: BTreeSet::new(),
        }
    }
}

impl StoreBookkeeping {
    pub(crate) fn clear(&mut self) {
        self.persisted.clear();
        self.persisted_meta = None;
        self.next_gen = 1;
        self.dirty_accounts.clear();
        self.pending_removals.clear();
    }
}

enum PlanEntry {
    Clean {
        id: String,
        gen: u64,
        shard_count: usize,
        byte_cost: usize,
    },
    Dirty {
        id: String,
        gen: u64,
        shards: Vec<String>,
        byte_cost: usize,
    },
}

impl PlanEntry {
    fn id(&self) -> &str {
        match self {
            Self::Clean { id, .. } | Self::Dirty { id, .. } => id,
        }
    }
    fn gen(&self) -> u64 {
        match self {
            Self::Clean { gen, .. } | Self::Dirty { gen, .. } => *gen,
        }
    }
    fn shard_count(&self) -> usize {
        match self {
            Self::Clean { shard_count, .. } => *shard_count,
            Self::Dirty { shards, .. } => shards.len(),
        }
    }
    fn byte_cost(&self) -> usize {
        match self {
            Self::Clean { byte_cost, .. } | Self::Dirty { byte_cost, .. } => *byte_cost,
        }
    }
}

fn allocate_gen(next_gen: &mut u64, active_gens: &mut BTreeSet<u64>) -> u64 {
    let mut gen = (*next_gen).max(1);
    while active_gens.contains(&gen) {
        gen = gen.wrapping_add(1).max(1);
    }
    active_gens.insert(gen);
    *next_gen = gen.wrapping_add(1).max(1);
    gen
}

fn plan_meta_json(plan: &[PlanEntry], next_gen: u64) -> String {
    let meta = StoreMeta {
        v: META_VERSION,
        next_gen,
        accounts: plan
            .iter()
            .map(|entry| AccountMeta {
                id: entry.id().to_owned(),
                gen: entry.gen(),
                shards: entry.shard_count(),
            })
            .collect(),
    };
    serde_json::to_string(&meta)
        .unwrap_or_else(|_| format!(r#"{{"v":{META_VERSION},"next_gen":{next_gen},"accounts":[]}}"#))
}

fn plan_footprint(plan: &[PlanEntry], meta_json: &str) -> (usize, usize) {
    let mut keys = 1usize;
    let mut bytes = META_KEY.len() + meta_json.len();
    for entry in plan {
        keys += entry.shard_count();
        bytes += entry.byte_cost();
    }
    (keys, bytes)
}

fn flush_pending_removals(store: &mut StoreHandle<'_>, pending: &mut BTreeSet<String>) {
    let keys: Vec<String> = pending.iter().cloned().collect();
    for key in keys {
        if store.remove(&key).is_ok() {
            pending.remove(&key);
        } else {
            break;
        }
    }
}

fn rollback_new_keys(
    store: &mut StoreHandle<'_>,
    written_keys: &[String],
    pending_removals: &mut BTreeSet<String>,
) {
    for key in written_keys {
        if store.remove(key).is_err() {
            pending_removals.insert(key.clone());
        }
    }
}

/// Loads intact snapshots from `host-store`, clearing corrupt/legacy metadata and orphan shards.
pub(crate) fn load_snapshots(
    store: &mut StoreHandle<'_>,
) -> (BTreeMap<String, RelationshipSnapshot>, StoreBookkeeping) {
    let mut snapshots = BTreeMap::new();
    let mut book = StoreBookkeeping::default();

    let Ok(Some(meta_raw)) = store.get(META_KEY) else {
        return (snapshots, book);
    };
    let Ok(meta) = serde_json::from_str::<StoreMeta>(&meta_raw) else {
        let _ = store.clear();
        return (snapshots, book);
    };
    if meta.v != META_VERSION {
        let _ = store.clear();
        return (snapshots, book);
    }

    let mut seen_ids = BTreeSet::new();
    let mut corrupt_keys = Vec::new();
    let mut meta_dirty = false;
    let mut max_acct_gen = 0u64;

    for acct in meta.accounts {
        let duplicate = !seen_ids.insert(acct.id.clone());
        if duplicate
            || snapshots.len() >= MAX_ACCOUNTS
            || acct.gen == 0
            || acct.shards == 0
            || acct.shards > MAX_SHARDS_PER_ACCOUNT
        {
            meta_dirty = true;
            let same_as_valid = duplicate
                && book
                    .persisted
                    .get(&acct.id)
                    .is_some_and(|p| p.gen == acct.gen);
            if acct.gen > 0 && !same_as_valid {
                for idx in 0..acct.shards.min(MAX_STORE_KEYS) {
                    corrupt_keys.push(shard_key(&acct.id, acct.gen, idx));
                }
            }
            continue;
        }

        max_acct_gen = max_acct_gen.max(acct.gen);
        let mut found_keys = Vec::with_capacity(acct.shards);
        let mut joined = String::new();
        let mut intact = true;
        for idx in 0..acct.shards {
            let key = shard_key(&acct.id, acct.gen, idx);
            match store.get(&key) {
                Ok(Some(chunk)) => {
                    joined.push_str(&chunk);
                    found_keys.push(key);
                }
                _ => {
                    intact = false;
                }
            }
        }
        if !intact {
            meta_dirty = true;
            corrupt_keys.extend(found_keys);
            continue;
        }
        let Ok(mut snap) = serde_json::from_str::<RelationshipSnapshot>(&joined) else {
            meta_dirty = true;
            corrupt_keys.extend(found_keys);
            continue;
        };
        snap.enforce_caps();
        let byte_cost = found_keys.iter().map(String::len).sum::<usize>() + joined.len();
        snapshots.insert(acct.id.clone(), snap);
        book.persisted.insert(
            acct.id,
            PersistedAccount {
                gen: acct.gen,
                shard_count: acct.shards,
                byte_cost,
            },
        );
    }

    book.next_gen = meta.next_gen.max(max_acct_gen.wrapping_add(1)).max(1);
    if meta_dirty {
        if snapshots.is_empty() {
            if store.clear().is_err() {
                book.pending_removals.extend(corrupt_keys);
            }
        } else {
            let clean_plan: Vec<PlanEntry> = book
                .persisted
                .iter()
                .map(|(id, p)| PlanEntry::Clean {
                    id: id.clone(),
                    gen: p.gen,
                    shard_count: p.shard_count,
                    byte_cost: p.byte_cost,
                })
                .collect();
            let clean_meta = plan_meta_json(&clean_plan, book.next_gen);
            if store.set(META_KEY, &clean_meta).is_ok() {
                book.persisted_meta = Some(clean_meta);
            }
            for key in corrupt_keys {
                if store.remove(&key).is_err() {
                    book.pending_removals.insert(key);
                }
            }
        }
    } else {
        book.persisted_meta = Some(meta_raw);
    }
    (snapshots, book)
}

/// Atomically persists changed accounts into new generation shards before updating `meta`.
pub(crate) fn persist_snapshots(
    store: &mut StoreHandle<'_>,
    snapshots: &BTreeMap<String, RelationshipSnapshot>,
    protected_account: &str,
    book: &mut StoreBookkeeping,
) {
    flush_pending_removals(store, &mut book.pending_removals);

    let mut ordered_ids: Vec<String> = snapshots
        .keys()
        .filter(|id| id.as_str() != protected_account)
        .cloned()
        .collect();
    if snapshots.contains_key(protected_account) {
        ordered_ids.push(protected_account.to_owned());
    }
    while ordered_ids.len() > MAX_ACCOUNTS {
        ordered_ids.remove(0);
    }

    let mut active_gens: BTreeSet<u64> = book.persisted.values().map(|p| p.gen).collect();
    let active_bytes = book
        .persisted_meta
        .as_ref()
        .map_or(0, |m| META_KEY.len() + m.len())
        + book.persisted.values().map(|p| p.byte_cost).sum::<usize>();
    let mut staged_dirty_bytes = 0usize;
    let mut plan: Vec<PlanEntry> = Vec::with_capacity(ordered_ids.len());

    for id in ordered_ids {
        let needs_write = book.dirty_accounts.contains(&id) || !book.persisted.contains_key(&id);
        if needs_write {
            let Some(snap) = snapshots.get(&id) else {
                continue;
            };
            let is_protected = id == protected_account;
            let gen = allocate_gen(&mut book.next_gen, &mut active_gens);
            let (_kept, shards, _) =
                fit_snapshot_to_budget_counted(&id, gen, snap, MAX_SINGLE_ACCOUNT_BUDGET);
            let byte_cost = shards_cost(&id, gen, &shards);
            if !is_protected
                && active_bytes
                    .saturating_add(staged_dirty_bytes)
                    .saturating_add(byte_cost)
                    + 2048
                    > SAFE_HOST_TOTAL_BYTES
            {
                if let Some(prev) = book.persisted.get(&id) {
                    plan.push(PlanEntry::Clean {
                        id,
                        gen: prev.gen,
                        shard_count: prev.shard_count,
                        byte_cost: prev.byte_cost,
                    });
                }
                continue;
            }
            staged_dirty_bytes = staged_dirty_bytes.saturating_add(byte_cost);
            plan.push(PlanEntry::Dirty {
                id,
                gen,
                shards,
                byte_cost,
            });
        } else if let Some(prev) = book.persisted.get(&id) {
            plan.push(PlanEntry::Clean {
                id,
                gen: prev.gen,
                shard_count: prev.shard_count,
                byte_cost: prev.byte_cost,
            });
        }
    }

    loop {
        let meta_json = plan_meta_json(&plan, book.next_gen);
        let (keys, bytes) = plan_footprint(&plan, &meta_json);
        if keys <= MAX_STORE_KEYS && bytes <= MAX_STORE_TOTAL_BUDGET {
            break;
        }
        if let Some(evict_pos) = plan.iter().position(|e| e.id() != protected_account) {
            plan.remove(evict_pos);
            continue;
        }
        if let Some(entry) = plan.first_mut() {
            if let Some(snap) = snapshots.get(entry.id()) {
                let id = entry.id().to_owned();
                let gen = allocate_gen(&mut book.next_gen, &mut active_gens);
                let budget = MAX_STORE_TOTAL_BUDGET.saturating_sub(meta_json.len() + 2048);
                let (_kept, shards, _) = fit_snapshot_to_budget_counted(&id, gen, snap, budget);
                let byte_cost = shards_cost(&id, gen, &shards);
                *entry = PlanEntry::Dirty {
                    id,
                    gen,
                    shards,
                    byte_cost,
                };
            }
        }
        break;
    }

    let kept_ids: BTreeSet<&str> = plan.iter().map(PlanEntry::id).collect();
    let has_dirty = plan.iter().any(|e| matches!(e, PlanEntry::Dirty { .. }));
    let has_eviction = book
        .persisted
        .keys()
        .any(|id| !kept_ids.contains(id.as_str()));
    if !has_dirty && !has_eviction {
        return;
    }

    let meta_json = plan_meta_json(&plan, book.next_gen);
    let new_dirty_bytes: usize = plan
        .iter()
        .filter(|e| matches!(e, PlanEntry::Dirty { .. }))
        .map(PlanEntry::byte_cost)
        .sum();
    if active_bytes
        .saturating_add(new_dirty_bytes)
        .saturating_add(META_KEY.len() + meta_json.len())
        > SAFE_HOST_TOTAL_BYTES
    {
        return;
    }

    // Phase 1: write all new generation shards without touching previous generations or `meta`.
    let mut written_new_keys = Vec::new();
    for entry in &plan {
        let PlanEntry::Dirty {
            id, gen, shards, ..
        } = entry
        else {
            continue;
        };
        for (idx, chunk) in shards.iter().enumerate() {
            let key = shard_key(id, *gen, idx);
            if store.set(&key, chunk).is_ok() {
                written_new_keys.push(key);
            } else {
                rollback_new_keys(store, &written_new_keys, &mut book.pending_removals);
                return;
            }
        }
    }

    // Phase 2: commit `meta` pointing to the new generations; roll back new shards on failure.
    if book.persisted_meta.as_deref() != Some(meta_json.as_str()) {
        if store.set(META_KEY, &meta_json).is_err() {
            rollback_new_keys(store, &written_new_keys, &mut book.pending_removals);
            return;
        }
        book.persisted_meta = Some(meta_json);
    }

    // Phase 3: update bookkeeping and remove obsolete old-generation and evicted shards.
    let mut obsolete_keys = Vec::new();
    for entry in &plan {
        if let PlanEntry::Dirty { id, .. } = entry {
            if let Some(old) = book.persisted.get(id) {
                for idx in 0..old.shard_count {
                    obsolete_keys.push(shard_key(id, old.gen, idx));
                }
            }
            book.dirty_accounts.remove(id);
        }
    }
    let evicted_ids: Vec<String> = book
        .persisted
        .keys()
        .filter(|id| !kept_ids.contains(id.as_str()))
        .cloned()
        .collect();
    for id in evicted_ids {
        if let Some(old) = book.persisted.remove(&id) {
            for idx in 0..old.shard_count {
                obsolete_keys.push(shard_key(&id, old.gen, idx));
            }
        }
        book.dirty_accounts.remove(&id);
    }
    for entry in plan {
        book.persisted.insert(
            entry.id().to_owned(),
            PersistedAccount {
                gen: entry.gen(),
                shard_count: entry.shard_count(),
                byte_cost: entry.byte_cost(),
            },
        );
    }
    for key in obsolete_keys {
        if store.remove(&key).is_err() {
            book.pending_removals.insert(key);
        }
    }
}
