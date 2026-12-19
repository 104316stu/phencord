//! Property values and GPUI-compatible length/layout enums for Sunbird element
//! rules.

mod parse;
mod values;

pub use parse::apply_declaration;
use serde::{
   Deserialize,
   Serialize,
};

use crate::color::Color;

/// Maximum UTF-8 byte length for `content: "..."` on `::before` / `::after`.
pub const MAX_CONTENT_BYTES: usize = 200;

/// CSS length value mapped onto GPUI `AbsoluteLength` / `DefiniteLength` /
/// `Length`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum LengthVal {
   /// Device-independent raw pixels (`0` or `<n>dpx`), unaffected by Discord
   /// zoom.
   DevicePx(f32),
   /// Rem-scaled length (`<n>px` divided by 16, or `<n>rem`), scaling with
   /// Discord zoom.
   Rem(f32),
   /// Percentage fraction (`<n>%` divided by 100).
   Fraction(f32),
}

/// Optional per-side values (`top`, `right`, `bottom`, `left`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EdgeLengths {
   pub top:    Option<LengthVal>,
   pub right:  Option<LengthVal>,
   pub bottom: Option<LengthVal>,
   pub left:   Option<LengthVal>,
}

impl EdgeLengths {
   pub fn is_empty(&self) -> bool {
      self.top.is_none() && self.right.is_none() && self.bottom.is_none() && self.left.is_none()
   }

   pub fn merge_from(&mut self, other: &Self) {
      if other.top.is_some() {
         self.top = other.top;
      }
      if other.right.is_some() {
         self.right = other.right;
      }
      if other.bottom.is_some() {
         self.bottom = other.bottom;
      }
      if other.left.is_some() {
         self.left = other.left;
      }
   }
}

/// Optional per-corner radii (`top_left`, `top_right`, `bottom_right`,
/// `bottom_left`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CornerRadii {
   pub top_left:     Option<LengthVal>,
   pub top_right:    Option<LengthVal>,
   pub bottom_right: Option<LengthVal>,
   pub bottom_left:  Option<LengthVal>,
}

impl CornerRadii {
   pub fn is_empty(&self) -> bool {
      self.top_left.is_none()
         && self.top_right.is_none()
         && self.bottom_right.is_none()
         && self.bottom_left.is_none()
   }

