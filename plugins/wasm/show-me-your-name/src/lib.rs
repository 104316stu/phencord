//! WASM port of `ShowMeYourName` (`showMeYourName`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use phencord_sdk::{
    BoundedCache, Cx, Plugin, PluginError, PluginManifest, SettingValue, Settings, Verdict,
};
use serde_json::Value;

pub const MAX_CACHE_ENTRIES: usize = 4096;
pub const MAX_FRIEND_NICK_CHARS: usize = 64;
pub const MAX_ID_LEN: usize = 64;

/// Settings for `ShowMeYourName`.
#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct ShowMeYourNameSettings {
    #[setting(
        key = "mode",
        label = "Mode",
        description = "How to display usernames and nicks",
        default = "user-nick",
        options = [
            ("Username then nickname", "user-nick"),
            ("Nickname then username", "nick-user"),
            ("Username only", "user"),
            ("Nickname only", "nick"),
        ],
        requires_restart = false
    )]
    pub mode: String,
    #[setting(
        key = "friendNicknames",
        label = "Friend Nicknames",
        description = "How to prioritise friend nicknames over server nicknames",
        default = "dms",
        options = [
            ("Show friend nicknames only in direct messages", "dms"),
            ("Prefer friend nicknames over server nicknames", "always"),
            ("Prefer server nicknames over friend nicknames", "fallback"),
        ],
        requires_restart = false
    )]
    pub friend_nicknames: String,
    #[setting(
        key = "displayNames",
        label = "Display Names",
        description = "Use display names in place of usernames",
        default = false,
        requires_restart = false
    )]
    pub display_names: bool,
    #[setting(
        key = "inReplies",
        label = "In Replies",
        description = "Also apply functionality to reply previews",
        default = false,
        requires_restart = false
    )]
    pub in_replies: bool,
}

/// Author identity fields supplied to [`format_smyn_name`].
pub struct SmynAuthor<'a> {
    pub username: &'a str,
    pub global_name: Option<&'a str>,
    pub server_nick: Option<&'a str>,
    pub friend_nick: Option<&'a str>,
}

/// Display options supplied to [`format_smyn_name`].
pub struct SmynOptions<'a> {
    pub is_dm: bool,
    pub mode: &'a str,
    pub friend_nicknames_mode: &'a str,
    pub display_names: bool,
}

/// Formats an author display name according to `ShowMeYourName`'s settings.
pub fn format_smyn_name(author: &SmynAuthor<'_>, opts: &SmynOptions<'_>) -> String {
    let base_name = if opts.display_names {
        author
            .global_name
            .filter(|s| !s.is_empty())
            .unwrap_or(author.username)
    } else {
        author.username
    };

    let clean_server = author.server_nick.filter(|s| !s.is_empty());
    let clean_friend = author.friend_nick.filter(|s| !s.is_empty());
    let clean_global = author.global_name.filter(|s| !s.is_empty());

    let effective_nick = if opts.is_dm {
        clean_friend.or(clean_global)
    } else {
        match opts.friend_nicknames_mode {
            "always" => clean_friend.or(clean_server).or(clean_global),
            "fallback" => clean_server.or(clean_friend).or(clean_global),
            _ => clean_server.or(clean_global),
        }
    };

    match opts.mode {
        "user" => base_name.to_owned(),
        "nick" => effective_nick.unwrap_or(base_name).to_owned(),
        "nick-user" => match effective_nick {
            Some(nick) if nick != base_name => format!("{nick} ({base_name})"),
            _ => base_name.to_owned(),
        },
        _ => match effective_nick {
            Some(nick) if nick != base_name => format!("{base_name} ({nick})"),
            _ => base_name.to_owned(),
        },
    }
}

fn non_empty_str<'a>(val: &'a Value, key: &str) -> Option<&'a str> {
    val.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

fn build_css(settings: &ShowMeYourNameSettings) -> String {
    let mode = match settings.mode.as_str() {
        "nick-user" => "nick-user",
        "user" => "user",
        "nick" => "nick",
        _ => "user-nick",
    };
    let in_replies = u8::from(settings.in_replies);
    format!(
        ":root {{ --phencord-smyn-mode: \"{mode}\"; --phencord-smyn-in-replies: {in_replies}; }}\n\
         .vc-smyn-suffix {{ color: var(--text-muted); margin-left: 0.25rem; font-weight: 400; }}\n"
    )
}

#[phencord_sdk::plugin(
    id = "showMeYourName",
    name = "ShowMeYourName",
    description = "Display usernames next to nicks, or no nicks at all",
    authors = ["aerosstube"],
    tags = ["Appearance", "Customisation"],
    default_enabled = false,
    requires_restart = false,
    needs = [IncomingMessage, DynamicTheme],
)]
#[derive(Debug)]
pub struct ShowMeYourName {
    enabled: bool,
    friend_nicknames: BoundedCache<String>,
}

impl Default for ShowMeYourName {
    fn default() -> Self {
        Self {
            enabled: false,
            friend_nicknames: BoundedCache::new(MAX_CACHE_ENTRIES),
        }
    }
}

