//! Icon, place and submenu of a plugin row in a context menu.
//!
//! The `dynamic-menu-item` record of the WIT contract has no field for these,
//! and with another one no plugin built before could be loaded any more. They
//! go through `sublabel` instead, which the host does not draw: an older host
//! shows the same rows as plain ones at the end of the menu.

use crate::types_v2_ui::DynamicMenuItem;

const FIELD: char = '\u{1F}';
const PART: char = '\u{1E}';

/// Where a row goes among Discord's own rows. An anchor is the id of one of
/// them, or its label after a `=` for the rows without an id. The first anchor
/// the menu has counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MenuRowPlace {
   /// Below all other rows.
   #[default]
   End,
   /// Directly above the anchor.
   Before(Vec<String>),
   /// Directly below the anchor.
   After(Vec<String>),
   /// At the end of the group the anchor is in.
   GroupEnd(Vec<String>),
   /// At the end of the last group but one, above `Copy ID`.
   BeforeLastGroup,
}

/// The row a submenu opens from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuRowParent {
   pub id:    String,
   pub label: String,
   pub icon:  Option<String>,
}

/// What a row has besides the fields of [`DynamicMenuItem`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuRowStyle {
   /// Name of a Mana icon (`Language`, `Copy`, ...).
   pub icon:    Option<String>,
   /// The place of the row, or of its parent when it is in a submenu.
   pub place:   MenuRowPlace,
   pub parent:  Option<MenuRowParent>,
   /// Ids of Discord's own rows that the menu is shown without.
   pub without: Vec<String>,
}

impl MenuRowStyle {
   fn encode(&self) -> String {
      let mut out = String::from(FIELD);
      let mut field = |key: char, parts: &[&str]| {
         out.push(key);
         out.push_str(&parts.join(&PART.to_string()));
         out.push(FIELD);
      };
      if let Some(icon) = &self.icon {
         field('i', &[icon]);
      }
      let anchors = |a: &'_ [String]| {
         a.iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\u{1E}")
      };
      match &self.place {
         MenuRowPlace::End => {},
         MenuRowPlace::Before(a) => field('b', &[&anchors(a)]),
         MenuRowPlace::After(a) => field('a', &[&anchors(a)]),
         MenuRowPlace::GroupEnd(a) => field('g', &[&anchors(a)]),
         MenuRowPlace::BeforeLastGroup => field('l', &[]),
      }
      if let Some(parent) = &self.parent {
         let icon = parent.icon.as_deref().unwrap_or_default();
         field('p', &[&parent.id, &parent.label, icon]);
      }
      if !self.without.is_empty() {
         field('x', &[&anchors(&self.without)]);
      }
      out
   }

   /// Reads the style out of a `sublabel`; plain for one that has none.
   pub fn decode(sublabel: Option<&str>) -> Self {
      let mut style = Self::default();
      let Some(fields) = sublabel.and_then(|s| s.strip_prefix(FIELD)) else {
         return style;
      };
      for field in fields.split(FIELD) {
         let mut chars = field.chars();
         let key = chars.next();
         let value = chars.as_str();
         let parts = || value.split(PART).map(str::to_owned).collect::<Vec<_>>();
         match key {
            Some('i') => style.icon = Some(value.to_owned()),
            Some('b') => style.place = MenuRowPlace::Before(parts()),
            Some('a') => style.place = MenuRowPlace::After(parts()),
            Some('g') => style.place = MenuRowPlace::GroupEnd(parts()),
            Some('l') => style.place = MenuRowPlace::BeforeLastGroup,
            Some('x') => {
               style.without = parts();
               style.without.retain(|id| !id.is_empty());
            },
            Some('p') => {
               let mut parts = value.split(PART);
               if let (Some(id), Some(label)) = (parts.next(), parts.next()) {
                  style.parent = Some(MenuRowParent {
                     id:    id.to_owned(),
                     label: label.to_owned(),
                     icon:  parts.next().filter(|i| !i.is_empty()).map(str::to_owned),
                  });
               }
            },
            _ => {},
         }
      }
      style
   }
}

