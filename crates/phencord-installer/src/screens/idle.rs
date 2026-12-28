//! What the window says while nothing runs: what is installed and what is
//! needed next.

use super::{
   Button,
   EMPTY,
   FADED_BIRD,
   PARTLY,
   PLUGGED,
   RESTARTS,
   STAYS,
   Screen,
   button,
   damaged,
   other,
   remove,
   repair,
   safe,
   start,
};
use crate::{
   actions::{
      DetectedInstall,
      EnvSnapshot,
      InstalledBuild,
   },
   model::{
      Act,
      Model,
   },
   picture::motion::Look,
};

impl Model {
   pub(crate) fn idle_screen(&self) -> Screen {
      let Some(snapshot) = &self.snapshot else {
         return Screen {
            main: None,
            ..Screen::new(
               "One moment",
               "Looking for Discord Phoenix on this computer.",
               start(""),
               EMPTY,
            )
         };
      };
      let own = format!("v{}", snapshot.version);
      let Some(target) = self.target() else {
         return Screen {
            note: STAYS.to_owned(),
            more: vec![button(
               "I have Discord Phoenix already",
               "Show the installer where it is",
               Act::ChoosePlace,
            )],
            ..Screen::new(
               "Discord Phoenix is not on this computer yet",
               "One click gets it from Discord and adds Phencord. The download is 230 to 340 MB.",
               button("Download and install", "", Act::Setup),
               EMPTY,
            )
         };
      };
      if target.is_usual {
         return misplaced(snapshot);
      }
      if let Some(build) = &target.old_build {
         // An older installer does not know what the newer Phencord works in.
         if target.phencord != InstalledBuild::Newer {
            return left_behind(snapshot, target, build);
         }
      }
      match target.phencord {
         InstalledBuild::None => without(snapshot),
         InstalledBuild::Older => older(snapshot, target, &own),
         InstalledBuild::Newer => {
            let there = match &target.phencord_version {
               Some(version) => format!("v{version}"),
               None => "a version".to_owned(),
            };
            // Never a way back to an older one.
            Screen {
               more: vec![safe(), other(snapshot), remove()],
               ..self.fine(&format!("It is {there}, newer than this installer."))
            }
         },
         InstalledBuild::Current => self.current(snapshot, target, &own),
      }
   }

   fn fine(&self, text: &str) -> Screen {
      let note = if self.has_dyed {
         "Themes do this to all of Discord"
      } else {
         "Click the bird for other colors"
      };
      Screen {
         note: note.to_owned(),
         dyeable: true,
         ..Screen::new("Phencord is in Discord Phoenix", text, start(""), PLUGGED)
      }
   }

   fn current(&self, snapshot: &EnvSnapshot, target: &DetectedInstall, own: &str) -> Screen {
      if self.refused {
         return Screen {
            more: vec![remove()],
            ..Screen::new(
               "This Discord does not start",
               "Its signature does not match, so macOS refuses it. Repair signs it again, your \
                settings stay.",
               repair(),
               Look {
                  card: 0.31,
                  knot: true,
                  ..PLUGGED
               },
            )
         };
      }
      if let Some(trouble) = &target.trouble {
         let text = format!(
            "That can be why something does not work. Repair puts them back, your settings stay. \
             {RESTARTS}"
         );
         return Screen {
            more: vec![
               button(
                  "Start Discord anyway",
                  "Without the missing files",
                  Act::Start,
               ),
               safe(),
               remove(),
            ],
            ..Screen::new(
               trouble.trim_end_matches('.'),
               &text,
               repair(),
               damaged(trouble),
            )
         };
      }
      let usual = [repair(), safe(), other(snapshot)]
         .into_iter()
         .chain(again(snapshot))
         .chain([remove()]);
      if let Some(findings) = &self.unknown {
         let newer = self.newer().map(|update| {
            let label = format!("Get v{}", update.latest);
            button(&label, "", Act::GetUpdate)
         });
         let as_it_is = newer.is_some().then(|| start("As it is"));
         return Screen {
            detail: findings.clone(),
            more: as_it_is.into_iter().chain(usual).collect(),
            ..Screen::new(
               "This Discord is new to Phencord",
               "It starts, but parts of Phencord may not work until the next version comes out.",
               newer.unwrap_or_else(|| start("")),
               PARTLY,
            )
         };
      }
      let has_pages = snapshot.os == "macos" || snapshot.arch != "aarch64";
      let where_to = if has_pages {
         "In Discord look for Phencord Settings in User Settings."
      } else {
         "In Discord for ARM it has no settings pages yet."
      };
      Screen {
         more: usual.collect(),
         ..self.fine(&format!("{own}, all in order. {where_to}"))
      }
   }
}

