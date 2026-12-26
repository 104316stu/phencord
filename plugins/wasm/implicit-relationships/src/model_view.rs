//! Ranking, report formatting, and UI node ID parsing for
//! `implicitRelationships`.

#![forbid(unsafe_code)]

use phencord_sdk::UiNodeSnapshot;

use super::{
   AffinityTracker,
   ImplicitContact,
   MAX_REPORT_CHARS,
};
use crate::parse::is_valid_snowflake;

impl AffinityTracker {
   pub fn ranked_implicit(&self, sort_by_affinity: bool) -> Vec<ImplicitContact> {
      let mut out: Vec<ImplicitContact> = self
         .signals
         .iter()
         .filter_map(|(uid, sig)| {
            if self.is_excluded(uid) {
               return None;
            }
            if !sig.in_touch() {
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
               score: sig.score(),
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

   /// The first `limit` people with their scores in one line, as many as a
   /// toast has room for.
   pub fn format_command_report(&self, sort_by_affinity: bool, limit: usize) -> String {
      let ranked = self.ranked_implicit(sort_by_affinity);
      let mut out = String::new();
      let mut shown = 0;
      for c in ranked.iter().take(limit) {
         let next = format!("{} ({})", c.display_name, c.score);
         let used = out.chars().count() + next.chars().count();
         if shown > 0 && used > MAX_REPORT_CHARS {
            break;
         }
         if shown > 0 {
            out.push_str(", ");
         }
         out.push_str(&next);
         shown += 1;
      }
      match (shown, ranked.len() - shown) {
         (0, _) => "You have not talked to anyone but friends yet".to_owned(),
         (_, 0) => out,
         (_, more) => format!("{out} and {more} more"),
      }
   }
}

/// The person of a row in the member list.
pub fn extract_user_id_from_node(node: &UiNodeSnapshot) -> Option<String> {
   if node.id_name.as_deref() == Some("member") {
      return node.id_number.map(|id| id.to_string());
   }
   [node.id_name.as_deref(), node.automation_id.as_deref()]
      .into_iter()
      .flatten()
      .filter_map(|name| name.strip_prefix("member-row-"))
      .filter_map(|rest| rest.split(['-', '.']).next())
      .find(|uid| is_valid_snowflake(uid))
      .map(str::to_owned)
}
