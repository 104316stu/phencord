//! Isolated `wasm32` `wit-bindgen` bindings crate for
//! `phencord:plugin/plugin-v2@0.2.0`.
//!
//! Kept in a dedicated crate so `@0.1.0` plugins never inherit `plugin-v2`
//! component-type custom sections under Cargo feature unification.

#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
#![deny(unsafe_code)]

extern crate self as phencord_sdk_abi_v2;

#[cfg(target_arch = "wasm32")] pub mod bindings_v2;

#[cfg(target_arch = "wasm32")] pub use wit_bindgen;
