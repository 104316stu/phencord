//! Pure-data manifest, capability, setting, event, and decision types for
//! Phencord plugins.

#![forbid(unsafe_code)]

use serde::{
   Deserialize,
   Serialize,
};
use thiserror::Error;

/// Current Phencord WASM plugin ABI version.
pub const ABI_VERSION: u32 = 1;

/// Official Vencord 21-tag taxonomy used by `Filter by Tags` in the Plugins UI.
pub const ALL_PLUGIN_TAGS: &[&str] = &[
   "Utility",
   "Appearance",
   "Chat",
   "Customisation",
   "Servers",
   "Media",
   "Emotes",
   "Notifications",
   "Shortcuts",
   "Voice",
   "Developers",
   "Friends",
   "Activity",
   "Roles",
   "Privacy",
   "Organisation",
   "Fun",
   "Accessibility",
   "Commands",
   "Console",
   "Reactions",
];

/// Fine-grained capabilities a plugin declares in `manifest.needs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Grant {
   Gateway,
   OutgoingMessage,
   EditMessage,
   IncomingMessage,
   DynamicTheme,
   Notifications,
   LocalStore,
   Sound,
   VoiceVolume,
   VoiceCallIdle,
   VoiceJoin,
   StreamerMode,
   Narrator,
   UiSurface,
   Time,
}

impl Grant {
   /// All supported grants in canonical declaration order.
   pub const ALL: &'static [Self] = &[
      Self::Gateway,
      Self::OutgoingMessage,
      Self::EditMessage,
      Self::IncomingMessage,
      Self::DynamicTheme,
      Self::Notifications,
      Self::LocalStore,
      Self::Sound,
      Self::VoiceVolume,
      Self::VoiceCallIdle,
      Self::VoiceJoin,
      Self::StreamerMode,
      Self::Narrator,
      Self::UiSurface,
      Self::Time,
   ];

   /// Canonical kebab-case identifier matching the WIT `grant` enum.
   pub const fn as_str(self) -> &'static str {
      match self {
         Self::Gateway => "gateway",
         Self::OutgoingMessage => "outgoing-message",
         Self::EditMessage => "edit-message",
         Self::IncomingMessage => "incoming-message",
         Self::DynamicTheme => "dynamic-theme",
         Self::Notifications => "notifications",
         Self::LocalStore => "local-store",
         Self::Sound => "sound",
         Self::VoiceVolume => "voice-volume",
         Self::VoiceCallIdle => "voice-call-idle",
         Self::VoiceJoin => "voice-join",
         Self::StreamerMode => "streamer-mode",
         Self::Narrator => "narrator",
         Self::UiSurface => "ui-surface",
         Self::Time => "time",
      }
   }

   /// Parses either a kebab-case WIT name (`"voice-call-idle"`) or PascalCase
   /// variant name (`"VoiceCallIdle"`).
   pub fn parse_name(name: &str) -> Option<Self> {
      match name {
         "gateway" | "Gateway" => Some(Self::Gateway),
         "outgoing-message" | "OutgoingMessage" => Some(Self::OutgoingMessage),
         "edit-message" | "EditMessage" => Some(Self::EditMessage),
         "incoming-message" | "IncomingMessage" => Some(Self::IncomingMessage),
         "dynamic-theme" | "DynamicTheme" => Some(Self::DynamicTheme),
         "notifications" | "Notifications" => Some(Self::Notifications),
         "local-store" | "LocalStore" => Some(Self::LocalStore),
         "sound" | "Sound" => Some(Self::Sound),
         "voice-volume" | "VoiceVolume" => Some(Self::VoiceVolume),
         "voice-call-idle" | "VoiceCallIdle" => Some(Self::VoiceCallIdle),
         "voice-join" | "VoiceJoin" => Some(Self::VoiceJoin),
         "streamer-mode" | "StreamerMode" => Some(Self::StreamerMode),
         "narrator" | "Narrator" => Some(Self::Narrator),
         "ui-surface" | "UiSurface" => Some(Self::UiSurface),
         "time" | "Time" => Some(Self::Time),
         _ => None,
      }
   }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LogLevel {
   Trace,
   Debug,
   Info,
   Warn,
   Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Error)]
#[serde(rename_all = "kebab-case")]
pub enum HostError {
   #[error("permission denied")]
   PermissionDenied,
   #[error("invalid argument")]
   InvalidArgument,
   #[error("limit exceeded")]
   LimitExceeded,
   #[error("host capability unavailable")]
   Unavailable,
   #[error("internal host error")]
   Internal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectChoice {
   pub label: String,
   pub value: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NumberRange {
   pub default_val: f64,
   pub min:         f64,
   pub max:         f64,
   pub step:        f64,
   pub unit:        String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StringSpec {
   pub default_val: String,
   pub placeholder: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectSpec {
   pub default_val: String,
   pub options:     Vec<SelectChoice>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "kebab-case")]
pub enum SettingKind {
   Bool(bool),
   Select(SelectSpec),
   String(StringSpec),
   Number(NumberRange),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingDef {
   pub key:              String,
   pub label:            String,
   pub description:      String,
   pub kind:             SettingKind,
   pub requires_restart: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "kebab-case")]
pub enum SettingValue {
   Bool(bool),
   String(String),
   Number(f64),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginManifest {
   pub abi_version:      u32,
   pub id:               String,
   pub name:             String,
   pub version:          String,
   pub description:      String,
   pub authors:          Vec<String>,
   pub tags:             Vec<String>,
   pub default_enabled:  bool,
   pub requires_restart: bool,
   pub dependencies:     Vec<String>,
   pub needs:            Vec<Grant>,
   pub settings:         Vec<SettingDef>,
}

/// Decision returned by message interception callbacks.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Verdict {
   #[default]
   Pass,
   Modified(String),
   Block,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatewayEvent {
   pub name:            String,
   pub payload_json:    String,
   pub current_user_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoundPlayEvent {
   pub name:        String,
   pub volume:      f32,
   pub is_ringtone: bool,
   pub channel_id:  Option<String>,
   pub message_id:  Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoundDecision {
   pub rename_to: Option<String>,
   pub volume:    f32,
   pub mute:      bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceJoinCheck {
   pub channel_id: String,
   pub now_ms:     u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VoiceEvent {
   SoundPlay(SoundPlayEvent),
   VoiceJoin(VoiceJoinCheck),
   VoiceVolume(f32),
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum VoiceDecision {
   #[default]
   Pass,
   Sound(SoundDecision),
   AllowJoin(bool),
   Volume(f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct NarratorUtterance {
   pub text:   String,
   pub voice:  Option<String>,
   pub volume: f64,
   pub rate:   f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiSurfaceKind {
   UserPanel,
   MemberList,
   MessageHeader,
   UserProfile,
   ContextMenu,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiBadge {
   pub id:        String,
   pub target_id: String,
   pub surface:   UiSurfaceKind,
   pub text:      String,
   pub tooltip:   Option<String>,
   pub color_hex: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiPanelItem {
   pub id:        String,
   pub title:     String,
   pub subtitle:  Option<String>,
   pub action_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiMenuItem {
   pub id:        String,
   pub menu_kind: String,
   pub label:     String,
   pub action_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiActionEvent {
   pub action_id:    String,
   pub target_id:    Option<String>,
   pub payload_json: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeToken {
   pub name:     String,
   pub rgba_hex: String,
}
