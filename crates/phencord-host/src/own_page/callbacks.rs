//! What Discord calls: the functions of the page and its handler, and the two
//! detours. None of them may panic, as Discord cannot take one from here.

use std::{
   panic::catch_unwind,
   sync::atomic::{
      AtomicBool,
      AtomicUsize,
      Ordering,
   },
};

use phencord_sigscan::locate_pages::TITLE_WITH_ICON;

use super::{
   ICON,
   Mode,
   NAME,
   ORIG_NOTIFY,
   ORIG_REGISTER,
   ORIG_TITLE,
   PAGE,
   PATH,
   Page,
   REDRAW,
   REGISTERED,
   TITLE,
   TYPE_ID,
   VIEW,
   drawn_with,
   is_open,
   layout::{
      LinkQuery,
      NOT_MINE,
      PageKind,
      Route,
   },
   now,
};
use crate::{
   actions::WorkspaceRef,
   gpui::{
      RawAnyElement,
      SharedString,
   },
};

/// `None` of a `String` and of the name in the title bar.
const NONE: usize = usize::MAX;

/// `String` as Discord has it.
type Text = [usize; 3];

/// `text` in Discord's memory, for Discord to free.
fn owned(text: &str) -> Text {
   let Some(copy) = crate::ui_tap::alloc_raw(text.len(), 1) else {
      return [0, 1, 0];
   };
   // SAFETY: a new block of this length.
   unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), copy, text.len()) };
   [text.len(), copy as usize, text.len()]
}

/// Adds our page after the first one of Discord's.
///
/// `registry` is what Discord fills once at its start, before it has an app: it
/// becomes part of the app later, and is no `App` itself.
pub(super) unsafe extern "C-unwind" fn register(registry: usize, kind: *const PageKind) {
   type Register = unsafe extern "C-unwind" fn(usize, *const PageKind);
   // SAFETY: published before the function was patched; Discord's arguments,
   // and then a page that lives for ever.
   unsafe {
      let register: Register = std::mem::transmute(ORIG_REGISTER.load(Ordering::Acquire));
      register(registry, kind);
      let Some(page) = PAGE.get() else {
         return;
      };
      if !REGISTERED.swap(true, Ordering::AcqRel) {
         register(registry, page.kind);
         log::info!("history page: registered, looks it up once there is a title bar");
      }
   }
}

/// Asks once whether Discord knows the page, and gives it up otherwise.
///
/// # Safety
/// `app` must be Discord's live `App`, on its UI thread.
unsafe fn look_up(page: &Page, app: usize) {
   type ByName = unsafe extern "C-unwind" fn(*const u8, usize, usize) -> *const PageKind;
   static ASKED: AtomicBool = AtomicBool::new(false);
   let Some(by_name) = page.by_name else {
      return;
   };
   if ASKED.swap(true, Ordering::Relaxed) {
      return;
   }
   // SAFETY: per the contract; the scan found this function by its arguments.
   let found =
      unsafe { std::mem::transmute::<usize, ByName>(by_name)(NAME.as_ptr(), NAME.len(), app) };
   if std::ptr::eq(found, page.kind) {
      log::info!("history page: Discord finds it by its name");
   } else {
      REGISTERED.store(false, Ordering::Release);
      log::warn!("history page: absent, Discord does not find it by its name");
   }
}

/// Our route: the empty parameters of the Nitro page, and our page.
///
/// # Safety
/// `out` must have room for `PAGE_PARAMS_SIZE` bytes and one address.
unsafe fn write_route(out: *mut u8, with_kind: bool) -> bool {
   type HandlerRoute = unsafe extern "C" fn(*mut Route, usize) -> *mut Route;
   let Some(page) = PAGE.get() else {
      return false;
   };
   let mut route = Route::zeroed();
   // SAFETY: the scan checked the size of what this function writes; it uses
   // nothing of the handler, which has no data.
   unsafe {
      let nitro: HandlerRoute = std::mem::transmute(page.nitro_route);
      nitro(&raw mut route, 1);
      std::ptr::copy_nonoverlapping(route.params.as_ptr(), out, route.params.len());
      if with_kind {
         out.add(route.params.len())
            .cast::<*const PageKind>()
            .write_unaligned(page.kind);
      }
   }
   true
}

