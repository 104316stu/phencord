//! WASM v0.2 port of `BetterRoleDot` (`betterRoleDot`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod targets;

use std::collections::{HashMap, VecDeque};

use phencord_sdk::{
    Cx, CxV2, DispatchPhase, MouseButton, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, Settings, UiActionEvent, UiColor, UiMouseBinding, UiMouseEvent, UiMouseVerdict,
    UiNodeSnapshot, UiOp, UiTextOp, UiTextSnapshot,
};
pub use targets::{HOSTED_ROLE_DOT_ID, TARGET_HOSTED_ROLE_DOT_PARENT};
use targets::{
    ancestor_message_id, ancestor_number, format_role_color_hex, has_ancestor, in_profile_surface,
    is_author_name_text, is_profile_popout_role_dot, parse_hex_rgb, path_message_id, rgba_to_rgb,
    role_dot_targets, role_dot_text_scopes, HOSTED_ROLES_MSG_ID, PB_ROLES_LIST_ID,
    TARGET_HOSTED_ROLE_DOT, TARGET_PB_ROLES_LIST_WITHIN, TARGET_PROFILE_ROLES_WITHIN,
};

const ACTION_COPY: &str = "role-dot-copy";
const ACTION_POPOUT_COPY: &str = "role-dot-popout-copy";
const MAX_ROLE_DOT_CACHE: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct BetterRoleDotSettings {
    #[setting(
        key = "bothStyles",
        label = "Both Styles",
        description = "Show both role dot and coloured names",
        default = false
    )]
    pub both_styles: bool,
    #[setting(
        key = "copyRoleColorInProfilePopout",
        label = "Copy Role Color In Profile Popout",
        description = "Allow click on role dot in profile popout to copy role color",
        default = false
    )]
    pub copy_role_color_in_profile_popout: bool,
}

#[derive(Debug, Default)]
struct U64ColorCache {
    map: HashMap<u64, u32>,
    order: VecDeque<u64>,
}

impl U64ColorCache {
    fn insert(&mut self, key: u64, rgb: u32) {
        if !self.map.contains_key(&key) {
            while self.order.len() >= MAX_ROLE_DOT_CACHE {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                }
            }
            self.order.push_back(key);
        }
        self.map.insert(key, rgb);
    }

    fn get(&self, key: u64) -> Option<u32> {
        self.map.get(&key).copied()
    }

    fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

pub fn role_dot_copy_color(
    role_color: u32,
    in_profile_popout: bool,
    settings: BetterRoleDotSettings,
) -> Option<String> {
    if in_profile_popout && !settings.copy_role_color_in_profile_popout {
        return None;
    }
    format_role_color_hex(role_color)
}

pub fn build_css(settings: BetterRoleDotSettings) -> String {
    let mut css = String::from(
        "/* Phencord: BetterRoleDot */\n\
         [class*=\"roleDot\"] { cursor: pointer; }\n",
    );
    if settings.both_styles {
        css.push_str(
            ":root { --phencord-role-dot-both-styles: 1; }\n\
             [class*=\"username\"][style*=\"color\"] + [class*=\"roleDot\"],\n\
             [class*=\"roleDot\"] + [class*=\"username\"] {\n\
               display: inline-flex !important;\n\
               opacity: 1 !important;\n\
             }\n",
        );
    }
    if settings.copy_role_color_in_profile_popout {
        css.push_str(
            ":root { --phencord-role-dot-popout-copy: 1; }\n\
             [class*=\"userPopout\"] [class*=\"roleCircle\"],\n\
             [class*=\"userPopout\"] [class*=\"roleDot\"] {\n\
               cursor: copy !important;\n\
             }\n",
        );
    }
    css
}

#[phencord_sdk::plugin_v2(
    id = "betterRoleDot",
    name = "BetterRoleDot",
    description = "Copy role colour on RoleDot (accessibility setting) click. Also allows using both RoleDot and coloured names simultaneously",
    authors = ["aerosstube"],
    tags = ["Roles", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [DynamicTheme, UiSurface],
    needs_v2 = [UiTapLayout, UiTapText, UiTapMouse, ClipboardWrite],
    hooks = [UiLayout, UiText, UiMouse, UiAction],
)]
#[derive(Debug, Default)]
pub struct BetterRoleDot {
    enabled: bool,
    msg_colors: U64ColorCache,
    wrapper_colors: U64ColorCache,
}

impl BetterRoleDot {
    pub fn apply_enable(
        &mut self,
        cx: &mut CxV2<'_, BetterRoleDotSettings>,
    ) -> Result<(), PluginError> {
        self.enabled = true;
        let css = build_css(*cx.settings());
        let _ = cx.ui().set_css(&css);
        cx.ui_tap().set_ui_targets(&role_dot_targets())?;
        cx.ui_tap().set_ui_text_scopes(&role_dot_text_scopes())?;
        Ok(())
    }

    pub fn apply_disable(&mut self, cx: &mut CxV2<'_, BetterRoleDotSettings>) {
        self.enabled = false;
        self.msg_colors.clear();
        self.wrapper_colors.clear();
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui_tap().set_ui_text_scopes(&[]);
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }

