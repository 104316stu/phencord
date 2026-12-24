//! What Discord's page registry works with, byte for byte, and the checks made
//! on the running Discord before any of it is used.

use phencord_sigscan::locate_pages::{
   PAGE_ENTRY_SIZE,
   PAGE_HANDLER_ROUTE,
   PAGE_HANDLER_SLOTS,
   PAGE_KIND_SIZE,
   PAGE_PARAMS_SIZE,
};

/// `xor eax, eax; ret`
const RETURNS_FALSE: [u8; 3] = [0x31, 0xC0, 0xC3];
/// `mov al, 1; ret`
const RETURNS_TRUE: [u8; 3] = [0xB0, 0x01, 0xC3];

/// `HANDLER_TYPE`, `HANDLER_GUILD`, ..: entries of the vtable of a handler.
pub(super) const HANDLER_TYPE: usize = 3;
const HANDLER_GUILD: usize = 4;
pub(super) const HANDLER_ROUTE: usize = PAGE_HANDLER_ROUTE;
const HANDLER_ALWAYS: usize = 13;
/// Whether the page draws up to the edges of the content by itself.
pub(super) const HANDLER_BARE: usize = 15;

/// Tag `from_link` gives for a link to some other page.
pub(super) const NOT_MINE: u64 = 2;

/// `&'static PageKind`. Lives for ever, as Discord keeps the address.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub(super) struct PageKind {
   pub name:       *const u8,
   pub name_len:   usize,
   pub feature:    usize,
   pub from_link:  usize,
   pub to_path:    usize,
   pub open:       usize,
   pub is_enabled: usize,
   pub kept:       usize,
   pub title:      usize,
   /// A number for some pages (`0xff`: none), then two switches.
   pub flags:      u64,
}

/// The view of a page: any entity, and the function that draws it.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub(super) struct AnyView {
   pub entity:        [u32; 2],
   /// `Weak` of the entity map; [`NO_MAP`] counts no references.
   pub map:           usize,
   pub type_id:       [u64; 2],
   pub render:        usize,
   pub type_name:     *const u8,
   pub type_name_len: usize,
}

/// `Weak::new()`.
pub(super) const NO_MAP: usize = usize::MAX;

#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub(super) struct PageEntry {
   pub name:     *const u8,
   pub name_len: usize,
   pub view:     AnyView,
   /// `Rc<dyn PageHandler>`: the counts, then the vtable.
   pub handler:  *const [usize; 2],
   pub vtable:   *const Handler,
}

pub(super) type Handler = [usize; PAGE_HANDLER_SLOTS];

/// The parameters of a page and its `PageKind`.
#[derive(Clone, Copy)]
#[repr(C, align(16))]
pub(super) struct Route {
   pub params: [u8; PAGE_PARAMS_SIZE],
   pub kind:   usize,
   /// Fills up the alignment; Discord does not write here.
   _rest:      usize,
}

impl Route {
   pub(super) const fn zeroed() -> Self {
      Self {
         params: [0; PAGE_PARAMS_SIZE],
         kind:   0,
         _rest:  0,
      }
   }
}

/// What `from_link` gets: the path without scheme and server, what is after
/// the `?`, and the link if Discord knows it.
#[repr(C)]
pub(super) struct LinkQuery {
   pub path:     *const u8,
   pub path_len: usize,
   pub query:    [usize; 2],
   pub link:     usize,
}

const _: () = {
   assert!(size_of::<PageKind>() == PAGE_KIND_SIZE);
   assert!(size_of::<PageEntry>() == PAGE_ENTRY_SIZE);
   assert!(std::mem::offset_of!(PageEntry, view) == 0x10);
   assert!(std::mem::offset_of!(AnyView, render) == 0x20);
   assert!(std::mem::offset_of!(PageEntry, handler) == 0x48);
   assert!(std::mem::offset_of!(Route, kind) == PAGE_PARAMS_SIZE);
   assert!(std::mem::offset_of!(LinkQuery, link) == 0x20);
};

/// Reads the running Discord. Only for addresses inside its image.
pub(super) trait Memory {
   fn read<const N: usize>(&self, at: usize) -> Option<[u8; N]>;

   fn word(&self, at: usize) -> Option<usize> {
      self.read(at).map(usize::from_le_bytes)
   }

   fn starts(&self, at: usize, code: [u8; 3]) -> bool {
      self.read(at) == Some(code)
   }

   fn text(&self, at: usize, len: usize, wanted: &str) -> bool {
      len == wanted.len()
         && wanted
            .bytes()
            .enumerate()
            .all(|(i, b)| self.read(at + i) == Some([b]))
   }
}

/// What the scan found is what is in memory: Discord's Nitro page, whose
/// functions ours borrows.
pub(super) fn read_kind(memory: &impl Memory, at: usize, feature: usize) -> Option<PageKind> {
   let mut words = [0; PAGE_KIND_SIZE / 8];
   for (i, word) in words.iter_mut().enumerate() {
      *word = memory.word(at + 8 * i)?;
   }
   let [
      name,
      name_len,
      _,
      from_link,
      to_path,
      open,
      is_enabled,
      kept,
      title,
      flags,
   ] = words;
   let feature_name = (memory.word(feature)?, memory.word(feature + 8)?);
   (memory.text(name, name_len, "nitro_home")
      && memory.text(feature_name.0, feature_name.1, "chat_feature_hooks")
      && [from_link, to_path, open, kept, title]
         .into_iter()
         .all(|f| memory.read::<16>(f).is_some())
      && memory.starts(is_enabled, RETURNS_TRUE)
      && flags < 1 << 24)
      .then_some(PageKind {
         name: name as *const u8,
         name_len,
         feature,
         from_link,
         to_path,
         open,
         is_enabled,
         kept,
         title,
         flags: flags as u64,
      })
}

/// The vtable of the Nitro page's handler, which has no data and says no to
/// most questions.
pub(super) fn read_handler(memory: &impl Memory, at: usize) -> Option<Handler> {
   let mut slots = [0; PAGE_HANDLER_SLOTS];
   for (i, slot) in slots.iter_mut().enumerate() {
      *slot = memory.word(at + 8 * i)?;
   }
   (slots[..HANDLER_TYPE] == [0, 0, 1]
      && slots[HANDLER_TYPE..]
         .iter()
         .all(|&f| memory.read::<16>(f).is_some())
      && memory.starts(slots[HANDLER_GUILD], RETURNS_FALSE)
      && memory.starts(slots[HANDLER_ALWAYS], RETURNS_TRUE)
      && memory.starts(slots[HANDLER_BARE], RETURNS_FALSE))
   .then_some(slots)
}

/// The handler of our page: that of the Nitro page but for its type, which must
/// not be taken for it, and its route. `bare` as Quests and the shop have it.
pub(super) fn own_handler(nitro: &Handler, type_id: usize, route: usize, bare: bool) -> Handler {
   let mut own = *nitro;
   own[HANDLER_TYPE] = type_id;
   own[HANDLER_ROUTE] = route;
   if bare {
      own[HANDLER_BARE] = nitro[HANDLER_ALWAYS];
   }
   own
}

#[cfg(test)] mod tests;
