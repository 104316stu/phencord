//! `loadingQuotes` ABI v2 WASM Component plugin for Phencord.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    ClientUiPolicyPatch, Cx, CxV2, Plugin, PluginError, PluginManifest, PluginManifestV2,
    PluginV2, SettingValue, Settings,
};

/// Curated plugin preset loading quotes.
pub const PLUGIN_PRESET_QUOTES: &[&str] = &[
    "Reticulating splines at native Rust speed...",
    "Did you know? Phencord loads disabled plugins with zero hooks.",
    "Hold tight, polishing the ManaTheme tokens.",
    "Warming up the Wumpus engine...",
    "Pro tip: Hydration improves reaction times in chat.",
    "Calibrating emoji bypass flux capacitors...",
    "Untangling gateway heartbeats...",
    "Loading memes faster than a Discord update.",
];

/// Four Discord usage tips (enabled when `enableDiscordPresetQuotes` is true).
pub const DISCORD_PRESET_QUOTES: &[&str] = &[
    "Hold Shift while clicking an emoji to send multiple at once.",
    "Press Ctrl+K (or Cmd+K) to jump to any server, channel, or DM.",
    "Click the server name at the top left to configure notification overrides.",
    "You can mark a channel as read by pressing Escape.",
];

const EMPTY_QUOTES_FALLBACK: &str =
    "Did you really disable all loading quotes? What a buffoon you are...";

/// A read after this gap indicates the connecting screen is shown again.
const NEW_SCREEN_GAP_MS: u64 = 3_000;
const MAX_CACHED_QUOTES: usize = 64;
const MAX_QUOTE_BYTES: usize = 512;

/// Typed settings matching native `loadingQuotes`.
#[derive(Clone, Debug, PartialEq, Settings)]
pub struct LoadingQuotesSettings {
    #[setting(
        key = "enablePluginPresetQuotes",
        label = "Enable Plugin Preset Quotes",
        description = "Enable the quotes preset by this plugin",
        default = true
    )]
    pub enable_plugin_preset_quotes: bool,
    #[setting(
        key = "enableDiscordPresetQuotes",
        label = "Enable Discord Tips",
        description = "Adds four Discord usage tips (in English) to the quotes",
        default = false
    )]
    pub enable_discord_preset_quotes: bool,
    #[setting(
        key = "additionalQuotes",
        label = "Additional Quotes",
        description = "Additional custom quotes to possibly appear, separated by the below delimiter",
        default = "",
        placeholder = "Quote 1|Quote 2|Quote 3"
    )]
    pub additional_quotes: String,
    #[setting(
        key = "additionalQuotesDelimiter",
        label = "Additional Quotes Delimiter",
        description = "Delimiter for additional quotes",
        default = "|",
        placeholder = "|"
    )]
    pub additional_quotes_delimiter: String,
}

/// Returns `true` when `key` is a built-in Discord Phoenix loading-screen quote i18n key.
pub fn is_loading_quote_i18n_key(key: &str) -> bool {
    key == "POLLS_MARKETING_EASTER_EGG_LOADING_LINE"
        || key.starts_with("LOADING_TIP_")
        || key.starts_with("LOADING_LINE_")
        || key.starts_with("ACCESSIBILITY_LOADING_TIP_")
        || key.starts_with("LOADING_KEYBIND_TIP_")
}

/// Builds the active pool of loading quotes honoring all 4 settings.
pub fn collect_loading_quotes(settings: &LoadingQuotesSettings) -> Vec<String> {
    let mut quotes = Vec::new();
    if settings.enable_plugin_preset_quotes {
        quotes.extend(PLUGIN_PRESET_QUOTES.iter().map(|s| (*s).to_owned()));
    }
    if settings.enable_discord_preset_quotes {
        quotes.extend(DISCORD_PRESET_QUOTES.iter().map(|s| (*s).to_owned()));
    }

    let raw_additional = settings.additional_quotes.as_str();
    if !raw_additional.trim().is_empty() {
        let delimiter = settings.additional_quotes_delimiter.as_str();
        if delimiter.is_empty() {
            quotes.push(raw_additional.trim().to_owned());
        } else {
            for part in raw_additional.split(delimiter) {
                let trimmed = part.trim();
                if !trimmed.is_empty() {
                    quotes.push(trimmed.to_owned());
                }
            }
        }
    }

    if quotes.is_empty() {
        quotes.push(EMPTY_QUOTES_FALLBACK.to_owned());
    }
    quotes
}

