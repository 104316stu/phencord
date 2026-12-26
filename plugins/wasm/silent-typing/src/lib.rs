//! `silentTyping` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::{
   BTreeSet,
   HashSet,
};

use phencord_sdk::{
   Cx,
   CxV2,
   ParentTarget,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingDef,
   SettingKind,
   SettingReader,
   SettingValue,
   Settings,
   StringSpec,
   UiActionEvent,
   UiBoxSpec,
   UiColor,
   UiElement,
   UiIconButtonSpec,
   UiInsert,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   read_bool,
   read_string,
};

const MAX_TYPING_EXCLUDED_CHANNELS: usize = 256;
const TOGGLE_ACTION: &str = "silentTyping.toggle";
const SILENT_TYPING_ICON_CSS: &str = "/* Phencord: SilentTyping chatbar toggle icon */\n\
.vc-silent-typing-icon { display: inline-flex; align-items: center; padding: 0 4px; }\n";

/// Typed settings matching native `silentTyping`.
///
/// Legacy `disabledLocations` and the unused Vencord `contextMenu`
/// keys are intentionally excluded from the UI schema, matching native Phencord
/// parity, while still loaded for compat.
#[derive(Clone, Debug, PartialEq)]
pub struct SilentTypingSettings {
   pub is_enabled:            bool,
   pub show_typing_in:        String,
   legacy_disabled_locations: Option<String>,
   legacy_show_icon:          bool,
   legacy_context_menu:       bool,
}

impl Settings for SilentTypingSettings {
   fn schema() -> Vec<SettingDef> {
      vec![
         SettingDef {
            key:              "showIcon".to_owned(),
            label:            "Show Icon".to_owned(),
            description:      "Show an icon for toggling the plugin".to_owned(),
            kind:             SettingKind::Bool(true),
            requires_restart: false,
         },
         SettingDef {
            key:              "isEnabled".to_owned(),
            label:            "Is Enabled".to_owned(),
            description:      "Keep others from seeing that you are typing".to_owned(),
            kind:             SettingKind::Bool(true),
            requires_restart: false,
         },
         SettingDef {
            key:              "showTypingIn".to_owned(),
            label:            "Show Typing In".to_owned(),
            description:      "Channels where others still see that you are typing. Write their IDs with commas in between."
               .to_owned(),
            kind:             SettingKind::String(StringSpec {
               default_val: String::new(),
               placeholder: "channel_id_1, channel_id_2".to_owned(),
            }),
            requires_restart: false,
         },
      ]
   }

   fn load(reader: &dyn SettingReader) -> Self {
      Self {
         is_enabled:                read_bool(reader, "isEnabled", true),
         show_typing_in:            read_string(reader, "showTypingIn", ""),
         legacy_disabled_locations: reader.get_string("disabledLocations"),
         legacy_show_icon:          read_bool(reader, "showIcon", true),
         legacy_context_menu:       reader.get_bool("contextMenu").unwrap_or(false),
      }
   }
}

fn parse_id_list(raw: &str) -> Vec<&str> {
   raw.split(|c: char| c == ',' || c == ';' || c == '\n' || c.is_whitespace())
      .map(str::trim)
      .filter(|s| !s.is_empty())
      .collect()
}

fn is_valid_snowflake(id: &str) -> bool {
   (17..=22).contains(&id.len())
      && id.bytes().all(|b| b.is_ascii_digit())
      && id.parse::<u64>().is_ok_and(|n| n > 0)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SilentTypingPolicy {
   pub active:             bool,
   pub show_icon:          bool,
   pub context_menu:       bool,
   pub is_enabled:         bool,
   pub excluded_locations: HashSet<String>,
}

impl SilentTypingPolicy {
   pub fn from_inputs(
      settings: &SilentTypingSettings,
      active: bool,
      legacy_disabled_locations: Option<&str>,
      show_icon: bool,
      context_menu: bool,
   ) -> Self {
      let mut excluded_locations: HashSet<String> = parse_id_list(&settings.show_typing_in)
         .into_iter()
         .map(str::to_owned)
         .collect();
      if let Some(legacy) = legacy_disabled_locations {
         for id in parse_id_list(legacy) {
            excluded_locations.insert(id.to_owned());
         }
      }
      Self {
         active,
         show_icon,
         context_menu,
         is_enabled: settings.is_enabled,
         excluded_locations,
      }
   }

   pub fn should_suppress(&self, channel_id: &str, guild_id: Option<&str>) -> bool {
      if !self.active || !self.is_enabled {
         return false;
      }
      let cid = channel_id.trim();
      if !cid.is_empty() && self.excluded_locations.contains(cid) {
         return false;
      }
      if let Some(gid) = guild_id.map(str::trim).filter(|s| !s.is_empty()) {
         if self.excluded_locations.contains(gid) {
            return false;
         }
      }
      true
   }

   fn host_excluded_snowflakes(&self) -> Vec<String> {
      let sorted: BTreeSet<&str> = self
         .excluded_locations
         .iter()
         .map(String::as_str)
         .filter(|id| is_valid_snowflake(id))
         .collect();
      sorted
         .into_iter()
         .take(MAX_TYPING_EXCLUDED_CHANNELS)
         .map(str::to_owned)
         .collect()
   }
}

/// Hides outbound typing indicators except in excluded channels/guilds.
#[phencord_sdk::plugin_v2(
    id = "silentTyping",
    name = "SilentTyping",
    description = "Stops others from seeing that you are typing, except in channels you list",
    authors = ["aerosstube"],
    tags = ["Chat", "Privacy"],
    needs = [DynamicTheme, UiSurface],
    needs_v2 = [TypingPolicy, UiTapLayout],
    hooks = [UiLayout, UiAction],
)]
#[derive(Default)]
pub struct SilentTypingPlugin {
   policy:                    SilentTypingPolicy,
   legacy_disabled_locations: Option<String>,
}

