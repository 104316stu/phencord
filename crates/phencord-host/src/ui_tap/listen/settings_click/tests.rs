//! The kept click against real `Rc` closures of this compiler, whose layout and
//! vtable are the ones Discord uses.

use std::{
   cell::RefCell,
   ptr,
   rc::Rc,
};

use super::*;

type Seen = Rc<RefCell<Vec<[usize; 3]>>>;
type Listener = Rc<dyn Fn(*const c_void, *mut c_void, *mut c_void)>;

/// Where the clicks of the test button lie in its `Interactivity`.
const CLICKS: usize = 0x20;

fn syms() -> TapSyms {
   TapSyms {
      click_vec_off: Some(CLICKS),
      ..super::super::tests::test_syms()
   }
}

fn gear(seen: &Seen) -> Listener {
   let seen = Rc::clone(seen);
   Rc::new(move |event, window, app| {
      seen
         .borrow_mut()
         .push([event as usize, window as usize, app as usize]);
   })
}

/// Lays out a button whose clicks are `listeners`.
fn lay_out(listeners: &[Listener]) {
   let mut inter = [0usize; 8];
   // SAFETY: an `Rc<dyn Fn>` is the address of its box and its vtable.
   let entries: Vec<[usize; 2]> = listeners
      .iter()
      .map(|l| unsafe { ptr::from_ref(l).cast::<[usize; 2]>().read() })
      .collect();
   let at = CLICKS / size_of::<usize>();
   inter[at] = entries.len();
   inter[at + 1] = entries.as_ptr() as usize;
   inter[at + 2] = entries.len();
   // SAFETY: `inter` has a listener vector at the offset of `syms`.
   unsafe { keep(inter.as_ptr().cast(), &syms()) };
}

fn click(plugin_click: impl FnOnce()) {
   // SAFETY: the test listeners only write the three addresses down.
   unsafe {
      after(
         plugin_click,
         ptr::without_provenance(1),
         ptr::without_provenance_mut(2),
         ptr::without_provenance_mut(3),
      );
   }
}

/// How often a button of a plugin that does `plugin_click` presses the gear,
/// which is on the screen.
pub(crate) fn presses_of_the_gear(plugin_click: impl FnOnce()) -> usize {
   let seen = Seen::default();
   let button = gear(&seen);
   lay_out(&[Rc::clone(&button)]);
   click(plugin_click);
   forget();
   let presses = seen.borrow().len();
   presses
}

#[test]
fn a_click_goes_on_to_the_settings_button_only_when_asked() {
   let seen = Seen::default();
   let button = gear(&seen);
   lay_out(&[Rc::clone(&button)]);

   click(|| {});
   assert!(seen.borrow().is_empty());

   click(|| assert!(ask()));
   assert_eq!(*seen.borrow(), vec![[1, 2, 3]]);

   // The wish is used up.
   click(|| {});
   assert_eq!(seen.borrow().len(), 1);
   assert_eq!(Rc::strong_count(&button), 1);
   forget();
}

#[test]
fn a_new_frame_replaces_the_button_and_a_gone_one_is_never_called() {
   let seen = Seen::default();
   let old = gear(&seen);
   lay_out(&[Rc::clone(&old)]);
   lay_out(&[Rc::clone(&old)]);
   assert_eq!(Rc::weak_count(&old), 1);

   let new = gear(&seen);
   lay_out(&[Rc::clone(&new)]);
   assert_eq!((Rc::weak_count(&old), Rc::weak_count(&new)), (0, 1));
   // A frame in which the button has no click changes nothing.
   lay_out(&[]);
   assert_eq!(Rc::weak_count(&new), 1);

   drop(new);
   assert!(!ask());
   click(|| assert!(!ask()));
   assert!(seen.borrow().is_empty());
   forget();
}
