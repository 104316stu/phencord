//! Quarantined Wasmtime bindings generated from `wit/phencord-plugin.wit`.

wasmtime::component::bindgen!({
    path: "../../wit",
    world: "plugin",
});
