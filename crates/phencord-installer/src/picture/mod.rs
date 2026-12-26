//! The board with the bird: a picture that is painted by the processor, so it
//! looks the same on every computer.

#[allow(dead_code)] mod apart;
pub mod bird;
pub(crate) mod board;
pub mod buttons;
mod canvas;
mod cord;
mod flight;
#[cfg(phencord_festive)] pub mod garland;
pub mod layers;
mod lines;
pub(crate) mod logo;
pub mod motion;
#[cfg(phencord_festive)] pub mod outfit;
pub mod paint;
pub mod paper;
pub mod scene;
