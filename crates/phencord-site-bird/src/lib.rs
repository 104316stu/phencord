//! The Phencord installer's string-art phoenix compiled for the web.
//!
//! Includes `crates/phencord-installer/src/picture` directly without modifying
//! the installer crate, and exposes a small C ABI for `docs/site/bird.js` when
//! targeting `wasm32-unknown-unknown`.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

#[allow(dead_code)]
#[path = "../../phencord-installer/src/picture/mod.rs"]
mod picture;

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod api;
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod controller;
#[cfg(target_arch = "wasm32")] mod wasm;

#[cfg(test)] mod tests;
