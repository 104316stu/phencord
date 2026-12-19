//! Pure-safe bridge adapting `phencord_sdk::Plugin` to generated `wit-bindgen`
//! bindings.

#![forbid(unsafe_code)]

use std::cell::RefCell;

use super::bindings::{
   GatewayEvent,
   PluginManifest,
   SettingValue,
   UiActionEvent,
   Verdict,
   VoiceDecision,
   VoiceEvent,
   phencord::{
      plugin as wit_host,
      plugin::types as wt,
   },
};
use crate::{
   context::Cx,
   plugin::{
      CachedPlugin,
      HostApi,
      Plugin,
      PluginError,
   },
   settings::SettingReader,
   types,
};

/// Zero-sized host adapter forwarding SDK trait calls to imported WIT
/// functions.
pub struct WasmHostApi;

impl SettingReader for WasmHostApi {
   fn get_bool(&self, key: &str) -> Option<bool> {
      wit_host::host_settings::get_bool(key)
   }

   fn get_string(&self, key: &str) -> Option<String> {
      wit_host::host_settings::get_string(key)
   }

   fn get_number(&self, key: &str) -> Option<f64> {
      wit_host::host_settings::get_number(key)
   }
}

impl HostApi for WasmHostApi {
   fn log(&mut self, level: types::LogLevel, message: &str) {
      wit_host::host_log::log(level.into(), message);
   }

   fn now_ms(&mut self) -> Result<u64, types::HostError> {
      wit_host::host_time::now_ms().map_err(Into::into)
   }

   fn unix_ms(&mut self) -> Result<u64, types::HostError> {
      wit_host::host_time::unix_ms().map_err(Into::into)
   }

   fn store_get(&mut self, key: &str) -> Result<Option<String>, types::HostError> {
      wit_host::host_store::get(key).map_err(Into::into)
   }

   fn store_set(&mut self, key: &str, value: &str) -> Result<(), types::HostError> {
      wit_host::host_store::set(key, value).map_err(Into::into)
   }

   fn store_remove(&mut self, key: &str) -> Result<(), types::HostError> {
      wit_host::host_store::remove(key).map_err(Into::into)
   }

   fn store_clear(&mut self) -> Result<(), types::HostError> {
      wit_host::host_store::clear().map_err(Into::into)
   }

   fn current_user_id(&mut self) -> Result<Option<String>, types::HostError> {
      wit_host::host_gateway::current_user_id().map_err(Into::into)
   }

   fn is_own_account(&mut self, user_id: &str) -> Result<bool, types::HostError> {
      wit_host::host_gateway::is_own_account(user_id).map_err(Into::into)
   }

   fn is_foreign_user(&mut self, user_id: &str) -> Result<bool, types::HostError> {
      wit_host::host_gateway::is_foreign_user(user_id).map_err(Into::into)
   }

   fn active_channel_id(&mut self) -> Result<Option<String>, types::HostError> {
      wit_host::host_messages::active_channel_id().map_err(Into::into)
   }

   fn active_guild_id(&mut self) -> Result<Option<String>, types::HostError> {
      wit_host::host_messages::active_guild_id().map_err(Into::into)
   }

   fn emit_local_notice(&mut self, channel_id: &str, body: &str) -> Result<(), types::HostError> {
      wit_host::host_messages::emit_local_notice(channel_id, body).map_err(Into::into)
   }

   fn set_call_idle_policy(
      &mut self,
      suppress_dm_disconnect: bool,
      suppress_afk_move: bool,
   ) -> Result<(), types::HostError> {
      wit_host::host_voice::set_call_idle_policy(suppress_dm_disconnect, suppress_afk_move)
         .map_err(Into::into)
   }

   fn set_notification_volume_scale(&mut self, scale: Option<f32>) -> Result<(), types::HostError> {
      wit_host::host_voice::set_notification_volume_scale(scale).map_err(Into::into)
   }

