//! The rows in the menus of Discord, and the button of a deleted message.

use phencord_sdk::{
   DynamicMenuItem,
   MenuKind,
   MenuRow,
   MenuTarget,
   UiColor,
   UiElement,
   UiIconButtonSpec,
   UiIconSpec,
   UiLeafElement,
   UiOp,
};

use crate::{
   Ctx,
   KeepDeleted,
   READ_PER_CALL_BYTES,
   entry::Look,
   kept::Place,
};

const MENU_TOGGLE: &str = "keepDeleted.toggle";
pub const MENU_CLEAR: &str = "keepDeleted.clear";
const MENU_CLEAR_CHANNEL: &str = "keepDeleted.clearChannel";
const MENU_CLEAR_BELOW: &str = "keepDeleted.clearBelow";
/// Rows of the menu of a message that do nothing for a deleted one.
const NOT_FOR_DELETED: [&str; 10] = [
   "edit",
   "reply",
   "forward",
   "thread",
   "pin",
   "delete",
   "mark-unread",
   "apps",
   "bookmark",
   "reminder",
];
/// The host takes everything else out of a toolbar for this name.
const ONLY: &str = "KeepDeleted:only";

impl KeepDeleted {
   /// The deleted message a menu was opened on.
   fn menu_message(&self, target: &MenuTarget) -> Option<u64> {
      let id = target.message_id.as_deref()?.parse().ok()?;
      self.deleted.contains_key(&id).then_some(id)
   }

   /// Deleted messages still shown in the channel a menu was opened on.
   fn in_channel(&self, target: &MenuTarget) -> impl Iterator<Item = u64> + '_ {
      let channel = target.channel_id.as_deref().and_then(|c| c.parse().ok());
      self
         .deleted
         .iter()
         .filter(move |(_, m)| Some(m.channel) == channel && m.look != Look::Gone)
         .map(|(&id, _)| id)
   }

   pub fn menu_items(&self, target: &MenuTarget) -> Vec<DynamicMenuItem> {
      match target.kind {
         MenuKind::Message => {
            let mut rows = Vec::new();
            if self.menu_message(target).is_some() {
               rows.push(
                  MenuRow::new(MENU_TOGGLE, "Toggle Deleted Highlight")
                     .icon("Eye")
                     .without(&NOT_FOR_DELETED),
               );
               rows.push(
                  MenuRow::new(MENU_CLEAR, "Clear Message History")
                     .icon("PaperClock")
                     .danger(),
               );
            }
            if menu_place(target).is_some_and(|p| self.missing_after(p).next().is_some()) {
               rows.push(
                  MenuRow::new(MENU_CLEAR_BELOW, "Clear Deleted Messages Below")
                     .icon("PaperClock")
                     .danger(),
               );
            }
            rows.into_iter().map(MenuRow::build).collect()
         },
         MenuKind::Channel | MenuKind::User if self.in_channel(target).next().is_some() => {
            let row = MenuRow::new(MENU_CLEAR_CHANNEL, "Clear Message Log")
               .icon("PaperClock")
               .danger()
               .group_end(&["mark-channel-read", "mark-channel-unread", "=Mark As Read"]);
            vec![row.build()]
         },
         _ => Vec::new(),
      }
   }

   pub fn clicked(&mut self, cx: &mut Ctx<'_>, item_id: &str, target: &MenuTarget) {
      let ids: Vec<u64> = match item_id {
         MENU_TOGGLE | MENU_CLEAR => self.menu_message(target).into_iter().collect(),
         MENU_CLEAR_CHANNEL => self.in_channel(target).collect(),
         MENU_CLEAR_BELOW => {
            menu_place(target)
               .map(|place| self.missing_after(place).collect())
               .unwrap_or_default()
         },
         _ => return,
      };
      for id in ids {
         if let Some(message) = self.deleted.get_mut(&id) {
            message.look = match (item_id, message.look) {
               (MENU_TOGGLE, Look::Plain) => Look::Red,
               (MENU_TOGGLE, _) => Look::Plain,
               _ => Look::Gone,
            };
            self.to_save.push(id);
         }
      }
      self.sync_log(cx, READ_PER_CALL_BYTES);
      let _ = cx.ui().request_refresh();
   }

   /// A click on the button of a deleted message.
   pub fn clear(&mut self, cx: &mut Ctx<'_>, id: u64) {
      if let Some(message) = self.deleted.get_mut(&id) {
         message.look = Look::Gone;
         self.to_save.push(id);
         self.sync_log(cx, READ_PER_CALL_BYTES);
         let _ = cx.ui().request_refresh();
      }
   }

   /// The toolbar of a deleted message has one button.
   pub fn toolbar(&self, id: u64) -> Vec<UiOp> {
      if self.deleted.get(&id).is_none_or(|m| m.look != Look::Red) {
         return Vec::new();
      }
      let only = UiLeafElement::Icon(UiIconSpec {
         icon_name: ONLY.to_owned(),
         color:     None,
         size_px:   None,
         tooltip:   None,
      });
      let button = UiLeafElement::IconButton(UiIconButtonSpec {
         action_id:    MENU_CLEAR.to_owned(),
         icon_name:    "PaperClock".to_owned(),
         tooltip:      Some("Clear history".to_owned()),
         target_id:    Some(id.to_string()),
         payload_json: None,
         color:        Some(UiColor::SemanticToken("icon-default".to_owned())),
         active:       false,
      });
      [only, button]
         .map(|leaf| UiOp::PushElement(UiElement::Leaf(leaf)))
         .into()
   }
}

fn menu_place(target: &MenuTarget) -> Option<Place> {
   let number = |id: &Option<String>| id.as_deref()?.parse().ok();
   Some((number(&target.channel_id)?, number(&target.message_id)?))
}
