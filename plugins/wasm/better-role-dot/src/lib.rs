//! WASM v0.2 port of `BetterRoleDot` (`betterRoleDot`).

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

use std::collections::{
   HashMap,
   VecDeque,
};

use phencord_sdk::{
   Cx,
   CxV2,
   DispatchPhase,
   MouseButton,
   Plugin,
   PluginError,
   PluginManifest,
   PluginManifestV2,
   PluginV2,
   SettingValue,
   Settings,
   TextContext,
   ToastKind,
   UiColor,
   UiLeafTarget,
   UiMouseBinding,
   UiMouseEvent,
   UiMouseVerdict,
   UiNodeSnapshot,
   UiOp,
   UiTarget,
   UiTextOp,
   UiTextSnapshot,
};

/// The view Discord draws a dot with, wherever it is.
const ROLE_DOT_ID: &str = "leyline::hosted::role_dot::RoleDot";
/// What Discord puts around the dots in chat and in the member list to show
/// the name of the role.
const HINT_ID: &str = "{}-{}";
/// A message, its number is the message.
const MESSAGE_ID: &str = "msg";
const MESSAGE_AUTHOR_PREFIX: &str = "message-author-";
/// The list of channels, its number is the open server.
const CHANNEL_LIST_ID: &str = "channel-list-box";
/// What stands in its place when no server is open. Groups have a member list
/// too.
const DM_LIST_ID: &str = "dm-list-box";
/// A person in the member list, its number is the person.
const MEMBER_ID: &str = "member";
const MEMBER_LIST_ID: &str = "member-list";
/// A profile, the element around a dot is the whole role there.
const PROFILE_ID: &str = "profile-body";
const ACTION_COPY: &str = "role-dot-copy";
const MAX_COLORS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Settings)]
pub struct BetterRoleDotSettings {
   #[setting(
      key = "bothStyles",
      label = "Both Styles",
      description = "Color names in chat and in the member list too, not only the role dot",
      default = false
   )]
   pub both_styles:                       bool,
   #[setting(
      key = "copyRoleColorInProfilePopout",
      label = "Copy Role Color In Profile Popout",
      description = "Also copy the color when you click a role's dot on a profile",
      default = false
   )]
   pub copy_role_color_in_profile_popout: bool,
}

/// Which place is open on the left, so member-list colors stay on their server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Open {
   #[default]
   Unknown,
   Guild(u64),
   Dms,
}

/// What has the color of a dot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Colored {
   /// The dot itself, by the number of the element it is in.
   Dot(u64),
   /// The author of a message.
   Author(u64),
   /// A person in the member list of one server, or before the server is known.
   Member(Option<u64>, u64),
}

/// The colors of the dots Discord has drawn last.
#[derive(Debug, Default)]
struct Colors {
   map:   HashMap<Colored, u32>,
   order: VecDeque<Colored>,
}

impl Colors {
   /// `true` if the color is not the one that was there.
   fn insert(&mut self, name: Colored, rgb: u32) -> bool {
      let old = self.map.insert(name, rgb);
      if old.is_none() {
         self.order.push_back(name);
         if self.order.len() > MAX_COLORS {
            if let Some(oldest) = self.order.pop_front() {
               self.map.remove(&oldest);
            }
         }
      }
      old != Some(rgb)
   }

   fn remove(&mut self, name: &Colored) {
      if self.map.remove(name).is_some() {
         self.order.retain(|existing| existing != name);
      }
   }
}

fn targets(settings: BetterRoleDotSettings) -> Vec<UiTarget> {
   let id = |id: &str| UiLeafTarget::Id(id.to_owned());
   let mut targets = vec![
      UiTarget::Within(id(ROLE_DOT_ID)),
      UiTarget::Leaf(id(HINT_ID)),
   ];
   if settings.copy_role_color_in_profile_popout {
      targets.push(UiTarget::Within(id(PROFILE_ID)));
   }
   if settings.both_styles {
      targets.push(UiTarget::Leaf(id(CHANNEL_LIST_ID)));
      targets.push(UiTarget::Leaf(id(DM_LIST_ID)));
      targets.push(UiTarget::Leaf(id(MEMBER_ID)));
   }
   targets
}