/// Deterministically selects a loading quote for `seed`.
pub fn select_loading_quote(settings: &LoadingQuotesSettings, seed: u64) -> Option<String> {
    let pool = collect_loading_quotes(settings);
    if pool.is_empty() {
        return None;
    }
    let idx = (seed as usize) % pool.len();
    pool.into_iter().nth(idx)
}

fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    let mut end = s.len().min(max_bytes);
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn escape_css_string(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(256));
    for ch in raw.chars().take(256) {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\'' => out.push_str("\\'"),
            ';' => out.push_str("\\3b "),
            '{' => out.push_str("\\7b "),
            '}' => out.push_str("\\7d "),
            '/' => out.push_str("\\2f "),
            '*' => out.push_str("\\2a "),
            c if c.is_control() => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

fn render_css(pool_len: usize, chosen: &str) -> String {
    let escaped = escape_css_string(chosen);
    format!(
        "/* Phencord: LoadingQuotes */\n\
         :root {{\n\
           --phencord-loading-quotes-count: {pool_len};\n\
           --phencord-loading-quote: \"{escaped}\";\n\
         }}\n\
         [class*=\"ready_\"] [class*=\"quote_\"]::after {{\n\
           content: var(--phencord-loading-quote);\n\
         }}\n"
    )
}

/// Replaces Discord's loading quotes with presets and custom delimited quotes.
#[phencord_sdk::plugin_v2(
    id = "loadingQuotes",
    name = "LoadingQuotes",
    description = "Replace Discords loading quotes",
    authors = ["aerosstube"],
    tags = ["Appearance", "Fun", "Customisation"],
    needs = [DynamicTheme, Time],
    needs_v2 = [ClientUiPolicy],
)]
#[derive(Default)]
pub struct LoadingQuotesPlugin {
    pool: Vec<String>,
    current_quote: Option<String>,
    cached_quotes: Vec<String>,
    last_read_ms: u64,
    rotation_counter: u64,
}

impl LoadingQuotesPlugin {
    fn next_seed(&mut self, now_ms: u64) -> u64 {
        let counter = self.rotation_counter;
        self.rotation_counter = self.rotation_counter.wrapping_add(1);
        counter.wrapping_add(now_ms)
    }

    fn cache_displayed_quote(&mut self, text: &str) -> String {
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed == EMPTY_QUOTES_FALLBACK {
            return EMPTY_QUOTES_FALLBACK.to_owned();
        }
        if let Some(&preset) = PLUGIN_PRESET_QUOTES
            .iter()
            .chain(DISCORD_PRESET_QUOTES.iter())
            .find(|&&q| q == trimmed)
        {
            return preset.to_owned();
        }
        let mut end = trimmed.len().min(MAX_QUOTE_BYTES);
        while end > 0 && !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        let bounded = &trimmed[..end];
        if let Some(existing) = self.cached_quotes.iter().find(|s| s.as_str() == bounded) {
            return existing.clone();
        }
        if self.cached_quotes.len() < MAX_CACHED_QUOTES {
            let owned = bounded.to_owned();
            self.cached_quotes.push(owned.clone());
            return owned;
        }
        PLUGIN_PRESET_QUOTES[0].to_owned()
    }

