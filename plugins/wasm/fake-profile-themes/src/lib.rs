//! WASM `@0.2.0` port of `FakeProfileThemes` (`fakeProfileThemes`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

pub mod codec;

pub use codec::{
    build_profile_css, decode_3y3, encode_3y3, encode_3y3_hex, format_hex_rgb, parse_hex_rgb,
    parse_user_profile_theme, parse_user_profile_update, validate_snowflake, CachedProfileTheme,
    ProfileThemeCache, MAX_EMITTED_CSS_BYTES, MAX_PROFILE_BODY_BYTES, MAX_PROFILE_CACHE,
};
use phencord_sdk::{
    deserialize_opt_id, Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    RestInterceptClass, RestInterceptEvent, SettingValue, Settings, ToastKind, UiActionEvent,
    UiButtonSpec, UiElement, UiLeafElement, UiLeafTarget, UiNodeSnapshot, UiOp, UiTarget, Verdict,
};
use serde::Deserialize;

const COMMAND_PREFIX: &str = "/fakeprofiletheme";
const ACTION_COPY_3Y3: &str = "copy-3y3-theme";
const USAGE_MSG: &str = "Usage: /fakeprofiletheme <#RRGGBB> <#RRGGBB>";

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct FakeProfileThemesSettings {
    #[setting(
        key = "nitroFirst",
        label = "Nitro First",
        description = "Default color source if both are present",
        default = "true",
        options = [("Nitro colors", "true"), ("Fake colors", "false")],
        requires_restart = false
    )]
    pub nitro_first: String,
}

impl FakeProfileThemesSettings {
    pub fn is_nitro_first(&self) -> bool {
        self.nitro_first != "false"
    }
}

#[derive(Debug, Default, Deserialize)]
struct OutgoingCommandPayload {
    #[serde(default)]
    content: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_id")]
    channel_id: Option<String>,
}

/// UI tap targets for Discord profile headers/modals.
pub fn profile_targets() -> Vec<UiTarget> {
    vec![
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "user-profile-".to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "profile-theme-".to_owned(),
        )),
        UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            "profile-modal-".to_owned(),
        )),
    ]
}

fn parse_slash_command(content: &str) -> Option<&str> {
    let trimmed = content.trim();
    let rest = trimmed.strip_prefix(COMMAND_PREFIX)?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim())
}

fn extract_node_user_id(node: &UiNodeSnapshot) -> Option<&str> {
    for candidate in [
        node.id_name.as_deref(),
        node.automation_id.as_deref(),
        node.nearest_id.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        for prefix in ["user-profile-", "profile-theme-", "profile-modal-"] {
            if let Some(rest) = candidate.strip_prefix(prefix) {
                let id = rest.split(['-', ':', '.']).next().unwrap_or("");
                if let Some(valid) = validate_snowflake(id) {
                    return Some(valid);
                }
            }
        }
    }
    None
}

