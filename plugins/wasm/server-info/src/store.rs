//! Bounded guild/extra cache and selection helpers for `serverInfo`.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use crate::model::{
   MAX_GUILDS,
   ServerInfoExtra,
   ServerInfoSummary,
   build_panel_snapshot_json,
};

#[derive(Debug, Default)]
pub(crate) struct ServerInfoStore {
   pub(crate) guilds:            BTreeMap<String, ServerInfoSummary>,
   pub(crate) extras:            BTreeMap<String, ServerInfoExtra>,
   pub(crate) selected_guild_id: Option<String>,
}

impl ServerInfoStore {
   pub(crate) fn clear(&mut self) {
      self.guilds.clear();
      self.extras.clear();
      self.selected_guild_id = None;
   }

   pub(crate) fn select(&mut self, guild_id: &str) {
      let trimmed = guild_id.trim();
      if !trimmed.is_empty() {
         self.selected_guild_id = Some(trimmed.to_owned());
      }
   }

   pub(crate) fn ensure_selected_valid(&mut self) {
      let valid = self
         .selected_guild_id
         .as_deref()
         .is_some_and(|id| self.guilds.contains_key(id));
      if !valid {
         self.selected_guild_id = self
            .guilds
            .values()
            .min_by(|a, b| {
               a.name
                  .to_lowercase()
                  .cmp(&b.name.to_lowercase())
                  .then_with(|| a.id.cmp(&b.id))
            })
            .map(|g| g.id.clone());
      }
   }

   /// The chosen server and the ID of its owner, whose name is not known yet.
   pub(crate) fn selected_without_owner_name(&self) -> Option<(String, String)> {
      let gid = self.selected_guild_id.as_ref()?;
      if self.extras.get(gid)?.owner_name.is_some() {
         return None;
      }
      Some((gid.clone(), self.guilds.get(gid)?.owner_id.clone()?))
   }

   pub(crate) fn picker_snapshot(
      &mut self,
   ) -> (
      Vec<ServerInfoSummary>,
      Option<String>,
      BTreeMap<String, ServerInfoExtra>,
   ) {
      self.ensure_selected_valid();
      let mut list: Vec<ServerInfoSummary> = self.guilds.values().cloned().collect();
      list.sort_by(|a, b| {
         a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
      });
      (list, self.selected_guild_id.clone(), self.extras.clone())
   }

   pub(crate) fn insert_gateway_summary(&mut self, summary: ServerInfoSummary) -> bool {
      if self.guilds.len() >= MAX_GUILDS && !self.guilds.contains_key(&summary.id) {
         return false;
      }
      if self.guilds.get(&summary.id) == Some(&summary) {
         return false;
      }
      self.guilds.insert(summary.id.clone(), summary);
      true
   }

   pub(crate) fn merge_store_summary(
      &mut self,
      mut summary: ServerInfoSummary,
      mut extra: ServerInfoExtra,
   ) -> bool {
      if self.guilds.len() >= MAX_GUILDS && !self.guilds.contains_key(&summary.id) {
         return false;
      }
      if let Some(prev) = self.guilds.get(&summary.id) {
         if summary.verification_level == "None" && prev.verification_level != "None" {
            summary.verification_level = prev.verification_level;
         }
         if summary.boost_count == 0 {
            summary.boost_count = prev.boost_count;
         }
         if summary.emoji_count == 0 {
            summary.emoji_count = prev.emoji_count;
         }
         if summary.features.is_empty() && !prev.features.is_empty() {
            summary.features = prev.features.clone();
         }
      }
      if let Some(prev_extra) = self.extras.get(&summary.id) {
         if extra.owner_name.is_none() && prev_extra.owner_name.is_some() {
            extra.owner_name = prev_extra.owner_name.clone();
         }
         if extra.joined_at_ms.is_none() {
            extra.joined_at_ms = prev_extra.joined_at_ms;
         }
         if extra.preferred_locale.is_none() && prev_extra.preferred_locale.is_some() {
            extra.preferred_locale = prev_extra.preferred_locale.clone();
         }
      }
      let changed = self.guilds.get(&summary.id) != Some(&summary)
         || self.extras.get(&summary.id) != Some(&extra);
      self.extras.insert(summary.id.clone(), extra);
      self.guilds.insert(summary.id.clone(), summary);
      changed
   }

   pub(crate) fn remove(&mut self, guild_id: &str) {
      self.guilds.remove(guild_id);
      self.extras.remove(guild_id);
   }

   pub(crate) fn snapshot_json(&mut self) -> Option<String> {
      self.ensure_selected_valid();
      build_panel_snapshot_json(
         &self.guilds,
         self.selected_guild_id.as_deref(),
         &self.extras,
      )
   }
}
