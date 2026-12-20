//! Pure-safe conversions for ABI v2 UI tap, declarative widget tree, mouse, and
//! menu types.

#![forbid(unsafe_code)]

use super::bindings_v2::{
   exports::phencord::plugin0_3_0::{
      guest_menus as wg_menus,
      guest_ui_tap as wg_ui,
   },
   phencord::plugin0_3_0::host_ui_tap as wh_ui,
};
use crate::types_v2_ui as st;

impl From<&st::UiLeafTarget> for wh_ui::UiLeafTarget {
   fn from(t: &st::UiLeafTarget) -> Self {
      match t {
         st::UiLeafTarget::Id(s) => Self::Id(s.clone()),
         st::UiLeafTarget::IdPrefix(s) => Self::IdPrefix(s.clone()),
         st::UiLeafTarget::Automation(s) => Self::Automation(s.clone()),
         st::UiLeafTarget::AutomationPrefix(s) => Self::AutomationPrefix(s.clone()),
         st::UiLeafTarget::IdOrAutomation(s) => Self::IdOrAutomation(s.clone()),
         st::UiLeafTarget::IdOrAutomationPrefix(s) => Self::IdOrAutomationPrefix(s.clone()),
         st::UiLeafTarget::Label(s) => Self::Label(s.clone()),
      }
   }
}

impl From<&st::UiTarget> for wh_ui::UiTarget {
   fn from(t: &st::UiTarget) -> Self {
      match t {
         st::UiTarget::Leaf(l) => Self::Leaf(l.into()),
         st::UiTarget::ParentOf(p) => {
            Self::ParentOf(wh_ui::ParentTarget {
               child: (&p.child).into(),
               depth: p.depth,
            })
         },
         st::UiTarget::Within(l) => Self::Within(l.into()),
      }
   }
}

impl From<st::MenuKind> for wh_ui::MenuKind {
   fn from(k: st::MenuKind) -> Self {
      match k {
         st::MenuKind::Role => Self::Role,
         st::MenuKind::SearchResult => Self::SearchResult,
         st::MenuKind::Guild => Self::Guild,
         st::MenuKind::Message => Self::Message,
         st::MenuKind::User => Self::User,
         st::MenuKind::Channel => Self::Channel,
         st::MenuKind::ChatImage => Self::ChatImage,
         st::MenuKind::MediaViewer => Self::MediaViewer,
         st::MenuKind::ExpressionPicker => Self::ExpressionPicker,
      }
   }
}

impl From<wh_ui::MenuKind> for st::MenuKind {
   fn from(k: wh_ui::MenuKind) -> Self {
      match k {
         wh_ui::MenuKind::Role => Self::Role,
         wh_ui::MenuKind::SearchResult => Self::SearchResult,
         wh_ui::MenuKind::Guild => Self::Guild,
         wh_ui::MenuKind::Message => Self::Message,
         wh_ui::MenuKind::User => Self::User,
         wh_ui::MenuKind::Channel => Self::Channel,
         wh_ui::MenuKind::ChatImage => Self::ChatImage,
         wh_ui::MenuKind::MediaViewer => Self::MediaViewer,
         wh_ui::MenuKind::ExpressionPicker => Self::ExpressionPicker,
      }
   }
}

impl From<wg_ui::UiNodeSnapshot> for st::UiNodeSnapshot {
   fn from(n: wg_ui::UiNodeSnapshot) -> Self {
      Self {
         node_handle:        n.node_handle,
         matched_target_idx: n.matched_target_idx,
         id_name:            n.id_name,
         id_number:          n.id_number,
         automation_id:      n.automation_id,
         label:              n.label,
         child_count:        n.child_count,
         background_rgba:    n.background_rgba,
         view_id:            n.view_id,
         nearest_id:         n.nearest_id,
         ancestors:          n
            .ancestors
            .into_iter()
            .map(|a| {
               st::UiAncestorInfo {
                  id_name:       a.id_name,
                  id_number:     a.id_number,
                  automation_id: a.automation_id,
                  label:         a.label,
               }
            })
            .collect(),
      }
   }
}

impl From<st::UiLeafElement> for wg_ui::UiLeafElement {
   fn from(el: st::UiLeafElement) -> Self {
      match el {
         st::UiLeafElement::Text(t) => {
            Self::Text(wg_ui::UiTextSpec {
               text:         t.text,
               color:        t.color.map(Into::into),
               font_size_px: t.font_size_px,
               bold:         t.bold,
               tooltip:      t.tooltip,
            })
         },
         st::UiLeafElement::Icon(i) => {
            Self::Icon(wg_ui::UiIconSpec {
               icon_name: i.icon_name,
               size_px:   i.size_px,
               color:     i.color.map(Into::into),
               tooltip:   i.tooltip,
            })
         },
         st::UiLeafElement::IconButton(b) => {
            Self::IconButton(wg_ui::UiIconButtonSpec {
               action_id:    b.action_id,
               icon_name:    b.icon_name,
               tooltip:      b.tooltip,
               target_id:    b.target_id,
               payload_json: b.payload_json,
               color:        b.color.map(Into::into),
               active:       b.active,
            })
         },
         st::UiLeafElement::Button(b) => {
            Self::Button(wg_ui::UiButtonSpec {
               action_id:    b.action_id,
               label:        b.label,
               tooltip:      b.tooltip,
               target_id:    b.target_id,
               payload_json: b.payload_json,
            })
         },
      }
   }
}

