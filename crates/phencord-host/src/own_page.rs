//! A page of Phencord's own in Discord's main window: the history.
//!
//! Every page of Discord is a `&'static PageKind` in one registry, which links,
//! back and forward and the route kept for a restart all go through. Ours is
//! added after Discord's first one, so before Discord looks for the page it was
//! on. It has its own route and view; nothing of Discord's pages runs for it.
//!
//! Without everything [`PageSigs`] lists there is no page, and nothing that
//! leads to it either.

mod callbacks;
mod layout;

use std::sync::{
   OnceLock,
   atomic::{
      AtomicBool,
      AtomicUsize,
      Ordering,
   },
};

use layout::{
   AnyView,
   Handler,
   Memory,
   NO_MAP,
   PageEntry,
   PageKind,
};
use phencord_hook::InlineHook;
use phencord_sigscan::{
   BinaryImage,
   PageSigs,
};

use crate::actions::WorkspaceRef;

const NAME: &str = "phencord_history";
/// Where Discord keeps the page over a restart of its own.
const PATH: &str = "/phencord-history";
const TITLE: &str = "History";
const ICON: &str = "Clock";
/// No type of Discord's.
const TYPE_ID: [u64; 2] = [0x5068_656E_636F_7264, 0x4869_7374_6F72_7921];
const TYPE_NAME: &str = "phencord::History";
/// Neither a number nor a switch, as Message Requests has it.
const FLAGS: u64 = 0xFF;
/// More than Discord can ever give up of the handler, which lives for ever.
const MANY: usize = 1 << 40;

/// How much of the page is used, to test it step by step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
   /// Only registered.
   Log,
   /// Opens, with nothing on it.
   Empty,
   /// `framed`: drawn into the frame Discord gives most of its pages.
   Full { framed: bool },
}

impl Mode {
   fn parse(value: Option<&str>) -> Self {
      match value.map(str::trim) {
         Some("log") => Self::Log,
         Some("empty") => Self::Empty,
         Some("framed") => Self::Full { framed: true },
         _ => Self::Full { framed: false },
      }
   }
}

/// Addresses in the running Discord, all checked.
#[derive(Debug)]
struct Page {
   mode:          Mode,
   kind:          &'static PageKind,
   handler:       &'static Handler,
   /// `RcBox` of the handler.
   counts:        usize,
   /// Tells the route of the Nitro page, whose parameters are as empty as ours.
   nitro_route:   usize,
   by_name:       Option<usize>,
   show:          usize,
   deselect:      usize,
   already_open:  usize,
   current:       usize,
   update_entity: usize,
   visited_off:   usize,
}

// SAFETY: the pointers in `kind` are to constants that live for ever.
unsafe impl Send for Page {}
// SAFETY: as above, and nothing is written.
unsafe impl Sync for Page {}

static PAGE: OnceLock<Page> = OnceLock::new();
static REGISTERED: AtomicBool = AtomicBool::new(false);
static ORIG_REGISTER: AtomicUsize = AtomicUsize::new(0);
static ORIG_TITLE: AtomicUsize = AtomicUsize::new(0);

struct Live<'a>(&'a BinaryImage<'static>);

impl Memory for Live<'_> {
   fn read<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
      self.0.read_va(at as u64, N)?.try_into().ok()
   }
}

/// Prepares the page and waits for Discord to register its own.
///
/// # Safety
/// `sigs` must be the scan of `image`, the running Discord, before its `main`.
pub(crate) unsafe fn install(image: &BinaryImage<'static>, sigs: &PageSigs) {
   // Off until it is known to work.
   let Ok(mode) = std::env::var("PHENCORD_HISTORY_PAGE") else {
      log::info!("history page: absent, not switched on");
      return;
   };
   let mode = Mode::parse(Some(&mode));
   let missing = sigs.missing();
   if !missing.is_empty() {
      log::warn!(
         "history page: absent, not found in this Discord: {}",
         missing.join(", ")
      );
      return;
   }
   let Some(page) = prepare(&Live(image), image.base_va as usize, sigs, mode) else {
      log::warn!("history page: absent, Discord's own page looks different in memory");
      return;
   };
   let at = |rva: Option<u64>| image.base_va as usize + rva.unwrap_or_default() as usize;
   let _ = PAGE.set(page);
   // SAFETY: the scan checked both functions; the detours pass everything on.
   let hooked = unsafe {
      hook(
         at(sigs.title_info_rva),
         callbacks::title_info as *const () as usize,
         &ORIG_TITLE,
      ) && hook(
         at(sigs.register_rva),
         callbacks::register as *const () as usize,
         &ORIG_REGISTER,
      )
   };
   if hooked {
      log::info!("history page: ready ({mode:?}), waits for Discord to register its pages");
   }
}

/// # Safety
/// `detour` must take what the function at `target` does.
unsafe fn hook(target: usize, detour: usize, orig: &AtomicUsize) -> bool {
   // SAFETY: per the contract.
   match unsafe { InlineHook::attach_into(target, detour, orig) } {
      Ok(hook) => {
         let _ = hook.leak();
         true
      },
      Err(error) => {
         log::warn!("history page: absent, a hook failed: {error}");
         false
      },
   }
}

