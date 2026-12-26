//! CustomRPC settings schema matching native `CUSTOM_RPC_SETTINGS` 1-to-1.

use phencord_sdk::{
   NumberRange,
   SelectChoice,
   SelectSpec,
   SettingDef,
   SettingKind,
   SettingReader,
   Settings,
   StringSpec,
   read_bool,
   read_number,
   read_string,
};

const MAX_UNIX_SECS: f64 = 4_102_444_800.0;

/// Active settings snapshot for `CustomRPC`.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomRpcSettings {
   pub enable_presence:     bool,
   pub config:              String,
   pub app_id:              String,
   pub app_name:            String,
   pub details:             String,
   pub state:               String,
   pub activity_type:       String,
   pub timestamp_mode:      String,
   pub start_time:          f64,
   pub end_time:            f64,
   pub image_big:           String,
   pub image_big_tooltip:   String,
   pub image_small:         String,
   pub image_small_tooltip: String,
   pub button_one_text:     String,
   pub button_one_url:      String,
   pub button_two_text:     String,
   pub button_two_url:      String,
}

impl Default for CustomRpcSettings {
   fn default() -> Self {
      Self {
         enable_presence:     true,
         config:              String::new(),
         app_id:              String::new(),
         app_name:            String::new(),
         details:             String::new(),
         state:               String::new(),
         activity_type:       "0".to_owned(),
         timestamp_mode:      "0".to_owned(),
         start_time:          0.0,
         end_time:            0.0,
         image_big:           String::new(),
         image_big_tooltip:   String::new(),
         image_small:         String::new(),
         image_small_tooltip: String::new(),
         button_one_text:     String::new(),
         button_one_url:      String::new(),
         button_two_text:     String::new(),
         button_two_url:      String::new(),
      }
   }
}

fn choice(label: &str, value: &str) -> SelectChoice {
   SelectChoice {
      label: label.to_owned(),
      value: value.to_owned(),
   }
}

fn string_def(key: &str, label: &str, description: &str, placeholder: &str) -> SettingDef {
   SettingDef {
      key:              key.to_owned(),
      label:            label.to_owned(),
      description:      description.to_owned(),
      kind:             SettingKind::String(StringSpec {
         default_val: String::new(),
         placeholder: placeholder.to_owned(),
      }),
      requires_restart: false,
   }
}

fn read_select_flexible(reader: &dyn SettingReader, key: &str, default: &str) -> String {
   if let Some(s) = reader.get_string(key) {
      return s;
   }
   if let Some(n) = reader.get_number(key) {
      if n.is_finite() && n >= 0.0 {
         return (n.round() as u64).to_string();
      }
   }
   default.to_owned()
}

