//! Runs a function on Discord's `Workspace` the way Discord does itself: the
//! entity is taken out of the map for the call, and put back.

use super::{
   abi::{
      self,
      OutBuf,
   },
   app::{
      self,
      ResolvedActions,
   },
   jobs,
   profile::{
      RawWeakEntity,
      weak_workspace,
   },
   workspace::release_weak_entity_ref,
};

/// `(workspace, cx, app)`.
pub(crate) type OnWorkspace = unsafe fn(usize, usize, usize);

const TYPE_NAME: &str = "discord_desktop_app_api::workspace::Workspace";

/// A `Workspace` that may be gone by the time it is used.
pub(crate) struct WorkspaceRef(RawWeakEntity);

impl WorkspaceRef {
   /// The one behind the `&WeakEntity<Workspace>` at `at`. It is not counted:
   /// what it points at lives as long as Discord's app.
   ///
   /// # Safety
   /// `at` must be what Discord gives as such.
   pub(crate) unsafe fn lent(at: usize) -> Option<Self> {
      // SAFETY: per the contract.
      unsafe { RawWeakEntity::read(at) }.map(Self)
   }
}

/// `Context<Workspace>`.
#[repr(C)]
struct RawContext {
   app:  usize,
   weak: RawWeakEntity,
}

const _: () = assert!(size_of::<RawContext>() == 0x28);

/// What the closure handed to `update_entity` borrows.
struct Borrowed<'a> {
   f:      OnWorkspace,
   weak:   &'a RawWeakEntity,
   notify: Option<usize>,
   ran:    bool,
}

/// `dyn FnMut(&mut dyn Any, &mut App)`.
#[repr(C)]
struct ClosureVtable {
   drop:      usize,
   size:      usize,
   align:     usize,
   call_once: unsafe extern "C" fn(*mut Borrowed<'_>, usize, usize, usize),
   call_mut:  unsafe extern "C" fn(*mut Borrowed<'_>, usize, usize, usize),
}

static CLOSURE: ClosureVtable = ClosureVtable {
   drop:      0,
   size:      size_of::<Borrowed<'_>>(),
   align:     align_of::<Borrowed<'_>>(),
   call_once: call,
   call_mut:  call,
};

unsafe extern "C" fn call(closure: *mut Borrowed<'_>, state: usize, vtable: usize, app: usize) {
   // SAFETY: Discord calls this during `update_entity`, with the closure it was
   // given, the entity as `&mut dyn Any`, and the app.
   unsafe {
      let borrowed = &mut *closure;
      let mut type_id = OutBuf::<0x20>::new();
      let read_type = *((vtable + 0x18) as *const usize);
      abi::call_sret_1(read_type, type_id.as_mut_ptr(), state);
      if !borrowed.weak.is_of_type(&type_id.data[..16]) {
         return;
      }
      borrowed.ran = true;
      let mut cx = RawContext {
         app,
         weak: borrowed.weak.duplicate(),
      };
      let f = borrowed.f;
      // Whatever it is, it may not reach Discord.
      let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
         f(state, &raw mut cx as usize, app);
      }));
      if let Some(notify) = borrowed.notify {
         let notify: unsafe extern "C" fn(usize, u32, u32) = std::mem::transmute(notify);
         let [low, high] = borrowed.weak.id();
         notify(app, low, high);
      }
   }
}

fn is_ready(a: &ResolvedActions) -> bool {
   a.has_update_wrapper()
      && a.platform_state.is_some()
      && a.window_workspace.is_some()
      && a.entity_map_read.is_some()
      && a.entity_map_off.is_some()
      && a.windows_slot_layout().is_some()
      && a.platform_state_layout().is_some()
}

