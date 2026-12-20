//! WASM `@0.2.0` port of `ShikiCodeblocks` (`shikiCodeblocks.desktop`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod custom_theme;
mod settings;
mod themes;

pub use custom_theme::{
    parse_custom_theme_json, validate_custom_theme_url, ALLOWED_CUSTOM_THEME_HOSTS,
    MAX_THEME_JSON_BYTES,
};
use phencord_sdk::{
    Cx, CxV2, HttpHeader, HttpMethod, HttpRequest, HttpResponseEvent, Plugin,
    PluginError, PluginManifest, PluginManifestV2, PluginV2, SettingValue,
};
pub use settings::ShikiCodeblocksSettings;
pub use themes::{
    build_css, builtin_theme_ids, clamp_bg_opacity, hex_rgb, resolve_builtin_theme,
    ShikiPanelSnapshot, ThemePalette,
};

/// Wave 3 client UI policy bit for `ShikiCodeblocks` (`1 << 13`).
pub const POLICY_SHIKI_CODEBLOCKS: u32 = 1 << 13;
pub const PANEL_ID: &str = "shikiCodeblocks";
const FETCH_TIMEOUT_MS: u32 = 8_000;

#[phencord_sdk::plugin_v2(
    id = "shikiCodeblocks.desktop",
    name = "ShikiCodeblocks",
    description = "Brings vscode-style codeblocks into Discord, powered by Shiki",
    authors = ["aerosstube"],
    tags = ["Appearance", "Chat", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [DynamicTheme],
    needs_v2 = [ClientPolicy, HttpFetch, SettingsPanelSnapshot],
    hooks = [HttpResponse],
)]
#[derive(Debug, Default)]
pub struct ShikiCodeblocks {
    enabled: bool,
    pending_req: Option<(u64, String)>,
    cached_custom: Option<(String, ThemePalette)>,
}

impl ShikiCodeblocks {
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn active_theme_id(&self) -> Option<&str> {
        self.cached_custom.as_ref().map(|(_, p)| p.id.as_str())
    }

    fn cancel_pending(&mut self, cx: &mut CxV2<'_, ShikiCodeblocksSettings>) {
        if let Some((req_id, _)) = self.pending_req.take() {
            let _ = cx.http().cancel_http(req_id);
        }
    }

    fn publish_state(
        &self,
        cx: &mut CxV2<'_, ShikiCodeblocksSettings>,
        palette: &ThemePalette,
        custom_url: &str,
    ) {
        let opacity = clamp_bg_opacity(cx.settings().bg_opacity);
        let try_discord = cx.settings().try_discord_highlighter.clone();
        let use_dev_icon = cx.settings().use_dev_icon.clone();
        let css = build_css(palette, opacity, &try_discord, &use_dev_icon);
        let _ = cx.ui().set_css(&css);
        let snap = ShikiPanelSnapshot {
            active: self.enabled,
            theme_id: &palette.id,
            theme_name: &palette.name,
            source: if palette.is_custom {
                "custom"
            } else {
                "builtin"
            },
            custom_theme_url: custom_url,
            bg_hex: hex_rgb(palette.bg),
            fg_hex: hex_rgb(palette.fg),
            bg_opacity: opacity,
            try_discord_highlighter: &try_discord,
            use_dev_icon: &use_dev_icon,
        };
        if let Ok(json) = serde_json::to_string(&snap) {
            let _ = cx.ui_tap().publish_panel_snapshot(PANEL_ID, &json);
        }
    }

    fn apply_config(&mut self, cx: &mut CxV2<'_, ShikiCodeblocksSettings>) -> Result<(), PluginError> {
        let policy_bits = if cx.settings().try_discord_highlighter == "ALWAYS" {
            0
        } else {
            POLICY_SHIKI_CODEBLOCKS
        };
        cx.policy()
            .set_client_ui_policy(policy_bits, None, None)?;

        let theme_setting = cx.settings().theme.clone();
        let custom_raw = cx.settings().custom_theme.clone();
        let validated_custom = validate_custom_theme_url(&custom_raw);

        if let Some(ref url) = validated_custom {
            if let Some((cached_url, palette)) = self.cached_custom.as_ref() {
                if cached_url == url {
                    let cloned = palette.clone();
                    self.publish_state(cx, &cloned, url);
                    return Ok(());
                }
            }
            self.cached_custom = None;
            if cx.http().is_allowed_http_url(url) {
                let already_pending = self
                    .pending_req
                    .as_ref()
                    .is_some_and(|(_, p)| p == url);
                if !already_pending {
                    self.cancel_pending(cx);
                    let req = HttpRequest {
                        method: HttpMethod::Get,
                        url: url.clone(),
                        headers: vec![HttpHeader {
                            name: "accept".to_owned(),
                            value: "application/json".to_owned(),
                        }],
                        body: None,
                        timeout_ms: Some(FETCH_TIMEOUT_MS),
                    };
                    match cx.http().http_fetch(&req) {
                        Ok(req_id) => {
                            self.pending_req = Some((req_id, url.clone()));
                        }
                        Err(err) => {
                            cx.log().warn(&format!(
                                "Shiki custom theme fetch skipped: {err}"
                            ));
                        }
                    }
                }
            }
        } else {
            self.cancel_pending(cx);
            self.cached_custom = None;
        }

        let fallback = resolve_builtin_theme(&theme_setting);
        let custom_url = validated_custom.as_deref().unwrap_or("");
        self.publish_state(cx, &fallback, custom_url);
        Ok(())
    }
}

impl Plugin for ShikiCodeblocks {
    type Settings = ShikiCodeblocksSettings;

    fn manifest() -> PluginManifest {
        ShikiCodeblocks::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for ShikiCodeblocks {
    fn manifest_v2() -> PluginManifestV2 {
        ShikiCodeblocks::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        if let Err(err) = self.apply_config(cx) {
            self.enabled = false;
            return Err(err);
        }
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.cancel_pending(cx);
        self.cached_custom = None;
        let _ = cx.policy().set_client_ui_policy(0, None, None);
        let _ = cx.ui().clear_css();
        let _ = cx.ui_tap().clear_panel_snapshot(PANEL_ID);
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled {
            return;
        }
        let _ = self.apply_config(cx);
    }

    fn on_http_response(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        ev: &HttpResponseEvent,
    ) {
        if !self.enabled {
            return;
        }
        let matches = self
            .pending_req
            .as_ref()
            .is_some_and(|(id, _)| *id == ev.req_id);
        if !matches {
            return;
        }
        let Some((_, url)) = self.pending_req.take() else {
            return;
        };
        if ev.error.is_some() || !(200..300).contains(&ev.status) {
            return;
        }
        let Ok(body) = std::str::from_utf8(&ev.body) else {
            return;
        };
        match parse_custom_theme_json(body) {
            Ok(palette) => {
                self.cached_custom = Some((url.clone(), palette.clone()));
                self.publish_state(cx, &palette, &url);
            }
            Err(reason) => {
                cx.log().warn(&format!(
                    "Ignoring invalid custom Shiki theme: {reason}"
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests;
