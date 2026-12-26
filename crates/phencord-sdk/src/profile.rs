//! Finds out whose profile is open.
//!
//! The one that pops up has the number of the person around it. The one beside
//! a direct message says only in the element of the username whose it is.

#![forbid(unsafe_code)]

use crate::types_v2_ui::{
   UiAncestorInfo,
   UiLeafTarget,
   UiNodeSnapshot,
   UiTarget,
};

const BODY_ID: &str = "profile-body";
const POPOUT_ID: &str = "profile-popout";
const USERNAME_PREFIX: &str = "profile-open-username-";
/// Names of elements that go on with the number of a person.
const PERSON_PREFIXES: [&str; 4] = [
   "profile-connections-",
   "profile-body-",
   "popout-frame-",
   "member-row-",
];

/// A profile on the screen, seen at its body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
   pub user_id:   String,
   /// It stands beside a direct message. That one leaves its margin to what
   /// stands in it.
   pub beside_dm: bool,
}

#[derive(Debug, Default)]
pub struct OpenProfile {
   beside_dm: Option<String>,
}

impl OpenProfile {
   /// The elements whose snapshots [`OpenProfile::name`] and
   /// [`OpenProfile::body`] read. They come first among the targets of a
   /// plugin.
   pub fn targets() -> Vec<UiTarget> {
      vec![
         UiTarget::Leaf(UiLeafTarget::IdOrAutomation(BODY_ID.to_owned())),
         UiTarget::Leaf(UiLeafTarget::IdOrAutomationPrefix(
            USERNAME_PREFIX.to_owned(),
         )),
      ]
   }

   /// `None` if `node` is not a username in a profile, else whether the profile
   /// beside the direct message belongs to somebody else from now on. It has
   /// been drawn by then and has to be drawn again.
   pub fn name(&mut self, node: &UiNodeSnapshot) -> Option<bool> {
      let mut names = names(node.id_name.as_deref(), node.automation_id.as_deref());
      let user = names.find_map(|name| name.strip_prefix(USERNAME_PREFIX))?;
      if !is_snowflake(user) || has_ancestor(node, POPOUT_ID) {
         return Some(false);
      }
      let changed = self.beside_dm.as_deref() != Some(user);
      self.beside_dm = Some(user.to_owned());
      Some(changed)
   }

   /// The profile `node` is the body of.
   pub fn body(&self, node: &UiNodeSnapshot) -> Option<Profile> {
      if node.matched_target_idx != 0 || has_ancestor(node, BODY_ID) {
         return None;
      }
      let named = person_named(node.id_name.as_deref(), node.automation_id.as_deref())
         .or_else(|| node.ancestors.iter().find_map(person_around));
      if let Some(user_id) = named {
         return Some(Profile {
            user_id,
            beside_dm: false,
         });
      }
      let user_id = self
         .beside_dm
         .clone()
         .filter(|_| !has_ancestor(node, POPOUT_ID))?;
      Some(Profile {
         user_id,
         beside_dm: true,
      })
   }
}

fn names<'a>(id: Option<&'a str>, automation: Option<&'a str>) -> impl Iterator<Item = &'a str> {
   id.into_iter().chain(automation)
}

fn has_ancestor(node: &UiNodeSnapshot, name: &str) -> bool {
   let mut all = node
      .ancestors
      .iter()
      .flat_map(|a| names(a.id_name.as_deref(), a.automation_id.as_deref()));
   all.any(|ancestor| ancestor == name)
}

fn is_snowflake(id: &str) -> bool {
   (17..=20).contains(&id.len())
      && id.bytes().all(|b| b.is_ascii_digit())
      && id.parse::<u64>().is_ok()
}

fn person_named(id: Option<&str>, automation: Option<&str>) -> Option<String> {
   let person = |name: &str| {
      // `rail-dm-<channel>-<person>`
      let user = match name.strip_prefix("rail-dm-") {
         Some(rest) => rest.split('-').nth(1),
         None => {
            let mut prefixes = PERSON_PREFIXES.iter();
            let rest = prefixes.find_map(|prefix| name.strip_prefix(prefix));
            rest.and_then(|rest| rest.split(['-', '.']).next())
         },
      };
      user.filter(|user| is_snowflake(user)).map(str::to_owned)
   };
   names(id, automation).find_map(person)
}

