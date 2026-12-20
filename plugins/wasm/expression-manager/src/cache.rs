//! Bounded FIFO cache of guild emojis and stickers populated from Gateway
//! events.

#![forbid(unsafe_code)]

use std::collections::{
   HashMap,
   VecDeque,
};

use crate::decode::CachedExpression;

pub const MAX_CACHED_GUILDS: usize = 64;
pub const MAX_TOTAL_EXPRESSIONS: usize = 4_096;

#[derive(Debug, Default)]
pub struct ExpressionCache {
   guild_order: VecDeque<String>,
   guild_ids:   HashMap<String, Vec<String>>,
   by_id:       HashMap<String, (String, CachedExpression)>,
}

impl ExpressionCache {
   pub fn insert_guild(&mut self, guild_id: String, entries: Vec<CachedExpression>) {
      self.remove_guild(&guild_id);

      while !self.guild_order.is_empty()
         && (self.guild_order.len() >= MAX_CACHED_GUILDS
            || self.by_id.len().saturating_add(entries.len()) > MAX_TOTAL_EXPRESSIONS)
      {
         if let Some(oldest) = self.guild_order.pop_front() {
            self.remove_guild_entries(&oldest);
         }
      }

      let mut ids = Vec::with_capacity(entries.len());
      for expr in entries {
         let eid = expr.id.clone();
         if !self.by_id.contains_key(&eid) && self.by_id.len() >= MAX_TOTAL_EXPRESSIONS {
            break;
         }
         if !self
            .by_id
            .get(&eid)
            .is_some_and(|(owner, _)| owner == &guild_id)
         {
            ids.push(eid.clone());
         }
         self.by_id.insert(eid, (guild_id.clone(), expr));
      }
      self.guild_order.push_back(guild_id.clone());
      self.guild_ids.insert(guild_id, ids);
   }

   pub fn remove_guild(&mut self, guild_id: &str) {
      self.guild_order.retain(|g| g != guild_id);
      self.remove_guild_entries(guild_id);
   }

   fn remove_guild_entries(&mut self, guild_id: &str) {
      if let Some(ids) = self.guild_ids.remove(guild_id) {
         for id in ids {
            if self
               .by_id
               .get(&id)
               .is_some_and(|(owner, _)| owner == guild_id)
            {
               self.by_id.remove(&id);
            }
         }
      }
   }

   pub fn get(&self, id: &str) -> Option<&CachedExpression> {
      self.by_id.get(id).map(|(_, expr)| expr)
   }

   pub fn get_with_guild(&self, id: &str) -> Option<(&str, &CachedExpression)> {
      self
         .by_id
         .get(id)
         .map(|(guild_id, expr)| (guild_id.as_str(), expr))
   }

   pub fn guild_count(&self) -> usize {
      self.guild_ids.len()
   }

   pub fn expression_count(&self) -> usize {
      self.by_id.len()
   }

   pub fn clear(&mut self) {
      self.guild_order.clear();
      self.guild_ids.clear();
      self.by_id.clear();
   }
}
