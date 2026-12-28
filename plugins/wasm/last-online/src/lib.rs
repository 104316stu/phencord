//! `LastOnline`: how long ago people were online, under their name.
//! Discord does not tell, so it only knows what it saw itself. The times stay
//! in Phencord's local storage.
#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]

mod book;
#[cfg(test)] mod tests;

use book::{
   Book,
   Channel,
   Presence,
   Ready,
   Relationship,
   Supplemental,
   ago,
};
use phencord_sdk::*;

const SAVED: &str = "people";
/// When it last ran, for those who were online then.
const ALIVE: &str = "alive";
const TICK_MS: u64 = 60_000;
const ALIVE_TICKS: u32 = 5;
const DM_ROW: &str = "dm-wrap";
const DM_NAME: &str = "dm-name-box";

#[derive(Clone, Debug, Settings)]
pub struct LastOnlineSettings {
   #[setting(
      key = "dms",
      label = "Show In Direct Messages",
      description = "Show it in your list of direct messages",
      default = true
   )]
   pub dms: bool,
}

#[phencord_sdk::plugin_v2(
    id = "lastOnline",
    name = "LastOnline",
    description = "Shows how long ago somebody was online, under their name. Counts from the moment you turn it on.",
    authors = ["104316stu"],
    tags = ["Friends"],
    default_enabled = false,
    requires_restart = false,
    needs = [Gateway, LocalStore, Time],
    needs_v2 = [UiTapLayout, Timers],
    gateway_events = ["READY", "READY_SUPPLEMENTAL", "PRESENCE_UPDATE", "CHANNEL_CREATE", "RELATIONSHIP_ADD"],
    hooks = [GatewayEvent, UiLayout, TimerCallback],
)]
#[derive(Debug, Default)]
pub struct LastOnline {
   enabled: bool,
   book:    Book,
   timer:   Option<u64>,
   ticks:   u32,
   /// When something that is drawn has to be drawn anew.
   due:     Option<u64>,
}

type Ctx<'a> = CxV2<'a, LastOnlineSettings>;

fn now(cx: &mut Ctx<'_>) -> u64 {
   cx.time().unix_ms().unwrap_or(0) / 1000
}

fn number_of(node: &UiNodeSnapshot, name: &str) -> Option<u64> {
   node
      .ancestors
      .iter()
      .find(|a| a.id_name.as_deref() == Some(name))
      .and_then(|a| a.id_number)
}

impl LastOnline {
   fn save(&mut self, cx: &mut Ctx<'_>) {
      if self.book.dirty && cx.store().set(SAVED, &self.book.save()).is_ok() {
         self.book.dirty = false;
      }
   }
   fn save_alive(&mut self, cx: &mut Ctx<'_>) {
      let now = now(cx);
      if now != 0 && self.book.anyone_online() {
         let _ = cx.store().set(ALIVE, &now.to_string());
      }
   }
}

impl Plugin for LastOnline {
   type Settings = LastOnlineSettings;
   fn manifest() -> PluginManifest {
      LastOnline::manifest()
   }
   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for LastOnline {
   fn manifest_v2() -> PluginManifestV2 {
      LastOnline::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      let saved = cx.store().get(SAVED).ok().flatten().unwrap_or_default();
      let alive = cx
         .store()
         .get(ALIVE)
         .ok()
         .flatten()
         .and_then(|a| a.parse().ok())
         .unwrap_or(0);
      self.book = Book::load(&saved, alive);
      cx.ui_tap()
         .set_ui_targets(&[UiTarget::ParentOf(ParentTarget {
            child: UiLeafTarget::IdOrAutomation(DM_NAME.to_owned()),
            depth: 2,
         })])?;
      self.timer = cx.system().set_timer(TICK_MS, true).ok();
      self.enabled = true;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      self.enabled = false;
      self.save(cx);
      self.save_alive(cx);
      if let Some(timer) = self.timer.take() {
         let _ = cx.system().cancel_timer(timer);
      }
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui().request_refresh();
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      let _ = cx.ui().request_refresh();
   }

   fn on_gateway_event_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>, event: &GatewayEvent) {
      if !self.enabled {
         return;
      }
      let now = now(cx);
      let json = event.payload_json.as_str();
      let changed = match event.name.as_str() {
         "READY" => {
            if let Ok(ready) = serde_json::from_str::<Ready>(json) {
               self.book.ready(&ready);
            }
            return;
         },
         "READY_SUPPLEMENTAL" => {
            let Ok(more) = serde_json::from_str::<Supplemental>(json) else {
               return;
            };
            self
               .book
               .supplemental(&more.merged_presences.unwrap_or_default(), now);
            self.save(cx);
            self.save_alive(cx);
            true
         },
         "PRESENCE_UPDATE" => {
            serde_json::from_str::<Presence>(json).is_ok_and(|p| self.book.presence(&p, now))
         },
         "CHANNEL_CREATE" => {
            if let Ok(channel) = serde_json::from_str::<Channel>(json) {
               self.book.channel(&channel);
            }
            false
         },
         "RELATIONSHIP_ADD" => {
            if let Ok(new) = serde_json::from_str::<Relationship>(json) {
               self.book.friend(&new);
            }
            false
         },
         _ => false,
      };
      self.book.heard = now;
      // Discord draws the row anew itself, but may have been faster than this.
      if changed && self.due.is_none() {
         self.due = Some(now);
      }
   }

   fn on_timer(&mut self, cx: &mut CxV2<'_, Self::Settings>, timer_id: u64, _monotonic_ms: u64) {
      if !self.enabled || self.timer != Some(timer_id) {
         return;
      }
      self.save(cx);
      self.ticks = self.ticks.wrapping_add(1);
      if self.ticks.is_multiple_of(ALIVE_TICKS) {
         self.save_alive(cx);
      }
      if self.due.is_some_and(|due| due <= now(cx)) {
         self.due = None;
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if !self.enabled {
         return Vec::new();
      }
      let person = match node.matched_target_idx {
         0 if cx.settings().dms => {
            number_of(node, DM_ROW).and_then(|channel| self.book.at_the_other_end(channel))
         },
         _ => None,
      };
      let Some(at) = person.and_then(|p| self.book.last_online(p)) else {
         return Vec::new();
      };
      let now = now(cx);
      let (text, more) = ago(now.saturating_sub(at));
      self.due = Some(self.due.map_or(now + more, |due| due.min(now + more)));
      let line = UiLeafElement::Text(UiTextSpec {
         text,
         color: Some(UiColor::SemanticToken("text-muted".to_owned())),
         font_size_px: Some(12.0),
         bold: false,
         tooltip: None,
      });
      // Without a gap Phencord draws it as Discord draws a status there.
      vec![UiOp::PushElement(UiElement::Column(UiBoxSpec {
         gap_px:     Some(0.0),
         padding_px: None,
         children:   vec![line],
      }))]
   }
}
