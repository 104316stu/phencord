use std::collections::VecDeque;
use std::sync::{LazyLock, PoisonError, RwLock};

use serde_json::Value;

use crate::plugins::api::actions;
use crate::plugins::api::{
    HookCaps, NativePlugin, PluginContext, PluginSpec, Ui, UiAction, UiNode, UiTarget,
    mutate_json_content,
};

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

const MAX_QUICK_MENTION_CACHE: usize = 256;
const BAR_TEXT: UiTarget = UiTarget::Id("bar-text-{}-{}");
pub(super) const QUICK_MENTION_HOVER_BAR: UiTarget = UiTarget::ParentOf(&BAR_TEXT);
const QUICK_MENTION_TARGETS: &[UiTarget] = &[QUICK_MENTION_HOVER_BAR];
pub(super) const QUICK_MENTION_ACTION: u32 = 1;

#[cfg(test)]
pub(super) static QUICK_MENTION_CACHE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CachedMessageAuthor {
    message_id: u64,
    channel_id: u64,
    author_id: u64,
}

static QUICK_MENTION_CACHE: LazyLock<RwLock<VecDeque<CachedMessageAuthor>>> =
    LazyLock::new(|| RwLock::new(VecDeque::new()));

fn parse_u64_field(v: Option<&Value>) -> Option<u64> {
    let val = v?;
    let parsed = val
        .as_u64()
        .or_else(|| val.as_str().and_then(|s| s.parse::<u64>().ok()))?;
    (parsed != 0).then_some(parsed)
}

fn cache_message_author(message_id: u64, channel_id: u64, author_id: u64) {
    if message_id == 0 || channel_id == 0 || author_id == 0 {
        return;
    }
    let mut cache = QUICK_MENTION_CACHE
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(pos) = cache.iter().position(|e| e.message_id == message_id) {
        cache.remove(pos);
    }
    while cache.len() >= MAX_QUICK_MENTION_CACHE {
        cache.pop_front();
    }
    cache.push_back(CachedMessageAuthor {
        message_id,
        channel_id,
        author_id,
    });
}

pub(super) fn lookup_message_author(message_id: u64) -> Option<(u64, u64)> {
    if message_id == 0 {
        return None;
    }
    QUICK_MENTION_CACHE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .rev()
        .find(|e| e.message_id == message_id)
        .map(|e| (e.channel_id, e.author_id))
}

pub(super) fn quick_mention_hover_button(msg_id: u64) -> Option<Ui> {
    lookup_message_author(msg_id)?;
    Some(Ui::icon_button(
        "At",
        "Mention",
        UiAction {
            key: QUICK_MENTION_ACTION,
            arg: msg_id,
        },
    ))
}

pub(super) fn apply_quick_mention_hover_insert(
    target: UiTarget,
    msg_id: Option<u64>,
    len: usize,
    insert: impl FnOnce(usize, &Ui),
) {
    if target != QUICK_MENTION_HOVER_BAR {
        return;
    }
    let Some(msg_id) = msg_id else {
        return;
    };
    if let Some(button) = quick_mention_hover_button(msg_id) {
        insert(len.saturating_sub(1), &button);
    }
}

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
    capabilities: HookCaps(HookCaps::INCOMING_MESSAGE.0 | HookCaps::UI.0),
    settings: &[],
};

impl NativePlugin for QuickMention {
    fn spec(&self) -> &'static PluginSpec {
        &QUICK_MENTION_SPEC
    }

    fn ui_targets(&self) -> &'static [UiTarget] {
        QUICK_MENTION_TARGETS
    }

    fn on_incoming_message(&self, msg: &mut Value, _ctx: &PluginContext<'_>) -> bool {
        let Some(message_id) = parse_u64_field(msg.get("id")) else {
            return false;
        };
        let Some(channel_id) = parse_u64_field(msg.get("channel_id")) else {
            return false;
        };
        let Some(author_id) = parse_u64_field(msg.get("author").and_then(|a| a.get("id"))) else {
            return false;
        };
        cache_message_author(message_id, channel_id, author_id);
        false
    }

    fn on_ui(&self, node: &mut UiNode<'_>, _ctx: &PluginContext<'_>) {
        let target = node.target();
        let msg_id = node.ancestor_number("msg");
        let len = node.len();
        apply_quick_mention_hover_insert(target, msg_id, len, |idx, btn| {
            let _ = node.insert(idx, btn);
        });
    }

    fn on_ui_action(&self, action: UiAction, _ctx: &PluginContext<'_>) {
        if action.key != QUICK_MENTION_ACTION {
            return;
        }
        if let Some((channel_id, author_id)) = lookup_message_author(action.arg) {
            let _ = actions::composer_mention(channel_id, author_id);
        }
    }

    fn on_disable(&self, _ctx: &PluginContext<'_>) {
        QUICK_MENTION_CACHE
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}