fn text_scopes(settings: BetterRoleDotSettings) -> Vec<UiTarget> {
   if !settings.both_styles {
      return Vec::new();
   }
   [MESSAGE_ID, MEMBER_LIST_ID]
      .map(|id| UiTarget::Leaf(UiLeafTarget::Id(id.to_owned())))
      .to_vec()
}

/// The color of the circle in a dot. What is around it has a child.
fn circle_color(node: &UiNodeSnapshot) -> Option<u32> {
   let rgba = node.background_rgba.filter(|_| node.child_count == 0)?;
   (rgba & 0xFF != 0).then_some(rgba >> 8)
}

fn member_colored(open: Open, user: u64) -> Option<Colored> {
   match open {
      Open::Guild(guild) => Some(Colored::Member(Some(guild), user)),
      Open::Unknown => Some(Colored::Member(None, user)),
      Open::Dms => None,
   }
}

fn name_next_to(node: &UiNodeSnapshot, open: Open) -> Option<Colored> {
   // From the square the circle is in up to the row.
   let mut in_line = 0;
   for around in &node.ancestors {
      match (around.id_name.as_deref(), around.id_number) {
         // The author stands in a line of their own. The dot of the message
         // this one answers has no such line around it.
         (Some(MESSAGE_ID), Some(message)) if in_line == 3 => {
            return Some(Colored::Author(message));
         },
         (Some(MEMBER_ID), Some(user)) => return member_colored(open, user),
         (Some("el"), _) => in_line += 1,
         (None | Some(HINT_ID | "chat-visit-{}"), _) => {},
         _ => return None,
      }
   }
   None
}

fn name_in_text(snap: &UiTextSnapshot, open: Open) -> Option<Colored> {
   let nearest = snap.id_path.last()?;
   if snap.context == TextContext::MessageAuthor {
      let message = nearest.strip_prefix(MESSAGE_AUTHOR_PREFIX)?;
      return message.parse().ok().map(Colored::Author);
   }
   // `mh.0.kmember-list-rows.k<user>.kmb-<user>.1.0.0`
   let (_, user) = nearest.split_once(".kmb-")?;
   let user = user.split('.').next()?.parse().ok()?;
   member_colored(open, user)
}

#[phencord_sdk::plugin_v2(
    id = "betterRoleDot",
    name = "BetterRoleDot",
    description = "Copies a role's color code when you click its dot, and can color names in chat and in the member list as well",
    authors = ["aerosstube"],
    tags = ["Roles", "Appearance"],
    default_enabled = false,
    requires_restart = false,
    needs = [Notifications],
    needs_v2 = [UiTapLayout, UiTapText, UiTapMouse, ClipboardWrite],
    hooks = [UiLayout, UiText, UiMouse],
)]
#[derive(Debug, Default)]
pub struct BetterRoleDot {
   enabled:        bool,
   open:           Open,
   /// The member whose row is laid out, until its dot or its name comes.
   pending_member: Option<Colored>,
   colors:         Colors,
}

impl Plugin for BetterRoleDot {
   type Settings = BetterRoleDotSettings;

   fn manifest() -> PluginManifest {
      BetterRoleDot::manifest()
   }

   fn enable(&mut self, _cx: &mut Cx<'_, Self::Settings>) -> Result<(), PluginError> {
      Ok(())
   }
}

impl PluginV2 for BetterRoleDot {
   fn manifest_v2() -> PluginManifestV2 {
      BetterRoleDot::manifest_v2()
   }