   pub fn merge_from(&mut self, other: &Self) {
      if other.top_left.is_some() {
         self.top_left = other.top_left;
      }
      if other.top_right.is_some() {
         self.top_right = other.top_right;
      }
      if other.bottom_right.is_some() {
         self.bottom_right = other.bottom_right;
      }
      if other.bottom_left.is_some() {
         self.bottom_left = other.bottom_left;
      }
   }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum PositionVal {
   Relative = 0,
   Absolute = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum FlexDir {
   Row           = 0,
   Column        = 1,
   RowReverse    = 2,
   ColumnReverse = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum AlignVal {
   Start     = 0,
   End       = 1,
   FlexStart = 2,
   FlexEnd   = 3,
   Center    = 4,
   Baseline  = 5,
   Stretch   = 6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum JustifyVal {
   Start        = 0,
   End          = 1,
   FlexStart    = 2,
   FlexEnd      = 3,
   Center       = 4,
   Stretch      = 5,
   SpaceBetween = 6,
   SpaceEvenly  = 7,
   SpaceAround  = 8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum FlexWrapVal {
   NoWrap      = 0,
   Wrap        = 1,
   WrapReverse = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum OverflowVal {
   Visible = 0,
   Clip    = 1,
   Hidden  = 2,
}

/// Resolved style patch produced by one element rule (or merged across matched
/// rules in file order).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ElementStyle {
   pub background:      Option<Color>,
   pub background_tint: Option<Color>,
   pub color:           Option<Color>,
   pub border_color:    Option<Color>,
   pub border_widths:   EdgeLengths,
   pub corner_radii:    CornerRadii,
   pub padding:         EdgeLengths,
   pub margin:          EdgeLengths,
   pub inset:           EdgeLengths,
   pub width:           Option<LengthVal>,
   pub height:          Option<LengthVal>,
   pub min_width:       Option<LengthVal>,
   pub min_height:      Option<LengthVal>,
   pub max_width:       Option<LengthVal>,
   pub max_height:      Option<LengthVal>,
   pub row_gap:         Option<LengthVal>,
   pub column_gap:      Option<LengthVal>,
   pub position:        Option<PositionVal>,
   pub display_none:    bool,
   pub flex_direction:  Option<FlexDir>,
   pub align_items:     Option<AlignVal>,
   pub align_self:      Option<AlignVal>,
   pub justify_content: Option<JustifyVal>,
   pub flex_wrap:       Option<FlexWrapVal>,
   pub flex_grow:       Option<f32>,
   pub flex_shrink:     Option<f32>,
   pub opacity:         Option<f32>,
   pub overflow_x:      Option<OverflowVal>,
   pub overflow_y:      Option<OverflowVal>,
   pub content:         Option<String>,
   pub font_family:     Option<String>,
   pub font_size:       Option<LengthVal>,
   pub font_weight:     Option<f32>,
   pub line_height:     Option<LengthVal>,
}

impl ElementStyle {
   pub fn is_empty(&self) -> bool {
      self.background.is_none()
         && self.background_tint.is_none()
         && self.color.is_none()
         && self.border_color.is_none()
         && self.border_widths.is_empty()
         && self.corner_radii.is_empty()
         && self.padding.is_empty()
         && self.margin.is_empty()
         && self.inset.is_empty()
         && self.width.is_none()
         && self.height.is_none()
         && self.min_width.is_none()
         && self.min_height.is_none()
         && self.max_width.is_none()
         && self.max_height.is_none()
         && self.row_gap.is_none()
         && self.column_gap.is_none()
         && self.position.is_none()
         && !self.display_none
         && self.flex_direction.is_none()
         && self.align_items.is_none()
         && self.align_self.is_none()
         && self.justify_content.is_none()
         && self.flex_wrap.is_none()
         && self.flex_grow.is_none()
         && self.flex_shrink.is_none()
         && self.opacity.is_none()
         && self.overflow_x.is_none()
         && self.overflow_y.is_none()
         && self.content.is_none()
         && self.font_family.is_none()
         && self.font_size.is_none()
         && self.font_weight.is_none()
         && self.line_height.is_none()
   }

   /// Merges `other` over `self` in file order (later rules win).
   pub fn merge_from(&mut self, other: &Self) {
      if other.background.is_some() {
         self.background = other.background;
      }
      if other.background_tint.is_some() {
         self.background_tint = other.background_tint;
      }
      if other.color.is_some() {
         self.color = other.color;
      }
      if other.border_color.is_some() {
         self.border_color = other.border_color;
      }
      self.border_widths.merge_from(&other.border_widths);
      self.corner_radii.merge_from(&other.corner_radii);
      self.padding.merge_from(&other.padding);
      self.margin.merge_from(&other.margin);
      self.inset.merge_from(&other.inset);
      if other.width.is_some() {
         self.width = other.width;
      }
      if other.height.is_some() {
         self.height = other.height;
      }
      if other.min_width.is_some() {
         self.min_width = other.min_width;
      }
      if other.min_height.is_some() {
         self.min_height = other.min_height;
      }
      if other.max_width.is_some() {
         self.max_width = other.max_width;
      }
      if other.max_height.is_some() {
         self.max_height = other.max_height;
      }
      if other.row_gap.is_some() {
         self.row_gap = other.row_gap;
      }
      if other.column_gap.is_some() {
         self.column_gap = other.column_gap;
      }
      if other.position.is_some() {
         self.position = other.position;
      }
      if other.display_none {
         self.display_none = true;
      }
      if other.flex_direction.is_some() {
         self.flex_direction = other.flex_direction;
      }
      if other.align_items.is_some() {
         self.align_items = other.align_items;
      }
      if other.align_self.is_some() {
         self.align_self = other.align_self;
      }
      if other.justify_content.is_some() {
         self.justify_content = other.justify_content;
      }
      if other.flex_wrap.is_some() {
         self.flex_wrap = other.flex_wrap;
      }
      if other.flex_grow.is_some() {
         self.flex_grow = other.flex_grow;
      }
      if other.flex_shrink.is_some() {
         self.flex_shrink = other.flex_shrink;
      }
      if other.opacity.is_some() {
         self.opacity = other.opacity;
      }
      if other.overflow_x.is_some() {
         self.overflow_x = other.overflow_x;
      }
      if other.overflow_y.is_some() {
         self.overflow_y = other.overflow_y;
      }
      if other.content.is_some() {
         self.content.clone_from(&other.content);
      }
      if other.font_family.is_some() {
         self.font_family.clone_from(&other.font_family);
      }
      if other.font_size.is_some() {
         self.font_size = other.font_size;
      }
      if other.font_weight.is_some() {
         self.font_weight = other.font_weight;
      }
      if other.line_height.is_some() {
         self.line_height = other.line_height;
      }
   }
}
