//! Safe conversions between `phencord_sdk::types` and Wasmtime-generated WIT
//! host types.

#![forbid(unsafe_code)]

use phencord_sdk::types as st;

use crate::bindings::phencord::plugin::types as wt;

pub(crate) fn grant_from_wit(value: wt::Grant) -> st::Grant {
   match value {
      wt::Grant::Gateway => st::Grant::Gateway,
      wt::Grant::OutgoingMessage => st::Grant::OutgoingMessage,
      wt::Grant::EditMessage => st::Grant::EditMessage,
      wt::Grant::IncomingMessage => st::Grant::IncomingMessage,
      wt::Grant::DynamicTheme => st::Grant::DynamicTheme,
      wt::Grant::Notifications => st::Grant::Notifications,
      wt::Grant::LocalStore => st::Grant::LocalStore,
      wt::Grant::Sound => st::Grant::Sound,
      wt::Grant::VoiceVolume => st::Grant::VoiceVolume,
      wt::Grant::VoiceCallIdle => st::Grant::VoiceCallIdle,
      wt::Grant::VoiceJoin => st::Grant::VoiceJoin,
      wt::Grant::StreamerMode => st::Grant::StreamerMode,
      wt::Grant::Narrator => st::Grant::Narrator,
      wt::Grant::UiSurface => st::Grant::UiSurface,
      wt::Grant::Time => st::Grant::Time,
   }
}

pub(crate) fn log_level_from_wit(value: wt::LogLevel) -> st::LogLevel {
   match value {
      wt::LogLevel::Trace => st::LogLevel::Trace,
      wt::LogLevel::Debug => st::LogLevel::Debug,
      wt::LogLevel::Info => st::LogLevel::Info,
      wt::LogLevel::Warn => st::LogLevel::Warn,
      wt::LogLevel::Error => st::LogLevel::Error,
   }
}

pub(crate) fn host_error_to_wit(value: st::HostError) -> wt::HostError {
   match value {
      st::HostError::PermissionDenied => wt::HostError::PermissionDenied,
      st::HostError::InvalidArgument => wt::HostError::InvalidArgument,
      st::HostError::LimitExceeded => wt::HostError::LimitExceeded,
      st::HostError::Unavailable => wt::HostError::Unavailable,
      st::HostError::Internal => wt::HostError::Internal,
   }
}

pub(crate) fn ui_surface_from_wit(value: wt::UiSurfaceKind) -> st::UiSurfaceKind {
   match value {
      wt::UiSurfaceKind::UserPanel => st::UiSurfaceKind::UserPanel,
      wt::UiSurfaceKind::MemberList => st::UiSurfaceKind::MemberList,
      wt::UiSurfaceKind::MessageHeader => st::UiSurfaceKind::MessageHeader,
      wt::UiSurfaceKind::UserProfile => st::UiSurfaceKind::UserProfile,
      wt::UiSurfaceKind::ContextMenu => st::UiSurfaceKind::ContextMenu,
   }
}

pub(crate) fn manifest_from_wit(m: wt::PluginManifest) -> st::PluginManifest {
   st::PluginManifest {
      abi_version:      m.abi_version,
      id:               m.id,
      name:             m.name,
      version:          m.version,
      description:      m.description,
      authors:          m.authors,
      tags:             m.tags,
      default_enabled:  m.default_enabled,
      requires_restart: m.requires_restart,
      dependencies:     m.dependencies,
      needs:            m.needs.into_iter().map(grant_from_wit).collect(),
      settings:         m.settings.into_iter().map(setting_def_from_wit).collect(),
   }
}

fn setting_def_from_wit(def: wt::SettingDef) -> st::SettingDef {
   let kind = match def.kind {
      wt::SettingKind::BoolVal(v) => st::SettingKind::Bool(v),
      wt::SettingKind::SelectVal(spec) => {
         st::SettingKind::Select(st::SelectSpec {
            default_val: spec.default_val,
            options:     spec
               .options
               .into_iter()
               .map(|c| {
                  st::SelectChoice {
                     label: c.label,
                     value: c.value,
                  }
               })
               .collect(),
         })
      },
      wt::SettingKind::StringVal(spec) => {
         st::SettingKind::String(st::StringSpec {
            default_val: spec.default_val,
            placeholder: spec.placeholder,
         })
      },
      wt::SettingKind::NumberVal(range) => {
         st::SettingKind::Number(st::NumberRange {
            default_val: range.default_val,
            min:         range.min,
            max:         range.max,
            step:        range.step,
            unit:        range.unit,
         })
      },
   };
   st::SettingDef {
      key: def.key,
      label: def.label,
      description: def.description,
      kind,
      requires_restart: def.requires_restart,
   }
}