/// Builds a [`DynamicMenuItem`] that looks and sits like one of Discord's own.
///
/// ```
/// use phencord_sdk::MenuRow;
///
/// let row = MenuRow::new("translate", "Translate")
///    .icon("Language")
///    .after(&["copy-text"])
///    .build();
/// assert_eq!(row.label, "Translate");
/// ```
#[derive(Clone, Debug)]
pub struct MenuRow {
   id:     String,
   label:  String,
   danger: bool,
   style:  MenuRowStyle,
}

impl MenuRow {
   pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
      Self {
         id:     id.into(),
         label:  label.into(),
         danger: false,
         style:  MenuRowStyle::default(),
      }
   }

   /// Draws a Mana icon at the end of the row.
   #[must_use]
   pub fn icon(mut self, name: &str) -> Self {
      self.style.icon = Some(name.to_owned());
      self
   }

   /// Draws the row in red.
   #[must_use]
   pub fn danger(mut self) -> Self {
      self.danger = true;
      self
   }

   /// Puts the row directly above the first of these rows the menu has.
   #[must_use]
   pub fn before(mut self, anchors: &[&str]) -> Self {
      self.style.place = MenuRowPlace::Before(owned(anchors));
      self
   }

   /// Puts the row directly below the first of these rows the menu has.
   #[must_use]
   pub fn after(mut self, anchors: &[&str]) -> Self {
      self.style.place = MenuRowPlace::After(owned(anchors));
      self
   }

   /// Puts the row at the end of the group with one of these rows.
   #[must_use]
   pub fn group_end(mut self, anchors: &[&str]) -> Self {
      self.style.place = MenuRowPlace::GroupEnd(owned(anchors));
      self
   }

   /// Puts the row at the end of the last group but one, above `Copy ID`.
   #[must_use]
   pub fn before_last_group(mut self) -> Self {
      self.style.place = MenuRowPlace::BeforeLastGroup;
      self
   }

   /// Puts the row in the submenu of a row with this id, which is made for it.
   /// The first row of a submenu decides where the submenu goes.
   #[must_use]
   pub fn in_submenu(mut self, id: &str, label: &str, icon: Option<&str>) -> Self {
      self.style.parent = Some(MenuRowParent {
         id:    id.to_owned(),
         label: label.to_owned(),
         icon:  icon.map(str::to_owned),
      });
      self
   }

   /// Leaves these rows of Discord out of a menu of a message, server, channel
   /// or role that has this row.
   #[must_use]
   pub fn without(mut self, ids: &[&str]) -> Self {
      self.style.without = owned(ids);
      self
   }

   pub fn build(self) -> DynamicMenuItem {
      let plain = self.style == MenuRowStyle::default();
      DynamicMenuItem {
         item_id:  self.id,
         label:    self.label,
         sublabel: (!plain).then(|| self.style.encode()),
         danger:   self.danger,
         disabled: false,
      }
   }
}

fn owned(anchors: &[&str]) -> Vec<String> {
   anchors.iter().map(|&a| a.to_owned()).collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_style_survives_the_way_through_the_sublabel() {
      let styles = [
         MenuRow::new("a", "A")
            .icon("Copy")
            .after(&["copy-text", "=Copy Text"]),
         MenuRow::new("a", "A").group_end(&["privacy"]),
         MenuRow::new("a", "A").before(&["close-dm"]),
         MenuRow::new("a", "A").before_last_group(),
         MenuRow::new("a", "A")
            .after(&["open-native-link"])
            .in_submenu("search-image", "Search Image", Some("MagnifyingGlass")),
         MenuRow::new("a", "A").in_submenu("more", "More", None),
         MenuRow::new("a", "A").without(&["edit", "reply"]),
      ];
      for row in styles {
         let style = row.style.clone();
         let item = row.build();
         assert!(item.sublabel.as_ref().is_some_and(|s| s.len() <= 256));
         assert_eq!(MenuRowStyle::decode(item.sublabel.as_deref()), style);
      }
   }

   #[test]
   fn a_plain_row_and_a_plain_sublabel_have_no_style() {
      let plain = MenuRow::new("a", "A").danger().build();
      assert!(plain.danger && plain.sublabel.is_none());
      assert_eq!(
         MenuRowStyle::decode(Some("5 members")),
         MenuRowStyle::default()
      );
      assert_eq!(
         MenuRowStyle::decode(Some("\u{1F}p\u{1F}x\u{1F}")),
         MenuRowStyle::default()
      );
   }
}
