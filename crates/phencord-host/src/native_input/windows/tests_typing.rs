//! Typing into the history's search box: Discord must not get any of it, as
//! GPUI runs its shortcuts on what `GetMessageW` returns.

use super::{
   tests::{
      AppWindow,
      TestEnv,
      attached,
      pump,
   },
   *,
};
use crate::native_input::{
   InputField,
   display_value,
   focus,
   is_focused,
};

const FIELD: InputField = InputField::HistorySearch;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_MOUSEWHEEL: u32 = 0x020A;
const VK_K: usize = 0x4B;
const VK_F4: usize = 0x73;

/// Opens the history, and leaves it afterwards.
struct Page {
   app:  AppWindow,
   _env: TestEnv,
}

impl Page {
   fn open() -> Self {
      let env = TestEnv::acquire();
      blur();
      let app = AppWindow::open();
      assert_eq!(crate::gpui::history_title("Quests"), Some("History"));
      crate::gpui::search_history("");
      focus(FIELD, "");
      Self { app, _env: env }
   }

   /// Lets the page take the messages; returns which ones Discord gets too.
   fn send(&self, messages: &[(u32, usize)]) -> Vec<(u32, usize)> {
      messages
         .iter()
         .flat_map(|&(message, key)| self.app.press(message, key))
         .collect()
   }
}

impl Drop for Page {
   fn drop(&mut self) {
      let _ = crate::gpui::history_title("");
      crate::gpui::search_history("");
      blur();
   }
}

#[test]
fn keys_go_only_to_the_search_box() {
   let page = Page::open();
   assert_eq!(page.app.0, attached());
   assert_eq!(page.send(&[(WM_KEYDOWN, VK_K)]), []);
   assert_eq!(display_value(FIELD, "").to_lowercase(), "k", "typed once");
   let rest = [
      (WM_CHAR, 0xE9),
      (WM_KEYDOWN, VK_BACK),
      (WM_SYSKEYDOWN, VK_K),
      (WM_KEYDOWN, 0x74),
   ];
   assert_eq!(page.send(&rest), []);
   assert_eq!(display_value(FIELD, "").to_lowercase(), "k");
   assert_eq!(page.send(&[(WM_SYSKEYDOWN, VK_F4)]), [(
      WM_SYSKEYDOWN,
      VK_F4
   )]);

   // Enter keeps the search and gives the keys back.
   assert_eq!(page.send(&[(WM_KEYDOWN, VK_RETURN)]), []);
   assert!(!is_focused(FIELD));
   let query = crate::gpui::searched_history();
   assert_eq!(query.to_lowercase(), "k");
   assert_eq!(page.send(&[(WM_KEYDOWN, VK_K)]), [(WM_KEYDOWN, VK_K)]);

   focus(FIELD, &query);
   assert_eq!(page.send(&[(WM_KEYDOWN, VK_ESCAPE)]), []);
   assert_eq!(crate::gpui::searched_history(), "");
   assert_eq!(page.send(&[(WM_KEYDOWN, VK_ESCAPE)]), [(
      WM_KEYDOWN, VK_ESCAPE
   )]);
}

#[test]
fn clicks_and_leaving_give_the_keys_back() {
   let page = Page::open();
   let _ = page.send(&[(WM_CHAR, 0x61), (WM_LBUTTONDOWN, 0)]);
   assert!(!is_focused(FIELD));
   assert_eq!(crate::gpui::searched_history(), "a");
   assert_eq!(page.send(&[(WM_KEYDOWN, VK_K)]), [(WM_KEYDOWN, VK_K)]);

   focus(FIELD, "a");
   // SAFETY: Posts to the live window of this thread.
   unsafe { PostMessageW(page.app.0, WM_KILLFOCUS, 0, 0) };
   pump();
   assert!(!is_focused(FIELD));

   focus(FIELD, "a");
   // Discord names the page anew in every frame.
   assert_eq!(crate::gpui::history_title("Quests"), Some("History"));
   assert!(is_focused(FIELD));
   assert_eq!(crate::gpui::history_title("Friends"), None);
   assert!(!is_focused(FIELD));
   assert_eq!(page.send(&[(WM_KEYDOWN, VK_K)]), [(WM_KEYDOWN, VK_K)]);
}

#[test]
fn the_wheel_reaches_discord_too() {
   let page = Page::open();
   assert!(ui_tap::remember_main_window());
   // One step down, as the upper half of a signed number.
   let down = usize::from((-120i16) as u16) << 16;
   let _ = page.send(&[(WM_MOUSEWHEEL, down)]);
   assert!(is_focused(FIELD), "scrolling does not end the typing");
   ui_tap::forget_main_window();
}

#[test]
fn a_window_over_the_chat_takes_every_key_until_escape() {
   let page = Page::open();
   blur();
   // Not on screen yet, so nothing may get lost.
   crate::gpui::open_chat_window_for_tests(false);
   assert_eq!(page.send(&[(WM_KEYDOWN, VK_K)]), [(WM_KEYDOWN, VK_K)]);

   crate::gpui::open_chat_window_for_tests(true);
   let keys = [
      (WM_KEYDOWN, 0x35),
      (WM_KEYDOWN, 0x61),
      (WM_KEYDOWN, VK_K),
      (WM_CHAR, 0x6B),
      (WM_SYSKEYDOWN, VK_K),
   ];
   assert_eq!(page.send(&keys), []);
   assert_eq!(
      crate::gpui::typed_in_chat_window().as_deref(),
      Some("05 01 yyyy -- -- --")
   );
   assert_eq!(page.send(&[(WM_SYSKEYDOWN, VK_F4)]), [(
      WM_SYSKEYDOWN,
      VK_F4
   )]);

   assert_eq!(page.send(&[(WM_KEYDOWN, VK_ESCAPE)]), []);
   assert!(!crate::gpui::chat_window_is_open());
   assert_eq!(page.send(&[(WM_KEYDOWN, VK_K)]), [(WM_KEYDOWN, VK_K)]);
}
