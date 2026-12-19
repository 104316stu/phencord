//! Declarative catalog integration for the 88 non-Native plugin stubs and the
//! hidden `noMiddleClickPaste` platform-unavailable marker.

#[forbid(unsafe_code)]
#[path = "../../../../plugins/catalog/mod.rs"]
mod data;

#[cfg(test)] pub use data::non_native_specs;
pub use data::plugins;
