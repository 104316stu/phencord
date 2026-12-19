//! Bounded UI descriptor storage, field validators, and theme-hook notification
//! helpers.

#![forbid(unsafe_code)]

#[cfg(test)]
use std::sync::atomic::{
   AtomicUsize,
   Ordering,
};
use std::{
   collections::BTreeMap,
   sync::{
      Mutex,
      PoisonError,
   },
};

use phencord_sdk::types::{
   HostError,
   UiBadge,
   UiMenuItem,
   UiPanelItem,
};
use phencord_themes::ThemeEngine;
use phencord_wasm_host::{
   MAX_BADGES,
   MAX_ID_BYTES,
   MAX_MENU_ITEMS,
   MAX_PANEL_ITEMS,
   MAX_TEXT_BYTES,
};

#[cfg(test)]
static THEME_NOTIFY_COUNT: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
pub(crate) fn theme_notify_count_for_tests() -> usize {
   THEME_NOTIFY_COUNT.load(Ordering::Acquire)
}

#[cfg(test)]
pub(crate) fn reset_theme_notify_count_for_tests() {
   THEME_NOTIFY_COUNT.store(0, Ordering::Release);
}

pub(super) fn notify_theme_changed() {
   #[cfg(test)]
   THEME_NOTIFY_COUNT.fetch_add(1, Ordering::AcqRel);
   #[cfg(not(test))]
   crate::bootstrap::notify_effective_backdrop_to_theme_hook();
}

/// Namespaces WASM plugin theme overrides so they never collide with native
/// plugin IDs.
pub(crate) fn wasm_theme_key(plugin_id: &str) -> String {
   format!("wasm:{plugin_id}")
}

pub(super) fn validate_required_id(value: &str) -> Result<(), HostError> {
   if value.is_empty() || value.len() > MAX_ID_BYTES {
      Err(HostError::InvalidArgument)
   } else {
      Ok(())
   }
}

pub(super) fn validate_bounded_id(value: &str) -> Result<(), HostError> {
   if value.len() > MAX_ID_BYTES {
      Err(HostError::LimitExceeded)
   } else {
      Ok(())
   }
}

pub(super) fn validate_opt_id(value: Option<&str>) -> Result<(), HostError> {
   match value {
      Some(v) => validate_bounded_id(v),
      None => Ok(()),
   }
}

pub(super) fn validate_text(value: &str) -> Result<(), HostError> {
   if value.len() > MAX_TEXT_BYTES {
      Err(HostError::LimitExceeded)
   } else {
      Ok(())
   }
}

pub(super) fn validate_opt_text(value: Option<&str>) -> Result<(), HostError> {
   match value {
      Some(v) => validate_text(v),
      None => Ok(()),
   }
}

#[derive(Default)]
pub(super) struct UiDescriptors {
   badges:      BTreeMap<String, BTreeMap<String, UiBadge>>,
   panel_items: BTreeMap<String, BTreeMap<String, UiPanelItem>>,
   menu_items:  BTreeMap<String, BTreeMap<String, UiMenuItem>>,
}

impl UiDescriptors {
   pub(super) fn upsert_badge(
      &mut self,
      plugin_id: &str,
      badge: &UiBadge,
   ) -> Result<(), HostError> {
      validate_required_id(&badge.id)?;
      validate_bounded_id(&badge.target_id)?;
      validate_text(&badge.text)?;
      validate_opt_text(badge.tooltip.as_deref())?;
      validate_opt_id(badge.color_hex.as_deref())?;
      let map = self.badges.entry(plugin_id.to_owned()).or_default();
      if !map.contains_key(&badge.id) && map.len() >= MAX_BADGES {
         return Err(HostError::LimitExceeded);
      }
      map.insert(badge.id.clone(), badge.clone());
      Ok(())
   }

   pub(super) fn remove_badge(&mut self, plugin_id: &str, id: &str) {
      if let Some(map) = self.badges.get_mut(plugin_id) {
         map.remove(id);
         if map.is_empty() {
            self.badges.remove(plugin_id);
         }
      }
   }

   pub(super) fn upsert_panel_item(
      &mut self,
      plugin_id: &str,
      item: &UiPanelItem,
   ) -> Result<(), HostError> {
      validate_required_id(&item.id)?;
      validate_text(&item.title)?;
      validate_opt_text(item.subtitle.as_deref())?;
      validate_opt_id(item.action_id.as_deref())?;
      let map = self.panel_items.entry(plugin_id.to_owned()).or_default();
      if !map.contains_key(&item.id) && map.len() >= MAX_PANEL_ITEMS {
         return Err(HostError::LimitExceeded);
      }
      map.insert(item.id.clone(), item.clone());
      Ok(())
   }

