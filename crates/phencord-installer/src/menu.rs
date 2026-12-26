//! The menu bar of a Mac. The usual keys only work with one.

use gpui::{
   App,
   KeyBinding,
   Menu,
   MenuItem,
   actions,
};

use crate::TITLE;

actions!([Hide, HideOthers, ShowAll, CloseWindow, Quit]);

/// `leave` closes the program, or says why this is not the moment for it.
pub(crate) fn install(leave: impl Fn(&mut App) + Clone + 'static, cx: &mut App) {
   cx.on_action(|_: &Hide, cx| cx.hide());
   cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
   cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
   cx.on_action({
      let leave = leave.clone();
      move |_: &CloseWindow, cx| leave(cx)
   });
   cx.on_action(move |_: &Quit, cx| leave(cx));
   cx.bind_keys([
      KeyBinding::new("cmd-h", Hide, None),
      KeyBinding::new("alt-cmd-h", HideOthers, None),
      KeyBinding::new("cmd-w", CloseWindow, None),
      KeyBinding::new("cmd-q", Quit, None),
   ]);
   let menu = |name: &str, items| {
      Menu {
         name: name.to_owned().into(),
         items,
         disabled: false,
      }
   };
   cx.set_menus([
      menu(TITLE, vec![
         MenuItem::action(format!("Hide {TITLE}"), Hide),
         MenuItem::action("Hide Others", HideOthers),
         MenuItem::action("Show All", ShowAll),
         MenuItem::separator(),
         MenuItem::action(format!("Quit {TITLE}"), Quit),
      ]),
      menu("File", vec![MenuItem::action("Close Window", CloseWindow)]),
   ]);
}