/// Whether a path of Discord's is that of our page.
fn is_ours(path: &[u8]) -> bool {
   path.strip_suffix(b"/").unwrap_or(path) == PATH.as_bytes()
}

pub(super) unsafe extern "C" fn from_link(out: *mut u8, query: *const LinkQuery) -> *mut u8 {
   // SAFETY: Discord's `&LinkQuery` and room for the parameters.
   unsafe {
      let (path, len) = ((*query).path, (*query).path_len);
      let ours = len <= PATH.len() + 1
         && !path.is_null()
         && is_ours(std::slice::from_raw_parts(path, len))
         && write_route(out, false);
      if ours {
         log::info!("history page: Discord asked for its path");
      } else {
         out.cast::<u64>().write(NOT_MINE);
      }
   }
   out
}

pub(super) unsafe extern "C" fn to_path(out: *mut Text, _params: *const u8) -> *mut Text {
   // SAFETY: room for a `String`.
   unsafe { out.write(owned(PATH)) };
   out
}

/// The name of the page in a tab: two that depend on the place, and one that
/// does not.
pub(super) unsafe extern "C" fn tab_title(out: *mut [Text; 3], _: usize) -> *mut [Text; 3] {
   // SAFETY: room for three `Option<String>`.
   unsafe { out.write([[NONE, 0, 0], [NONE, 0, 0], owned(TITLE)]) };
   out
}

/// Whether Discord may go to the page. Otherwise it stays where it is.
pub(super) unsafe extern "C" fn is_enabled(_route: usize, _: usize, _: usize) -> bool {
   catch_unwind(super::is_available).unwrap_or_default()
}

/// Back, forward, a tab or a restart of Discord leads here, with a
/// `&WeakEntity<Workspace>`. The parameters are ours and own nothing.
pub(super) unsafe extern "C" fn open(workspace: usize, _params: usize, _window: usize, _cx: usize) {
   let _ = catch_unwind(|| {
      log::info!("history page: Discord wants it open");
      // SAFETY: what Discord gives to every page.
      let workspace = unsafe { WorkspaceRef::lent(workspace) };
      super::open_in(workspace)
   });
}

pub(super) unsafe extern "C" fn handler_type(out: *mut [u64; 2], _: usize) -> *mut [u64; 2] {
   // SAFETY: room for a `TypeId`.
   unsafe { out.write(TYPE_ID) };
   out
}

pub(super) unsafe extern "C" fn handler_route(out: *mut u8, _: usize) -> *mut u8 {
   // SAFETY: room for a whole route.
   unsafe { write_route(out, true) };
   out
}

/// Draws the page.
pub(super) unsafe extern "C" fn render(
   out: *mut RawAnyElement,
   view: *const [u32; 2],
   _window: usize,
   app: usize,
) -> *mut RawAnyElement {
   static DRAWN: AtomicBool = AtomicBool::new(false);
   static AGAIN: AtomicBool = AtomicBool::new(false);
   // SAFETY: Discord's `&AnyView` starts with the id of its entity, and `app`
   // is the one it draws with.
   unsafe { crate::actions::note_entity_used(app, *view) };
   let full = matches!(PAGE.get(), Some(page) if matches!(page.mode, Mode::Full { .. }));
   let list = if full {
      catch_unwind(crate::gpui::build_history_page).unwrap_or_default()
   } else {
      None
   };
   if !DRAWN.swap(true, Ordering::Relaxed) {
      log::info!(
         "history page: drawn for the first time ({})",
         if list.is_some() {
            "with the list"
         } else {
            "empty"
         }
      );
   }
   if let Some(ms) = REDRAW.done(now()) {
      if !AGAIN.swap(true, Ordering::Relaxed) {
         log::info!("history page: drawn again {ms} ms after it was asked to");
      }
   }
   // SAFETY: room for an `AnyElement`. The page opens only once elements can be
   // built, so there is always one.
   unsafe { out.write(list.unwrap_or_else(crate::gpui::empty_element)) };
   out
}

