//! Ranking, report formatting, panel snapshot serialization, and UI node ID
//! parsing for `implicitRelationships`.

#![forbid(unsafe_code)]

use phencord_sdk::UiNodeSnapshot;
use serde::Serialize;

use super::{
   AffinityTracker,
   ImplicitContact,
   MAX_PANEL_CONTACTS,
   MAX_PANEL_JSON_BYTES,
   MAX_REPORT_BYTES,
};
use crate::parse::{
   is_valid_snowflake,
   truncate_utf8,
};

impl AffinityTracker {
   pub fn ranked_implicit(&self, sort_by_affinity: bool) -> Vec<ImplicitContact> {
      let mut out: Vec<ImplicitContact> = self
         .signals
         .iter()
         .filter_map(|(uid, sig)| {
            if self.is_excluded(uid) {
               return None;
            }
            let score = sig.score();
            if score == 0 {
               return None;
            }
            let display_name = self
               .user_names
               .get(uid)
               .cloned()
               .unwrap_or_else(|| uid.clone());
            Some(ImplicitContact {
               user_id: uid.clone(),
               display_name,
               score,
               shared_guilds: sig.shared_guilds.len(),
               dm_channels: sig.dm_channels,
               group_dms: sig.group_dms,
               messages: sig.dm_messages.saturating_add(sig.guild_messages),
               mentions: sig.mentions,
               breakdown: sig.summary_label(),
            })
         })
         .collect();

      if sort_by_affinity {
         out.sort_by(|a, b| {
            b.score
               .cmp(&a.score)
               .then_with(|| {
                  a.display_name
                     .to_lowercase()
                     .cmp(&b.display_name.to_lowercase())
               })
               .then_with(|| a.user_id.cmp(&b.user_id))
         });
      } else {
         out.sort_by(|a, b| {
            a.display_name
               .to_lowercase()
               .cmp(&b.display_name.to_lowercase())
               .then_with(|| a.user_id.cmp(&b.user_id))
         });
      }
      out
   }

   pub fn format_command_report(&self, sort_by_affinity: bool, limit: usize) -> String {
      let ranked = self.ranked_implicit(sort_by_affinity);
      if ranked.is_empty() {
         return "No implicit relationships tracked yet.".to_owned();
      }
      let capped = limit.clamp(1, MAX_PANEL_CONTACTS);
      let order_label = if sort_by_affinity {
         "affinity"
      } else {
         "alphabetical"
      };
      let mut out = format!(
         "Implicit Relationships ({} total, sorted by {order_label}):",
         ranked.len()
      );
      for (idx, c) in ranked.iter().take(capped).enumerate() {
         let line = format!(
            "\n{}. {} ({}) — score {} [{}]",
            idx + 1,
            c.display_name,
            c.user_id,
            c.score,
            c.breakdown
         );
         if out.len().saturating_add(line.len()) > MAX_REPORT_BYTES {
            break;
         }
         out.push_str(&line);
      }
      truncate_utf8(&out, MAX_REPORT_BYTES).to_owned()
   }

   pub fn panel_snapshot_json(&self, sort_by_affinity: bool) -> String {
      #[derive(Serialize)]
      struct Snapshot<'a> {
         #[serde(rename = "sortByAffinity")]
         sort_by_affinity: bool,
         #[serde(rename = "totalCount")]
         total_count:      usize,
         contacts:         &'a [ImplicitContact],
      }
      let ranked = self.ranked_implicit(sort_by_affinity);
      let total_count = ranked.len();
      let mut limit = total_count.min(MAX_PANEL_CONTACTS);
      loop {
         let snap = Snapshot {
            sort_by_affinity,
            total_count,
            contacts: &ranked[..limit],
         };
         if let Ok(json) = serde_json::to_string(&snap) {
            if json.len() <= MAX_PANEL_JSON_BYTES || limit == 0 {
               return json;
            }
         }
         limit /= 2;
      }
   }
}

pub fn extract_user_id_from_node(node: &UiNodeSnapshot) -> Option<String> {
   for candidate in [node.id_name.as_deref(), node.automation_id.as_deref()]
      .into_iter()
      .flatten()
   {
      if let Some(rest) = candidate.strip_prefix("rail-dm-") {
         let mut parts = rest.split('-');
         let _ch = parts.next();
         if let Some(uid) = parts.next() {
            if is_valid_snowflake(uid) {
               return Some(uid.to_owned());
            }
         }
      }
      if let Some(rest) = candidate.strip_prefix("member-row-") {
         if !rest.starts_with("host-") {
            if let Some(uid) = rest.split(['-', '.']).next() {
               if is_valid_snowflake(uid) {
                  return Some(uid.to_owned());
               }
            }
         }
      }
      if let Some(rest) = candidate.strip_prefix("friends-row-") {
         if let Some(uid) = rest.split(['-', '.']).next() {
            if is_valid_snowflake(uid) {
               return Some(uid.to_owned());
            }
         }
      }
   }
   None
}
