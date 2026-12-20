//! Pure-safe conversions between SDK v0.1 types and `phencord-sdk-abi-v2`
//! bindings.

#![forbid(unsafe_code)]

use phencord_sdk_abi_v2::bindings_v2::phencord::plugin0_1_0::types as wt;

use crate::types;

impl From<types::Grant> for wt::Grant {
   fn from(value: types::Grant) -> Self {
      match value {
         types::Grant::Gateway => Self::Gateway,
         types::Grant::OutgoingMessage => Self::OutgoingMessage,
         types::Grant::EditMessage => Self::EditMessage,
         types::Grant::IncomingMessage => Self::IncomingMessage,
         types::Grant::DynamicTheme => Self::DynamicTheme,
         types::Grant::Notifications => Self::Notifications,
         types::Grant::LocalStore => Self::LocalStore,
         types::Grant::Sound => Self::Sound,
         types::Grant::VoiceVolume => Self::VoiceVolume,
         types::Grant::VoiceCallIdle => Self::VoiceCallIdle,
         types::Grant::VoiceJoin => Self::VoiceJoin,
         types::Grant::StreamerMode => Self::StreamerMode,
         types::Grant::Narrator => Self::Narrator,
         types::Grant::UiSurface => Self::UiSurface,
         types::Grant::Time => Self::Time,
      }
   }
}

impl From<types::LogLevel> for wt::LogLevel {
   fn from(value: types::LogLevel) -> Self {
      match value {
         types::LogLevel::Trace => Self::Trace,
         types::LogLevel::Debug => Self::Debug,
         types::LogLevel::Info => Self::Info,
         types::LogLevel::Warn => Self::Warn,
         types::LogLevel::Error => Self::Error,
      }
   }
}

impl From<wt::HostError> for types::HostError {
   fn from(value: wt::HostError) -> Self {
      match value {
         wt::HostError::PermissionDenied => Self::PermissionDenied,
         wt::HostError::InvalidArgument => Self::InvalidArgument,
         wt::HostError::LimitExceeded => Self::LimitExceeded,
         wt::HostError::Unavailable => Self::Unavailable,
         wt::HostError::Internal => Self::Internal,
      }
   }
}

impl From<types::UiSurfaceKind> for wt::UiSurfaceKind {
   fn from(value: types::UiSurfaceKind) -> Self {
      match value {
         types::UiSurfaceKind::UserPanel => Self::UserPanel,
         types::UiSurfaceKind::MemberList => Self::MemberList,
         types::UiSurfaceKind::MessageHeader => Self::MessageHeader,
         types::UiSurfaceKind::UserProfile => Self::UserProfile,
         types::UiSurfaceKind::ContextMenu => Self::ContextMenu,
      }
   }
}

impl From<types::SettingDef> for wt::SettingDef {
   fn from(def: types::SettingDef) -> Self {
      let kind = match def.kind {
         types::SettingKind::Bool(v) => wt::SettingKind::BoolVal(v),
         types::SettingKind::Select(spec) => {
            wt::SettingKind::SelectVal(wt::SelectSpec {
               default_val: spec.default_val,
               options:     spec
                  .options
                  .into_iter()
                  .map(|c| {
                     wt::SelectChoice {
                        label: c.label,
                        value: c.value,
                     }
                  })
                  .collect(),
            })
         },
         types::SettingKind::String(spec) => {
            wt::SettingKind::StringVal(wt::StringSpec {
               default_val: spec.default_val,
               placeholder: spec.placeholder,
            })
         },
         types::SettingKind::Number(range) => {
            wt::SettingKind::NumberVal(wt::NumberRange {
               default_val: range.default_val,
               min:         range.min,
               max:         range.max,
               step:        range.step,
               unit:        range.unit,
            })
         },
      };
      Self {
         key: def.key,
         label: def.label,
         description: def.description,
         kind,
         requires_restart: def.requires_restart,
      }
   }
}

impl From<types::PluginManifest> for wt::PluginManifest {
   fn from(m: types::PluginManifest) -> Self {
      Self {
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
         needs:            m.needs.into_iter().map(Into::into).collect(),
         settings:         m.settings.into_iter().map(Into::into).collect(),
      }
   }
}

impl From<wt::SettingValue> for types::SettingValue {
   fn from(value: wt::SettingValue) -> Self {
      match value {
         wt::SettingValue::BoolVal(v) => Self::Bool(v),
         wt::SettingValue::StringVal(v) => Self::String(v),
         wt::SettingValue::NumberVal(v) => Self::Number(v),
      }
   }
}

impl From<types::Verdict> for wt::Verdict {
   fn from(value: types::Verdict) -> Self {
      match value {
         types::Verdict::Pass => Self::Pass,
         types::Verdict::Modified(s) => Self::Modified(s),
         types::Verdict::Block => Self::Block,
      }
   }
}

impl From<wt::GatewayEvent> for types::GatewayEvent {
   fn from(event: wt::GatewayEvent) -> Self {
      Self {
         name:            event.name,
         payload_json:    event.payload_json,
         current_user_id: event.current_user_id,
      }
   }
}

impl From<wt::VoiceEvent> for types::VoiceEvent {
   fn from(event: wt::VoiceEvent) -> Self {
      match event {
         wt::VoiceEvent::SoundPlay(ev) => {
            Self::SoundPlay(types::SoundPlayEvent {
               name:        ev.name,
               volume:      ev.volume,
               is_ringtone: ev.is_ringtone,
               channel_id:  ev.channel_id,
               message_id:  ev.message_id,
            })
         },
         wt::VoiceEvent::VoiceJoin(ev) => {
            Self::VoiceJoin(types::VoiceJoinCheck {
               channel_id: ev.channel_id,
               now_ms:     ev.now_ms,
            })
         },
         wt::VoiceEvent::VoiceVolume(vol) => Self::VoiceVolume(vol),
      }
   }
}

impl From<types::VoiceDecision> for wt::VoiceDecision {
   fn from(decision: types::VoiceDecision) -> Self {
      match decision {
         types::VoiceDecision::Pass => Self::Pass,
         types::VoiceDecision::Sound(s) => {
            Self::Sound(wt::SoundDecision {
               rename_to: s.rename_to,
               volume:    s.volume,
               mute:      s.mute,
            })
         },
         types::VoiceDecision::AllowJoin(allow) => Self::AllowJoin(allow),
         types::VoiceDecision::Volume(vol) => Self::Volume(vol),
      }
   }
}

impl From<wt::UiActionEvent> for types::UiActionEvent {
   fn from(action: wt::UiActionEvent) -> Self {
      Self {
         action_id:    action.action_id,
         target_id:    action.target_id,
         payload_json: action.payload_json,
      }
   }
}
