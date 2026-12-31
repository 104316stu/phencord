//! [`UiNode`]: the safe view of a Discord `Div` a plugin gets in `on_ui`.

use std::marker::PhantomData;

use super::{
   TapSyms,
   anchors,
   listen,
   raw::{
      self,
      ElementId,
      IdPath,
   },
};
use crate::{
   gpui::SharedString,
   plugins::api::{
      Ui,
      UiAction,
      UiMouseAction,
      UiTarget,
   },
};

/// The accessibility label is the `Option<SharedString>` right after the
/// automation id.
const LABEL_AFTER_AUTOMATION: usize = 0x18;

/// Element id, automation id and accessibility label of an `Interactivity`.
///
/// # Safety
/// `inter` must be a live `Interactivity` that outlives `'a`.
pub(super) unsafe fn names_of<'a>(
   inter: *const u8,
   syms: &TapSyms,
) -> (Option<ElementId<'a>>, Option<&'a str>, Option<&'a str>) {
   // SAFETY: per the contract; the offsets come from sigscan for this build.
   unsafe {
      let id = raw::element_id(inter.add(syms.element_id_off));
      let (automation, label) = match syms.automation_id_off {
         Some(off) => {
            (
               raw::shared_str(inter.add(off)),
               raw::shared_str(inter.add(off + LABEL_AFTER_AUTOMATION)),
            )
         },
         None => (None, None),
      };
      (id, automation, label)
   }
}

/// Names an element of Phencord's own for programs that read the screen.
///
/// # Safety
/// `inter` must be the live `Interactivity` of a `Div` not yet laid out.
pub(crate) unsafe fn own_label(inter: *mut u8, label: &'static str) {
   let Some(off) = super::SYMS.get().and_then(|syms| syms.automation_id_off) else {
      return;
   };
   // SAFETY: per the contract; the offset comes from the scan of this build. A
   // static text in place of none leaves nothing to free.
   unsafe {
      let at = inter.add(off + LABEL_AFTER_AUTOMATION);
      if raw::shared_str(at).is_none() {
         at.cast::<SharedString>()
            .write_unaligned(SharedString::from_static(label));
      }
   }
}

/// Identifier snapshot for one enclosing `Div` frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(dead_code)]
pub struct AncestorInfo<'a> {
   pub id_name:       Option<&'a str>,
   pub id_number:     Option<u64>,
   pub automation_id: Option<&'a str>,
   pub label:         Option<&'a str>,
}

/// Between a word of a message and what a plugin puts beside it.
const WORD_GAP_PX: f32 = 4.0;

/// `ui` as large as Discord's zoom shows its own elements now.
fn for_zoom(ui: &Ui) -> std::borrow::Cow<'_, Ui> {
   let zoom = crate::theme_paint::Screen::now().map_or(1.0, |screen| screen.zoom());
   zoomed(ui, zoom)
}

/// `ui` with its lengths `zoom` times as long. Untouched at 100% and for a zoom
/// that cannot be.
fn zoomed(ui: &Ui, zoom: f32) -> std::borrow::Cow<'_, Ui> {
   let is_usual = (zoom - 1.0).abs() < 0.005;
   if is_usual || !(0.5..=3.0).contains(&zoom) {
      return std::borrow::Cow::Borrowed(ui);
   }
   std::borrow::Cow::Owned(ui.clone().scaled(zoom))
}

