use serde_json::Value;

use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, mutate_json_content,
};

use super::helpers::is_snowflake;

// ---------------------------------------------------------------------------
// 10. FriendInvites
// ---------------------------------------------------------------------------

pub(super) struct FriendInvites;

// Creating, listing and revoking friend invites needs Discord's `/users/@me/invites` API through
// the client's own HTTP stack and a local answer, which the message hook cannot give: it can
// neither cancel a send nor reply locally. Until then the plugin attaches nothing, so the typed
// command is sent as typed and no made-up `discord.gg` link ever reaches a chat.
static FRIEND_INVITES_SPEC: PluginSpec = PluginSpec {
    id: "friendInvites",
    name: "FriendInvites",
    description: "Create and manage friend invite links via slash commands (/create friend invite, /view friend invites, /revoke friend invites).",
    authors: &["aerosstube"],
    tags: &["Friends", "Commands"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::NONE,
    settings: &[],
};

impl NativePlugin for FriendInvites {
    fn spec(&self) -> &'static PluginSpec {
        &FRIEND_INVITES_SPEC
    }
}

// ---------------------------------------------------------------------------
// 19. petpet
// ---------------------------------------------------------------------------

pub(super) struct Petpet;

static PETPET_SPEC: PluginSpec = PluginSpec {
    id: "petpet",
    name: "petpet",
    description: "Adds a /petpet slash command to create headpet gifs from any image",
    authors: &["aerosstube"],
    tags: &["Fun", "Commands"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps::OUTGOING_MESSAGE,
    settings: &[],
};

impl NativePlugin for Petpet {
    fn spec(&self) -> &'static PluginSpec {
        &PETPET_SPEC
    }

    fn on_outgoing_message(&self, msg: &mut Value, _ctx: &PluginContext<'_>) -> bool {
        mutate_json_content(msg, |c| {
            let trimmed = c.trim();
            if trimmed.eq_ignore_ascii_case("/petpet") {
                return Some("*pats* 🫳".to_owned());
            }
            let target = trimmed.strip_prefix("/petpet ")?.trim();
            if target.is_empty() {
                return Some("*pats* 🫳".to_owned());
            }
            if target.starts_with("http://") || target.starts_with("https://") {
                Some(format!("*petpet* 🫳 {target}"))
            } else {
                Some(format!("*pats {target}* 🫳"))
            }
        })
    }
}

// ---------------------------------------------------------------------------
// 20. QuickMention
// ---------------------------------------------------------------------------

pub(super) struct QuickMention;

static QUICK_MENTION_SPEC: PluginSpec = PluginSpec {
    id: "quickMention",
    name: "QuickMention",
    description: "Adds a quick mention button to the message actions bar",
    authors: &["aerosstube"],
    tags: &["Chat", "Shortcuts"],
    required: false,
    hidden: false,
    requires_restart: false,
    default_enabled: false,
    dependencies: &[],
    capabilities: HookCaps(HookCaps::OUTGOING_MESSAGE.0 | HookCaps::DYNAMIC_THEME.0),
    settings: &[],
};

impl NativePlugin for QuickMention {
    fn spec(&self) -> &'static PluginSpec {
        &QUICK_MENTION_SPEC
    }

    fn dynamic_css(&self, _ctx: &PluginContext<'_>) -> Option<String> {
        Some(
            ":root { --vc-quick-mention: 1; }\n\
             .vc-quick-mention-btn { display: inline-flex; align-items: center; cursor: pointer; }\n"
                .to_owned(),
        )
    }

    fn on_outgoing_message(&self, msg: &mut Value, _ctx: &PluginContext<'_>) -> bool {
        mutate_json_content(msg, |c| {
            let trimmed = c.trim();
            let rest = trimmed.strip_prefix("/mention ")?.trim();
            let (id, trailing) = match rest.find(char::is_whitespace) {
                Some(pos) => (&rest[..pos], rest[pos..].trim()),
                None => (rest, ""),
            };
            if !is_snowflake(id) {
                return None;
            }
            if trailing.is_empty() {
                Some(format!("<@{id}>"))
            } else {
                Some(format!("<@{id}> {trailing}"))
            }
        })
    }
}
