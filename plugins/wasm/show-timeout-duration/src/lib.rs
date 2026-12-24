//! `ShowTimeoutDuration` (`showTimeoutDuration`): how long somebody is still
//! timed out, beside Discord's own icon for it at their messages.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

mod state;
mod time_parse;

use phencord_sdk::{
   Cx,
   CxV2,
   GatewayEvent,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   RestInterceptClass,
   RestInterceptEvent,
   SettingValue,
   Settings,
   UiAncestorInfo,
   UiColor,
   UiElement,
   UiIconSpec,
   UiLeafElement,
   UiLeafTarget,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextSpec,
   Verdict,
};
use state::{
   GuildCreatePayload,
   MemberListPayload,
   MemberPayload,
   MessagePayload,
   MsgAuthorCache,
   TimeoutStore,
   parse_messages,
};
pub use state::{
   MAX_GUILDS,
   MAX_MEMBERS,
   MAX_MSG_AUTHORS,
   MAX_SCANNED_MEMBERS,
};
pub use time_parse::{
   format_remaining_duration,
   parse_rfc3339_utc_ms,
};

const TICK_MS: u64 = 1_000;
/// Discord's icon with the text for screen readers, `timeout-icon-<message>`,
/// and the part of it that has the tooltip. Neither was seen on screen yet.
const ICON: &str = "timeout-icon-";
const ICON_TEXT: &str = "timeout-text";
/// What has the id of a message, in a name or beside it.
const MESSAGE_PREFIXES: &[&str] = &[
   ICON,
   "message-row-",
   "message-header-",
   "message-content-",
   "chat-row-",
];

#[derive(Clone, Debug, PartialEq, Eq, Settings)]
pub struct ShowTimeoutDurationSettings {
   #[setting(
        key = "displayStyle",
        label = "Display Style",
        description = "How to display the timeout duration",
        default = "ssalggnikool",
        options = [
            ("In the Tooltip", "tooltip"),
            ("Next to the timeout icon", "ssalggnikool"),
        ],
        requires_restart = false
    )]
   pub display_style: String,
}

fn timeout_targets() -> Vec<UiTarget> {
   vec![
      UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(ICON.to_owned())),
      UiTarget::Leaf(UiLeafTarget::IdOrAutomation(ICON_TEXT.to_owned())),
   ]
}

fn message_in(name: &str) -> Option<u64> {
   let rest = MESSAGE_PREFIXES
      .iter()
      .find_map(|prefix| name.strip_prefix(prefix))?;
   let id = rest.split(['-', '.']).next()?;
   id.parse().ok().filter(|&id| id != 0)
}

fn message_of(node: &UiNodeSnapshot) -> Option<u64> {
   let own = [node.id_name.as_deref(), node.automation_id.as_deref()];
   own.into_iter().flatten().find_map(message_in).or_else(|| {
      node.ancestors.iter().find_map(|around: &UiAncestorInfo| {
         let names = [around.id_name.as_deref(), around.automation_id.as_deref()];
         names
            .into_iter()
            .flatten()
            .find_map(message_in)
            .or_else(|| {
               around
                  .id_number
                  .filter(|&id| id != 0 && around.id_name.as_deref() == Some("msg"))
            })
      })
   })
}

fn build_timeout_element(duration: &str, name: Option<&str>, in_tooltip: bool) -> UiElement {
   let color = Some(UiColor::SemanticToken("status-danger".to_owned()));
   UiElement::Leaf(if in_tooltip {
      // Discord's own text of 2026-12.
      let who = name.unwrap_or("This user");
      UiLeafElement::Icon(UiIconSpec {
         icon_name: "Clock".to_owned(),
         size_px: Some(16.0),
         color,
         tooltip: Some(format!("{who} has {duration} remaining in timeout.")),
      })
   } else {
      UiLeafElement::Text(UiTextSpec {
         text: format!("{duration} timeout remaining"),
         color,
         font_size_px: Some(16.0),
         bold: false,
         tooltip: None,
      })
   })
}

#[phencord_sdk::plugin_v2(
    id = "showTimeoutDuration",
    name = "ShowTimeoutDuration",
    description = "Shows how much longer a user's timeout will last, either in the timeout icon tooltip or next to it",
    authors = ["aerosstube"],
    tags = ["Servers", "Utility"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, Time, UiSurface],
    needs_v2 = [UiTapLayout, Timers, DiscordRestIntercept],
    gateway_events = [
        "GUILD_CREATE",
        "GUILD_MEMBER_UPDATE",
        "GUILD_MEMBER_LIST_UPDATE",
        "MESSAGE_CREATE",
        "MESSAGE_UPDATE",
    ],
    hooks = [GatewayEvent, UiLayout, TimerCallback, AsyncCallbacks],
)]
#[derive(Debug, Default)]
pub struct ShowTimeoutDuration {
   enabled:     bool,
   store:       TimeoutStore,
   msg_authors: MsgAuthorCache,
   timer_id:    Option<u64>,
   /// The views that showed a time since the last tick.
   drawn:       Vec<Option<u64>>,
   /// Discord draws the element around the text, which is then left alone.
   sees_icon:   bool,
   has_logged:  bool,
}

impl ShowTimeoutDuration {
   pub fn tracked_timeout_count(&self) -> usize {
      self.store.len()
   }

   pub fn cached_msg_author_count(&self) -> usize {
      self.msg_authors.len()
   }

   pub fn active_timer_id(&self) -> Option<u64> {
      self.timer_id
   }