/// Whether an element with these names is picked by `target` (`ParentOf` never
/// matches here).
pub(super) fn matches(
   target: UiTarget,
   id: Option<ElementId<'_>>,
   automation: Option<&str>,
   label: Option<&str>,
) -> bool {
   match target {
      UiTarget::Id(name) => id.is_some_and(|i| i.name == name),
      UiTarget::IdPrefix(prefix) => id.is_some_and(|i| i.name.starts_with(prefix)),
      UiTarget::Automation(name) => automation == Some(name),
      UiTarget::AutomationPrefix(prefix) => automation.is_some_and(|a| a.starts_with(prefix)),
      UiTarget::IdOrAutomation(name) => {
         id.is_some_and(|i| i.name == name) || automation == Some(name)
      },
      UiTarget::IdOrAutomationPrefix(prefix) => {
         id.is_some_and(|i| i.name.starts_with(prefix))
            || automation.is_some_and(|a| a.starts_with(prefix))
      },
      UiTarget::Label(name) => label == Some(name),
      UiTarget::ParentOf(_) | UiTarget::Within(_) => false,
   }
}

/// What is around an element: the `Div`s, nearest first, and the id path of the
/// nearest one with an id, which also names the components between them.
#[derive(Clone, Copy)]
pub(super) struct Ancestors<'a> {
   inters: &'a [*mut u8],
   path:   Option<IdPath>,
   syms:   &'static TapSyms,
}

impl<'a> Ancestors<'a> {
   /// # Safety
   /// Every pointer in `inters` must be a live `Interactivity` and `path` a
   /// live id path of the elements around, all for `'a`.
   pub(super) unsafe fn new(
      inters: &'a [*mut u8],
      path: Option<IdPath>,
      syms: &'static TapSyms,
   ) -> Self {
      Self { inters, path, syms }
   }

   fn names(
      &self,
   ) -> impl Iterator<Item = (Option<ElementId<'a>>, Option<&'a str>, Option<&'a str>)> + '_ {
      // SAFETY: see `new`.
      self
         .inters
         .iter()
         .map(|&inter| unsafe { names_of(inter, self.syms) })
   }

   /// Ids around the element, nearest first: the id path when there is one,
   /// else the ids of the `Div`s.
   fn ids(&self) -> impl Iterator<Item = ElementId<'a>> + '_ {
      let from_path = self.path.into_iter().flat_map(|p| {
         // SAFETY: see `new`; `i < len`.
         (0..p.len()).rev().filter_map(move |i| unsafe { p.get(i) })
      });
      let from_divs = self
         .path
         .is_none()
         .then(|| self.names().filter_map(|(id, ..)| id))
         .into_iter()
         .flatten();
      from_path.chain(from_divs)
   }

   pub(super) fn nearest_id(&self) -> Option<&'a str> {
      self.ids().next().map(|i| i.name)
   }

   /// Element id names along the nearest enclosing id path, from root to
   /// nearest (`None` for unnamed ids such as `view:…`).
   pub(super) fn id_path(
      &self,
   ) -> impl DoubleEndedIterator<Item = Option<&'a str>> + ExactSizeIterator + '_ {
      let len = self.path.map_or(0, IdPath::len);
      let path = self.path;
      (0..len).map(move |i| {
         // SAFETY: see `new`; `path` is `Some` whenever `len > 0`, and `i <
         // len`.
         path.and_then(|p| unsafe { p.get(i) }).map(|id| id.name)
      })
   }