   fn enable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) -> Result<(), PluginError> {
      self.enabled = true;
      let settings = *cx.settings();
      cx.ui_tap().set_ui_targets(&targets(settings))?;
      cx.ui_tap().set_ui_text_scopes(&text_scopes(settings))?;
      Ok(())
   }

   fn disable_v2(&mut self, cx: &mut CxV2<'_, Self::Settings>) {
      *self = Self::default();
      let _ = cx.ui_tap().set_ui_targets(&[]);
      let _ = cx.ui_tap().set_ui_text_scopes(&[]);
   }

   fn on_setting_changed_v2(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      _key: &str,
      _value: &SettingValue,
   ) {
      if self.enabled {
         let settings = *cx.settings();
         if !settings.both_styles {
            self.open = Open::Unknown;
            self.pending_member = None;
         }
         let _ = cx.ui_tap().set_ui_targets(&targets(settings));
         let _ = cx.ui_tap().set_ui_text_scopes(&text_scopes(settings));
         let _ = cx.ui().request_refresh();
      }
   }

   fn on_ui(&mut self, cx: &mut CxV2<'_, Self::Settings>, node: &UiNodeSnapshot) -> Vec<UiOp> {
      if node.matched_target_idx == 0 {
         let Some(rgb) = circle_color(node) else {
            return Vec::new();
         };
         // The circle is in a square, and that is in what gets clicked.
         let dot = node.ancestors.get(1).and_then(|around| around.id_number);
         let next_to = cx
            .settings()
            .both_styles
            .then(|| name_next_to(node, self.open))
            .flatten();
         if next_to.is_some() && next_to == self.pending_member {
            self.pending_member = None;
         }
         for colored in dot.map(Colored::Dot).into_iter().chain(next_to) {
            // Both were there before the circle.
            if self.colors.insert(colored, rgb) {
               let _ = cx.ui().request_refresh();
            }
         }
         return Vec::new();
      }
      match (node.id_name.as_deref(), node.id_number) {
         (Some(CHANNEL_LIST_ID), Some(guild)) => {
            self.open = Open::Guild(guild);
            return Vec::new();
         },
         (Some(DM_LIST_ID), _) => {
            self.open = Open::Dms;
            return Vec::new();
         },
         (Some(MEMBER_ID), Some(user)) => {
            self.pending_member = member_colored(self.open, user);
            return Vec::new();
         },
         _ => {},
      }
      // Discord does not tell the dot itself about clicks.
      node
         .id_number
         .and_then(|id| self.colors.map.get(&Colored::Dot(id)))
         .map(|rgb| {
            UiOp::AttachMouseDown(UiMouseBinding {
               action_id:    ACTION_COPY.to_owned(),
               button:       MouseButton::Left,
               phase:        DispatchPhase::Bubble,
               target_id:    Some(format!("#{rgb:06x}")),
               payload_json: None,
            })
         })
         .into_iter()
         .collect()
   }

   fn on_ui_text(
      &mut self,
      _cx: &mut CxV2<'_, Self::Settings>,
      snap: &UiTextSnapshot,
   ) -> Vec<UiTextOp> {
      let Some(name) = name_in_text(snap, self.open) else {
         return Vec::new();
      };
      // The dot comes before the name. A row without one has lost its role.
      if self.pending_member == Some(name) {
         self.colors.remove(&name);
      }
      self
         .colors
         .map
         .get(&name)
         .map(|rgb| UiTextOp::SetColor(UiColor::Rgba((rgb << 8) | 0xFF)))
         .into_iter()
         .collect()
   }

   fn on_ui_mouse_action(
      &mut self,
      cx: &mut CxV2<'_, Self::Settings>,
      ev: &UiMouseEvent,
   ) -> UiMouseVerdict {
      let color = ev
         .target_id
         .as_deref()
         .filter(|_| ev.action_id == ACTION_COPY);
      if let Some(color) = color {
         if cx.system().copy_text(color).is_ok() {
            let _ = cx
               .system()
               .show_typed_toast(&format!("Copied {color}"), ToastKind::Success);
         }
      }
      UiMouseVerdict {
         // The member under the dot would open their profile.
         stop_propagation: color.is_some(),
      }
   }
}

#[cfg(test)] mod tests;