    /// Returns the quote to display at `now_ms`, holding it stable across frames and rotating
    /// after [`NEW_SCREEN_GAP_MS`] of inactivity. Custom quotes are cached only on display.
    pub fn active_loading_quote_at(&mut self, now_ms: u64) -> Option<String> {
        let last = self.last_read_ms;
        self.last_read_ms = now_ms;
        let new_screen = now_ms.saturating_sub(last) >= NEW_SCREEN_GAP_MS;
        if !new_screen {
            if let Some(existing) = &self.current_quote {
                return Some(existing.clone());
            }
            if self.pool.is_empty() {
                return None;
            }
        }
        if self.pool.is_empty() {
            return None;
        }
        if new_screen || self.current_quote.is_none() {
            let seed = self.next_seed(now_ms);
            let len = self.pool.len();
            let idx = (seed as usize) % len;
            let raw = self.pool[idx].clone();
            let mut chosen = self.cache_displayed_quote(&raw);
            if len > 1 && self.current_quote.as_deref() == Some(chosen.as_str()) {
                let alt = self.pool[(idx + 1) % len].clone();
                chosen = self.cache_displayed_quote(&alt);
            }
            self.current_quote = Some(chosen);
        }
        self.current_quote.clone()
    }

    pub fn dynamic_css(&mut self, settings: &LoadingQuotesSettings, now_ms: u64) -> String {
        let seed = self.next_seed(now_ms);
        let pool = collect_loading_quotes(settings);
        let chosen = select_loading_quote(settings, seed).unwrap_or_default();
        render_css(pool.len(), &chosen)
    }

    #[cfg(test)]
    pub(crate) fn cached_quote_count(&self) -> usize {
        self.cached_quotes.len()
    }
}

impl Plugin for LoadingQuotesPlugin {
    type Settings = LoadingQuotesSettings;

    fn manifest() -> PluginManifest {
        LoadingQuotesPlugin::manifest()
    }

    fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        Ok(())
    }
}

impl PluginV2 for LoadingQuotesPlugin {
    fn manifest_v2() -> PluginManifestV2 {
        LoadingQuotesPlugin::manifest_v2()
    }

    fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
        let settings = cx.settings().clone();
        self.pool = collect_loading_quotes(&settings);
        self.current_quote = None;
        let now_ms = cx.time().unix_ms().unwrap_or(0);
        let seed = self.next_seed(now_ms);
        let chosen = (!self.pool.is_empty()).then(|| {
            let raw = &self.pool[(seed as usize) % self.pool.len()];
            truncate_utf8(raw, MAX_QUOTE_BYTES).to_owned()
        });
        let css = render_css(self.pool.len(), chosen.as_deref().unwrap_or_default());

        if let Err(err) = cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::LoadingQuote(chosen))
        {
            self.pool.clear();
            return Err(err.into());
        }
        if let Err(err) = cx.ui().set_css(&css) {
            let _ = cx
                .system()
                .set_client_ui_policy(&ClientUiPolicyPatch::LoadingQuote(None));
            self.pool.clear();
            return Err(err.into());
        }
        Ok(())
    }

    fn on_setting_changed_v2(
        &mut self,
        cx: &mut CxV2<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        let settings = cx.settings().clone();
        self.pool = collect_loading_quotes(&settings);
        self.current_quote = None;
        let now_ms = cx.time().unix_ms().unwrap_or(0);
        let seed = self.next_seed(now_ms);
        let chosen = (!self.pool.is_empty()).then(|| {
            let raw = &self.pool[(seed as usize) % self.pool.len()];
            truncate_utf8(raw, MAX_QUOTE_BYTES).to_owned()
        });
        let css = render_css(self.pool.len(), chosen.as_deref().unwrap_or_default());
        let _ = cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::LoadingQuote(chosen));
        let _ = cx.ui().set_css(&css);
    }

    fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
        self.pool.clear();
        self.current_quote = None;
        let _ = cx
            .system()
            .set_client_ui_policy(&ClientUiPolicyPatch::LoadingQuote(None));
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }
}

#[cfg(test)]
mod tests;