pub(crate) fn setting_value_to_wit(value: &st::SettingValue) -> wt::SettingValue {
   match value {
      st::SettingValue::Bool(v) => wt::SettingValue::BoolVal(*v),
      st::SettingValue::String(s) => wt::SettingValue::StringVal(s.clone()),
      st::SettingValue::Number(n) => wt::SettingValue::NumberVal(*n),
   }
}

pub(crate) fn verdict_from_wit(verdict: wt::Verdict) -> st::Verdict {
   match verdict {
      wt::Verdict::Pass => st::Verdict::Pass,
      wt::Verdict::Modified(s) => st::Verdict::Modified(s),
      wt::Verdict::Block => st::Verdict::Block,
   }
}

pub(crate) fn gateway_event_to_wit(event: &st::GatewayEvent) -> wt::GatewayEvent {
   wt::GatewayEvent {
      name:            event.name.clone(),
      payload_json:    event.payload_json.clone(),
      current_user_id: event.current_user_id.clone(),
   }
}

pub(crate) fn voice_event_to_wit(event: &st::VoiceEvent) -> wt::VoiceEvent {
   match event {
      st::VoiceEvent::SoundPlay(ev) => {
         wt::VoiceEvent::SoundPlay(wt::SoundPlayEvent {
            name:        ev.name.clone(),
            volume:      ev.volume,
            is_ringtone: ev.is_ringtone,
            channel_id:  ev.channel_id.clone(),
            message_id:  ev.message_id.clone(),
         })
      },
      st::VoiceEvent::VoiceJoin(ev) => {
         wt::VoiceEvent::VoiceJoin(wt::VoiceJoinCheck {
            channel_id: ev.channel_id.clone(),
            now_ms:     ev.now_ms,
         })
      },
      st::VoiceEvent::VoiceVolume(vol) => wt::VoiceEvent::VoiceVolume(*vol),
   }
}

pub(crate) fn voice_decision_from_wit(decision: wt::VoiceDecision) -> st::VoiceDecision {
   match decision {
      wt::VoiceDecision::Pass => st::VoiceDecision::Pass,
      wt::VoiceDecision::Sound(s) => {
         st::VoiceDecision::Sound(st::SoundDecision {
            rename_to: s.rename_to,
            volume:    s.volume,
            mute:      s.mute,
         })
      },
      wt::VoiceDecision::AllowJoin(allow) => st::VoiceDecision::AllowJoin(allow),
      wt::VoiceDecision::Volume(vol) => st::VoiceDecision::Volume(vol),
   }
}

pub(crate) fn ui_action_to_wit(action: &st::UiActionEvent) -> wt::UiActionEvent {
   wt::UiActionEvent {
      action_id:    action.action_id.clone(),
      target_id:    action.target_id.clone(),
      payload_json: action.payload_json.clone(),
   }
}

pub(crate) fn narrator_utterance_from_wit(u: wt::NarratorUtterance) -> st::NarratorUtterance {
   st::NarratorUtterance {
      text:   u.text,
      voice:  u.voice,
      volume: u.volume,
      rate:   u.rate,
   }
}

pub(crate) fn ui_badge_from_wit(badge: wt::UiBadge) -> st::UiBadge {
   st::UiBadge {
      id:        badge.id,
      target_id: badge.target_id,
      surface:   ui_surface_from_wit(badge.surface),
      text:      badge.text,
      tooltip:   badge.tooltip,
      color_hex: badge.color_hex,
   }
}

pub(crate) fn ui_panel_item_from_wit(item: wt::UiPanelItem) -> st::UiPanelItem {
   st::UiPanelItem {
      id:        item.id,
      title:     item.title,
      subtitle:  item.subtitle,
      action_id: item.action_id,
   }
}

pub(crate) fn ui_menu_item_from_wit(item: wt::UiMenuItem) -> st::UiMenuItem {
   st::UiMenuItem {
      id:        item.id,
      menu_kind: item.menu_kind,
      label:     item.label,
      action_id: item.action_id,
   }
}

pub(crate) fn theme_token_from_wit(token: wt::ThemeToken) -> st::ThemeToken {
   st::ThemeToken {
      name:     token.name,
      rgba_hex: token.rgba_hex,
   }
}