fn person_around(ancestor: &UiAncestorInfo) -> Option<String> {
   let named = person_named(
      ancestor.id_name.as_deref(),
      ancestor.automation_id.as_deref(),
   );
   named.or_else(|| {
      // Elements without a name of their own have a number that means nobody.
      let number = ancestor
         .id_number
         .filter(|_| ancestor.id_name.as_deref() != Some("el"));
      number.map(|n| n.to_string()).filter(|id| is_snowflake(id))
   })
}

#[cfg(test)]
mod tests {
   use super::*;

   const MIA: &str = "100000000000000010";
   const LEO: &str = "200000000000000020";
   const CHAT: &str = "300000000000000030";

   fn around(name: &str, number: Option<u64>) -> UiAncestorInfo {
      UiAncestorInfo {
         id_name:       Some(name.to_owned()),
         id_number:     number,
         automation_id: None,
         label:         None,
      }
   }

   fn node(target: u16, name: &str, ancestors: Vec<UiAncestorInfo>) -> UiNodeSnapshot {
      UiNodeSnapshot {
         node_handle: 1,
         matched_target_idx: target,
         id_name: Some(name.to_owned()),
         id_number: None,
         automation_id: None,
         label: None,
         child_count: 0,
         background_rgba: None,
         view_id: None,
         nearest_id: None,
         ancestors,
      }
   }

   fn username(user: &str, ancestors: Vec<UiAncestorInfo>) -> UiNodeSnapshot {
      node(1, &format!("{USERNAME_PREFIX}{user}"), ancestors)
   }

   #[test]
   fn the_person_is_read_from_the_names_around_a_profile() {
      let profile = OpenProfile::default();
      let shown = |ancestor| {
         let shown = profile.body(&node(0, BODY_ID, vec![ancestor]))?;
         assert!(!shown.beside_dm);
         Some(shown.user_id)
      };
      for name in [
         format!("popout-frame-{MIA}"),
         format!("popout-frame-{MIA}-{CHAT}"),
         format!("member-row-{MIA}"),
         format!("profile-body-{MIA}"),
         format!("profile-connections-{MIA}.1"),
         // The other number is the one of the conversation.
         format!("rail-dm-{CHAT}-{MIA}"),
      ] {
         assert_eq!(shown(around(&name, None)).as_deref(), Some(MIA), "{name}");
      }
      let number = MIA.parse().ok();
      assert_eq!(shown(around("member", number)).as_deref(), Some(MIA));
      assert_eq!(shown(around("el", number)), None, "means nobody");
      assert_eq!(shown(around("member", Some(7))), None);

      let person = around(&format!("member-row-{MIA}"), None);
      let nested = vec![around(BODY_ID, None), person.clone()];
      assert_eq!(profile.body(&node(0, BODY_ID, nested)), None);
      assert_eq!(profile.body(&node(1, BODY_ID, vec![person])), None);
   }

   #[test]
   fn a_name_tells_only_of_the_profile_beside_a_direct_message() {
      let mut profile = OpenProfile::default();
      let in_popout = || vec![around("el", None), around(POPOUT_ID, None)];
      let beside_dm = |user: &str| {
         Some(Profile {
            user_id:   user.to_owned(),
            beside_dm: true,
         })
      };
      let body = node(0, BODY_ID, Vec::new());
      assert_eq!(profile.body(&body), None, "nobody has been named");
      assert_eq!(profile.name(&body), None);

      assert_eq!(profile.name(&username(MIA, Vec::new())), Some(true));
      assert_eq!(profile.name(&username(MIA, Vec::new())), Some(false));
      assert_eq!(profile.name(&username("7", Vec::new())), Some(false));
      assert_eq!(profile.name(&username(LEO, in_popout())), Some(false));
      assert_eq!(profile.body(&body), beside_dm(MIA));
      // That one belongs to somebody else, it only does not say to whom.
      assert_eq!(profile.body(&node(0, BODY_ID, in_popout())), None);

      assert_eq!(profile.name(&username(LEO, Vec::new())), Some(true));
      assert_eq!(profile.body(&body), beside_dm(LEO));
   }
}