/// The page, if Discord's Nitro page is in memory as the scan expects it.
fn prepare(memory: &impl Memory, base: usize, sigs: &PageSigs, mode: Mode) -> Option<Page> {
   let at = |rva: Option<u64>| base.checked_add(usize::try_from(rva?).ok()?);
   let nitro = layout::read_kind(memory, at(sigs.kind_rva)?, at(sigs.feature_rva)?)?;
   let handler = layout::read_handler(memory, at(sigs.handler_rva)?)?;
   let bare = mode != Mode::Full { framed: true };
   Some(Page {
      mode,
      kind: Box::leak(Box::new(PageKind {
         name: NAME.as_ptr(),
         name_len: NAME.len(),
         from_link: callbacks::from_link as *const () as usize,
         to_path: callbacks::to_path as *const () as usize,
         open: callbacks::open as *const () as usize,
         is_enabled: callbacks::is_enabled as *const () as usize,
         title: callbacks::tab_title as *const () as usize,
         flags: FLAGS,
         ..nitro
      })),
      handler: Box::leak(Box::new(layout::own_handler(
         &handler,
         callbacks::handler_type as *const () as usize,
         callbacks::handler_route as *const () as usize,
         bare,
      ))),
      counts: Box::into_raw(Box::new([MANY; 2])) as usize,
      nitro_route: handler[layout::HANDLER_ROUTE],
      by_name: at(sigs.by_name_rva),
      show: at(sigs.show_rva)?,
      deselect: at(sigs.deselect_rva)?,
      already_open: at(sigs.already_open_rva)?,
      current: at(sigs.current_rva)?,
      update_entity: at(sigs.update_entity_rva)?,
      visited_off: usize::try_from(sigs.visited_off?).ok()?,
   })
}

/// The page, once Discord knows it.
fn registered() -> Option<&'static Page> {
   PAGE
      .get()
      .filter(|_| REGISTERED.load(Ordering::Acquire) && crate::gpui::can_draw())
}

/// Whether there is a page to open.
pub(crate) fn is_available() -> bool {
   registered().is_some_and(|page| page.mode != Mode::Log)
}

/// Opens the page in Discord's main window, as soon as Discord has a moment.
pub(crate) fn open() -> bool {
   open_in(None)
}

fn open_in(workspace: Option<WorkspaceRef>) -> bool {
   let Some(page) = registered().filter(|_| is_available()) else {
      log::warn!("history page: not available, stays closed");
      return false;
   };
   log::info!("history page: wants to open");
   // SAFETY: `update_entity` was found by the scan and checked.
   unsafe { crate::actions::with_workspace(page.update_entity, workspace, show) }
}

/// Shows the page the way Discord opens its Nitro page.
///
/// # Safety
/// Only for [`crate::actions::with_workspace`]: `workspace` is borrowed for
/// this call, and `cx` its `Context`, which starts with `app`.
unsafe fn show(workspace: usize, cx: usize, app: usize) {
   type OnWorkspace = unsafe extern "C" fn(usize, usize);
   type Deselect = unsafe extern "C" fn(usize, usize, usize, usize);
   type Show = unsafe extern "C" fn(usize, *mut PageEntry, usize);

   let Some(page) = registered() else {
      return;
   };
   // SAFETY: all of these are Discord's functions with these arguments, found
   // in the one that opens the Nitro page; `entry` is moved into `Show`.
   unsafe {
      if is_open(page, workspace, app) {
         log::info!("history page: is open already");
         std::mem::transmute::<usize, OnWorkspace>(page.already_open)(workspace, cx);
         return;
      }
      // An entity that lives as long as the workspace, so that whatever is
      // under the mouse on the page can ask to be drawn again. It is neither
      // counted nor used.
      let entity = std::ptr::read((workspace + page.visited_off) as *const [u32; 2]);
      if entity[0] == 0 {
         log::warn!("history page: Discord has no list of visited pages, stays closed");
         return;
      }
      let mut entry = std::mem::ManuallyDrop::new(PageEntry {
         name:     page.kind.name,
         name_len: page.kind.name_len,
         view:     AnyView {
            entity,
            map: NO_MAP,
            type_id: TYPE_ID,
            render: callbacks::render as *const () as usize,
            type_name: TYPE_NAME.as_ptr(),
            type_name_len: TYPE_NAME.len(),
         },
         handler:  page.counts as *const [usize; 2],
         vtable:   page.handler,
      });
      std::mem::transmute::<usize, Deselect>(page.deselect)(workspace, 0, 0, cx);
      std::mem::transmute::<usize, Show>(page.show)(workspace, &raw mut *entry, cx);
      log::info!(
         "history page: shown, Discord {} it as the open page",
         if is_open(page, workspace, app) {
            "knows"
         } else {
            "does NOT know"
         }
      );
   }
}

/// Whether ours is the page `workspace` shows.
///
/// # Safety
/// `workspace` and `app` must be live, on Discord's UI thread.
unsafe fn is_open(page: &Page, workspace: usize, app: usize) -> bool {
   type Current = unsafe extern "C-unwind" fn(usize, usize) -> *const PageEntry;
   // SAFETY: per the contract; the scan found this function by what it reads.
   unsafe {
      let entry = std::mem::transmute::<usize, Current>(page.current)(workspace, app);
      !entry.is_null() && (*entry).name == page.kind.name
   }
}

#[cfg(test)] mod tests;
