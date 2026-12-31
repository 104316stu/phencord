//! Which plugins want the channel list hidden, and how far the hooks are.

use std::{
   collections::BTreeMap,
   time::{
      Duration,
      Instant,
   },
};

use phencord_common::health::HookState;
use phencord_hook::HookError;

use crate::plugin_bus::retry::RETRY_DELAYS_MS;

/// What the hook on `width` answers. Whoever saves the width hears the real
/// one, or the list would stay narrow without the plugin.
pub(super) fn width_to_tell(
   is_hidden: bool,
   is_saving: bool,
   without_list: impl FnOnce() -> f32,
   real: impl FnOnce() -> f32,
) -> f32 {
   if is_hidden && !is_saving {
      without_list()
   } else {
      real()
   }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
   EndDrag,
   Width,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hooks {
   /// Nobody has found the functions in this Discord.
   Nowhere,
   /// No plugin has asked yet.
   Unused,
   /// A [`State::flush`] attaches them, not before that time when a function
   /// was busy the last time.
   Wanted {
      tries:      usize,
      not_before: Option<Instant>,
   },
   Attached,
   /// They cannot be attached, and trying again does not help.
   Failed,
}

#[derive(Debug)]
pub(super) struct State {
   hooks:        Hooks,
   /// `end_drag` is hooked already, `width` is not.
   has_end_drag: bool,
   /// The plugins that have asked, and whether they want the list hidden.
   plugins:      BTreeMap<String, bool>,
   /// The list came or went, or a plugin may ask for that from now on.
   needs_redraw: bool,
}

#[derive(Debug, Default, PartialEq)]
pub(super) struct Flushed {
   pub(super) redraw: bool,
   /// Set when the hooks are there, and when they never will be.
   pub(super) news:   Option<(HookState, String)>,
}

impl State {
   pub(super) const fn new() -> Self {
      Self {
         hooks:        Hooks::Nowhere,
         has_end_drag: false,
         plugins:      BTreeMap::new(),
         needs_redraw: false,
      }
   }

   /// This Discord has both functions.
   pub(super) fn found(&mut self) {
      if self.hooks == Hooks::Nowhere {
         self.hooks = Hooks::Unused;
      }
   }

   pub(super) fn is_hidden(&self) -> bool {
      self.plugins.values().any(|hidden| *hidden)
   }

   pub(super) fn has_work(&self) -> bool {
      matches!(self.hooks, Hooks::Wanted { .. }) || self.needs_redraw
   }

   /// Returns `false` when the list cannot be hidden, or not yet. A plugin that
   /// hears that has to ask again, so it never takes the list for hidden when
   /// the hooks do not come after all.
   pub(super) fn set(&mut self, plugin: &str, hidden: bool) -> bool {
      match self.hooks {
         // Nothing will ever come of it.
         Hooks::Nowhere | Hooks::Failed => return !hidden,
         Hooks::Unused => {
            self.hooks = Hooks::Wanted {
               tries:      0,
               not_before: None,
            };
         },
         Hooks::Wanted { .. } | Hooks::Attached => {},
      }
      let is_possible = !hidden || self.hooks == Hooks::Attached;
      self.change(|plugins| {
         plugins.insert(plugin.to_owned(), hidden && is_possible);
      });
      is_possible
   }

   /// The plugin is off now.
   pub(super) fn forget(&mut self, plugin: &str) {
      self.change(|plugins| {
         plugins.remove(plugin);
      });
      if self.plugins.is_empty() && matches!(self.hooks, Hooks::Wanted { .. }) {
         self.hooks = Hooks::Unused;
      }
   }

   fn change(&mut self, change: impl FnOnce(&mut BTreeMap<String, bool>)) {
      let was_hidden = self.is_hidden();
      change(&mut self.plugins);
      self.needs_redraw |= self.is_hidden() != was_hidden;
   }

   /// Attaches the hooks when somebody waits for them. A function that is busy
   /// gets its hook later: a try can hold up the window for a quarter of a
   /// second, and this is called for every element that a plugin watches.
   pub(super) fn flush(
      &mut self,
      now: Instant,
      attach: impl FnMut(Target) -> Result<(), HookError>,
   ) -> Flushed {
      let mut news = None;
      if let Hooks::Wanted { tries, not_before } = self.hooks {
         if not_before.is_some_and(|at| now < at) {
            return Flushed::default();
         }
         match self.attach_all(attach) {
            Ok(()) => {
               self.hooks = Hooks::Attached;
               self.needs_redraw = true;
               news = Some((HookState::Active, "hooks active".to_owned()));
            },
            Err(HookError::Busy { .. }) if tries < RETRY_DELAYS_MS.len() => {
               self.hooks = Hooks::Wanted {
                  tries:      tries + 1,
                  not_before: Some(now + Duration::from_millis(RETRY_DELAYS_MS[tries])),
               };
               return Flushed::default();
            },
            Err(e) => {
               let what = if self.has_end_drag {
                  "width"
               } else {
                  "end_drag"
               };
               self.hooks = Hooks::Failed;
               news = Some((HookState::Failed, format!("no hook on {what}: {e}")));
            },
         }
      }
      Flushed {
         redraw: std::mem::take(&mut self.needs_redraw),
         news,
      }
   }

   /// `end_drag` first, so nobody ever saves the width without the list. A hook
   /// that is there stays when the other one fails, alone it changes nothing.
   fn attach_all(
      &mut self,
      mut attach: impl FnMut(Target) -> Result<(), HookError>,
   ) -> Result<(), HookError> {
      if !self.has_end_drag {
         attach(Target::EndDrag)?;
         self.has_end_drag = true;
      }
      attach(Target::Width)
   }
}