impl From<st::UiElement> for wg_ui::UiElement {
   fn from(el: st::UiElement) -> Self {
      let conv_box = |b: st::UiBoxSpec| {
         wg_ui::UiBoxSpec {
            gap_px:     b.gap_px,
            padding_px: b.padding_px,
            children:   b.children.into_iter().map(Into::into).collect(),
         }
      };
      match el {
         st::UiElement::Leaf(l) => Self::Leaf(l.into()),
         st::UiElement::Row(b) => Self::Row(conv_box(b)),
         st::UiElement::Column(b) => Self::Column(conv_box(b)),
      }
   }
}

fn conv_btn_to_wit(b: st::MouseButton) -> wg_ui::MouseButton {
   match b {
      st::MouseButton::Left => wg_ui::MouseButton::Left,
      st::MouseButton::Right => wg_ui::MouseButton::Right,
      st::MouseButton::Middle => wg_ui::MouseButton::Middle,
   }
}

fn conv_phase_to_wit(p: st::DispatchPhase) -> wg_ui::DispatchPhase {
   match p {
      st::DispatchPhase::Capture => wg_ui::DispatchPhase::Capture,
      st::DispatchPhase::Bubble => wg_ui::DispatchPhase::Bubble,
   }
}

impl From<st::UiMouseBinding> for wg_ui::UiMouseBinding {
   fn from(b: st::UiMouseBinding) -> Self {
      Self {
         action_id:    b.action_id,
         button:       conv_btn_to_wit(b.button),
         phase:        conv_phase_to_wit(b.phase),
         target_id:    b.target_id,
         payload_json: b.payload_json,
      }
   }
}

impl From<st::UiOp> for wg_ui::UiOp {
   fn from(op: st::UiOp) -> Self {
      match op {
         st::UiOp::Hide => Self::Hide,
         st::UiOp::RemoveChild(idx) => Self::RemoveChild(idx),
         st::UiOp::PushElement(el) => Self::PushElement(el.into()),
         st::UiOp::InsertElement(ins) => {
            Self::InsertElement(wg_ui::UiInsert {
               index:   ins.index,
               element: ins.element.into(),
            })
         },
         st::UiOp::AttachClick(b) => Self::AttachClick(b.into()),
         st::UiOp::AttachMouseDown(b) => Self::AttachMouseDown(b.into()),
         st::UiOp::AttachRightClick(b) => Self::AttachRightClick(b.into()),
      }
   }
}

impl From<wg_ui::TextContext> for st::TextContext {
   fn from(c: wg_ui::TextContext) -> Self {
      match c {
         wg_ui::TextContext::Unknown => Self::Unknown,
         wg_ui::TextContext::MessageAuthor => Self::MessageAuthor,
         wg_ui::TextContext::MemberList => Self::MemberList,
         wg_ui::TextContext::TypingBar => Self::TypingBar,
         wg_ui::TextContext::RolePill => Self::RolePill,
         wg_ui::TextContext::ReplyAuthor => Self::ReplyAuthor,
         wg_ui::TextContext::ProfileHeader => Self::ProfileHeader,
         wg_ui::TextContext::ChannelName => Self::ChannelName,
      }
   }
}

impl From<wg_ui::UiTextSnapshot> for st::UiTextSnapshot {
   fn from(s: wg_ui::UiTextSnapshot) -> Self {
      Self {
         matched_scope_idx: s.matched_scope_idx,
         text:              s.text,
         context:           s.context.into(),
         has_plain_color:   s.has_plain_color,
         id_path:           s.id_path,
         ancestor_divs:     s.ancestor_divs,
         runs:              s
            .runs
            .into_iter()
            .map(|r| {
               st::TextRunSpan {
                  run_index:  r.run_index,
                  start_byte: r.start_byte,
                  end_byte:   r.end_byte,
                  color_rgba: r.color_rgba,
               }
            })
            .collect(),
      }
   }
}

impl From<st::UiTextOp> for wg_ui::UiTextOp {
   fn from(op: st::UiTextOp) -> Self {
      match op {
         st::UiTextOp::SetColor(c) => Self::SetColor(c.into()),
         st::UiTextOp::SetRunColor(r) => {
            Self::SetRunColor(wg_ui::TextRunColor {
               run_index: r.run_index,
               color:     r.color.into(),
            })
         },
         st::UiTextOp::SetText(s) => Self::SetText(s),
      }
   }
}

impl From<wg_ui::UiMouseEvent> for st::UiMouseEvent {
   fn from(e: wg_ui::UiMouseEvent) -> Self {
      let button = match e.button {
         wg_ui::MouseButton::Left => st::MouseButton::Left,
         wg_ui::MouseButton::Right => st::MouseButton::Right,
         wg_ui::MouseButton::Middle => st::MouseButton::Middle,
      };
      let phase = match e.phase {
         wg_ui::DispatchPhase::Capture => st::DispatchPhase::Capture,
         wg_ui::DispatchPhase::Bubble => st::DispatchPhase::Bubble,
      };
      Self {
         action_id: e.action_id,
         target_id: e.target_id,
         button,
         phase,
         shift: e.shift,
         ctrl: e.ctrl,
         alt: e.alt,
         meta: e.meta,
         payload_json: e.payload_json,
         clicks: e.clicks,
      }
   }
}

impl From<wg_menus::MenuTarget> for st::MenuTarget {
   fn from(t: wg_menus::MenuTarget) -> Self {
      Self {
         kind:       t.kind.into(),
         guild_id:   t.guild_id,
         channel_id: t.channel_id,
         message_id: t.message_id,
         user_id:    t.user_id,
         role_id:    t.role_id,
         query_text: t.query_text,
         url:        t.url,
      }
   }
}

impl From<st::DynamicMenuItem> for wg_menus::DynamicMenuItem {
   fn from(i: st::DynamicMenuItem) -> Self {
      Self {
         item_id:  i.item_id,
         label:    i.label,
         sublabel: i.sublabel,
         danger:   i.danger,
         disabled: i.disabled,
      }
   }
}
