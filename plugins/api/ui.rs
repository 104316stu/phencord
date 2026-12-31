//! Safe types for plugins that change Discord's interface (`HookCaps::UI`).
//!
//! A plugin names the elements it wants in [`NativePlugin::ui_targets`](super::NativePlugin) and
//! gets each of them in `on_ui` right before Discord lays the element out,
//! every time it does. It can insert native elements described by [`Ui`],
//! remove children or hide the element. Texts inside the elements named in
//! `ui_text_scopes` reach `on_ui_text` and can be rewritten there.
//! Clicks on inserted buttons come back through `on_ui_action`.
//!
//! Discord keeps unchanged parts of the window between frames. Phencord lays
//! the window out again when UI plugins are switched or the config changes; a
//! plugin whose output changes for another reason than that or Discord's own
//! re-render calls `PluginContext::refresh_ui`.

/// Picks Discord elements by what identifies them in Discord's element tree
/// (`lab tree` shows it).
// Plugin API: not every part has a consumer plugin yet.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiTarget {
   /// Element id: the full name (`tb-pins`) or the name part of a numbered id
   /// (`msg` in `msg#<message id>`). When the id belongs to a component rather
   /// than a `Div`, the targets are the outermost `Div`s with an id inside it.
   Id(&'static str),
   /// Element id that starts with this text, for ids that carry data in the
   /// name itself such as `embed-article-<message id>-<n>`. Components are
   /// handled as for `Id`.
   IdPrefix(&'static str),
   /// Automation id, for example `chat-composer` or `cm1-root-reply`.
   Automation(&'static str),
   /// Prefix match on `Interactivity::automation_id` (`+0xd0`).
   AutomationPrefix(&'static str),
   /// Exact match on either `element_id.name` or `automation_id` (emits at most
   /// one hit per `Div`).
   IdOrAutomation(&'static str),
   /// Prefix match on either `element_id.name` or `automation_id` (emits at
   /// most one hit per `Div`).
   IdOrAutomationPrefix(&'static str),
   /// Accessibility label, for example `Message Actions`.
   Label(&'static str),
   /// The element that directly contains an element picked by the inner target,
   /// also when Discord wraps that element in a component. It is learned from
   /// the frame in which the inner element is laid out, so `on_ui` sees the
   /// container from the next frame on (Phencord asks Discord for that frame at
   /// once). Only containers with an element id or a stable position under one
   /// can be learned. Nested, it goes further up: `ParentOf(&ParentOf(&x))` is
   /// the element around that container (four levels at most).
   ParentOf(&'static UiTarget),
   /// Every `Div` inside an element or component picked by the inner target,
   /// including anonymous `Div`s that carry no element id of their own.
   Within(&'static UiTarget),
}

/// Text colour from Discord's live theme, or a fixed `0xRRGGBB`.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiColor {
   Normal,
   Strong,
   Muted,
   Link,
   Error,
   /// The icons of Discord's own buttons.
   Icon,
   /// Cannot be seen.
   Clear,
   Rgb(u32),
}

/// Modifier key bitmask reported in [`UiAction::modifiers`] and matched by
/// [`UiMouseAction`].
pub const MOD_CTRL: u8 = 1;
pub const MOD_SHIFT: u8 = 2;
pub const MOD_ALT: u8 = 4;
pub const MOD_PLATFORM: u8 = 8;

/// What a click or mouse listener reports to `on_ui_action`: a plugin-defined
/// key, an argument (such as a message or role id), click count, and active
/// modifier keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct UiAction {
   pub key:             u32,
   pub arg:             u64,
   /// Click count (`1` for a single or keyboard click, `2` for a double-click).
   pub clicks:          u8,
   /// Modifier bitmask (`MOD_CTRL | MOD_SHIFT | MOD_ALT | MOD_PLATFORM`).
   pub modifiers:       u8,
   /// True only for real pointer events (false for `ClickEvent::Keyboard` or
   /// synthetic actions).
   pub trusted_pointer: bool,
}

#[allow(dead_code)]
impl UiAction {
   pub const fn new(key: u32, arg: u64) -> Self {
      Self {
         key,
         arg,
         clicks: 0,
         modifiers: 0,
         trusted_pointer: false,
      }
   }
}

/// Mouse button codes matching GPUI's `MouseButton` discriminant.
#[allow(dead_code)]
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
   Back    = 0,
   Forward = 1,
   Left    = 2,
   Right   = 3,
   Middle  = 4,
}

/// GPUI event dispatch phase.
#[allow(dead_code)]
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DispatchPhase {
   Bubble  = 0,
   Capture = 1,
}

/// Configuration for a raw mouse-down or mouse-up listener attached to an
/// existing element.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UiMouseAction {
   pub button:           MouseButton,
   pub phase:            DispatchPhase,
   /// Optional exact modifier bitmask filter (`None` matches any modifier
   /// state).
   pub modifiers:        Option<u8>,
   /// When `true`, clears GPUI's propagation flag so subsequent listeners do
   /// not run.
   pub stop_propagation: bool,
   pub action:           UiAction,
}

#[allow(dead_code)]
impl UiMouseAction {
   pub const fn new(button: MouseButton, phase: DispatchPhase, action: UiAction) -> Self {
      Self {
         button,
         phase,
         modifiers: None,
         stop_propagation: false,
         action,
      }
   }

   pub const fn with_modifiers(mut self, modifiers: u8) -> Self {
      self.modifiers = Some(modifiers);
      self
   }

   pub const fn stop_propagation(mut self) -> Self {
      self.stop_propagation = true;
      self
   }
}

/// Native elements a plugin inserts, built with Discord's own components.
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq)]
pub enum Ui {
   /// A line of text in the surrounding font.
   Text {
      text:   String,
      color:  Option<UiColor>,
      size:   Option<f32>,
      weight: Option<f32>,
   },
   /// Non-interactive Mana icon glyph (`Folder`, `Copy`, ...); clicks fall
   /// through to parents.
   Icon {
      icon:  &'static str,
      size:  f32,
      color: Option<UiColor>,
   },
   /// `ui` with a bubble that says `text` while the mouse is over it. Clicks
   /// still go to what is around it.
   Tooltip { ui: Box<Ui>, text: String },
   /// The picture of a person, which is round, or of a role, from an address
   /// of Discord's own.
   Picture {
      url:   String,
      size:  f32,
      round: bool,
   },
   /// Discord's icon button with a hover tooltip. `icon` is a Mana icon name
   /// such as `Language`, `Copy` or `Bell`; an unknown name shows `fallback`
   /// text instead.
   IconButton {
      icon:     &'static str,
      fallback: &'static str,
      tooltip:  String,
      size:     f32,
      /// The muted color of Discord's own icon buttons without one.
      color:    Option<UiColor>,
      action:   UiAction,
   },
   /// Discord's text button.
   Button { label: String, action: UiAction },
   /// Children side by side, centred vertically.
   Row {
      gap:      f32,
      padding:  f32,
      children: Vec<Ui>,
   },
   /// Children below each other.
   Column {
      gap:      f32,
      padding:  f32,
      children: Vec<Ui>,
   },
}

#[allow(dead_code)]
impl Ui {
   pub fn text(text: impl Into<String>) -> Self {
      Self::Text {
         text:   text.into(),
         color:  None,
         size:   None,
         weight: None,
      }
   }

   /// A non-interactive Mana icon glyph sized in logical pixels.
   pub fn icon(icon: &'static str, size: f32) -> Self {
      Self::Icon {
         icon,
         size,
         color: None,
      }
   }

   /// Sets the colour of a [`Ui::Text`], [`Ui::Icon`] or [`Ui::IconButton`],
   /// other kinds stay unchanged.
   pub fn color(mut self, value: UiColor) -> Self {
      match &mut self {
         Self::Text { color, .. } | Self::Icon { color, .. } | Self::IconButton { color, .. } => {
            *color = Some(value);
         },
         _ => {},
      }
      self
   }

   /// Sets the space around the children of a [`Ui::Row`] or [`Ui::Column`],
   /// other kinds stay unchanged.
   pub fn padding(mut self, px: f32) -> Self {
      if let Self::Row { padding, .. } | Self::Column { padding, .. } = &mut self {
         *padding = px;
      }
      self
   }

   /// Sets the font size in pixels of a [`Ui::Text`], other kinds stay
   /// unchanged.
   pub fn size(mut self, px: f32) -> Self {
      if let Self::Text { size, .. } = &mut self {
         *size = Some(px);
      }
      self
   }

   /// Sets the font weight (400 regular, 600 semibold) of a [`Ui::Text`].
   pub fn weight(mut self, value: f32) -> Self {
      if let Self::Text { weight, .. } = &mut self {
         *weight = Some(value);
      }
      self
   }

   /// An icon button the size of the buttons in Discord's message hover bar.
   pub fn icon_button(icon: &'static str, tooltip: impl Into<String>, action: UiAction) -> Self {
      Self::IconButton {
         icon,
         fallback: "?",
         tooltip: tooltip.into(),
         size: 28.0,
         color: None,
         action,
      }
   }

   pub fn button(label: impl Into<String>, action: UiAction) -> Self {
      Self::Button {
         label: label.into(),
         action,
      }
   }

   /// The same with every length `zoom` times as long. Plugins give lengths
   /// for a Discord at 100%, and Discord's own elements grow with its zoom. A
   /// text without a size has that of the text around it, which has grown.
   pub fn scaled(self, zoom: f32) -> Self {
      match self {
         Self::Text {
            text,
            color,
            size,
            weight,
         } => {
            Self::Text {
               text,
               color,
               size: size.map(|px| px * zoom),
               weight,
            }
         },
         Self::Icon { icon, size, color } => {
            Self::Icon {
               icon,
               size: size * zoom,
               color,
            }
         },
         Self::Tooltip { ui, text } => {
            Self::Tooltip {
               ui: Box::new(ui.scaled(zoom)),
               text,
            }
         },
         Self::Picture { url, size, round } => {
            Self::Picture {
               url,
               size: size * zoom,
               round,
            }
         },
         Self::IconButton {
            icon,
            fallback,
            tooltip,
            size,
            color,
            action,
         } => {
            Self::IconButton {
               icon,
               fallback,
               tooltip,
               size: size * zoom,
               color,
               action,
            }
         },
         // Discord draws its text button itself.
         Self::Button { .. } => self,
         Self::Row {
            gap,
            padding,
            children,
         } => {
            Self::Row {
               gap:      gap * zoom,
               padding:  padding * zoom,
               children: children.into_iter().map(|c| c.scaled(zoom)).collect(),
            }
         },
         Self::Column {
            gap,
            padding,
            children,
         } => {
            Self::Column {
               gap:      gap * zoom,
               padding:  padding * zoom,
               children: children.into_iter().map(|c| c.scaled(zoom)).collect(),
            }
         },
      }
   }

   pub fn row(gap: f32, children: Vec<Ui>) -> Self {
      Self::Row {
         gap,
         padding: 0.0,
         children,
      }
   }

   pub fn column(gap: f32, children: Vec<Ui>) -> Self {
      Self::Column {
         gap,
         padding: 0.0,
         children,
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn scaled_changes_every_length_and_nothing_else() {
      let button = Ui::icon_button("Language", "Translate", UiAction::new(1, 0));
      let ui = Ui::row(4.0, vec![
         Ui::text("a"),
         Ui::text("b").size(12.0),
         Ui::icon("Clock", 20.0),
         Ui::column(2.0, vec![button.clone()]).padding(2.0),
         Ui::button("Go", UiAction::new(2, 0)),
      ])
      .padding(8.0);
      let Ui::Row {
         gap,
         padding,
         children,
      } = ui.clone().scaled(1.5)
      else {
         panic!("no row any more");
      };
      assert_eq!((gap, padding), (6.0, 12.0));
      assert_eq!(children[0], Ui::text("a"));
      assert_eq!(children[1], Ui::text("b").size(18.0));
      assert_eq!(children[2], Ui::icon("Clock", 30.0));
      let Ui::Column {
         gap,
         padding,
         children: inner,
      } = &children[3]
      else {
         panic!("no column any more");
      };
      assert_eq!((*gap, *padding), (3.0, 3.0));
      assert!(matches!(inner[0], Ui::IconButton { size, .. } if size == 42.0));
      assert_eq!(children[4], Ui::button("Go", UiAction::new(2, 0)));
      assert_eq!(ui.clone().scaled(1.0), ui);
   }
}
