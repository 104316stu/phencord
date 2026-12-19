//! `openInApp` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod url_helpers;

#[cfg(test)]
mod tests;

use phencord_sdk::{
    Cx, CxV2, OpenUrlRequest, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    SettingValue, UrlVerdict,
};

use crate::url_helpers::{is_valid_id_token, parse_http_url};

const MAX_URL_BYTES: usize = 2_048;

/// Settings schema for `openInApp`.
#[derive(Clone, Debug, PartialEq, Eq, phencord_sdk::Settings)]
pub struct OpenInAppSettings {
    #[setting(
        key = "spotify",
        label = "Spotify",
        description = "Open Spotify links in the Spotify app",
        default = true,
    )]
    pub spotify: bool,

    #[setting(
        key = "steam",
        label = "Steam",
        description = "Open Steam links in the Steam app",
        default = true,
    )]
    pub steam: bool,

    #[setting(
        key = "epic",
        label = "Epic",
        description = "Open Epic Games links in the Epic Games Launcher",
        default = true,
    )]
    pub epic: bool,

    #[setting(
        key = "tidal",
        label = "Tidal",
        description = "Open Tidal links in the Tidal app",
        default = true,
    )]
    pub tidal: bool,

    #[setting(
        key = "itunes",
        label = "iTunes",
        description = "Open Apple Music links in the iTunes app",
        default = true,
    )]
    pub itunes: bool,
}

impl Default for OpenInAppSettings {
    fn default() -> Self {
        Self {
            spotify: true,
            steam: true,
            epic: true,
            tidal: true,
            itunes: true,
        }
    }
}

/// Maps supported external HTTP(S) links to their native desktop app URI schemes on link open.
#[phencord_sdk::plugin_v2(
    id = "openInApp",
    name = "OpenInApp",
    description = "Open links in their respective apps instead of your browser",
    authors = ["aerosstube"],
    tags = ["Utility"],
    needs_v2 = [OpenUrl],
    hooks = [UrlEval],
)]
#[derive(Default)]
pub struct OpenInAppPlugin;

/// Maps a supported HTTP(S) link to its native desktop app URI according to the enabled toggles.
pub fn map_to_native_uri(
    url: &str,
    spotify: bool,
    steam: bool,
    epic: bool,
    tidal: bool,
    itunes: bool,
) -> Option<String> {
    map_to_native_uri_unbounded(url, spotify, steam, epic, tidal, itunes)
        .filter(|uri| uri.len() <= MAX_URL_BYTES)
}

fn map_to_native_uri_unbounded(
    url: &str,
    spotify: bool,
    steam: bool,
    epic: bool,
    tidal: bool,
    itunes: bool,
) -> Option<String> {
    let parts = parse_http_url(url)?;
    let host = parts.host_lower.as_str();

    if spotify && matches!(host, "open.spotify.com" | "play.spotify.com") {
        let mut segs: Vec<&str> = parts
            .path
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        if segs.first().is_some_and(|s| s.starts_with("intl-")) {
            segs.remove(0);
        }
        if segs.first().copied() == Some("embed") {
            segs.remove(0);
        }
        if segs.len() >= 2
            && matches!(
                segs[0],
                "track" | "album" | "playlist" | "artist" | "episode" | "show" | "user"
            )
            && is_valid_id_token(segs[1])
        {
            return Some(format!("spotify:{}:{}", segs[0], segs[1]));
        }
    }

    if steam
        && (host == "store.steampowered.com"
            || host == "steamcommunity.com"
            || host == "help.steampowered.com")
    {
        return Some(format!("steam://openurl/{url}"));
    }

    if epic && host == "store.epicgames.com" {
        let mut segs: Vec<&str> = parts
            .path
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        // Skip locale segment such as `en-US` or `de`.
        if segs.first().is_some_and(|s| {
            (s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic()))
                || (s.len() == 5
                    && s.as_bytes()[2] == b'-'
                    && s.as_bytes()[0..2].iter().all(u8::is_ascii_alphabetic)
                    && s.as_bytes()[3..5].iter().all(u8::is_ascii_alphabetic))
        }) {
            segs.remove(0);
        }
        if !segs.is_empty()
            && segs
                .iter()
                .all(|s| *s != "." && *s != ".." && is_valid_id_token(s))
        {
            return Some(format!("com.epicgames.launcher://store/{}", segs.join("/")));
        }
    }

    if tidal && (host == "tidal.com" || host == "listen.tidal.com") {
        let mut segs: Vec<&str> = parts
            .path
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        if segs.first().copied() == Some("browse") {
            segs.remove(0);
        }
        if segs.len() >= 2
            && matches!(
                segs[0],
                "track" | "album" | "playlist" | "artist" | "video" | "mix"
            )
            && is_valid_id_token(segs[1])
        {
            return Some(format!("tidal://{}/{}", segs[0], segs[1]));
        }
    }

    if itunes
        && matches!(
            host,
            "music.apple.com" | "itunes.apple.com" | "geo.music.apple.com"
        )
    {
        let rest = url.get(parts.scheme.len() + 3..)?;
        return Some(format!("itmss://{rest}"));
    }

    None
}

fn has_any_enabled(settings: &OpenInAppSettings) -> bool {
    settings.spotify || settings.steam || settings.epic || settings.tidal || settings.itunes
}

impl Plugin for OpenInAppPlugin {
    type Settings = OpenInAppSettings;

    fn manifest() -> PluginManifest {
        OpenInAppPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for OpenInAppPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        OpenInAppPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let active = has_any_enabled(cx.settings());
        cx.urls().set_url_intercept_enabled(active)?;
        Ok(())
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        if !matches!(key, "spotify" | "steam" | "epic" | "tidal" | "itunes") {
            return;
        }
        let active = has_any_enabled(cx.settings());
        let _ = cx.urls().set_url_intercept_enabled(active);
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        let _ = cx.urls().set_url_intercept_enabled(false);
    }

    fn evaluate_open_url(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        req: &OpenUrlRequest,
    ) -> UrlVerdict {
        let s = cx.settings();
        if !(s.spotify || s.steam || s.epic || s.tidal || s.itunes) {
            return UrlVerdict::Pass;
        }
        match map_to_native_uri(&req.url, s.spotify, s.steam, s.epic, s.tidal, s.itunes) {
            Some(uri) => UrlVerdict::Rewrite(uri),
            None => UrlVerdict::Pass,
        }
    }
}
