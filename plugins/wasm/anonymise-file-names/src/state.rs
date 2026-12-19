//! Bounded upload-slot rename cache using host monotonic millisecond timestamps.

use std::collections::{HashMap, HashSet, VecDeque};

pub(crate) const MAX_RECENT_UPLOAD_RENAMES: usize = 64;
pub(crate) const RECENT_UPLOAD_TTL_MS: u64 = 300_000;
const MAX_PER_KEY_QUEUE: usize = 8;

/// Maps original filenames to recently generated upload-slot names so the follow-up message POST
/// reuses the same anonymized name without double-renaming.
#[derive(Default)]
pub(crate) struct SlotRenameCache {
    slot_renames: HashMap<String, VecDeque<(String, u64)>>,
    slot_rename_order: VecDeque<String>,
    generated_names: HashSet<String>,
    generated_order: VecDeque<(String, u64)>,
}

impl SlotRenameCache {
    pub(crate) fn clear(&mut self) {
        self.slot_renames.clear();
        self.slot_rename_order.clear();
        self.generated_names.clear();
        self.generated_order.clear();
    }

    #[cfg(test)]
    pub(crate) fn key_count(&self) -> usize {
        self.slot_renames.len()
    }

    fn prune(&mut self, now_ms: u64) {
        while let Some((name, ts)) = self.generated_order.front() {
            if now_ms.saturating_sub(*ts) >= RECENT_UPLOAD_TTL_MS
                || self.generated_order.len() > MAX_RECENT_UPLOAD_RENAMES
            {
                let old = name.clone();
                self.generated_order.pop_front();
                self.generated_names.remove(&old);
            } else {
                break;
            }
        }
        self.slot_renames.retain(|_, q| {
            while let Some((_, ts)) = q.front() {
                if now_ms.saturating_sub(*ts) >= RECENT_UPLOAD_TTL_MS {
                    q.pop_front();
                } else {
                    break;
                }
            }
            !q.is_empty()
        });
        self.slot_rename_order
            .retain(|k| self.slot_renames.contains_key(k));
    }

    pub(crate) fn remember_slot_rename(&mut self, orig: &str, anon: &str, now_ms: u64) {
        self.prune(now_ms);
        if !self.slot_renames.contains_key(orig) {
            self.slot_rename_order.push_back(orig.to_owned());
            while self.slot_rename_order.len() > MAX_RECENT_UPLOAD_RENAMES {
                if let Some(old_key) = self.slot_rename_order.pop_front() {
                    self.slot_renames.remove(&old_key);
                }
            }
        }
        let q = self.slot_renames.entry(orig.to_owned()).or_default();
        if q.len() >= MAX_PER_KEY_QUEUE {
            q.pop_front();
        }
        q.push_back((anon.to_owned(), now_ms));
        self.generated_names.insert(anon.to_owned());
        self.generated_order.push_back((anon.to_owned(), now_ms));
        while self.generated_order.len() > MAX_RECENT_UPLOAD_RENAMES {
            if let Some((old, _)) = self.generated_order.pop_front() {
                self.generated_names.remove(&old);
            }
        }
    }

    pub(crate) fn take_slot_rename(&mut self, orig: &str, now_ms: u64) -> Option<String> {
        self.prune(now_ms);
        let q = self.slot_renames.get_mut(orig)?;
        let (anon, _) = q.pop_front()?;
        if q.is_empty() {
            self.slot_renames.remove(orig);
            self.slot_rename_order.retain(|k| k != orig);
        }
        Some(anon)
    }

    pub(crate) fn is_already_generated(&mut self, name: &str, now_ms: u64) -> bool {
        self.prune(now_ms);
        self.generated_names.contains(name)
    }
}
