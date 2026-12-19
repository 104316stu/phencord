//! Procedural macros for declaring Phencord WASM Component plugins and typed settings.

#![forbid(unsafe_code)]

use proc_macro::TokenStream;

mod plugin_attr;
mod plugin_v2_attr;
mod settings_derive;
mod settings_validate;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_v2;

/// Declares plugin manifest metadata, validates ID/tags/grants at compile time, generates
/// inherent `StructName::manifest()` (and `manifest_v2()` when ABI v2 is selected), and emits
/// the `wasm32` Component Model export module.
#[proc_macro_attribute]
pub fn plugin(attr: TokenStream, item: TokenStream) -> TokenStream {
    match plugin_attr::expand_plugin(attr.into(), item.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Declares an ABI v2 (`phencord:plugin@0.2.0`) plugin manifest and `wasm32` export module.
#[proc_macro_attribute]
pub fn plugin_v2(attr: TokenStream, item: TokenStream) -> TokenStream {
    match plugin_attr::expand_plugin_v2(attr.into(), item.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Derives `phencord_sdk::Settings` with schema generation, numeric clamping, and select fallback.
#[proc_macro_derive(Settings, attributes(setting))]
pub fn derive_settings(input: TokenStream) -> TokenStream {
    match settings_derive::expand_settings(input.into()) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}
