//! XSOverlay settings schema matching native `XSOVERLAY_SETTINGS` 1-to-1.

use phencord_sdk::{
   NumberRange,
   SettingDef,
   SettingKind,
   SettingReader,
   Settings,
   StringSpec,
   read_bool,
   read_number,
   read_string,
};

pub const MIN_LOOPBACK_PORT: u16 = 1_024;
pub const DEFAULT_UDP_PORT: u16 = 42_069;
pub const DEFAULT_WS_PORT: u16 = 42_070;

/// Active settings snapshot for `XSOverlay`.
#[derive(Clone, Debug, PartialEq)]
pub struct XsOverlaySettings {
   pub web_socket_port:        f64,
   pub prefer_udp:             bool,
   pub bot_notifications:      bool,
   pub server_notifications:   bool,
   pub dm_notifications:       bool,
   pub group_dm_notifications: bool,
   pub call_notifications:     bool,
   pub ping_color:             String,
   pub channel_ping_color:     String,
   pub sound_path:             String,
   pub timeout:                f64,
   pub length_based_timeout:   bool,
   pub opacity:                f64,
   pub volume:                 f64,
}

impl Default for XsOverlaySettings {
   fn default() -> Self {
      Self {
         web_socket_port:        f64::from(DEFAULT_WS_PORT),
         prefer_udp:             false,
         bot_notifications:      false,
         server_notifications:   true,
         dm_notifications:       true,
         group_dm_notifications: true,
         call_notifications:     false,
         ping_color:             "#7289da".to_owned(),
         channel_ping_color:     "#8a2be2".to_owned(),
         sound_path:             "default".to_owned(),
         timeout:                3.0,
         length_based_timeout:   true,
         opacity:                1.0,
         volume:                 0.2,
      }
   }
}

impl Settings for XsOverlaySettings {
   fn schema() -> Vec<SettingDef> {
      vec![
            SettingDef {
                key: "webSocketPort".to_owned(),
                label: "Web Socket Port".to_owned(),
                description: "Port where XSOverlay listens for WebSockets, 42070 unless you changed it there. Prefer UDP does not use it.".to_owned(),
                kind: SettingKind::Number(NumberRange {
                    default_val: f64::from(DEFAULT_WS_PORT),
                    min: 1_024.0,
                    max: 65_535.0,
                    step: 1.0,
                    unit: String::new(),
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "preferUDP".to_owned(),
                label: "Prefer UDP".to_owned(),
                description: "Send messages over UDP, for an old XSOverlay that cannot use WebSockets".to_owned(),
                kind: SettingKind::Bool(false),
                requires_restart: false,
            },
            SettingDef {
                key: "botNotifications".to_owned(),
                label: "Bot Notifications".to_owned(),
                description: "Send messages from bots to XSOverlay too".to_owned(),
                kind: SettingKind::Bool(false),
                requires_restart: false,
            },
            SettingDef {
                key: "serverNotifications".to_owned(),
                label: "Server Notifications".to_owned(),
                description: "Send messages from servers to XSOverlay".to_owned(),
                kind: SettingKind::Bool(true),
                requires_restart: false,
            },
            SettingDef {
                key: "dmNotifications".to_owned(),
                label: "DM Notifications".to_owned(),
                description: "Send your direct messages to XSOverlay".to_owned(),
                kind: SettingKind::Bool(true),
                requires_restart: false,
            },
            SettingDef {
                key: "groupDmNotifications".to_owned(),
                label: "Group DM Notifications".to_owned(),
                description: "Send messages from group chats to XSOverlay".to_owned(),
                kind: SettingKind::Bool(true),
                requires_restart: false,
            },
            // Vencord's `callNotifications` is not offered: incoming calls are not sent to XSOverlay.
            SettingDef {
                key: "pingColor".to_owned(),
                label: "Ping Color".to_owned(),
                description: "Color for mentions of people, roles and everyone, such as #7289da".to_owned(),
                kind: SettingKind::String(StringSpec {
                    default_val: "#7289da".to_owned(),
                    placeholder: "#7289da".to_owned(),
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "channelPingColor".to_owned(),
                label: "Channel Ping Color".to_owned(),
                description: "Color for mentions of channels, such as #8a2be2".to_owned(),
                kind: SettingKind::String(StringSpec {
                    default_val: "#8a2be2".to_owned(),
                    placeholder: "#8a2be2".to_owned(),
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "soundPath".to_owned(),
                label: "Sound Path".to_owned(),
                description: "Sound that plays with a message. Write default, warning or error.".to_owned(),
                kind: SettingKind::String(StringSpec {
                    default_val: "default".to_owned(),
                    placeholder: "default".to_owned(),
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "timeout".to_owned(),
                label: "Timeout".to_owned(),
                description: "Seconds a message stays on screen".to_owned(),
                kind: SettingKind::Number(NumberRange {
                    default_val: 3.0,
                    min: 0.5,
                    max: 60.0,
                    step: 0.5,
                    unit: "s".to_owned(),
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "lengthBasedTimeout".to_owned(),
                label: "Length Based Timeout".to_owned(),
                description: "Keep long messages on screen longer, by up to 10 seconds".to_owned(),
                kind: SettingKind::Bool(true),
                requires_restart: false,
            },
            SettingDef {
                key: "opacity".to_owned(),
                label: "Opacity".to_owned(),
                description: "How solid a message looks, from 0 for invisible to 1 for fully solid".to_owned(),
                kind: SettingKind::Number(NumberRange {
                    default_val: 1.0,
                    min: 0.0,
                    max: 1.0,
                    step: 0.1,
                    unit: String::new(),
                }),
                requires_restart: false,
            },
            SettingDef {
                key: "volume".to_owned(),
                label: "Volume".to_owned(),
                description: "How loud the sound of a message is, from 0 for silent to 1 for the loudest".to_owned(),
                kind: SettingKind::Number(NumberRange {
                    default_val: 0.2,
                    min: 0.0,
                    max: 1.0,
                    step: 0.1,
                    unit: String::new(),
                }),
                requires_restart: false,
            },
        ]
   }

   fn load(reader: &dyn SettingReader) -> Self {
      Self {
         web_socket_port:        read_number(
            reader,
            "webSocketPort",
            f64::from(DEFAULT_WS_PORT),
            f64::from(MIN_LOOPBACK_PORT),
            65_535.0,
         ),
         prefer_udp:             read_bool(reader, "preferUDP", false),
         bot_notifications:      read_bool(reader, "botNotifications", false),
         server_notifications:   read_bool(reader, "serverNotifications", true),
         dm_notifications:       read_bool(reader, "dmNotifications", true),
         group_dm_notifications: read_bool(reader, "groupDmNotifications", true),
         call_notifications:     read_bool(reader, "callNotifications", false),
         ping_color:             read_string(reader, "pingColor", "#7289da"),
         channel_ping_color:     read_string(reader, "channelPingColor", "#8a2be2"),
         sound_path:             read_string(reader, "soundPath", "default"),
         timeout:                read_number(reader, "timeout", 3.0, 0.5, 60.0),
         length_based_timeout:   read_bool(reader, "lengthBasedTimeout", true),
         opacity:                read_number(reader, "opacity", 1.0, 0.0, 1.0),
         volume:                 read_number(reader, "volume", 0.2, 0.0, 1.0),
      }
   }
}