   fn sync_timer(&mut self, cx: &mut CxV2<'_, ShowTimeoutDurationSettings>) {
      if self.enabled && !self.store.is_empty() {
         if self.timer_id.is_none() {
            if let Ok(id) = cx.system().set_timer(TICK_MS, true) {
               self.timer_id = Some(id);
            }
         }
      } else if let Some(id) = self.timer_id.take() {
         let _ = cx.system().cancel_timer(id);
      }
   }

   /// Lays out what showed a time, all of the window if its view is not known.
   fn redraw(&mut self, cx: &mut CxV2<'_, ShowTimeoutDurationSettings>) {
      let drawn = std::mem::take(&mut self.drawn);
      let is_done = drawn
         .iter()
         .all(|view| view.is_some_and(|view| cx.ui_tap().notify_view(view).is_ok()));
      if !is_done {
         let _ = cx.ui().request_refresh();
      }
   }
}

impl Plugin for ShowTimeoutDuration {
   type Settings = ShowTimeoutDurationSettings;

   fn manifest() -> PluginManifest {
      ShowTimeoutDuration::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for ShowTimeoutDuration {
   fn manifest_v2() -> PluginManifestV2 {
      ShowTimeoutDuration::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      cx.rest()
         .subscribe_rest_responses(&[RestInterceptClass::ChannelMessages])?;
      cx.ui_tap().set_ui_targets(&timeout_targets())?;
      self.sync_timer(cx);
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      if let Some(id) = self.timer_id.take() {
         let _ = cx.system().cancel_timer(id);
      }
      *self = Self::default();
      let _ = cx.rest().subscribe_rest_responses(&[]);
      let _ = cx.ui_tap().set_ui_targets(&[]);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if self.enabled {
         self.redraw(cx);
      }
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      let payload = event.payload_json.as_str();
      let now_ms = cx.time().unix_ms().unwrap_or(0);
      // Filter event.name strictly BEFORE deserializing any JSON payload.
      let changed = match event.name.as_str() {
         "GUILD_CREATE" => {
            let Ok(guild) = serde_json::from_str::<GuildCreatePayload>(payload) else {
               return;
            };
            self.store.apply_guild_create(&guild, now_ms)
         },
         "GUILD_MEMBER_UPDATE" => {
            let Ok(member) = serde_json::from_str::<MemberPayload>(payload) else {
               return;
            };
            let Some(gid) = member.guild_id.as_deref() else {
               return;
            };
            self.store.apply_member(gid, &member, now_ms)
         },
         "GUILD_MEMBER_LIST_UPDATE" => {
            let Ok(list) = serde_json::from_str::<MemberListPayload>(payload) else {
               return;
            };
            let Some(gid) = list.guild_id.as_deref() else {
               return;
            };
            let mut changed = false;
            for member in list.members() {
               if member.communication_disabled_until.is_some() {
                  changed |= self.store.apply_member(gid, member, now_ms);
               }
            }
            changed
         },
         "MESSAGE_CREATE" | "MESSAGE_UPDATE" => {
            if let Ok(msg) = serde_json::from_str::<MessagePayload>(payload) {
               self.msg_authors.record(&msg, None);
            }
            return;
         },
         _ => return,
      };
      let pruned = !self.store.prune_expired(now_ms).is_empty();
      if changed || pruned {
         self.sync_timer(cx);
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_rest_intercept(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      ev: &RestInterceptEvent,
   ) -> Verdict {
      if self.enabled
         && ev.class == RestInterceptClass::ChannelMessages
         && (200..300).contains(&ev.status_code)
      {
         for msg in parse_messages(&ev.body_json) {
            self.msg_authors.record(&msg, ev.guild_id.as_deref());
         }
      }
      Verdict::Pass
   }

   fn on_timer(&mut self, cx: &mut CxV2<'_, Self::Settings>, timer_id: u64, _monotonic_ms: u64) {
      if !self.enabled || self.timer_id != Some(timer_id) {
         return;
      }
      // Host timers pass monotonic ms; read wall-clock UTC ms to compare
      // against RFC3339 expiries.
      let now_ms = cx.time().unix_ms().unwrap_or(0);
      if !self.store.prune_expired(now_ms).is_empty() {
         self.sync_timer(cx);
      }
      if !self.drawn.is_empty() {
         self.redraw(cx);
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let is_icon = node.matched_target_idx == 0;
      if !self.has_logged || is_icon && !self.sees_icon {
         self.has_logged = true;
         let what = if is_icon { ICON } else { ICON_TEXT };
         let is_known = message_of(node).is_some_and(|id| self.msg_authors.lookup(id).is_some());
         cx.log().info(&format!(
            "[showTimeoutDuration] found {what} with {} children, author known: {is_known}",
            node.child_count
         ));
      }
      self.sees_icon |= is_icon;
      if self.sees_icon != is_icon {
         return Vec::new();
      }
      let Some(author) = message_of(node).and_then(|id| self.msg_authors.lookup(id)) else {
         return Vec::new();
      };
      let now_ms = cx.time().unix_ms().unwrap_or(0);
      let Some(left) = self
         .store
         .remaining_ms(author.guild.as_deref(), &author.id, now_ms)
      else {
         return Vec::new();
      };
      if !self.drawn.contains(&node.view_id) {
         self.drawn.push(node.view_id);
      }
      vec![UiOp::PushElement(build_timeout_element(
         &format_remaining_duration(left),
         author.name.as_deref(),
         cx.settings().display_style == "tooltip",
      ))]
   }
}

#[cfg(test)] mod tests;