/// Runs `f` on `workspace`, or on that of the main window, at Discord's next
/// moment, and has it drawn again. Returns whether that is going to happen.
///
/// # Safety
/// `update_entity` must be `App::update_entity` of the running Discord, and `f`
/// fit for its `Workspace`.
pub(crate) unsafe fn with_workspace(
   update_entity: usize,
   workspace: Option<WorkspaceRef>,
   f: OnWorkspace,
) -> bool {
   type UpdateEntity = unsafe extern "C" fn(
      usize,
      *const RawWeakEntity,
      *const u8,
      usize,
      *mut Borrowed<'_>,
      *const ClosureVtable,
   );
   if !app::addrs_if_ready().is_some_and(|a| is_ready(&a)) {
      return false;
   }
   jobs::enqueue(Box::new(move || {
      let ran = app::with_app_update(|app, a| {
         // SAFETY: on Discord's UI thread, in an update of its app, so nobody
         // has the workspace. `update_entity` reads the id the weak reference
         // starts with.
         unsafe {
            let (weak, counted) = match &workspace {
               Some(WorkspaceRef(weak)) => (weak.duplicate(), false),
               None => {
                  match weak_workspace(app, a) {
                     Some((weak, _)) => (weak, true),
                     None => return false,
                  }
               },
            };
            // Discord does not survive an update of what is gone.
            if !is_there(app, a, weak.id()) {
               if counted {
                  release_weak_entity_ref(weak.map());
               }
               return false;
            }
            let mut closure = Borrowed {
               f,
               weak: &weak,
               notify: a.app_notify,
               ran: false,
            };
            let update: UpdateEntity = std::mem::transmute(update_entity);
            update(
               app,
               &raw const weak,
               TYPE_NAME.as_ptr(),
               TYPE_NAME.len(),
               &raw mut closure,
               &raw const CLOSURE,
            );
            let ran = closure.ran;
            if counted {
               release_weak_entity_ref(weak.map());
            }
            ran
         }
      });
      if ran != Some(true) {
         log::warn!("actions: no workspace to work on");
      }
   }))
}

/// Whether the entity `id` is alive and not in use. While something is drawn,
/// Discord then draws it again after a change of the entity.
///
/// # Safety
/// `app` must be Discord's live `App`, on its UI thread.
unsafe fn is_there(app: usize, a: &ResolvedActions, [low, high]: [u32; 2]) -> bool {
   let (Some(read), Some(map)) = (a.entity_map_read, a.entity_map_off) else {
      return false;
   };
   // SAFETY: per the contract; `EntityMap::read(&map, id)` gives nothing for an
   // entity that is gone.
   unsafe { abi::call_ret2_3(read, app + map, low as usize, high as usize).0 != 0 }
}

/// Tells Discord that what is being drawn depends on the entity `id`.
///
/// # Safety
/// `app` must be the one Discord is drawing with.
pub(crate) unsafe fn note_entity_used(app: usize, id: [u32; 2]) {
   if let Some(addrs) = app::addrs_if_ready() {
      // SAFETY: per the contract.
      let _ = unsafe { is_there(app, &addrs, id) };
   }
}

#[cfg(test)]
mod tests {
   use std::cell::Cell;

   use super::*;

   thread_local! {
      static SEEN: Cell<[usize; 3]> = const { Cell::new([0; 3]) };
   }

   unsafe fn note(workspace: usize, cx: usize, app: usize) {
      // SAFETY: `cx` is a live context.
      SEEN.set([workspace, unsafe { *(cx as *const usize) }, app]);
   }

   unsafe extern "C" fn type_id(out: *mut [u64; 2], _: usize) {
      // SAFETY: room for a `TypeId`.
      unsafe { out.write([3, 4]) };
   }

   #[test]
   fn runs_only_on_an_entity_of_the_right_type() {
      let vtable = [0usize, 0, 0, type_id as *const () as usize];
      for (expected, ran) in [([3, 4], true), ([3, 5], false)] {
         let weak = RawWeakEntity::for_tests([1, 2], expected);
         let mut closure = Borrowed {
            f:      note,
            weak:   &weak,
            notify: None,
            ran:    false,
         };
         // SAFETY: a closure and a vtable like Discord's; the state is only
         // passed on.
         unsafe { call(&raw mut closure, 0x7000, vtable.as_ptr() as usize, 0x9000) };
         let seen = if ran {
            [0x7000, 0x9000, 0x9000]
         } else {
            [0; 3]
         };
         assert_eq!((SEEN.take(), closure.ran), (seen, ran));
      }
   }
}