   fn set_volume_boost(&mut self, multiplier: Option<f64>) -> Result<(), types::HostError> {
      wit_host::host_voice::set_volume_boost(multiplier).map_err(Into::into)
   }

   fn os_double_click_ms(&mut self) -> Result<Option<u64>, types::HostError> {
      wit_host::host_voice::os_double_click_ms().map_err(Into::into)
   }

   fn request_streamer_mode(&mut self, enable: bool) -> Result<(), types::HostError> {
      wit_host::host_voice::request_streamer_mode(enable).map_err(Into::into)
   }

   fn narrator_speak(
      &mut self,
      utterance: &types::NarratorUtterance,
   ) -> Result<(), types::HostError> {
      let converted = wt::NarratorUtterance {
         text:   utterance.text.clone(),
         voice:  utterance.voice.clone(),
         volume: utterance.volume,
         rate:   utterance.rate,
      };
      wit_host::host_voice::narrator_speak(&converted).map_err(Into::into)
   }

   fn narrator_stop(&mut self) -> Result<(), types::HostError> {
      wit_host::host_voice::narrator_stop().map_err(Into::into)
   }

   fn show_toast(&mut self, title: &str, body: &str) -> Result<(), types::HostError> {
      wit_host::host_ui::show_toast(title, body).map_err(Into::into)
   }

   fn upsert_badge(&mut self, badge: &types::UiBadge) -> Result<(), types::HostError> {
      let converted = wt::UiBadge {
         id:        badge.id.clone(),
         target_id: badge.target_id.clone(),
         surface:   badge.surface.into(),
         text:      badge.text.clone(),
         tooltip:   badge.tooltip.clone(),
         color_hex: badge.color_hex.clone(),
      };
      wit_host::host_ui::upsert_badge(&converted).map_err(Into::into)
   }

   fn remove_badge(&mut self, id: &str) -> Result<(), types::HostError> {
      wit_host::host_ui::remove_badge(id).map_err(Into::into)
   }

   fn upsert_panel_item(&mut self, item: &types::UiPanelItem) -> Result<(), types::HostError> {
      let converted = wt::UiPanelItem {
         id:        item.id.clone(),
         title:     item.title.clone(),
         subtitle:  item.subtitle.clone(),
         action_id: item.action_id.clone(),
      };
      wit_host::host_ui::upsert_panel_item(&converted).map_err(Into::into)
   }

   fn remove_panel_item(&mut self, id: &str) -> Result<(), types::HostError> {
      wit_host::host_ui::remove_panel_item(id).map_err(Into::into)
   }

   fn register_menu_item(&mut self, item: &types::UiMenuItem) -> Result<(), types::HostError> {
      let converted = wt::UiMenuItem {
         id:        item.id.clone(),
         menu_kind: item.menu_kind.clone(),
         label:     item.label.clone(),
         action_id: item.action_id.clone(),
      };
      wit_host::host_ui::register_menu_item(&converted).map_err(Into::into)
   }

   fn unregister_menu_item(&mut self, id: &str) -> Result<(), types::HostError> {
      wit_host::host_ui::unregister_menu_item(id).map_err(Into::into)
   }

   fn set_css(&mut self, css: &str) -> Result<(), types::HostError> {
      wit_host::host_ui::set_css(css).map_err(Into::into)
   }

   fn clear_css(&mut self) -> Result<(), types::HostError> {
      wit_host::host_ui::clear_css().map_err(Into::into)
   }

   fn set_semantic_tokens(&mut self, tokens: &[types::ThemeToken]) -> Result<(), types::HostError> {
      let converted: Vec<wt::ThemeToken> = tokens
         .iter()
         .map(|t| {
            wt::ThemeToken {
               name:     t.name.clone(),
               rgba_hex: t.rgba_hex.clone(),
            }
         })
         .collect();
      wit_host::host_ui::set_semantic_tokens(&converted).map_err(Into::into)
   }