   /// Enclosing `Div` frames from nearest to outermost as `(id_name, label)`.
   pub(super) fn div_chain(&self) -> impl Iterator<Item = (Option<&'a str>, Option<&'a str>)> + '_ {
      self
         .names()
         .map(|(id, _, label)| (id.map(|i| i.name), label))
   }

   /// Enclosing `Div` frames from nearest to outermost including
   /// `automation_id` and `id_number`.
   pub(super) fn ancestor_infos(&self) -> impl Iterator<Item = AncestorInfo<'a>> + '_ {
      self.names().map(|(id, automation_id, label)| {
         AncestorInfo {
            id_name: id.map(|i| i.name),
            id_number: id.and_then(|i| i.number),
            automation_id,
            label,
         }
      })
   }

   pub(super) fn automation_id(&self, prefix: &str) -> Option<&'a str> {
      self
         .names()
         .find_map(|(_, auto, _)| auto.filter(|a| a.starts_with(prefix)))
   }

   /// Extracts a snowflake ID from enclosing `Div`s (`id_name` and
   /// `automation_id`) matching `prefixes`, then falls back to the
   /// `GlobalElementId` path matching `prefixes` or legacy
   /// `ElementId::NamedInteger(legacy_named_int, Some(id))`.
   pub(super) fn snowflake(
      &self,
      prefixes: &[&str],
      legacy_named_int: Option<&str>,
   ) -> Option<u64> {
      for (id, automation, _) in self.names() {
         for &prefix in prefixes {
            if let Some(id_name) = id.map(|i| i.name) {
               if let Some(n) = anchors::parse_prefixed_snowflake(id_name, prefix) {
                  return Some(n);
               }
            }
            if let Some(auto) = automation {
               if let Some(n) = anchors::parse_prefixed_snowflake(auto, prefix) {
                  return Some(n);
               }
            }
         }
      }
      for id in self.ids() {
         for &prefix in prefixes {
            if let Some(n) = anchors::parse_prefixed_snowflake(id.name, prefix) {
               return Some(n);
            }
         }
         if let Some(legacy) = legacy_named_int {
            if id.name == legacy {
               if let Some(n) = id.number {
                  return Some(n);
               }
            }
         }
      }
      None
   }

   pub(super) fn message_id(&self) -> Option<u64> {
      self.snowflake(anchors::MESSAGE_ID_PREFIXES, Some(anchors::LEGACY_MSG))
   }

   pub(super) fn member_id(&self) -> Option<u64> {
      self.snowflake(anchors::MEMBER_ID_PREFIXES, Some(anchors::LEGACY_MEMBER))
   }

   pub(super) fn number(&self, id_name: &str) -> Option<u64> {
      self.ids().find(|i| i.name == id_name)?.number
   }

   pub(super) fn label(&self, id_name: &str) -> Option<&'a str> {
      self
         .names()
         .find(|(id, ..)| id.is_some_and(|i| i.name == id_name))
         .and_then(|(_, _, label)| label)
   }

   pub(super) fn any(&self, target: UiTarget) -> bool {
      self
         .names()
         .any(|(id, automation, label)| matches(target, id, automation, label))
         || self.ids().any(|id| matches(target, Some(id), None, None))
   }
}

/// A Discord `Div` right before Discord lays it out. Valid only inside `on_ui`.
pub struct UiNode<'a> {
   div:       *mut u8,
   inter:     *mut u8,
   target:    UiTarget,
   plugin:    usize,
   syms:      &'static TapSyms,
   own_path:  Option<IdPath>,
   ancestors: Ancestors<'a>,
   _frame:    PhantomData<&'a mut u8>,
}

// Plugin API: not every part has a consumer plugin yet.
#[allow(dead_code)]
impl<'a> UiNode<'a> {
   /// # Safety
   /// `div` must be a live `Div` with `Interactivity` `inter` that Discord lays
   /// out only after the node is gone, `ancestors` live `Interactivity`s around
   /// it, `own_path` this `Div`'s own live `GlobalElementId` path (if it has an
   /// element id), and `around` the live id path of the element around it, all
   /// for `'a`.
   #[allow(clippy::too_many_arguments)]
   pub(super) unsafe fn new(
      div: *mut u8,
      inter: *mut u8,
      target: UiTarget,
      plugin: usize,
      syms: &'static TapSyms,
      ancestors: &'a [*mut u8],
      own_path: Option<IdPath>,
      around: Option<IdPath>,
   ) -> Self {
      Self {
         div,
         inter,
         target,
         plugin,
         syms,
         own_path,
         // SAFETY: forwarded contract.
         ancestors: unsafe { Ancestors::new(ancestors, around, syms) },
         _frame: PhantomData,
      }
   }

   /// Which of the plugin's `ui_targets` picked this element.
   pub fn target(&self) -> UiTarget {
      self.target
   }

