//! The groups one shares with a person, below their profile, by the
//! `mutualGroupDMs` plugin. Vencord has them in a tab of the profile.
//!
//! No id in a profile has the person. Discord asks for a profile when it opens
//! one, so the answer that comes right then tells whose it is. When none comes
//! nothing is shown, rather than the groups of somebody else.

use std::{
   sync::{
      Mutex,
      Once,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use super::{
   actions::Action,
   builder::Builder,
   chat_modal,
   place::Place,
   popups::Picture,
   raw_div::{
      RawAnyElement,
      RawDiv,
      intern,
   },
   style::{
      ALIGN_CENTER,
      CURSOR_POINTER,
      OVERFLOW_HIDDEN,
      gpui_frac,
      gpui_px,
   },
   symbols::SYMBOLS,
};

const PICTURE_PX: f32 = 40.0;
/// Shown until one asks for all of them.
const FIRST_GROUPS: usize = 6;
/// More are only counted.
pub(crate) const MAX_GROUPS: usize = 96;
/// An answer may come this long before the profile is first drawn.
const BEFORE: Duration = Duration::from_millis(1_500);
/// and this long after it.
const AFTER: Duration = Duration::from_secs(20);
/// A profile that was not drawn for this long was closed.
const CLOSED_AFTER: Duration = Duration::from_secs(5 * 60);
const MAX_VIEWS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Group {
   pub id:      u64,
   pub name:    String,
   pub members: u64,
   pub picture: Picture,
}

/// What a person shares with the account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shared {
   pub person: u64,
   /// All of them, `groups` has the first ones.
   pub count:  usize,
   pub groups: Vec<Group>,
}

/// Whose profile a view of Discord shows.
#[derive(Debug)]
struct Profile {
   view:   u64,
   since:  Instant,
   last:   Instant,
   shared: Option<Shared>,
   /// Another person was asked for meanwhile.
   unsure: bool,
   /// All groups are shown.
   all:    bool,
}

#[derive(Debug)]
struct Profiles {
   /// The last answer, until a profile takes it.
   told:  Option<(Instant, Shared)>,
   views: Vec<Profile>,
}

impl Profiles {
   const fn new() -> Self {
      Self {
         told:  None,
         views: Vec::new(),
      }
   }

   fn tell(&mut self, shared: Shared, now: Instant) {
      for profile in &mut self.views {
         let is_open = now.duration_since(profile.last) < CLOSED_AFTER;
         match &mut profile.shared {
            // Discord asks again for more of the same person.
            Some(known) if known.person == shared.person => *known = shared.clone(),
            Some(_) if is_open => profile.unsure = true,
            _ => {},
         }
      }
      self.told = Some((now, shared));
   }

   /// The groups after the first `from` that were told of `person`.
   fn tell_more(&mut self, person: u64, from: usize, groups: &[Group]) {
      let told = self.told.as_mut().map(|(_, shared)| shared);
      let shown = self.views.iter_mut().filter_map(|p| p.shared.as_mut());
      for shared in told.into_iter().chain(shown) {
         if shared.person == person && shared.groups.len() == from {
            let room = MAX_GROUPS.saturating_sub(from);
            shared.groups.extend(groups.iter().take(room).cloned());
         }
      }
   }

   fn toggle_all(&mut self, view: u64) {
      if let Some(profile) = self.views.iter_mut().find(|p| p.view == view) {
         profile.all = !profile.all;
      }
   }

   /// What to show in the profile in `view`, which is being drawn, and whether
   /// all of it.
   fn of(&mut self, view: u64, now: Instant) -> Option<(&Shared, bool)> {
      self
         .views
         .retain(|p| now.duration_since(p.last) < CLOSED_AFTER);
      let at = self
         .views
         .iter()
         .position(|p| p.view == view)
         .unwrap_or_else(|| {
            if self.views.len() >= MAX_VIEWS {
               self.views.remove(0);
            }
            self.views.push(Profile {
               view,
               since: now,
               last: now,
               shared: None,
               unsure: false,
               all: false,
            });
            self.views.len() - 1
         });
      let profile = &mut self.views[at];
      profile.last = now;
      if profile.shared.is_none() {
         let since = profile.since;
         profile.shared = self
            .told
            .take_if(|(at, _)| *at + BEFORE >= since && *at <= since + AFTER)
            .map(|(_, shared)| shared);
      }
      let all = profile.all;
      profile
         .shared
         .as_ref()
         .filter(|shared| !profile.unsure && !shared.groups.is_empty())
         .map(|shared| (shared, all))
   }
}

static PROFILES: Mutex<Profiles> = Mutex::new(Profiles::new());
static IS_ON: AtomicBool = AtomicBool::new(false);
static PLACE: Place = Place::new();

fn with_profiles<R>(run: impl FnOnce(&mut Profiles) -> R) -> R {
   run(&mut PROFILES.lock().unwrap_or_else(PoisonError::into_inner))
}

pub(crate) fn is_on() -> bool {
   IS_ON.load(Ordering::Acquire)
}

/// Returns whether this was off.
pub(crate) fn turn_on() -> bool {
   !IS_ON.swap(true, Ordering::AcqRel)
}

/// Returns whether this was on.
pub(crate) fn turn_off() -> bool {
   with_profiles(|profiles| *profiles = Profiles::new());
   IS_ON.swap(false, Ordering::AcqRel)
}

/// Discord got the profile of a person who shares this with the account.
pub(crate) fn tell(shared: Shared) {
   with_profiles(|profiles| profiles.tell(shared, Instant::now()));
   PLACE.wake();
   PLACE.refresh();
}

/// More groups of the person of the last [`tell`], after the first `from`.
pub(crate) fn tell_more(person: u64, from: usize, groups: &[Group]) {
   with_profiles(|profiles| profiles.tell_more(person, from, groups));
   PLACE.refresh();
}

/// The line below the groups was clicked.
pub(super) fn toggle_all(view: u64) {
   with_profiles(|profiles| profiles.toggle_all(view));
   PLACE.wake();
   PLACE.refresh();
}

/// The groups for the profile that is being laid out in `view`.
pub(crate) fn build(view: Option<u64>) -> Option<RawAnyElement> {
   if !is_on() {
      return None;
   }
   PLACE.seen(view);
   let view = view?;
   let (shared, all) = with_profiles(|profiles| {
      let (shared, all) = profiles.of(view, Instant::now())?;
      Some((shared.clone(), all))
   })?;
   static FIRST: Once = Once::new();
   FIRST.call_once(|| {
      log::info!("mutualGroupDMs: shows {} groups in a profile", shared.count);
   });
   let b = Builder::new(SYMBOLS.get()?);
   let title = match shared.count {
      1 => "1 Mutual Group".to_owned(),
      count => format!("{count} Mutual Groups"),
   };
   let mut list = b.style_div(b.v_stack(12.0), |s| {
      s.flex_shrink(0.0);
      s.padding(12.0, 16.0, 16.0, 16.0);
   });
   list = b.push_div(
      list,
      b.text_line(&title, 14.0, Some(600.0), b.pal.text_strong),
   );
   let shown = if all { MAX_GROUPS } else { FIRST_GROUPS };
   for (at, group) in shared.groups.iter().take(shown).enumerate() {
      list = b.push_div(list, row(&b, intern(&format!("pc-group-{at}")), group));
   }
   if shared.groups.len() > FIRST_GROUPS {
      let label = if all {
         "Show less".to_owned()
      } else {
         format!("Show {} more", shared.groups.len() - FIRST_GROUPS)
      };
      list = b.push_div(list, more(&b, &label, view));
   }
   Some(b.div_into_any(list))
}

fn more(b: &Builder, label: &str, view: u64) -> RawDiv {
   let line = b.text_line(label, 12.0, Some(500.0), b.pal.text_muted);
   let line = b.style_div(line, |s| {
      s.flex_shrink(0.0);
      s.cursor(CURSOR_POINTER);
   });
   b.on_click_action(line, Action::Chat(chat_modal::Control::MoreGroups(view)))
}

fn row(b: &Builder, id: &'static str, group: &Group) -> RawDiv {
   let row = b.style_div(b.h_row_auto(12.0, false), |s| {
      s.width(gpui_frac(1.0));
      s.align_items(ALIGN_CENTER);
      s.corner_radii(8.0, 8.0, 8.0, 8.0);
      s.cursor(CURSOR_POINTER);
   });
   let row = b.push_div(row, b.picture(id, &group.picture, PICTURE_PX, 14.0));
   let texts = b.style_div(b.v_stack(2.0), |s| {
      s.flex_grow(1.0);
      s.min_width(gpui_px(0.0));
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
   });
   let name = b.style_div(b.raw_div(), |s| {
      s.font_size(16.0);
      s.line_height(20.0);
      s.max_size(gpui_frac(1.0), gpui_px(20.0));
      s.overflow(OVERFLOW_HIDDEN, OVERFLOW_HIDDEN);
      s.font_weight(500.0);
      s.text_color(b.pal.text_strong);
   });
   let mut texts = texts;
   if let Some(name) = b.push_owned_str(name, &group.name) {
      texts = b.push_div(texts, name);
   }
   let members = format!("{} Members", group.members);
   texts = b.push_div(
      texts,
      b.text_line(&members, 12.0, Some(500.0), b.pal.text_primary),
   );
   let row = b.push_div(row, texts);
   let row = b.hover(row, id, |s| s.bg(b.pal.item_bg_hover));
   b.on_click_action(row, Action::Chat(chat_modal::Control::OpenGroup(group.id)))
}

#[cfg(test)]
mod tests {
   use super::*;

   fn shared(person: u64) -> Shared {
      Shared {
         person,
         count: 1,
         groups: vec![Group {
            id:      9,
            name:    "Trip".to_owned(),
            members: 3,
            picture: Picture {
               url:      None,
               initials: "T".to_owned(),
               is_round: true,
            },
         }],
      }
   }

   fn person(profiles: &mut Profiles, view: u64, now: Instant) -> Option<u64> {
      profiles.of(view, now).map(|(shared, _)| shared.person)
   }

   #[test]
   fn an_answer_belongs_to_the_profile_that_opens() {
      let (mut profiles, start) = (Profiles::new(), Instant::now());
      let at = |ms| start + Duration::from_millis(ms);
      assert_eq!(person(&mut profiles, 1, at(0)), None);
      profiles.tell(shared(7), at(300));
      assert_eq!(person(&mut profiles, 1, at(310)), Some(7));
      // Another profile without an answer is not about the same person.
      assert_eq!(person(&mut profiles, 2, at(9_000)), None);
      // The answer came before the first frame.
      profiles.tell(shared(8), at(10_000));
      assert_eq!(person(&mut profiles, 3, at(10_500)), Some(8));
      profiles.tell(shared(9), at(20_000));
      assert_eq!(person(&mut profiles, 4, at(30_000)), None, "too old");
   }

   #[test]
   fn all_groups_are_shown_when_asked_for() {
      let (mut profiles, now) = (Profiles::new(), Instant::now());
      let group = shared(7).groups;
      profiles.tell(shared(7), now);
      profiles.tell_more(7, 1, &group);
      let seen = |profiles: &mut Profiles, view| {
         let (shared, all) = profiles.of(view, now).unwrap();
         (shared.groups.len(), all)
      };
      assert_eq!(seen(&mut profiles, 1), (2, false));
      profiles.tell_more(7, 2, &group);
      profiles.tell_more(8, 3, &group);
      profiles.tell_more(7, 5, &group);
      assert_eq!(seen(&mut profiles, 1), (3, false), "only what follows");
      profiles.toggle_all(1);
      assert_eq!(seen(&mut profiles, 1), (3, true));
      profiles.tell(shared(7), now);
      assert_eq!(seen(&mut profiles, 1), (1, true), "told anew, still open");
      profiles.toggle_all(1);
      assert_eq!(seen(&mut profiles, 1), (1, false));
   }

   #[test]
   fn shows_nothing_when_it_is_not_sure() {
      let (mut profiles, now) = (Profiles::new(), Instant::now());
      profiles.tell(shared(7), now);
      assert_eq!(person(&mut profiles, 1, now), Some(7));
      profiles.tell(shared(7), now);
      assert_eq!(person(&mut profiles, 1, now), Some(7), "the same again");
      profiles.tell(shared(8), now);
      assert_eq!(person(&mut profiles, 1, now), None);
      assert_eq!(person(&mut profiles, 2, now), Some(8));
      let mut none = shared(5);
      none.groups.clear();
      profiles.tell(none, now);
      assert_eq!(person(&mut profiles, 3, now), None);
   }
}