   fn clear_semantic_tokens(&mut self) -> Result<(), types::HostError> {
      wit_host::host_ui::clear_semantic_tokens().map_err(Into::into)
   }

   fn request_refresh(&mut self) -> Result<(), types::HostError> {
      wit_host::host_ui::request_refresh().map_err(Into::into)
   }
}

fn with_plugin<P, R>(
   slot: &RefCell<Option<CachedPlugin<P>>>,
   default: R,
   f: impl FnOnce(&mut P, &mut Cx<'_, P::Settings>) -> R,
) -> R
where
   P: Plugin,
{
   let Ok(mut guard) = slot.try_borrow_mut() else {
      return default;
   };
   let Some(state) = guard.as_mut() else {
      return default;
   };
   let mut host = WasmHostApi;
   state.with_cx(&mut host, f)
}

pub fn bridge_manifest<P: Plugin>() -> PluginManifest {
   P::manifest().into()
}

pub fn bridge_enable<P: Plugin + Default>(
   slot: &RefCell<Option<CachedPlugin<P>>>,
) -> Result<(), String> {
   let mut guard = slot
      .try_borrow_mut()
      .map_err(|_| "re-entrant enable call".to_owned())?;
   let mut host = WasmHostApi;
   let cached = CachedPlugin::enable(P::default(), &mut host).map_err(PluginError::into_inner)?;
   *guard = Some(cached);
   Ok(())
}

pub fn bridge_disable<P: Plugin>(slot: &RefCell<Option<CachedPlugin<P>>>) {
   let Ok(mut guard) = slot.try_borrow_mut() else {
      return;
   };
   if let Some(state) = guard.take() {
      let mut host = WasmHostApi;
      state.disable(&mut host);
   }
}

pub fn bridge_on_setting_changed<P: Plugin>(
   slot: &RefCell<Option<CachedPlugin<P>>>,
   key: String,
   value: SettingValue,
) {
   let Ok(mut guard) = slot.try_borrow_mut() else {
      return;
   };
   let Some(state) = guard.as_mut() else {
      return;
   };
   let val = value.into();
   let mut host = WasmHostApi;
   state.with_reloaded_cx(&mut host, |plugin, cx| {
      plugin.on_setting_changed(cx, &key, &val);
   });
}

pub fn bridge_on_gateway_event<P: Plugin>(
   slot: &RefCell<Option<CachedPlugin<P>>>,
   event: GatewayEvent,
) {
   let ev = event.into();
   with_plugin(slot, (), |plugin, cx| {
      plugin.on_gateway_event(cx, &ev);
   });
}

pub fn bridge_on_outgoing_message<P: Plugin>(
   slot: &RefCell<Option<CachedPlugin<P>>>,
   payload_json: String,
) -> Verdict {
   with_plugin(slot, Verdict::Pass, |plugin, cx| {
      plugin.on_outgoing_message(cx, &payload_json).into()
   })
}

pub fn bridge_on_edit_message<P: Plugin>(
   slot: &RefCell<Option<CachedPlugin<P>>>,
   content: String,
) -> Verdict {
   with_plugin(slot, Verdict::Pass, |plugin, cx| {
      plugin.on_edit_message(cx, &content).into()
   })
}

pub fn bridge_on_incoming_message<P: Plugin>(
   slot: &RefCell<Option<CachedPlugin<P>>>,
   payload_json: String,
) -> Verdict {
   with_plugin(slot, Verdict::Pass, |plugin, cx| {
      plugin.on_incoming_message(cx, &payload_json).into()
   })
}

pub fn bridge_on_voice_event<P: Plugin>(
   slot: &RefCell<Option<CachedPlugin<P>>>,
   event: VoiceEvent,
) -> VoiceDecision {
   let ev = event.into();
   with_plugin(slot, VoiceDecision::Pass, |plugin, cx| {
      plugin.on_voice_event(cx, &ev).into()
   })
}

pub fn bridge_on_ui_action<P: Plugin>(
   slot: &RefCell<Option<CachedPlugin<P>>>,
   action: UiActionEvent,
) {
   let ev = action.into();
   with_plugin(slot, (), |plugin, cx| {
      plugin.on_ui_action(cx, &ev);
   });
}

pub fn bridge_on_tick<P: Plugin>(slot: &RefCell<Option<CachedPlugin<P>>>, now_ms: u64) {
   with_plugin(slot, (), |plugin, cx| {
      plugin.on_tick(cx, now_ms);
   });
}

/// Exports a [`Plugin`] implementation as a WebAssembly Component world guest.
#[macro_export]
macro_rules! export_plugin {
    ($plugin_ty:ty) => {
        ::std::thread_local! {
            static __PHENCORD_PLUGIN_STATE: ::core::cell::RefCell<
                ::core::option::Option<$crate::plugin::CachedPlugin<$plugin_ty>>,
            > = const { ::core::cell::RefCell::new(::core::option::Option::None) };
        }

        struct __PhencordPluginGuest;

        impl $crate::wit_abi::Guest for __PhencordPluginGuest {
            fn manifest() -> $crate::wit_abi::PluginManifest {
                $crate::wit_abi::bridge_manifest::<$plugin_ty>()
            }

            fn enable() -> ::core::result::Result<(), ::std::string::String> {
                __PHENCORD_PLUGIN_STATE.with(|slot| $crate::wit_abi::bridge_enable(slot))
            }

            fn disable() {
                __PHENCORD_PLUGIN_STATE.with(|slot| $crate::wit_abi::bridge_disable(slot))
            }

            fn on_setting_changed(
                key: ::std::string::String,
                value: $crate::wit_abi::SettingValue,
            ) {
                __PHENCORD_PLUGIN_STATE
                    .with(|slot| $crate::wit_abi::bridge_on_setting_changed(slot, key, value))
            }

            fn on_gateway_event(event: $crate::wit_abi::GatewayEvent) {
                __PHENCORD_PLUGIN_STATE
                    .with(|slot| $crate::wit_abi::bridge_on_gateway_event(slot, event))
            }

            fn on_outgoing_message(
                payload_json: ::std::string::String,
            ) -> $crate::wit_abi::Verdict {
                __PHENCORD_PLUGIN_STATE
                    .with(|slot| $crate::wit_abi::bridge_on_outgoing_message(slot, payload_json))
            }

            fn on_edit_message(content: ::std::string::String) -> $crate::wit_abi::Verdict {
                __PHENCORD_PLUGIN_STATE
                    .with(|slot| $crate::wit_abi::bridge_on_edit_message(slot, content))
            }

            fn on_incoming_message(
                payload_json: ::std::string::String,
            ) -> $crate::wit_abi::Verdict {
                __PHENCORD_PLUGIN_STATE
                    .with(|slot| $crate::wit_abi::bridge_on_incoming_message(slot, payload_json))
            }

            fn on_voice_event(
                event: $crate::wit_abi::VoiceEvent,
            ) -> $crate::wit_abi::VoiceDecision {
                __PHENCORD_PLUGIN_STATE
                    .with(|slot| $crate::wit_abi::bridge_on_voice_event(slot, event))
            }

            fn on_ui_action(action: $crate::wit_abi::UiActionEvent) {
                __PHENCORD_PLUGIN_STATE
                    .with(|slot| $crate::wit_abi::bridge_on_ui_action(slot, action))
            }

            fn on_tick(now_ms: u64) {
                __PHENCORD_PLUGIN_STATE.with(|slot| $crate::wit_abi::bridge_on_tick(slot, now_ms))
            }
        }

        $crate::wit_abi::__export_phencord_plugin!(
            __PhencordPluginGuest with_types_in $crate::wit_abi::bindings
        );
    };
}