   fn names(&self) -> (Option<ElementId<'_>>, Option<&str>, Option<&str>) {
      // SAFETY: `inter` is live while the node exists (see `new`).
      unsafe { names_of(self.inter, self.syms) }
   }

   /// Element id name, `msg` for `msg#123`.
   pub fn id_name(&self) -> Option<&str> {
      self.names().0.map(|i| i.name)
   }

   /// Number of a numbered element id, 123 for `msg#123`.
   pub fn id_number(&self) -> Option<u64> {
      self.names().0.and_then(|i| i.number)
   }

   pub fn automation_id(&self) -> Option<&str> {
      self.names().1
   }

   pub fn label(&self) -> Option<&str> {
      self.names().2
   }

   /// Number of the nearest enclosing element whose id is called `id_name`, for
   /// example the message id from `msg`.
   pub fn ancestor_number(&self, id_name: &str) -> Option<u64> {
      self.ancestors.number(id_name)
   }

   /// Nearest enclosing `ElementId` name (excludes own id when `own_path` is
   /// `Some`).
   pub(super) fn nearest_id(&self) -> Option<&'a str> {
      self.ancestors.nearest_id()
   }

   /// Nearest enclosing `automation_id` starting with `prefix`.
   pub fn ancestor_automation_id(&self, prefix: &str) -> Option<&str> {
      self.ancestors.automation_id(prefix)
   }

   /// Enclosing `Div` identifiers including `automation_id`.
   pub fn ancestor_infos(&self) -> impl Iterator<Item = AncestorInfo<'_>> + '_ {
      self.ancestors.ancestor_infos()
   }

   /// Extracts a snowflake ID from enclosing `Div` / `GlobalElementId` prefixes
   /// with optional legacy `ElementId::NamedInteger` fallback.
   pub fn ancestor_snowflake(
      &self,
      prefixes: &[&str],
      legacy_named_int: Option<&str>,
   ) -> Option<u64> {
      self.ancestors.snowflake(prefixes, legacy_named_int)
   }

   /// Enclosing Discord message snowflake ID (`2.0.101686` `message-row-*` /
   /// `message-header-*` / `message-author-*` / `message-content-*` /
   /// `chat-row-*`, with legacy `2.0.101081` `NamedInteger("msg", id)`
   /// fallback).
   pub fn ancestor_message_id(&self) -> Option<u64> {
      self.ancestors.message_id()
   }

   /// Enclosing Discord member snowflake ID (`2.0.101686` `member-row-*` /
   /// `member-styled-name-*` / `member-avatar-*`, with legacy `2.0.101081`
   /// `NamedInteger("member", id)` fallback).
   pub fn ancestor_member_id(&self) -> Option<u64> {
      self.ancestors.member_id()
   }

   /// Accessibility label of the nearest enclosing element whose id is called
   /// `id_name`.
   pub fn ancestor_label(&self, id_name: &str) -> Option<&str> {
      self.ancestors.label(id_name)
   }

   /// Whether an enclosing element is picked by `target`.
   pub fn has_ancestor(&self, target: UiTarget) -> bool {
      self.ancestors.any(target)
   }

   /// The id of a component around it that begins with `prefix`. Components
   /// without a `Div` of their own are not in [`Self::ancestor_infos`].
   pub(super) fn component_id(&self, prefix: &str) -> Option<&str> {
      let mut ids = self.ancestors.ids();
      ids.find_map(|id| Some(id.name).filter(|name| name.starts_with(prefix)))
   }

   /// Number of children, including those Discord wraps in components.
   pub fn len(&self) -> usize {
      // SAFETY: `div` is live while the node exists.
      unsafe { raw::children_len(self.div) }
   }

   pub fn is_empty(&self) -> bool {
      self.len() == 0
   }

   /// Inserts `ui` before the child at `index` (at the end when `index >=
   /// len`). Beside a word of a message, not above it.
   pub fn insert(&mut self, index: usize, ui: &Ui) -> bool {
      let inserted = self.insert_child(index, ui);
      if inserted && self.id_name().is_some_and(anchors::is_word) {
         self.stand_in_a_row();
      }
      inserted
   }

   fn insert_child(&mut self, index: usize, ui: &Ui) -> bool {
      #[cfg(test)]
      if let Some(ok) = super::node_fixture::try_test_insert(self.div, index, ui) {
         return ok;
      }
      let Some(elem) = crate::gpui::build_ui(&for_zoom(ui), self.plugin) else {
         return false;
      };
      // SAFETY: `div` is live and not laid out yet; `elem` was built for this
      // frame.
      unsafe { raw::insert_child(self.div, index, elem) }
   }

   /// Fills the background with `rgba` (`0xRRGGBBAA`).
   pub(super) fn fill(&mut self, rgba: u32) {
      let Some(off) = self.syms.background_off else {
         return;
      };
      let hsla = crate::theme_hook::rgba_u32_to_hsla(rgba);
      // SAFETY: `inter` belongs to `div`, which is not laid out yet.
      unsafe { raw::fill_background(self.inter, self.syms.style_off, off, hsla) };
   }

   /// Appends `elem`, which must have been built for this frame.
   pub(super) fn push_element(&mut self, elem: crate::gpui::RawAnyElement) -> bool {
      // SAFETY: `div` is live and not laid out yet while this node exists;
      // `elem` was built for this frame.
      unsafe { raw::insert_child(self.div, usize::MAX, elem) }
   }

   /// [`Self::insert`] for a button of the chat bar with more than `ui` can
   /// say.
   pub(super) fn insert_chat_button(
      &mut self,
      index: usize,
      ui: &Ui,
      extra: crate::gpui::ChatButtonExtra,
   ) -> bool {
      let Some(elem) = crate::gpui::build_chat_button(&for_zoom(ui), self.plugin, extra) else {
         return self.insert(index, ui);
      };
      // SAFETY: `div` is live and not laid out yet; `elem` was built for this
      // frame.
      unsafe { raw::insert_child(self.div, index, elem) }
   }

   /// Adds an element of Phencord's own at the end.
   pub(super) fn push_own(&mut self, elem: crate::gpui::RawAnyElement) {
      // SAFETY: `div` is live and not laid out yet; `elem` was built for this
      // frame.
      unsafe { raw::insert_child(self.div, usize::MAX, elem) };
   }

   fn stand_in_a_row(&mut self) {
      #[cfg(test)]
      if super::node_fixture::try_test_row(self.div) {
         return;
      }
      // SAFETY: `div` is live and not laid out yet.
      let _ = unsafe { crate::gpui::style_div_inline_row(self.div.cast(), WORD_GAP_PX) };
   }

   pub fn push(&mut self, ui: &Ui) -> bool {
      self.insert(usize::MAX, ui)
   }

   /// Removes the child at `index`.
   pub fn remove(&mut self, index: usize) -> bool {
      // SAFETY: `div` is live and not laid out yet.
      unsafe { raw::remove_child(self.div, index) }
   }

   /// Takes the frame, colours and spacing Discord gave the element.
   pub(super) fn clear_style(&mut self) -> bool {
      let (inter_of, style_off) = (self.syms.div_interactivity, self.syms.style_off);
      // SAFETY: `div` is live and not laid out yet, the offset verified. The
      // element with the old style belongs to the frame, which drops it.
      unsafe {
         let Some(old) = crate::gpui::live_div::take_style(self.div, inter_of, style_off) else {
            return false;
         };
         let len = raw::children_len(self.div);
         raw::insert_child(self.div, usize::MAX, old) && raw::remove_child(self.div, len)
      }
   }

   /// Hides the element; it keeps its place in the tree.
   pub fn hide(&mut self) -> bool {
      let _ = self.clear_style();
      // SAFETY: `div` is live and not laid out yet.
      if unsafe { crate::gpui::live_div::hide(self.div) } {
         return true;
      }
      let Some(display_off) = self.syms.display_off else {
         return false;
      };
      // SAFETY: `inter` belongs to `div`, which is not laid out yet.
      unsafe { raw::hide(self.inter, self.syms.style_off, display_off) }
   }

   /// Solid background fill colour of this `Div`'s base style as `0x00RRGGBB`,
   /// or `None` when transparent / unset / non-solid.
   pub fn background(&self) -> Option<u32> {
      let bg_off = self.syms.background_off?;
      // SAFETY: `inter` is live for `'a`; `style_off` and `bg_off` come from
      // sigscan.
      unsafe { raw::read_background(self.inter, self.syms.style_off, bg_off) }
   }

   /// Nearest `ElementId::View` (`EntityId` as `u64`, low 32 = version, high 32
   /// = slot) from this `Div`'s own `GlobalElementId` path. Returns `None` when
   /// the `Div` has no element id of its own (never falls back to
   /// `Ancestors.path`, which may belong to an enclosing parent view).
   pub fn view_id(&self) -> Option<u64> {
      // SAFETY: `own_path` is this `Div`'s live `GlobalElementId` for `'a`.
      self.own_path.and_then(|p| unsafe { p.nearest_view_id() })
   }

   /// Attaches a left-click listener to this existing element (requires an
   /// element id).
   pub fn on_click(&mut self, action: UiAction) -> bool {
      // SAFETY: `inter` belongs to `div`, which has not been laid out yet.
      unsafe { listen::push_click(self.inter, self.syms, self.plugin, action, false) }
   }

   /// Attaches a right-click listener to this existing element (requires an
   /// element id).
   pub fn on_right_click(&mut self, action: UiAction) -> bool {
      // SAFETY: `inter` belongs to `div`, which has not been laid out yet.
      unsafe { listen::push_click(self.inter, self.syms, self.plugin, action, true) }
   }

   /// Attaches a middle-click listener to this existing element (requires an
   /// element id).
   pub(crate) fn on_middle_click(&mut self, action: UiAction) -> bool {
      // SAFETY: `inter` belongs to `div`, which has not been laid out yet.
      unsafe { listen::push_middle_click(self.inter, self.syms, self.plugin, action) }
   }

   /// Attaches a raw mouse-down listener to this existing element (works
   /// without an element id).
   pub fn on_mouse_down(&mut self, action: UiMouseAction) -> bool {
      // SAFETY: `inter` belongs to `div`, which has not been laid out yet.
      unsafe { listen::push_mouse(self.inter, self.syms, self.plugin, action, false) }
   }

   /// Attaches a raw mouse-up listener to this existing element (works without
   /// an element id).
   pub fn on_mouse_up(&mut self, action: UiMouseAction) -> bool {
      // SAFETY: `inter` belongs to `div`, which has not been laid out yet.
      unsafe { listen::push_mouse(self.inter, self.syms, self.plugin, action, true) }
   }
}

#[cfg(test)]
mod zoom_tests {
   use std::borrow::Cow;

   use super::*;

   #[test]
   fn what_plugins_insert_grows_with_the_zoom_of_discord() {
      let line = Ui::column(0.0, vec![Ui::text("Online 8h ago").size(12.0)]);
      assert!(matches!(zoomed(&line, 1.0), Cow::Borrowed(_)));
      assert!(matches!(zoomed(&line, f32::NAN), Cow::Borrowed(_)));
      assert!(matches!(zoomed(&line, 40.0), Cow::Borrowed(_)));
      let larger = zoomed(&line, 1.25).into_owned();
      assert_eq!(
         larger,
         Ui::column(0.0, vec![Ui::text("Online 8h ago").size(15.0)])
      );
   }
}