impl SilentTypingPlugin {
   pub fn policy(&self) -> &SilentTypingPolicy {
      &self.policy
   }

   pub fn should_suppress_typing(&self, channel_id: &str, guild_id: Option<&str>) -> bool {
      self.policy.should_suppress(channel_id, guild_id)
   }

   pub fn dynamic_css(&self) -> Option<&'static str> {
      self.policy.show_icon.then_some(SILENT_TYPING_ICON_CSS)
   }

   pub fn apply_policy_v2(
      &mut self,
      cx: &mut CxV2<'_, SilentTypingSettings>,
      legacy_disabled_locations: Option<&str>,
      show_icon: bool,
      context_menu: bool,
   ) -> Result<(), PluginError> {
      let next = SilentTypingPolicy::from_inputs(
         cx.settings(),
         true,
         legacy_disabled_locations,
         show_icon,
         context_menu,
      );
      let excluded = next.host_excluded_snowflakes();
      cx.presence()
         .set_typing_suppression(next.active && next.is_enabled, &excluded)?;
      let css_result = if next.show_icon {
         cx.ui().set_css(SILENT_TYPING_ICON_CSS)
      } else {
         cx.ui().clear_css()
      };
      if let Err(err) = css_result {
         let _ = cx.presence().set_typing_suppression(false, &[]);
         self.policy.active = false;
         return Err(err.into());
      }
      self.legacy_disabled_locations = legacy_disabled_locations.map(str::to_owned);
      self.policy = next;
      let targets = if show_icon {
         // The row of buttons in the chat bar has no name of its own.
         vec![UiTarget::ParentOf(ParentTarget {
            child: UiLeafTarget::Id("emoji-tooltip".to_owned()),
            depth: 1,
         })]
      } else {
         Vec::new()
      };
      // Hiding works without the button.
      if cx.ui_tap().set_ui_targets(&targets).is_err() {
         cx.log().warn("[silentTyping] no button in the chat bar");
      }
      let _ = cx.ui().request_refresh();
      Ok(())
   }

   fn chat_bar_button(&self) -> UiOp {
      let tooltip = if self.policy.is_enabled {
         "Disable Silent Typing"
      } else {
         "Enable Silent Typing"
      };
      UiOp::InsertElement(UiInsert {
         index:   0,
         // As wide as Discord's own buttons.
         element: UiElement::Row(UiBoxSpec {
            gap_px:     None,
            padding_px: Some(2.0),
            children:   vec![UiLeafElement::IconButton(UiIconButtonSpec {
               action_id:    TOGGLE_ACTION.to_owned(),
               icon_name:    "Keyboard".to_owned(),
               tooltip:      Some(tooltip.to_owned()),
               target_id:    None,
               payload_json: None,
               color:        Some(UiColor::SemanticToken("icon-default".to_owned())),
               // Phencord strikes the icon out while this is on.
               active:       self.policy.is_enabled,
            })],
         }),
      })
   }

   pub fn toggle_v2(&mut self, cx: &mut CxV2<'_, SilentTypingSettings>) -> bool {
      self.policy.is_enabled = !self.policy.is_enabled;
      let excluded = self.policy.host_excluded_snowflakes();
      let _ = cx
         .presence()
         .set_typing_suppression(self.policy.active && self.policy.is_enabled, &excluded);
      self.policy.is_enabled
   }
}

impl Plugin for SilentTypingPlugin {
   type Settings = SilentTypingSettings;

   fn manifest() -> PluginManifest {
      SilentTypingPlugin::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for SilentTypingPlugin {
   fn manifest_v2() -> PluginManifestV2 {
      SilentTypingPlugin::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      let legacy = cx.settings().legacy_disabled_locations.clone();
      let show_icon = cx.settings().legacy_show_icon;
      let context_menu = cx.settings().legacy_context_menu;
      self.apply_policy_v2(cx, legacy.as_deref(), show_icon, context_menu)
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      let legacy = cx
         .settings()
         .legacy_disabled_locations
         .clone()
         .or_else(|| self.legacy_disabled_locations.clone());
      let show_icon = cx.settings().legacy_show_icon;
      let context_menu = cx.settings().legacy_context_menu || self.policy.context_menu;
      let _ = self.apply_policy_v2(cx, legacy.as_deref(), show_icon, context_menu);
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.policy = SilentTypingPolicy::default();
      self.legacy_disabled_locations = None;
      let _ = cx.presence().set_typing_suppression(false, &[]);
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui().clear_css();
      let _ = cx.ui().clear_semantic_tokens();
   }

   fn on_ui(&mut self, _cx: &mut CxV2<'_, Self::Settings>, _node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.policy.active || !self.policy.show_icon {
         return Vec::new();
      }
      vec![self.chat_bar_button()]
   }

   /// Phencord itself takes the click where it can, to keep the choice in the
   /// settings.
   fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
      if action.action_id == TOGGLE_ACTION && self.policy.active {
         let _ = self.toggle_v2(cx);
         let _ = cx.ui().request_refresh();
      }
   }
}

#[cfg(test)] mod tests;
