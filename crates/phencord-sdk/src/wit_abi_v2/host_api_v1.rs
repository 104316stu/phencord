//! Pure-safe v0.1 `SettingReader` and `HostApi` adapters for `WasmHostApiV2`.

#![forbid(unsafe_code)]

use super::{
   WasmHostApiV2,
   wh_v1,
   wt1,
};
use crate::{
   plugin::HostApi,
   settings::SettingReader,
   types,
};

impl SettingReader for WasmHostApiV2 {
   fn get_bool(&self, key: &str) -> Option<bool> {
      wh_v1::host_settings::get_bool(key)
   }

   fn get_string(&self, key: &str) -> Option<String> {
      wh_v1::host_settings::get_string(key)
   }

   fn get_number(&self, key: &str) -> Option<f64> {
      wh_v1::host_settings::get_number(key)
   }
}

impl HostApi for WasmHostApiV2 {
   fn log(&mut self, level: types::LogLevel, message: &str) {
      wh_v1::host_log::log(level.into(), message);
   }
   fn now_ms(&mut self) -> Result<u64, types::HostError> {
      wh_v1::host_time::now_ms().map_err(Into::into)
   }
   fn unix_ms(&mut self) -> Result<u64, types::HostError> {
      wh_v1::host_time::unix_ms().map_err(Into::into)
   }
   fn store_get(&mut self, key: &str) -> Result<Option<String>, types::HostError> {
      wh_v1::host_store::get(key).map_err(Into::into)
   }
   fn store_set(&mut self, key: &str, value: &str) -> Result<(), types::HostError> {
      wh_v1::host_store::set(key, value).map_err(Into::into)
   }
   fn store_remove(&mut self, key: &str) -> Result<(), types::HostError> {
      wh_v1::host_store::remove(key).map_err(Into::into)
   }
   fn store_clear(&mut self) -> Result<(), types::HostError> {
      wh_v1::host_store::clear().map_err(Into::into)
   }
   fn current_user_id(&mut self) -> Result<Option<String>, types::HostError> {
      wh_v1::host_gateway::current_user_id().map_err(Into::into)
   }
   fn is_own_account(&mut self, user_id: &str) -> Result<bool, types::HostError> {
      wh_v1::host_gateway::is_own_account(user_id).map_err(Into::into)
   }
   fn is_foreign_user(&mut self, user_id: &str) -> Result<bool, types::HostError> {
      wh_v1::host_gateway::is_foreign_user(user_id).map_err(Into::into)
   }
   fn active_channel_id(&mut self) -> Result<Option<String>, types::HostError> {
      wh_v1::host_messages::active_channel_id().map_err(Into::into)
   }
   fn active_guild_id(&mut self) -> Result<Option<String>, types::HostError> {
      wh_v1::host_messages::active_guild_id().map_err(Into::into)
   }
   fn emit_local_notice(&mut self, channel_id: &str, body: &str) -> Result<(), types::HostError> {
      wh_v1::host_messages::emit_local_notice(channel_id, body).map_err(Into::into)
   }
   fn set_call_idle_policy(
      &mut self,
      suppress_dm_disconnect: bool,
      suppress_afk_move: bool,
   ) -> Result<(), types::HostError> {
      wh_v1::host_voice::set_call_idle_policy(suppress_dm_disconnect, suppress_afk_move)
         .map_err(Into::into)
   }
   fn set_notification_volume_scale(&mut self, scale: Option<f32>) -> Result<(), types::HostError> {
      wh_v1::host_voice::set_notification_volume_scale(scale).map_err(Into::into)
   }
   fn set_volume_boost(&mut self, multiplier: Option<f64>) -> Result<(), types::HostError> {
      wh_v1::host_voice::set_volume_boost(multiplier).map_err(Into::into)
   }
   fn os_double_click_ms(&mut self) -> Result<Option<u64>, types::HostError> {
      wh_v1::host_voice::os_double_click_ms().map_err(Into::into)
   }
   fn request_streamer_mode(&mut self, enable: bool) -> Result<(), types::HostError> {
      wh_v1::host_voice::request_streamer_mode(enable).map_err(Into::into)
   }
   fn narrator_speak(
      &mut self,
      utterance: &types::NarratorUtterance,
   ) -> Result<(), types::HostError> {
      let converted = wt1::NarratorUtterance {
         text:   utterance.text.clone(),
         voice:  utterance.voice.clone(),
         volume: utterance.volume,
         rate:   utterance.rate,
      };
      wh_v1::host_voice::narrator_speak(&converted).map_err(Into::into)
   }
   fn narrator_stop(&mut self) -> Result<(), types::HostError> {
      wh_v1::host_voice::narrator_stop().map_err(Into::into)
   }
   fn show_toast(&mut self, title: &str, body: &str) -> Result<(), types::HostError> {
      wh_v1::host_ui::show_toast(title, body).map_err(Into::into)
   }
   fn upsert_badge(&mut self, badge: &types::UiBadge) -> Result<(), types::HostError> {
      let converted = wt1::UiBadge {
         id:        badge.id.clone(),
         target_id: badge.target_id.clone(),
         surface:   badge.surface.into(),
         text:      badge.text.clone(),
         tooltip:   badge.tooltip.clone(),
         color_hex: badge.color_hex.clone(),
      };
      wh_v1::host_ui::upsert_badge(&converted).map_err(Into::into)
   }
   fn remove_badge(&mut self, id: &str) -> Result<(), types::HostError> {
      wh_v1::host_ui::remove_badge(id).map_err(Into::into)
   }
   fn upsert_panel_item(&mut self, item: &types::UiPanelItem) -> Result<(), types::HostError> {
      let converted = wt1::UiPanelItem {
         id:        item.id.clone(),
         title:     item.title.clone(),
         subtitle:  item.subtitle.clone(),
         action_id: item.action_id.clone(),
      };
      wh_v1::host_ui::upsert_panel_item(&converted).map_err(Into::into)
   }
   fn remove_panel_item(&mut self, id: &str) -> Result<(), types::HostError> {
      wh_v1::host_ui::remove_panel_item(id).map_err(Into::into)
   }
   fn register_menu_item(&mut self, item: &types::UiMenuItem) -> Result<(), types::HostError> {
      let converted = wt1::UiMenuItem {
         id:        item.id.clone(),
         menu_kind: item.menu_kind.clone(),
         label:     item.label.clone(),
         action_id: item.action_id.clone(),
      };
      wh_v1::host_ui::register_menu_item(&converted).map_err(Into::into)
   }
   fn unregister_menu_item(&mut self, id: &str) -> Result<(), types::HostError> {
      wh_v1::host_ui::unregister_menu_item(id).map_err(Into::into)
   }
   fn set_css(&mut self, css: &str) -> Result<(), types::HostError> {
      wh_v1::host_ui::set_css(css).map_err(Into::into)
   }
   fn clear_css(&mut self) -> Result<(), types::HostError> {
      wh_v1::host_ui::clear_css().map_err(Into::into)
   }
   fn set_semantic_tokens(&mut self, tokens: &[types::ThemeToken]) -> Result<(), types::HostError> {
      let converted: Vec<wt1::ThemeToken> = tokens
         .iter()
         .map(|t| {
            wt1::ThemeToken {
               name:     t.name.clone(),
               rgba_hex: t.rgba_hex.clone(),
            }
         })
         .collect();
      wh_v1::host_ui::set_semantic_tokens(&converted).map_err(Into::into)
   }
   fn clear_semantic_tokens(&mut self) -> Result<(), types::HostError> {
      wh_v1::host_ui::clear_semantic_tokens().map_err(Into::into)
   }
   fn request_refresh(&mut self) -> Result<(), types::HostError> {
      wh_v1::host_ui::request_refresh().map_err(Into::into)
   }
}