impl Settings for CustomRpcSettings {
   fn schema() -> Vec<SettingDef> {
      vec![
         SettingDef {
            key:              "enablePresence".to_owned(),
            label:            "Enable Presence".to_owned(),
            description:      "Show the activity you set up below on your profile".to_owned(),
            kind:             SettingKind::Bool(true),
            requires_restart: false,
         },
         string_def(
            "config",
            "Config",
            "The same settings as JSON text, used for fields you leave empty",
            "Optional JSON Rich Presence config",
         ),
         string_def(
            "appID",
            "Application ID",
            "ID of your application from the Discord Developer Portal. Nothing is shown without it.",
            "123456789012345678",
         ),
         string_def(
            "appName",
            "Application Name",
            "The name of the activity. Empty uses the application's own name.",
            "Application's own name",
         ),
         string_def(
            "details",
            "Details",
            "First line below the activity name",
            "Details text",
         ),
         string_def(
            "state",
            "State",
            "Second line below the activity name",
            "State text",
         ),
         SettingDef {
            key:              "type".to_owned(),
            label:            "Activity Type".to_owned(),
            description:
               "What your status says you are doing, for example playing or listening".to_owned(),
            kind:             SettingKind::Select(SelectSpec {
               default_val: "0".to_owned(),
               options:     vec![
                  choice("Playing", "0"),
                  choice("Listening", "2"),
                  choice("Watching", "3"),
                  choice("Competing", "5"),
               ],
            }),
            requires_restart: false,
         },
         SettingDef {
            key:              "timestampMode".to_owned(),
            label:            "Timestamp Mode".to_owned(),
            description:
               "What the timer counts from. The option with your local time starts at zero whenever you change a setting here."
                  .to_owned(),
            kind:             SettingKind::Select(SelectSpec {
               default_val: "0".to_owned(),
               options:     vec![
                  choice("None", "0"),
                  choice("Since Discord opened", "1"),
                  choice("Since your current local time", "2"),
                  choice("Custom", "3"),
               ],
            }),
            requires_restart: false,
         },
         SettingDef {
            key:              "startTime".to_owned(),
            label:            "Custom Start Time".to_owned(),
            description:
               "Start of the timer as Unix time in seconds. Used when Timestamp Mode is Custom."
                  .to_owned(),
            kind:             SettingKind::Number(NumberRange {
               default_val: 0.0,
               min:         0.0,
               max:         MAX_UNIX_SECS,
               step:        1.0,
               unit:        "s".to_owned(),
            }),
            requires_restart: false,
         },
         SettingDef {
            key:              "endTime".to_owned(),
            label:            "Custom End Time".to_owned(),
            description:
               "End of the timer as Unix time in seconds. Used when Timestamp Mode is Custom."
                  .to_owned(),
            kind:             SettingKind::Number(NumberRange {
               default_val: 0.0,
               min:         0.0,
               max:         MAX_UNIX_SECS,
               step:        1.0,
               unit:        "s".to_owned(),
            }),
            requires_restart: false,
         },
         string_def(
            "imageBig",
            "Large Image",
            "Large picture, by its name in your application or as a link that starts with https",
            "https://... or asset_key",
         ),
         string_def(
            "imageBigTooltip",
            "Large Image Tooltip",
            "Hover text for the large image",
            "Tooltip text",
         ),
         string_def(
            "imageSmall",
            "Small Image",
            "Small picture, by its name in your application or as a link that starts with https",
            "https://... or asset_key",
         ),
         string_def(
            "imageSmallTooltip",
            "Small Image Tooltip",
            "Hover text for the small image",
            "Tooltip text",
         ),
         string_def(
            "buttonOneText",
            "Button 1 Text",
            "Text on the first button, up to 32 characters",
            "Visit Website",
         ),
         string_def(
            "buttonOneURL",
            "Button 1 URL",
            "Link that the first button opens, starting with https",
            "https://example.com",
         ),
         string_def(
            "buttonTwoText",
            "Button 2 Text",
            "Text on the second button, up to 32 characters",
            "Source Code",
         ),
         string_def(
            "buttonTwoURL",
            "Button 2 URL",
            "Link that the second button opens, starting with https",
            "https://example.com",
         ),
      ]
   }

   fn load(reader: &dyn SettingReader) -> Self {
      Self {
         enable_presence:     read_bool(reader, "enablePresence", true),
         config:              read_string(reader, "config", ""),
         app_id:              read_string(reader, "appID", ""),
         app_name:            read_string(reader, "appName", ""),
         details:             read_string(reader, "details", ""),
         state:               read_string(reader, "state", ""),
         activity_type:       read_select_flexible(reader, "type", "0"),
         timestamp_mode:      read_select_flexible(reader, "timestampMode", "0"),
         start_time:          read_number(reader, "startTime", 0.0, 0.0, MAX_UNIX_SECS),
         end_time:            read_number(reader, "endTime", 0.0, 0.0, MAX_UNIX_SECS),
         image_big:           read_string(reader, "imageBig", ""),
         image_big_tooltip:   read_string(reader, "imageBigTooltip", ""),
         image_small:         read_string(reader, "imageSmall", ""),
         image_small_tooltip: read_string(reader, "imageSmallTooltip", ""),
         button_one_text:     read_string(reader, "buttonOneText", ""),
         button_one_url:      read_string(reader, "buttonOneURL", ""),
         button_two_text:     read_string(reader, "buttonTwoText", ""),
         button_two_url:      read_string(reader, "buttonTwoURL", ""),
      }
   }
}
