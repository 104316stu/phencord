//! Forgets where a container was once it has moved.
//!
//! A container without an id is known by its place among its siblings (see
//! `element_key`). When Discord draws something before it, it is learned at its
//! new place, and what stands at the old one would get the same additions.

use std::{
   sync::Once,
   time::Instant,
};

use super::{
   super::{
      refresh,
      table::{
         Hit,
         Learned,
      },
   },
   Frame,
   LOCAL,
   STACK,
};

/// Pops the frame pushed for a `Div` once its layout returned (or unwound).
pub(super) struct PopGuard;

impl Drop for PopGuard {
   fn drop(&mut self) {
      let left = STACK.with_borrow_mut(leave);
      if left.is_empty() || std::thread::panicking() {
         return;
      }
      LOCAL.with_borrow_mut(|l| {
         for place in &left {
            let learned = if place.is_wasm {
               &mut l.wasm_learned
            } else {
               &mut l.learned
            };
            learned.forget(place.key, place.hit);
         }
      });
      static FIRST: Once = Once::new();
      FIRST.call_once(|| log::info!("ui_tap: a container has moved, its old place is forgotten"));
      refresh::learned(Instant::now());
   }
}

/// What is known of the `Div` with `key`, whose names were just looked at.
/// Notes for the `Div`s around it what those names say of them.
pub(super) fn enter(key: u64, is_named: bool) -> Containers {
   let (containers, seen) = LOCAL.with_borrow_mut(|l| {
      (
         Containers::of(key, is_named, &l.learned, &l.wasm_learned),
         [
            (l.learned.take_seen(), false),
            (l.wasm_learned.take_seen(), true),
         ],
      )
   });
   STACK.with_borrow_mut(|s| {
      for (seen, is_wasm) in seen {
         see(s, seen, is_wasm);
      }
   });
   containers
}

/// A learned container that is laid out now.
struct Container {
   key:      u64,
   hit:      Hit,
   is_wasm:  bool,
   /// It has an id, which is right wherever it stands.
   is_named: bool,
   /// What it is known for was laid out inside of it this time.
   is_true:  bool,
}

/// The learned containers in a `Div`, and itself when it is one. They are
/// compared within the nearest `Div` with an id, which their keys begin at.
#[derive(Default)]
pub(super) struct Containers(Vec<Container>);

/// A place that a container has left.
struct Left {
   key:     u64,
   hit:     Hit,
   is_wasm: bool,
}

impl Containers {
   /// What is known of the `Div` with `key`, before its children are laid out.
   fn of(key: u64, is_named: bool, native: &Learned, wasm: &Learned) -> Self {
      let known = [(false, native), (true, wasm)];
      let all = known.into_iter().flat_map(|(is_wasm, learned)| {
         let hits = learned.get(key).unwrap_or_default().iter();
         hits.map(move |&hit| {
            Container {
               key,
               hit,
               is_wasm,
               is_named,
               is_true: false,
            }
         })
      });
      Self(all.collect())
   }

   fn see(&mut self, key: u64, is_named: bool, hit: Hit, is_wasm: bool) {
      let known = self
         .0
         .iter_mut()
         .find(|c| c.key == key && c.hit == hit && c.is_wasm == is_wasm);
      match known {
         Some(container) => container.is_true = true,
         None => {
            self.0.push(Container {
               key,
               hit,
               is_wasm,
               is_named,
               is_true: true,
            });
         },
      }
   }

   fn left(&self) -> Vec<Left> {
      let is_elsewhere = |old: &Container| {
         self
            .0
            .iter()
            .any(|c| c.is_true && c.hit == old.hit && c.is_wasm == old.is_wasm)
      };
      self
         .0
         .iter()
         .filter(|c| !c.is_true && !c.is_named && is_elsewhere(c))
         .map(|c| {
            Left {
               key:     c.key,
               hit:     c.hit,
               is_wasm: c.is_wasm,
            }
         })
         .collect()
   }
}

/// Notes that the `Div`s around are what `seen` says of their keys.
fn see(stack: &mut [Frame], seen: Vec<(u64, Hit)>, is_wasm: bool) {
   for (key, hit) in seen {
      if let Some(frame) = stack.iter_mut().rev().find(|f| f.key == key) {
         frame.containers.see(key, frame.is_named, hit, is_wasm);
      }
   }
}

/// Takes the innermost `Div` from the stack, whose layout is done, and tells
/// which places in it have been left.
fn leave(stack: &mut Vec<Frame>) -> Vec<Left> {
   let Some(Frame {
      key,
      is_named,
      mut containers,
      ..
   }) = stack.pop()
   else {
      return Vec::new();
   };
   if containers.0.is_empty() {
      return Vec::new();
   }
   let around = stack.last_mut();
   let mut left = Vec::new();
   if is_named || around.is_none() {
      left = containers.left();
      containers.0.retain(|c| c.key == key);
   }
   if let Some(around) = around {
      around.containers.0.append(&mut containers.0);
   }
   left
}
