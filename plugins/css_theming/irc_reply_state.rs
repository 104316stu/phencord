//! Tracks reply mention state and `@`-prefixed user display names for `IrcColors`.
//!
//! Discord renders ping replies with a prepended `@` (`@Ally`, `@@home`) and quiet replies without
//! one (`Ally`, `@home`). Tracking gateway `MESSAGE_CREATE`/`MESSAGE_UPDATE` reply mentions plus
//! real `@`-prefixed display names (for REST-loaded history) lets `IrcColors` strip a leading `@`
//! only when Discord itself added it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{LazyLock, PoisonError, RwLock};

use serde_json::Value;

const MAX_REPLY_PINGS: usize = 4_096;
const MAX_AT_NAMES: usize = 1_024;

#[derive(Default)]
pub(super) struct ReplyAtState {
    /// Bounded FIFO map of `reply_message_id -> whether the reply pinged its referenced author`.
    reply_order: VecDeque<u64>,
    reply_pings: HashMap<u64, bool>,
    /// Display names / nicks / usernames observed starting with `@` outside reply bars.
    at_names: HashSet<String>,
}

impl ReplyAtState {
    pub(super) fn clear(&mut self) {
        self.reply_order.clear();
        self.reply_pings.clear();
        self.at_names.clear();
    }

    pub(super) fn record_reply_ping(&mut self, msg_id: u64, pinged: bool) {
        if self.reply_pings.insert(msg_id, pinged).is_none() {
            self.reply_order.push_back(msg_id);
            while self.reply_order.len() > MAX_REPLY_PINGS {
                if let Some(old) = self.reply_order.pop_front() {
                    self.reply_pings.remove(&old);
                }
            }
        }
    }

    pub(super) fn record_at_name(&mut self, name: &str) -> bool {
        if name.starts_with('@')
            && self.at_names.len() < MAX_AT_NAMES
            && !self.at_names.contains(name)
        {
            self.at_names.insert(name.to_owned());
            return true;
        }
        false
    }

    /// Whether `text` in a reply bar for `msg_id` has a Discord-added leading `@` that should be
    /// stripped before hashing.
    pub(super) fn should_strip_reply_at(&self, msg_id: u64, text: &str) -> bool {
        if !text.starts_with('@') {
            return false;
        }
        if let Some(&pinged) = self.reply_pings.get(&msg_id) {
            return pinged;
        }
        // REST history fallback: keep `@` when `text` itself is a known real display name
        // (`@home` quiet reply), strip it otherwise (`@Ally` or `@@home` ping reply).
        !self.at_names.contains(text)
    }

    pub(super) fn on_gateway_event(&mut self, event: &str, data: &Value) {
        match event {
            "READY" => {
                self.visit_user(data.get("user"));
                self.visit_array(data.get("users"), Self::visit_user);
                if let Some(chs) = data.get("private_channels").and_then(Value::as_array) {
                    for ch in chs {
                        self.visit_array(ch.get("recipients"), Self::visit_user);
                    }
                }
                if let Some(guilds) = data.get("guilds").and_then(Value::as_array) {
                    for g in guilds {
                        self.visit_array(g.get("members"), Self::visit_member);
                    }
                }
            }
            "GUILD_CREATE" => self.visit_array(data.get("members"), Self::visit_member),
            "GUILD_MEMBER_ADD" | "GUILD_MEMBER_UPDATE" => self.visit_member(Some(data)),
            "GUILD_MEMBER_LIST_UPDATE" => {
                if let Some(ops) = data.get("ops").and_then(Value::as_array) {
                    for op in ops {
                        self.visit_member(op.get("item").and_then(|i| i.get("member")));
                        if let Some(items) = op.get("items").and_then(Value::as_array) {
                            for item in items {
                                self.visit_member(item.get("member"));
                            }
                        }
                    }
                }
            }
            "MESSAGE_CREATE" | "MESSAGE_UPDATE" => {
                self.visit_user(data.get("author"));
                self.visit_member(data.get("member"));
                self.visit_array(data.get("mentions"), Self::visit_user);
                if let Some(ref_msg) = data.get("referenced_message") {
                    self.visit_user(ref_msg.get("author"));
                    if let Some((msg_id, pinged)) = extract_reply_ping(data, ref_msg) {
                        self.record_reply_ping(msg_id, pinged);
                    }
                }
            }
            _ => {}
        }
    }

    fn visit_array(&mut self, arr: Option<&Value>, f: fn(&mut Self, Option<&Value>)) {
        if let Some(items) = arr.and_then(Value::as_array) {
            for item in items {
                f(self, Some(item));
            }
        }
    }

    fn visit_member(&mut self, member: Option<&Value>) {
        let Some(m) = member else {
            return;
        };
        if let Some(nick) = m.get("nick").and_then(Value::as_str) {
            self.record_at_name(nick);
        }
        self.visit_user(m.get("user"));
    }

    fn visit_user(&mut self, user: Option<&Value>) {
        let Some(u) = user else {
            return;
        };
        for field in ["global_name", "username"] {
            if let Some(name) = u.get(field).and_then(Value::as_str) {
                self.record_at_name(name);
            }
        }
    }
}

fn extract_reply_ping(data: &Value, ref_msg: &Value) -> Option<(u64, bool)> {
    let msg_id = data.get("id")?.as_str()?.parse().ok()?;
    let ref_author = ref_msg.get("author")?.get("id")?.as_str()?;
    let pinged = data
        .get("mentions")
        .and_then(Value::as_array)
        .is_some_and(|list| {
            list.iter()
                .any(|u| u.get("id").and_then(Value::as_str) == Some(ref_author))
        });
    Some((msg_id, pinged))
}

static STATE: LazyLock<RwLock<ReplyAtState>> = LazyLock::new(RwLock::default);

pub(super) fn on_gateway_event(event: &str, data: &Value) {
    STATE
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .on_gateway_event(event, data);
}

pub(super) fn clear() {
    STATE
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
}

pub(super) fn remember_at_name(name: &str) -> bool {
    if !name.starts_with('@') {
        return false;
    }
    let already = STATE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .at_names
        .contains(name);
    if already {
        return false;
    }
    STATE
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .record_at_name(name)
}

pub(super) fn should_strip_reply_at(msg_id: u64, text: &str) -> bool {
    if !text.starts_with('@') {
        return false;
    }
    STATE
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .should_strip_reply_at(msg_id, text)
}