/// `App::notify`: an element under the mouse asks for the view it is in to be
/// drawn again, which for our page has to be the workspace.
pub(super) unsafe extern "C-unwind" fn notify(app: usize, low: u32, high: u32) {
   type Notify = unsafe extern "C-unwind" fn(usize, u32, u32);
   // SAFETY: published before the function was patched; Discord's arguments,
   // and then the workspace that shows the page.
   unsafe {
      let orig: Notify = std::mem::transmute(ORIG_NOTIFY.load(Ordering::Acquire));
      orig(app, low, high);
      if let Some([low, high]) = drawn_with([low, high]) {
         orig(app, low, high);
         let _ = catch_unwind(|| {
            if REDRAW.ask(now()) {
               crate::ui_tap::request_refresh();
            }
         });
      }
   }
}

/// Names our page in the title bar, for which Discord knows no name, and
/// follows whether it is open.
pub(super) unsafe extern "C-unwind" fn title_info(
   out: *mut usize,
   workspace: usize,
   window: usize,
   app: usize,
) -> *mut usize {
   type TitleInfo = unsafe extern "C-unwind" fn(*mut usize, usize, usize, usize) -> *mut usize;
   /// The workspace our page was last seen in.
   static SEEN_IN: AtomicUsize = AtomicUsize::new(0);
   // SAFETY: published before the function was patched; Discord's arguments.
   let ret = unsafe {
      let orig: TitleInfo = std::mem::transmute(ORIG_TITLE.load(Ordering::Acquire));
      orig(out, workspace, window, app)
   };
   let Some(page) = PAGE.get().filter(|_| REGISTERED.load(Ordering::Acquire)) else {
      return ret;
   };
   // SAFETY: Discord has just read its open page with this app.
   unsafe { look_up(page, app) };
   // SAFETY: Discord just asked the same for these two.
   if !unsafe { is_open(page, workspace, app) } {
      // Another window may show another page at the same time.
      if SEEN_IN.load(Ordering::Relaxed) == workspace {
         SEEN_IN.store(0, Ordering::Relaxed);
         VIEW.store(0, Ordering::Relaxed);
         let _ = catch_unwind(|| crate::gpui::history_page_open(false));
      }
      return ret;
   }
   SEEN_IN.store(workspace, Ordering::Relaxed);
   let _ = catch_unwind(|| crate::gpui::history_page_open(true));
   // SAFETY: what Discord wrote: nothing to free if it is `None`. A name with
   // an icon is the tag, the icon, two words without a meaning, and the text.
   unsafe {
      if *out == NONE {
         if let Some(icon) = catch_unwind(|| crate::gpui::icon_id(ICON)).ok().flatten() {
            out.add(1).write(usize::from(icon));
            out.add(2).write(0);
            out.add(3).write(0);
            out.add(4)
               .cast::<SharedString>()
               .write(SharedString::from_static(TITLE));
            out.write(TITLE_WITH_ICON as usize);
         }
      }
   }
   ret
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn only_the_path_of_the_page_is_ours() {
      assert!(is_ours(b"/phencord-history"));
      assert!(is_ours(b"/phencord-history/"));
      for path in [
         "",
         "/",
         "/quest-home",
         "/phencord-history2",
         "phencord-history",
      ] {
         assert!(!is_ours(path.as_bytes()), "{path}");
      }
   }

   #[test]
   fn other_links_are_left_to_discord() {
      let path = b"/quest-home";
      let query = LinkQuery {
         path:     path.as_ptr(),
         path_len: path.len(),
         query:    [1, 0],
         link:     0,
      };
      let mut out = [u64::MAX; 0x110 / 8];
      // SAFETY: a valid query and room for the parameters.
      unsafe { from_link(out.as_mut_ptr().cast(), &raw const query) };
      assert_eq!((out[0], out[1]), (NOT_MINE, u64::MAX));
   }

   #[test]
   fn the_handler_has_a_type_of_its_own() {
      let mut out = [0; 2];
      // SAFETY: room for a `TypeId`.
      unsafe { handler_type(&raw mut out, 1) };
      assert_eq!(out, TYPE_ID);
   }
}
