//! Generated `wit-bindgen` bindings for `phencord:plugin/plugin`.

#![allow(unsafe_code, clippy::too_many_arguments)]

wit_bindgen::generate!({
    path: "../../wit",
    world: "plugin",
    pub_export_macro: true,
    export_macro_name: "__export_phencord_plugin",
    default_bindings_module: "::phencord_sdk::wit_abi::bindings",
    runtime_path: "::phencord_sdk::wit_bindgen::rt",
});
