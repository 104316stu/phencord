//! Persisted channel-location store and snowflake parsing for `keepCurrentChannel`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub(crate) const STORE_KEY: &str = "state";
pub(crate) const MAX_PERSISTED_ACCOUNTS: usize = 128;
pub(crate) const MAX_STORE_VALUE_BYTES: usize = 64 * 1024;

impl KeepCurrentChannelPersisted {
    pub(crate) fn serialize_bounded(&self) -> Option<String> {
        let json = serde_json::to_string(self).ok()?;
        (json.len() <= MAX_STORE_VALUE_BYTES).then_some(json)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedChannelLocation {
    pub guild_id: Option<String>,
    pub channel_id: String,
    pub saved_at_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KeepCurrentChannelPersisted {
    pub(crate) last_location: Option<SavedChannelLocation>,
    pub(crate) by_account: BTreeMap<String, SavedChannelLocation>,
}

impl KeepCurrentChannelPersisted {
    pub(crate) fn enforce_caps(&mut self, max: usize) {
        while self.by_account.len() > max {
            let Some(oldest) = self
                .by_account
                .iter()
                .min_by_key(|(_, loc)| loc.saved_at_ms)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            self.by_account.remove(&oldest);
        }
    }

    pub(crate) fn has_any(&self) -> bool {
        self.last_location.is_some() || !self.by_account.is_empty()
    }

    pub(crate) fn drop_location(&mut self, account_id: Option<&str>, channel_id: &str) -> bool {
        let mut changed = false;
        if let Some(acct) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
            if self.by_account.remove(acct).is_some() {
                changed = true;
            }
        }
        if self
            .last_location
            .as_ref()
            .is_some_and(|loc| loc.channel_id == channel_id)
        {
            self.last_location = None;
            changed = true;
        }
        changed
    }

    pub(crate) fn record_location(
        &mut self,
        account_id: Option<&str>,
        guild_id: Option<&str>,
        channel_id: &str,
        now_ms: u64,
        dedup: bool,
    ) -> bool {
        let clean_channel = channel_id.trim();
        if clean_channel.is_empty() {
            return false;
        }
        let clean_guild = guild_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let clean_acct = account_id.map(str::trim).filter(|s| !s.is_empty());

        let last_same = self
            .last_location
            .as_ref()
            .is_some_and(|prev| prev.channel_id == clean_channel && prev.guild_id == clean_guild);
        let acct_same = match clean_acct {
            Some(acct) => self
                .by_account
                .get(acct)
                .is_some_and(|prev| prev.channel_id == clean_channel && prev.guild_id == clean_guild),
            None => true,
        };
        if dedup && last_same && acct_same {
            return false;
        }

        let loc = SavedChannelLocation {
            guild_id: clean_guild,
            channel_id: clean_channel.to_owned(),
            saved_at_ms: now_ms,
        };
        self.last_location = Some(loc.clone());
        if let Some(acct) = clean_acct {
            if !self.by_account.contains_key(acct) {
                self.enforce_caps(MAX_PERSISTED_ACCOUNTS.saturating_sub(1));
            }
            self.by_account.insert(acct.to_owned(), loc);
        }
        true
    }

    pub(crate) fn restore_location(&self, account_id: Option<&str>) -> Option<SavedChannelLocation> {
        if let Some(acct) = account_id.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(loc) = self.by_account.get(acct) {
                return Some(loc.clone());
            }
        }
        self.last_location.clone()
    }
}

pub(crate) fn parse_snowflake_str(raw: Option<&str>) -> Option<u64> {
    raw?.trim().parse::<u64>().ok().filter(|&id| id != 0)
}
