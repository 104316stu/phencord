//! Generated `wit-bindgen` bindings for `phencord:plugin/plugin-v2@0.2.0`.

#![allow(unsafe_code, clippy::too_many_arguments)]

wit_bindgen::generate!({
    path: "../../wit/v2",
    world: "plugin-v2",
    generate_all,
    pub_export_macro: true,
    export_macro_name: "__export_phencord_plugin_v2",
    default_bindings_module: "::phencord_sdk_abi_v2::bindings_v2",
    runtime_path: "::phencord_sdk_abi_v2::wit_bindgen::rt",
});