   pub(super) fn remove_panel_item(&mut self, plugin_id: &str, id: &str) {
      if let Some(map) = self.panel_items.get_mut(plugin_id) {
         map.remove(id);
         if map.is_empty() {
            self.panel_items.remove(plugin_id);
         }
      }
   }

   pub(super) fn register_menu_item(
      &mut self,
      plugin_id: &str,
      item: &UiMenuItem,
   ) -> Result<(), HostError> {
      validate_required_id(&item.id)?;
      validate_required_id(&item.menu_kind)?;
      validate_text(&item.label)?;
      validate_bounded_id(&item.action_id)?;
      let map = self.menu_items.entry(plugin_id.to_owned()).or_default();
      if !map.contains_key(&item.id) && map.len() >= MAX_MENU_ITEMS {
         return Err(HostError::LimitExceeded);
      }
      map.insert(item.id.clone(), item.clone());
      Ok(())
   }

   pub(super) fn unregister_menu_item(&mut self, plugin_id: &str, id: &str) {
      if let Some(map) = self.menu_items.get_mut(plugin_id) {
         map.remove(id);
         if map.is_empty() {
            self.menu_items.remove(plugin_id);
         }
      }
   }

   pub(super) fn remove_plugin(&mut self, plugin_id: &str) {
      self.badges.remove(plugin_id);
      self.panel_items.remove(plugin_id);
      self.menu_items.remove(plugin_id);
   }

   #[cfg(test)]
   pub(super) fn counts(&self, plugin_id: &str) -> (usize, usize, usize) {
      let badges = self.badges.get(plugin_id).map_or(0, BTreeMap::len);
      let panels = self.panel_items.get(plugin_id).map_or(0, BTreeMap::len);
      let menus = self.menu_items.get(plugin_id).map_or(0, BTreeMap::len);
      (badges, panels, menus)
   }
}

/// Tracks which WASM plugins own CSS or semantic token overrides so revocation
/// notifies `theme_hook` only when overrides were actually cleared.
#[derive(Default)]
pub(super) struct ThemeOwners(Mutex<BTreeMap<String, (bool, bool)>>);

impl ThemeOwners {
   pub(super) fn set_css(&self, plugin_id: &str, css: &str) {
      ThemeEngine::global().set_plugin_css(&wasm_theme_key(plugin_id), css);
      self.update_flag(plugin_id, false, !css.is_empty());
      notify_theme_changed();
   }

   pub(super) fn clear_css(&self, plugin_id: &str) {
      ThemeEngine::global().remove_plugin_css(&wasm_theme_key(plugin_id));
      if self.update_flag(plugin_id, false, false) {
         notify_theme_changed();
      }
   }

   pub(super) fn set_tokens(
      &self,
      plugin_id: &str,
      tokens: BTreeMap<String, phencord_themes::Color>,
   ) {
      let non_empty = !tokens.is_empty();
      ThemeEngine::global().set_plugin_tokens(&wasm_theme_key(plugin_id), tokens);
      self.update_flag(plugin_id, true, non_empty);
      notify_theme_changed();
   }

   pub(super) fn clear_tokens(&self, plugin_id: &str) {
      ThemeEngine::global().remove_plugin_tokens(&wasm_theme_key(plugin_id));
      if self.update_flag(plugin_id, true, false) {
         notify_theme_changed();
      }
   }

   pub(super) fn revoke(&self, plugin_id: &str) {
      let key = wasm_theme_key(plugin_id);
      ThemeEngine::global().remove_plugin_css(&key);
      ThemeEngine::global().remove_plugin_tokens(&key);
      let had = self
         .0
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .remove(plugin_id)
         .is_some_and(|(c, t)| c || t);
      if had {
         notify_theme_changed();
      }
   }

   fn update_flag(&self, plugin_id: &str, is_tokens: bool, next: bool) -> bool {
      let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
      let Some(entry) = map.get_mut(plugin_id) else {
         if next {
            map.insert(
               plugin_id.to_owned(),
               if is_tokens {
                  (false, true)
               } else {
                  (true, false)
               },
            );
         }
         return false;
      };
      let slot = if is_tokens {
         &mut entry.1
      } else {
         &mut entry.0
      };
      let had = *slot;
      *slot = next;
      if !entry.0 && !entry.1 {
         map.remove(plugin_id);
      }
      had
   }
}
