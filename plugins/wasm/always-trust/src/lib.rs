//! WASM `@0.2.0` port of `AlwaysTrust` (`alwaysTrust`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    Cx, CxV2, OpenUrlRequest, Plugin, PluginError, PluginManifest, PluginManifestV2, PluginV2,
    SettingValue, Settings, UrlConfirmPolicy,
};

const MAX_URL_BYTES: usize = 2_048;
/// Matches `POLICY_ALWAYS_TRUST` in `phencord-host::plugin_bus::wave3_policy`.
const POLICY_ALWAYS_TRUST: u32 = 1 << 0;

/// Schemes that must never bypass link or download confirmation prompts.
const BLOCKED_SCHEMES: &[&str] = &[
    "file",
    "javascript",
    "data",
    "vbscript",
    "smb",
    "shell",
    "ms-msdt",
    "search-ms",
    "applescript",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct AlwaysTrustSettings {
    #[setting(
        key = "domain",
        label = "Domain",
        description = "Remove the untrusted domain popup when opening links",
        default = true,
        requires_restart = true
    )]
    pub domain: bool,
    #[setting(
        key = "file",
        label = "File",
        description = "Remove the 'Potentially Dangerous Download' popup when opening links",
        default = true,
        requires_restart = true
    )]
    pub file: bool,
}

impl Default for AlwaysTrustSettings {
    fn default() -> Self {
        Self {
            domain: true,
            file: true,
        }
    }
}

/// Builds the push-based `host-urls::set-url-confirm-policy` payload for `domain`.
///
/// The host `url-confirm-policy` record on `origin/main` exposes only `trusted-domains`
/// and `trust-all-public-https` (no separate download-warning field yet). Blocked
/// schemes and non-public hosts remain strictly guarded by the host regardless.
pub fn build_url_confirm_policy(settings: AlwaysTrustSettings) -> Option<UrlConfirmPolicy> {
    settings.domain.then(|| UrlConfirmPolicy {
        trusted_domains: Vec::new(),
        trust_all_public_https: true,
    })
}

/// Evaluates whether a link request would be eligible to skip Discord's suspicious-file
/// download confirmation when `file` is enabled.
///
/// Rejects non-HTTPS schemes, blocked schemes, control characters, backslashes, userinfo,
/// missing hosts, and obvious local/private hostnames.
pub fn should_skip_file_popup(req: &OpenUrlRequest, file_enabled: bool) -> bool {
    if !file_enabled || req.url.is_empty() || req.url.len() > MAX_URL_BYTES {
        return false;
    }
    if req.url.bytes().any(|b| b <= 0x1F || b == 0x7F)
        || req.url.contains('\\')
        || req.url.starts_with("//")
    {
        return false;
    }
    let scheme = req.scheme.to_ascii_lowercase();
    if BLOCKED_SCHEMES.contains(&scheme.as_str()) || scheme != "https" {
        return false;
    }
    let Some(host) = req.host.as_deref() else {
        return false;
    };
    let lower_host = host.trim_end_matches('.').to_ascii_lowercase();
    if lower_host.is_empty()
        || lower_host.contains('@')
        || lower_host == "localhost"
        || lower_host.ends_with(".localhost")
        || lower_host.ends_with(".local")
        || lower_host.ends_with(".internal")
    {
        return false;
    }
    if let Some((_, after_scheme)) = req.url.split_once("://") {
        let authority_end = after_scheme.find(['/', '?', '#']).unwrap_or(after_scheme.len());
        if after_scheme[..authority_end].contains('@') {
            return false;
        }
    } else {
        return false;
    }
    true
}

#[phencord_sdk::plugin_v2(
    id = "alwaysTrust",
    name = "AlwaysTrust",
    description = "Removes the annoying untrusted domain and suspicious file popup",
    authors = ["aerosstube"],
    tags = ["Utility"],
    default_enabled = false,
    requires_restart = false,
    needs_v2 = [OpenUrl, ClientPolicy],
    hooks = [],
)]
#[derive(Debug, Default)]
pub struct AlwaysTrust {
    enabled: bool,
    last_domain_policy: Option<bool>,
    last_file_enabled: bool,
    last_file_policy: Option<bool>,
}

impl AlwaysTrust {
    /// Returns the last applied `file` toggle state tracked by the plugin.
    pub fn file_suppression_enabled(&self) -> bool {
        self.enabled && self.last_file_enabled
    }

    fn sync_policy(
        &mut self,
        cx: &mut CxV2<'_, AlwaysTrustSettings>,
    ) -> Result<(), PluginError> {
        let settings = *cx.settings();
        self.last_file_enabled = settings.file;
        let policy = build_url_confirm_policy(settings);
        let desired_domain = Some(settings.domain);
        if self.last_domain_policy != desired_domain {
            cx.urls().set_url_confirm_policy(policy.as_ref())?;
            self.last_domain_policy = desired_domain;
        }
        let desired_file = Some(settings.file);
        if self.last_file_policy != desired_file {
            let bits = if settings.file { POLICY_ALWAYS_TRUST } else { 0 };
            cx.policy().set_client_ui_policy(bits, None, None)?;
            self.last_file_policy = desired_file;
        }
        Ok(())
    }
}

impl Plugin for AlwaysTrust {
    type Settings = AlwaysTrustSettings;

    fn manifest() -> PluginManifest {
        AlwaysTrust::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for AlwaysTrust {
    fn manifest_v2() -> PluginManifestV2 {
        AlwaysTrust::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        self.last_domain_policy = None;
        self.last_file_policy = None;
        if let Err(err) = self.sync_policy(cx) {
            self.enabled = false;
            self.last_domain_policy = None;
            self.last_file_enabled = false;
            self.last_file_policy = None;
            let _ = cx.urls().set_url_confirm_policy(None);
            let _ = cx.policy().set_client_ui_policy(0, None, None);
            return Err(err);
        }
        Ok(())
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.enabled = false;
        self.last_domain_policy = None;
        self.last_file_enabled = false;
        self.last_file_policy = None;
        let _ = cx.urls().set_url_confirm_policy(None);
        let _ = cx.policy().set_client_ui_policy(0, None, None);
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        key: &str,
        _value: &SettingValue,
    ) {
        if !self.enabled || !matches!(key, "domain" | "file") {
            return;
        }
        let _ = self.sync_policy(cx);
    }
}

#[cfg(test)]
mod tests;