impl ShowMeYourName {
    /// Registers or removes a trusted local friend nickname for `user_id`.
    pub fn set_friend_nickname(&mut self, user_id: &str, nickname: Option<&str>) {
        if user_id.is_empty() || user_id.len() > MAX_ID_LEN {
            return;
        }
        match nickname.map(str::trim).filter(|s| !s.is_empty()) {
            Some(n) => {
                self.friend_nicknames
                    .insert(user_id.to_owned(), truncate_chars(n, MAX_FRIEND_NICK_CHARS));
            }
            None => {
                self.friend_nicknames.remove(user_id);
            }
        }
    }

    pub fn friend_nickname(&self, user_id: &str) -> Option<&str> {
        self.friend_nicknames.get(user_id).map(String::as_str)
    }

    pub fn friend_nickname_count(&self) -> usize {
        self.friend_nicknames.len()
    }

    fn apply_to_message(
        &self,
        msg: &mut Value,
        inherited_is_dm: bool,
        settings: &ShowMeYourNameSettings,
    ) -> bool {
        let is_dm = match msg.get("guild_id") {
            Some(v) => v.is_null(),
            None => inherited_is_dm,
        };

        let Some(username) = msg
            .get("author")
            .and_then(|a| non_empty_str(a, "username"))
            .map(|s| truncate_chars(s, MAX_FRIEND_NICK_CHARS))
        else {
            return false;
        };

        let author_id = msg
            .get("author")
            .and_then(|a| non_empty_str(a, "id"))
            .map(str::to_owned);
        let global_name = msg
            .get("author")
            .and_then(|a| non_empty_str(a, "global_name"))
            .map(|s| truncate_chars(s, MAX_FRIEND_NICK_CHARS));
        let server_nick = msg
            .get("member")
            .and_then(|m| non_empty_str(m, "nick"))
            .map(|s| truncate_chars(s, MAX_FRIEND_NICK_CHARS));

        // Never let untrusted incoming `friend_nick` poison the local cache.
        let cached_friend_nick = author_id
            .as_deref()
            .and_then(|uid| self.friend_nicknames.get(uid).cloned());
        let friend_nick = cached_friend_nick.or_else(|| {
            msg.get("author")
                .and_then(|a| non_empty_str(a, "friend_nick"))
                .or_else(|| non_empty_str(msg, "friend_nick"))
                .map(|s| truncate_chars(s, MAX_FRIEND_NICK_CHARS))
        });

        let formatted = format_smyn_name(
            &SmynAuthor {
                username: &username,
                global_name: global_name.as_deref(),
                server_nick: server_nick.as_deref(),
                friend_nick: friend_nick.as_deref(),
            },
            &SmynOptions {
                is_dm,
                mode: &settings.mode,
                friend_nicknames_mode: &settings.friend_nicknames,
                display_names: settings.display_names,
            },
        );

        let mut modified = false;
        if let Some(member) = msg.get_mut("member").and_then(Value::as_object_mut) {
            if member.get("nick").and_then(Value::as_str) != Some(formatted.as_str()) {
                member.insert("nick".to_owned(), Value::String(formatted.clone()));
                modified = true;
            }
        }
        if let Some(author) = msg.get_mut("author").and_then(Value::as_object_mut) {
            if author.get("global_name").and_then(Value::as_str) != Some(formatted.as_str()) {
                author.insert("global_name".to_owned(), Value::String(formatted));
                modified = true;
            }
        }
        modified
    }
}

impl Plugin for ShowMeYourName {
    type Settings = ShowMeYourNameSettings;

    fn manifest() -> PluginManifest {
        ShowMeYourName::manifest()
    }

    fn enable(&mut self, cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
        self.enabled = true;
        let css = build_css(cx.settings());
        cx.ui().set_css(&css)?;
        Ok(())
    }

    fn disable(&mut self, cx: &mut Cx<'_, Self::Settings>) {
        self.enabled = false;
        self.friend_nicknames.clear();
        let _ = cx.ui().clear_css();
        let _ = cx.ui().clear_semantic_tokens();
    }

    fn on_setting_changed(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        _key: &str,
        _value: &SettingValue,
    ) {
        if self.enabled {
            let css = build_css(cx.settings());
            let _ = cx.ui().set_css(&css);
        }
    }

    fn on_incoming_message(
        &mut self,
        cx: &mut Cx<'_, Self::Settings>,
        payload_json: &str,
    ) -> Verdict {
        if !self.enabled {
            return Verdict::Pass;
        }
        let Ok(mut msg) = serde_json::from_str::<Value>(payload_json) else {
            return Verdict::Pass;
        };
        let settings = cx.settings();
        let is_dm = msg.get("guild_id").is_none_or(Value::is_null);
        let mut modified = self.apply_to_message(&mut msg, is_dm, settings);

        if settings.in_replies {
            if let Some(ref_msg) = msg.get_mut("referenced_message") {
                if ref_msg.is_object() && self.apply_to_message(ref_msg, is_dm, settings) {
                    modified = true;
                }
            }
        }
        if modified {
            serde_json::to_string(&msg).map_or(Verdict::Pass, Verdict::Modified)
        } else {
            Verdict::Pass
        }
    }
}

#[cfg(test)]
mod tests;
