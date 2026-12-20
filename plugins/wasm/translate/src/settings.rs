//! Settings matching `plugins/catalog/entries_c.rs` for `Translate` (10 keys).

#![forbid(unsafe_code)]

use std::fmt;

use phencord_sdk::Settings;

/// Exact 10 catalog settings for `Translate`.
///
/// Secrets (`deepl_api_key`, `kagi_session`) are intentionally redacted in `Debug`
/// and must never be logged or persisted to KV store.
#[derive(Clone, PartialEq, Eq, Settings)]
pub struct TranslateSettings {
    #[setting(
        key = "receivedInput",
        label = "Received Input",
        description = "Language incoming messages are translated from",
        default = "auto",
        placeholder = "auto",
        requires_restart = false
    )]
    pub received_input: String,
    #[setting(
        key = "receivedOutput",
        label = "Received Output",
        description = "Language incoming messages are translated to",
        default = "en",
        placeholder = "en",
        requires_restart = false
    )]
    pub received_output: String,
    #[setting(
        key = "sentInput",
        label = "Sent Input",
        description = "Language your messages are translated from",
        default = "auto",
        placeholder = "auto",
        requires_restart = false
    )]
    pub sent_input: String,
    #[setting(
        key = "sentOutput",
        label = "Sent Output",
        description = "Language your messages are translated to",
        default = "en",
        placeholder = "en",
        requires_restart = false
    )]
    pub sent_output: String,
    #[setting(
        key = "service",
        label = "Service",
        description = "Translation provider",
        default = "google",
        options = [
            ("Google Translate", "google"),
            ("DeepL Free — API key required", "deepl"),
            ("DeepL Pro — API key required", "deepl-pro"),
            ("Kagi Translate — API key required", "kagi"),
        ],
        requires_restart = false
    )]
    pub service: String,
    #[setting(
        key = "deeplApiKey",
        label = "DeepL API Key",
        description = "Your DeepL API key (from deepl.com/your-account)",
        default = "",
        placeholder = "DeepL API key",
        requires_restart = false
    )]
    pub deepl_api_key: String,
    #[setting(
        key = "kagiSession",
        label = "Kagi Session",
        description = "Your Kagi session token (from kagi.com/settings?p=user_details)",
        default = "",
        placeholder = "Kagi session token",
        requires_restart = false
    )]
    pub kagi_session: String,
    #[setting(
        key = "autoTranslate",
        label = "Auto Translate",
        description = "Automatically translate your messages before sending. You can also Shift+click or right-click the translate button to toggle this",
        default = false,
        requires_restart = false
    )]
    pub auto_translate: bool,
    #[setting(
        key = "showAutoTranslateTooltip",
        label = "Show Auto Translate Tooltip",
        description = "Show a tooltip on the chat bar button when a message is auto-translated",
        default = true,
        requires_restart = false
    )]
    pub show_auto_translate_tooltip: bool,
    #[setting(
        key = "manageTranslateSettings",
        label = "Manage Translate Settings",
        description = "",
        default = "",
        placeholder = "Translate settings",
        requires_restart = false
    )]
    pub manage_translate_settings: String,
}

impl fmt::Debug for TranslateSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TranslateSettings")
            .field("received_input", &self.received_input)
            .field("received_output", &self.received_output)
            .field("sent_input", &self.sent_input)
            .field("sent_output", &self.sent_output)
            .field("service", &self.service)
            .field(
                "deepl_api_key",
                if self.deepl_api_key.is_empty() {
                    &""
                } else {
                    &"<redacted>"
                },
            )
            .field(
                "kagi_session",
                if self.kagi_session.is_empty() {
                    &""
                } else {
                    &"<redacted>"
                },
            )
            .field("auto_translate", &self.auto_translate)
            .field(
                "show_auto_translate_tooltip",
                &self.show_auto_translate_tooltip,
            )
            .field("manage_translate_settings", &self.manage_translate_settings)
            .finish()
    }
}

/// Validates and normalizes a BCP-47-like language code (or `"auto"`).
pub fn normalize_lang(raw: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 20 {
        return fallback.to_owned();
    }
    if trimmed.eq_ignore_ascii_case("auto") {
        return "auto".to_owned();
    }
    let ok = trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if ok {
        trimmed.to_owned()
    } else {
        fallback.to_owned()
    }
}
