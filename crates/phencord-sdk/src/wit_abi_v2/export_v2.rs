//! Declarative `export_plugin_v2!` macro wiring all `plugin-v2` guest
//! interfaces.

#![forbid(unsafe_code)]

/// Exports a [`crate::plugin_v2::PluginV2`] implementation as a WebAssembly
/// Component v0.2 guest.
#[macro_export]
macro_rules! export_plugin_v2 {
    ($plugin_ty:ty) => {
        ::std::thread_local! {
            static __PHENCORD_PLUGIN_V2_STATE: ::core::cell::RefCell<
                ::core::option::Option<$crate::plugin_v2::CachedPluginV2<$plugin_ty>>,
            > = const { ::core::cell::RefCell::new(::core::option::Option::None) };
        }

        struct __PhencordPluginV2Guest;

        impl $crate::wit_abi_v2::Guest for __PhencordPluginV2Guest {
            fn manifest_v2() -> $crate::wit_abi_v2::PluginManifestV2 {
                $crate::wit_abi_v2::bridge_v2_manifest::<$plugin_ty>()
            }
            fn enable() -> ::core::result::Result<(), ::std::string::String> {
                __PHENCORD_PLUGIN_V2_STATE.with(|s| $crate::wit_abi_v2::bridge_v2_enable(s))
            }
            fn disable() {
                __PHENCORD_PLUGIN_V2_STATE.with(|s| $crate::wit_abi_v2::bridge_v2_disable(s))
            }
            fn on_setting_changed(
                key: ::std::string::String,
                value: $crate::wit_abi_v2::SettingValue,
            ) {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_setting_changed(s, key, value))
            }
            fn on_gateway_event(event: $crate::wit_abi_v2::GatewayEvent) {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_gateway_event(s, event))
            }
            fn on_outgoing_message(
                payload_json: ::std::string::String,
            ) -> $crate::wit_abi_v2::Verdict {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_outgoing_message(s, payload_json))
            }
            fn on_edit_message(content: ::std::string::String) -> $crate::wit_abi_v2::Verdict {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_edit_message(s, content))
            }
            fn on_incoming_message(
                payload_json: ::std::string::String,
            ) -> $crate::wit_abi_v2::Verdict {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_incoming_message(s, payload_json))
            }
            fn on_voice_event(
                event: $crate::wit_abi_v2::VoiceEvent,
            ) -> $crate::wit_abi_v2::VoiceDecision {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_voice_event(s, event))
            }
            fn on_ui_action(action: $crate::wit_abi_v2::UiActionEvent) {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_ui_action(s, action))
            }
            fn on_tick(now_ms: u64) {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_tick(s, now_ms))
            }
        }

        impl $crate::wit_abi_v2::guest_urls::Guest for __PhencordPluginV2Guest {
            fn evaluate_open_url(
                req: $crate::wit_abi_v2::guest_urls::OpenUrlRequest,
            ) -> $crate::wit_abi_v2::guest_urls::UrlVerdict {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_evaluate_open_url(s, req))
            }
        }

        impl $crate::wit_abi_v2::guest_ui_tap::Guest for __PhencordPluginV2Guest {
            fn on_ui(
                node: $crate::wit_abi_v2::guest_ui_tap::UiNodeSnapshot,
            ) -> ::std::vec::Vec<$crate::wit_abi_v2::guest_ui_tap::UiOp> {
                __PHENCORD_PLUGIN_V2_STATE.with(|s| $crate::wit_abi_v2::bridge_v2_on_ui(s, node))
            }
            fn on_ui_text(
                snap: $crate::wit_abi_v2::guest_ui_tap::UiTextSnapshot,
            ) -> ::std::vec::Vec<$crate::wit_abi_v2::guest_ui_tap::UiTextOp> {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_ui_text(s, snap))
            }
            fn on_ui_mouse_action(
                ev: $crate::wit_abi_v2::guest_ui_tap::UiMouseEvent,
            ) -> $crate::wit_abi_v2::guest_ui_tap::UiMouseVerdict {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_ui_mouse_action(s, ev))
            }
        }

        impl $crate::wit_abi_v2::guest_menus::Guest for __PhencordPluginV2Guest {
            fn build_menu_items(
                target: $crate::wit_abi_v2::guest_menus::MenuTarget,
            ) -> ::std::vec::Vec<$crate::wit_abi_v2::guest_menus::DynamicMenuItem> {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_build_menu_items(s, target))
            }
            fn on_menu_click(
                item_id: ::std::string::String,
                target: $crate::wit_abi_v2::guest_menus::MenuTarget,
            ) {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_menu_click(s, item_id, target))
            }
        }

        impl $crate::wit_abi_v2::guest_composer::Guest for __PhencordPluginV2Guest {
            fn on_picker_send(
                ev: $crate::wit_abi_v2::guest_composer::PickerSendEvent,
            ) -> $crate::wit_abi_v2::guest_composer::PickerVerdict {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_picker_send(s, ev))
            }
            fn rewrite_upload_filename(
                original_name: ::std::string::String,
            ) -> ::core::option::Option<::std::string::String> {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_rewrite_upload_filename(s, original_name))
            }
        }

        impl $crate::wit_abi_v2::guest_async::Guest for __PhencordPluginV2Guest {
            fn on_rest_response(
                req_id: u64,
                res: ::core::result::Result<
                    $crate::wit_abi_v2::guest_async::RestResponse,
                    $crate::wit_abi_v2::bindings_v2::phencord::plugin0_1_0::types::HostError,
                >,
            ) {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_rest_response(s, req_id, res))
            }
            fn on_rest_intercept(
                ev: $crate::wit_abi_v2::guest_async::RestInterceptEvent,
            ) -> $crate::wit_abi_v2::Verdict {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_rest_intercept(s, ev))
            }
            fn on_attachment_response(
                req_id: u64,
                res: ::core::result::Result<
                    $crate::wit_abi_v2::guest_async::AttachmentPayload,
                    $crate::wit_abi_v2::bindings_v2::phencord::plugin0_1_0::types::HostError,
                >,
            ) {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_attachment_response(s, req_id, res))
            }
            fn on_store_response(
                req_id: u64,
                res: ::core::result::Result<
                    ::std::vec::Vec<$crate::wit_abi_v2::guest_async::StoreSnapshotEntry>,
                    $crate::wit_abi_v2::bindings_v2::phencord::plugin0_1_0::types::HostError,
                >,
            ) {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_store_response(s, req_id, res))
            }
            fn on_composer_text(req_id: u64, text: ::core::option::Option<::std::string::String>) {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_composer_text(s, req_id, text))
            }
            fn on_visible_channel(
                req_id: u64,
                channel_id: ::core::option::Option<::std::string::String>,
            ) {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_visible_channel(s, req_id, channel_id))
            }
            fn on_http_response(ev: $crate::wit_abi_v2::guest_async::HttpResponseEvent) {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_http_response(s, ev))
            }
        }

        impl $crate::wit_abi_v2::guest_timers::Guest for __PhencordPluginV2Guest {
            fn on_timer(timer_id: u64, now_ms: u64) {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_timer(s, timer_id, now_ms))
            }
        }

        impl $crate::wit_abi_v2::guest_keybinds::Guest for __PhencordPluginV2Guest {
            fn on_keybind(ev: $crate::wit_abi_v2::guest_keybinds::KeybindEvent) {
                __PHENCORD_PLUGIN_V2_STATE
                    .with(|s| $crate::wit_abi_v2::bridge_v2_on_keybind(s, ev))
            }
        }

        $crate::wit_abi_v2::__export_phencord_plugin_v2!(
            __PhencordPluginV2Guest with_types_in $crate::wit_abi_v2::bindings_v2
        );
    };
}