#[phencord_sdk::plugin_v2(
    id = "fakeProfileThemes",
    name = "FakeProfileThemes",
    description = "Allows profile theming by hiding the colors in your bio thanks to invisible 3y3 encoding",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [OutgoingMessage, DynamicTheme, Notifications, UiSurface],
    needs_v2 = [DiscordRestIntercept, UiTapLayout, ClipboardWrite],
    hooks = [OutgoingMessage, UiLayout, UiAction, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct FakeProfileThemes {
    enabled: bool,
    cache: ProfileThemeCache,
    last_encoded_pair: Option<(u32, u32)>,
}

impl FakeProfileThemes {
    pub fn cached_theme(&self, user_id: &str) -> Option<&CachedProfileTheme> {
        self.cache.get(user_id)
    }

    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    pub fn resolved_colors(&self, user_id: &str, nitro_first: bool) -> Option<(u32, u32)> {
        self.cache.get(user_id).and_then(|t| t.resolve(nitro_first))
    }

    fn apply_css(&self, cx: &mut CxV2<'_, FakeProfileThemesSettings>) {
        let css = build_profile_css(&self.cache, cx.settings().is_nitro_first());
        let _ = cx.ui().set_css(&css);
    }

    fn copy_pair(
        &mut self,
        cx: &mut CxV2<'_, FakeProfileThemesSettings>,
        primary: u32,
        accent: u32,
        channel_id: Option<&str>,
    ) {
        let encoded = encode_3y3(primary, accent);
        let p_hex = format_hex_rgb(primary);
        let a_hex = format_hex_rgb(accent);
        match cx.system().copy_text(&encoded) {
            Ok(true) => {
                self.last_encoded_pair = Some((primary, accent));
                let msg = format!("Copied 3y3 theme ({p_hex}, {a_hex}) to clipboard");
                let _ = cx.system().show_typed_toast(&msg, ToastKind::Success);
                if let Some(cid) = channel_id {
                    let _ = cx.messages().emit_local_notice(cid, &msg);
                }
            }
            Ok(false) | Err(_) => {
                let _ = cx
                    .system()
                    .show_typed_toast("Failed to copy 3y3 theme to clipboard", ToastKind::Failure);
            }
        }
    }

    fn handle_copy_action(&mut self, cx: &mut CxV2<'_, FakeProfileThemesSettings>, target: Option<&str>) {
        let nitro_first = cx.settings().is_nitro_first();
        let pair = target
            .and_then(|uid| self.resolved_colors(uid, nitro_first))
            .or(self.last_encoded_pair);
        match pair {
            Some((primary, accent)) => self.copy_pair(cx, primary, accent, None),
            None => {
                let _ = cx.system().show_typed_toast(
                    "No profile theme available to copy",
                    ToastKind::Failure,
                );
            }
        }
    }
}

impl Plugin for FakeProfileThemes {
    type Settings = FakeProfileThemesSettings;

    fn manifest() -> PluginManifest {
        FakeProfileThemes::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for FakeProfileThemes {
    fn manifest_v2() -> PluginManifestV2 {
        FakeProfileThemes::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        cx.rest()
            .subscribe_rest_responses(&[RestInterceptClass::UserProfile])?;
        cx.ui_tap().set_ui_targets(&profile_targets())?;
        self.apply_css(cx);
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.cache.clear();
        self.last_encoded_pair = None;
        let _ = cx.rest().subscribe_rest_responses(&[]);
        let _ = cx.ui_tap().set_ui_targets(&[]);
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled {
            return;
        }
        if key == "nitroFirst" {
            self.apply_css(cx);
        }
    }

    fn on_outgoing_message_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled || !payload_json.contains(COMMAND_PREFIX) {
            return Verdict::Pass;
        }
        let Ok(payload) = serde_json::from_str::<OutgoingCommandPayload>(payload_json) else {
            return Verdict::Pass;
        };
        let Some(content) = payload.content.as_deref() else {
            return Verdict::Pass;
        };
        let Some(args) = parse_slash_command(content) else {
            return Verdict::Pass;
        };
        let channel_id = payload.channel_id.as_deref();
        let mut parts = args.split_whitespace();
        let (Some(primary_raw), Some(accent_raw), None) =
            (parts.next(), parts.next(), parts.next())
        else {
            let _ = cx.system().show_typed_toast(USAGE_MSG, ToastKind::Failure);
            if let Some(cid) = channel_id {
                let _ = cx.messages().emit_local_notice(cid, USAGE_MSG);
            }
            return Verdict::Block;
        };

        let (Some(primary), Some(accent)) = (parse_hex_rgb(primary_raw), parse_hex_rgb(accent_raw))
        else {
            let err_msg = "Invalid hex colors. Use /fakeprofiletheme <#RRGGBB> <#RRGGBB>";
            let _ = cx.system().show_typed_toast(err_msg, ToastKind::Failure);
            if let Some(cid) = channel_id {
                let _ = cx.messages().emit_local_notice(cid, err_msg);
            }
            return Verdict::Block;
        };

        self.copy_pair(cx, primary, accent, channel_id);
        Verdict::Block
    }

    fn on_rest_intercept(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &RestInterceptEvent,
    ) -> Verdict {
        if !self.enabled || ev.class != RestInterceptClass::UserProfile {
            return Verdict::Pass;
        }
        if !(200..300).contains(&ev.status_code) {
            return Verdict::Pass;
        }
        if let Some((user_id, update)) = parse_user_profile_update(&ev.body_json) {
            match update {
                Some(theme) => {
                    self.cache.insert(user_id, theme);
                    self.apply_css(cx);
                }
                None => {
                    if self.cache.remove(&user_id) {
                        self.apply_css(cx);
                    }
                }
            }
        }
        Verdict::Pass
    }

    fn on_ui(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        node: &UiNodeSnapshot,
    ) -> Vec<UiOp> {
        if !self.enabled {
            return Vec::new();
        }
        let Some(uid) = extract_node_user_id(node) else {
            return Vec::new();
        };
        let nitro_first = cx.settings().is_nitro_first();
        let Some((primary, accent)) = self.resolved_colors(uid, nitro_first) else {
            return Vec::new();
        };
        let tooltip = format!(
            "Copy 3y3 Theme ({}, {})",
            format_hex_rgb(primary),
            format_hex_rgb(accent)
        );
        vec![UiOp::PushElement(UiElement::Leaf(UiLeafElement::Button(
            UiButtonSpec {
                action_id: ACTION_COPY_3Y3.to_owned(),
                label: "Copy 3y3 Theme".to_owned(),
                tooltip: Some(tooltip),
                target_id: Some(uid.to_owned()),
                payload_json: None,
            },
        )))]
    }

    fn on_ui_action_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, action: &UiActionEvent) {
        if !self.enabled || action.action_id != ACTION_COPY_3Y3 {
            return;
        }
        self.handle_copy_action(cx, action.target_id.as_deref());
    }
}

#[cfg(test)]
mod tests;