    fn handle_copy_action(
        &mut self,
        cx: &mut CxV2<'_, BetterRoleDotSettings>,
        action_id: &str,
        target_id: Option<&str>,
    ) -> bool {
        let in_popout = match action_id {
            ACTION_COPY | "1" => false,
            ACTION_POPOUT_COPY | "2" => true,
            _ => return false,
        };
        let Some(rgb) = target_id.and_then(parse_hex_rgb) else {
            return false;
        };
        if let Some(hex) = role_dot_copy_color(rgb, in_popout, *cx.settings()) {
            let _ = cx.system().copy_text(&hex);
            return in_popout;
        }
        false
    }
}

impl Plugin for BetterRoleDot {
    type Settings = BetterRoleDotSettings;

    fn manifest() -> PluginManifest {
        BetterRoleDot::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }

    fn on_setting_changed(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        _key: &str,
        _value: &phencord_sdk::SettingValue,
    ) {
        if !self.enabled {
            return;
        }
        let css = build_css(*cx.settings());
        let _ = cx.ui().set_css(&css);
    }
}

impl PluginV2 for BetterRoleDot {
    fn manifest_v2() -> PluginManifestV2 {
        BetterRoleDot::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.apply_enable(cx)
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.apply_disable(cx);
    }

    fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
        let _ = self.handle_copy_action(cx, &action.action_id, action.target_id.as_deref());
    }

    fn on_ui(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        node: &UiNodeSnapshot,
    ) -> Vec<UiOp> {
        let settings = *cx.settings();
        if node.matched_target_idx == TARGET_PROFILE_ROLES_WITHIN
            || node.matched_target_idx == TARGET_PB_ROLES_LIST_WITHIN
        {
            let in_hosted_roles = has_ancestor(&node.ancestors, HOSTED_ROLES_MSG_ID)
                && ancestor_number(&node.ancestors, "el").is_some();
            let in_pb_roles = has_ancestor(&node.ancestors, PB_ROLES_LIST_ID);
            if !settings.copy_role_color_in_profile_popout
                || node.id_name.is_some()
                || node.label.is_some()
                || node.automation_id.is_some()
                || node.child_count > 1
                || !(in_hosted_roles || in_pb_roles)
                || !in_profile_surface(node)
            {
                return Vec::new();
            }
            let Some(rgb) = rgba_to_rgb(node.background_rgba) else {
                return Vec::new();
            };
            let Some(hex) = role_dot_copy_color(rgb, true, settings) else {
                return Vec::new();
            };
            return vec![UiOp::AttachMouseDown(UiMouseBinding {
                action_id: ACTION_POPOUT_COPY.to_owned(),
                button: MouseButton::Left,
                phase: DispatchPhase::Bubble,
                target_id: Some(hex),
                payload_json: None,
            })];
        }

        let rgb = match rgba_to_rgb(node.background_rgba) {
            Some(rgb) => {
                if node.matched_target_idx == TARGET_HOSTED_ROLE_DOT {
                    if let Some(wrapper_id) = ancestor_number(&node.ancestors, "el") {
                        self.wrapper_colors.insert(wrapper_id, rgb);
                    }
                    if settings.both_styles {
                        if let Some(msg_id) = ancestor_message_id(&node.ancestors) {
                            self.msg_colors.insert(msg_id, rgb);
                        }
                    }
                    return Vec::new();
                }
                rgb
            }
            None => {
                let Some(wrapper_id) = node.id_number else {
                    return Vec::new();
                };
                let Some(rgb) = self.wrapper_colors.get(wrapper_id) else {
                    return Vec::new();
                };
                rgb
            }
        };

        if settings.both_styles {
            if let Some(msg_id) = ancestor_message_id(&node.ancestors) {
                self.msg_colors.insert(msg_id, rgb);
            }
        }
        let in_popout = is_profile_popout_role_dot(node);
        let Some(hex) = role_dot_copy_color(rgb, in_popout, settings) else {
            return Vec::new();
        };
        let action_id = if in_popout {
            ACTION_POPOUT_COPY
        } else {
            ACTION_COPY
        };
        let binding = UiMouseBinding {
            action_id: action_id.to_owned(),
            button: MouseButton::Left,
            phase: DispatchPhase::Bubble,
            target_id: Some(hex),
            payload_json: None,
        };
        vec![
            UiOp::AttachClick(binding.clone()),
            UiOp::AttachMouseDown(binding),
        ]
    }

    fn on_ui_text(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        snap: &UiTextSnapshot,
    ) -> Vec<UiTextOp> {
        if !cx.settings().both_styles {
            return Vec::new();
        }
        if !is_author_name_text(&snap.id_path, &snap.text, snap.context) {
            return Vec::new();
        }
        let Some(msg_id) = path_message_id(&snap.id_path) else {
            return Vec::new();
        };
        let Some(rgb) = self.msg_colors.get(msg_id) else {
            return Vec::new();
        };
        vec![UiTextOp::SetColor(UiColor::Rgba(
            ((rgb & 0x00FF_FFFF) << 8) | 0xFF,
        ))]
    }

    fn on_ui_mouse_action(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &UiMouseEvent,
    ) -> UiMouseVerdict {
        let stop = self.handle_copy_action(cx, &ev.action_id, ev.target_id.as_deref());
        UiMouseVerdict {
            stop_propagation: stop,
        }
    }
}

#[cfg(test)]
mod tests;
