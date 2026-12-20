//! Quarantined Wasmtime bindings generated from `wit/v3` (`plugin-v2` at
//! `@0.3.0`).

wasmtime::component::bindgen!({
    path: "../../wit/v3",
    world: "plugin-v2",
    with: {
        "phencord:plugin/types@0.1.0": crate::bindings::phencord::plugin::types,
        "phencord:plugin/host-log@0.1.0": crate::bindings::phencord::plugin::host_log,
        "phencord:plugin/host-time@0.1.0": crate::bindings::phencord::plugin::host_time,
        "phencord:plugin/host-settings@0.1.0": crate::bindings::phencord::plugin::host_settings,
        "phencord:plugin/host-store@0.1.0": crate::bindings::phencord::plugin::host_store,
        "phencord:plugin/host-gateway@0.1.0": crate::bindings::phencord::plugin::host_gateway,
        "phencord:plugin/host-messages@0.1.0": crate::bindings::phencord::plugin::host_messages,
        "phencord:plugin/host-voice@0.1.0": crate::bindings::phencord::plugin::host_voice,
        "phencord:plugin/host-ui@0.1.0": crate::bindings::phencord::plugin::host_ui,
    },
});

/// Slim base world bindings so third-party components omitting optional
/// `guest-*@0.3.0` exports package cleanly.
pub(crate) mod base {
   wasmtime::component::bindgen!({
       path: "../../wit/v3",
       world: "plugin-v2-base",
       with: {
           "phencord:plugin/types@0.1.0": crate::bindings::phencord::plugin::types,
           "phencord:plugin/host-log@0.1.0": crate::bindings::phencord::plugin::host_log,
           "phencord:plugin/host-time@0.1.0": crate::bindings::phencord::plugin::host_time,
           "phencord:plugin/host-settings@0.1.0": crate::bindings::phencord::plugin::host_settings,
           "phencord:plugin/host-store@0.1.0": crate::bindings::phencord::plugin::host_store,
           "phencord:plugin/host-gateway@0.1.0": crate::bindings::phencord::plugin::host_gateway,
           "phencord:plugin/host-messages@0.1.0": crate::bindings::phencord::plugin::host_messages,
           "phencord:plugin/host-voice@0.1.0": crate::bindings::phencord::plugin::host_voice,
           "phencord:plugin/host-ui@0.1.0": crate::bindings::phencord::plugin::host_ui,
           "phencord:plugin/types-v2@0.3.0": crate::bindings_v3::phencord::plugin0_3_0::types_v2,
       },
   });
}