impl Model {
   /// The Discords somebody can choose instead of this one.
   pub fn choices(&self) -> Vec<Button> {
      let installs = self.snapshot.iter().flat_map(|s| &s.installs).enumerate();
      let now = self.target().map(|target| &target.path);
      installs
         .filter(|(_, install)| Some(&install.path) != now)
         .map(|(i, install)| button(&install.label, &install.path, Act::Choose(i)))
         .collect()
   }
}

/// All Discords share one folder of plugins. A new copy would bring the older
/// ones of this installer, so it is not offered next to a newer Phencord.
fn may_download(snapshot: &EnvSnapshot) -> bool {
   let is_newer = |install: &DetectedInstall| install.phencord == InstalledBuild::Newer;
   !snapshot.installs.iter().any(is_newer)
}

fn again(snapshot: &EnvSnapshot) -> Option<Button> {
   let hint = format!("A fresh copy, with Phencord in it. {RESTARTS}");
   may_download(snapshot).then(|| button("Download Discord again", &hint, Act::Setup))
}

fn without(snapshot: &EnvSnapshot) -> Screen {
   // With Phencord in another Discord nobody knows whether it was in this one.
   let is_nowhere = |install: &DetectedInstall| install.phencord == InstalledBuild::None;
   let was_here = snapshot.was_here && snapshot.installs.iter().all(is_nowhere);
   let text = if was_here {
      "It was in this Discord before. When Discord updates itself, Phencord has to go in again."
   } else {
      "Phencord brings plugins, themes and wallpapers."
   };
   Screen {
      note: STAYS.to_owned(),
      more: [other(snapshot)]
         .into_iter()
         .chain(again(snapshot))
         .collect(),
      ..Screen::new(
         "Discord Phoenix is here, but without Phencord",
         &format!("{text} {RESTARTS}"),
         button("Install Phencord", "", Act::Install),
         Look {
            brass: was_here,
            ..Look::QUIET
         },
      )
   }
}

/// Phencord does not work in this build any more, a new copy comes instead.
fn left_behind(snapshot: &EnvSnapshot, target: &DetectedInstall, build: &str) -> Screen {
   let remove = (target.phencord != InstalledBuild::None).then(remove);
   let title = "Phencord has moved to Discord Stable";
   if !may_download(snapshot) {
      return Screen {
         more: [other(snapshot)].into_iter().chain(remove).collect(),
         ..Screen::new(
            title,
            &format!(
               "Discord {build} stops working soon. Your other Discord has a newer Phencord."
            ),
            start(""),
            FADED_BIRD,
         )
      };
   }
   Screen {
      note: STAYS.to_owned(),
      more: [start("As it is"), other(snapshot)]
         .into_iter()
         .chain(remove)
         .collect(),
      ..Screen::new(
         title,
         &format!(
            "Discord {build} stops working soon. One click gets the stable one, your account, \
             settings and themes stay. {RESTARTS}"
         ),
         button("Get Discord Stable", "", Act::Setup),
         FADED_BIRD,
      )
   }
}

/// Before v0.3.6 Phencord went into it too. It can only come out again.
fn misplaced(snapshot: &EnvSnapshot) -> Screen {
   Screen {
      more: vec![start("As it is"), other(snapshot)],
      ..Screen::new(
         "Phencord is in your usual Discord",
         "It works only in Discord Phoenix now. Take it out here, your settings and themes stay.",
         remove(),
         FADED_BIRD,
      )
   }
}

fn older(snapshot: &EnvSnapshot, target: &DetectedInstall, own: &str) -> Screen {
   // Libraries before v0.3.6 do not say their version, and another build of the
   // same version counts as older too.
   let there = target.phencord_version.as_ref().map(|v| format!("v{v}"));
   let is_same = there.as_deref() == Some(own);
   let text = match &there {
      Some(there) if !is_same => format!("You have {there}, this installer brings {own}."),
      _ => format!("This installer brings {own}."),
   };
   let title = if is_same {
      format!("Another build of {own} is in Discord")
   } else {
      "There is a newer Phencord".to_owned()
   };
   Screen {
      more: [start("Without the update"), other(snapshot)]
         .into_iter()
         .chain(again(snapshot))
         .chain([remove()])
         .collect(),
      ..Screen::new(
         &title,
         &format!("{text} Your settings stay. {RESTARTS}"),
         button(&format!("Update to {own}"), "", Act::Install),
         FADED_BIRD,
      )
   }
}
