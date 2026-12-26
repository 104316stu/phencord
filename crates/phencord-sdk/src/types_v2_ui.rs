//! Additive ABI v2 UI tap, declarative widget tree, mouse event, and menu
//! types.

#![forbid(unsafe_code)]

use serde::{
   Deserialize,
   Serialize,
};

use crate::types_v2::UiColor;

/// Non-recursive leaf selector for declarative UI tapping.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UiLeafTarget {
   Id(String),
   IdPrefix(String),
   Automation(String),
   AutomationPrefix(String),
   IdOrAutomation(String),
   IdOrAutomationPrefix(String),
   Label(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ParentTarget {
   pub child: UiLeafTarget,
   pub depth: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UiTarget {
   Leaf(UiLeafTarget),
   ParentOf(ParentTarget),
   Within(UiLeafTarget),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MenuKind {
   Role,
   SearchResult,
   Guild,
   Message,
   User,
   Channel,
   ChatImage,
   MediaViewer,
   ExpressionPicker,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiAncestorInfo {
   pub id_name:       Option<String>,
   pub id_number:     Option<u64>,
   pub automation_id: Option<String>,
   pub label:         Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiNodeSnapshot {
   pub node_handle:        u32,
   pub matched_target_idx: u16,
   pub id_name:            Option<String>,
   pub id_number:          Option<u64>,
   pub automation_id:      Option<String>,
   pub label:              Option<String>,
   pub child_count:        u32,
   pub background_rgba:    Option<u32>,
   pub view_id:            Option<u64>,
   pub nearest_id:         Option<String>,
   pub ancestors:          Vec<UiAncestorInfo>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiTextSpec {
   pub text:         String,
   pub color:        Option<UiColor>,
   pub font_size_px: Option<f32>,
   pub bold:         bool,
   pub tooltip:      Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiIconSpec {
   /// Name of one of Discord's icons that Phencord knows,
   /// `avatar:<user id>/<hash>` for the picture of a person, without the hash
   /// when they have none, or `role-icon:<role id>/<hash>`.
   pub icon_name: String,
   pub size_px:   Option<f32>,
   pub color:     Option<UiColor>,
   pub tooltip:   Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiIconButtonSpec {
   pub action_id:    String,
   pub icon_name:    String,
   pub tooltip:      Option<String>,
   pub target_id:    Option<String>,
   pub payload_json: Option<String>,
   pub color:        Option<UiColor>,
   pub active:       bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiButtonSpec {
   pub action_id:    String,
   pub label:        String,
   pub tooltip:      Option<String>,
   pub target_id:    Option<String>,
   pub payload_json: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiLeafElement {
   Text(UiTextSpec),
   Icon(UiIconSpec),
   IconButton(UiIconButtonSpec),
   Button(UiButtonSpec),
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiBoxSpec {
   pub gap_px:     Option<f32>,
   pub padding_px: Option<f32>,
   pub children:   Vec<UiLeafElement>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiElement {
   Leaf(UiLeafElement),
   Row(UiBoxSpec),
   Column(UiBoxSpec),
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiInsert {
   pub index:   u32,
   pub element: UiElement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
   Left,
   Right,
   Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DispatchPhase {
   Capture,
   Bubble,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiMouseBinding {
   pub action_id:    String,
   pub button:       MouseButton,
   pub phase:        DispatchPhase,
   pub target_id:    Option<String>,
   pub payload_json: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum UiOp {
   Hide,
   RemoveChild(u32),
   PushElement(UiElement),
   InsertElement(UiInsert),
   AttachClick(UiMouseBinding),
   AttachMouseDown(UiMouseBinding),
   AttachRightClick(UiMouseBinding),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextContext {
   Unknown,
   MessageAuthor,
   MemberList,
   TypingBar,
   RolePill,
   ReplyAuthor,
   ProfileHeader,
   ChannelName,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextRunSpan {
   pub run_index:  u32,
   pub start_byte: u32,
   pub end_byte:   u32,
   pub color_rgba: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UiTextSnapshot {
   pub matched_scope_idx: u16,
   pub text:              String,
   pub context:           TextContext,
   pub has_plain_color:   bool,
   pub id_path:           Vec<String>,
   pub ancestor_divs:     u32,
   pub runs:              Vec<TextRunSpan>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextRunColor {
   pub run_index: u32,
   pub color:     UiColor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiTextOp {
   SetColor(UiColor),
   SetRunColor(TextRunColor),
   SetText(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiMouseEvent {
   pub action_id:    String,
   pub target_id:    Option<String>,
   pub button:       MouseButton,
   pub phase:        DispatchPhase,
   pub shift:        bool,
   pub ctrl:         bool,
   pub alt:          bool,
   pub meta:         bool,
   pub payload_json: Option<String>,
   pub clicks:       u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct UiMouseVerdict {
   pub stop_propagation: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuTarget {
   pub kind:       MenuKind,
   pub guild_id:   Option<String>,
   pub channel_id: Option<String>,
   pub message_id: Option<String>,
   pub user_id:    Option<String>,
   pub role_id:    Option<String>,
   pub query_text: Option<String>,
   pub url:        Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicMenuItem {
   pub item_id:  String,
   pub label:    String,
   pub sublabel: Option<String>,
   pub danger:   bool,
   pub disabled: bool,
}
