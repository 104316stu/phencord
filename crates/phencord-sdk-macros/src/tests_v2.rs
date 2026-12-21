//! Unit tests for ABI v2 `#[plugin(..., abi = 2)]` and `#[plugin_v2(...)]`
//! macro expansion.

use quote::quote;

use crate::{
   plugin_attr::{
      expand_plugin,
      expand_plugin_v2,
   },
   plugin_v2_attr::{
      parse_grant_v2_variant,
      parse_hook_flag,
   },
};

#[test]
fn plugin_macro_auto_selects_v2_on_v2_attrs_and_keeps_v1_unchanged() {
   let item = quote! {
       #[derive(Default)]
       pub struct Sample;
   };

   let v1 = expand_plugin(
      quote! {
          id = "sampleV1",
          name = "Sample V1",
          description = "v1",
          needs = [Time],
      },
      item.clone(),
   )
   .expect("v1 valid")
   .to_string();
   assert!(v1.contains("export_plugin !"));
   assert!(!v1.contains("export_plugin_v2 !"));
   assert!(v1.contains("ABI_VERSION"));

   let v2 = expand_plugin(
      quote! {
          id = "sampleV2",
          name = "Sample V2",
          description = "v2",
          needs = [Gateway],
          needs_v2 = [OpenUrl, "local-timezone"],
          gateway_events = ["GUILD_MEMBER_LIST_UPDATE", "SESSIONS_REPLACE"],
          hooks = [GatewayEvent, UrlEval, "timer-callback"],
      },
      item.clone(),
   )
   .expect("v2 valid")
   .to_string();
   assert!(v2.contains("export_plugin_v2 !"));
   assert!(v2.contains("ABI_VERSION_V2"));
   assert!(v2.contains("GrantV2 :: OpenUrl"));
   assert!(v2.contains("GrantV2 :: LocalTimezone"));
   assert!(v2.contains("GUILD_MEMBER_LIST_UPDATE"));
   assert!(v2.contains("ImplementedHooks :: URL_EVAL"));
   assert!(v2.contains("ImplementedHooks :: TIMER_CALLBACK"));

   let explicit_v2 = expand_plugin_v2(
      quote! {
          id = "explicitV2",
          name = "Explicit V2",
          description = "v2",
      },
      item,
   )
   .expect("explicit v2 valid")
   .to_string();
   assert!(explicit_v2.contains("export_plugin_v2 !"));
   assert!(explicit_v2.contains("ImplementedHooks :: EMPTY"));
}

#[test]
fn plugin_v2_macro_rejects_invalid_abi_grants_hooks_and_events() {
   let item = quote! { pub struct Bad; };

   assert!(
      expand_plugin(
         quote! {
             id = "bad",
             name = "Bad",
             description = "x",
             abi = 3,
         },
         item.clone(),
      )
      .is_err()
   );

   assert!(
      expand_plugin(
         quote! {
             id = "bad",
             name = "Bad",
             description = "x",
             abi = 1,
             needs_v2 = [OpenUrl],
         },
         item.clone(),
      )
      .is_err()
   );

   assert!(
      expand_plugin_v2(
         quote! {
             id = "bad",
             name = "Bad",
             description = "x",
             abi = 1,
         },
         item.clone(),
      )
      .is_err()
   );

   assert!(
      expand_plugin_v2(
         quote! {
             id = "bad",
             name = "Bad",
             description = "x",
             needs_v2 = [OpenUrl, "open-url"],
         },
         item.clone(),
      )
      .is_err()
   );

   assert!(
      expand_plugin_v2(
         quote! {
             id = "bad",
             name = "Bad",
             description = "x",
             gateway_events = ["GUILD_MEMBER_LIST_UPDATE"],
         },
         item.clone(),
      )
      .is_err()
   );

   assert!(
      expand_plugin_v2(
         quote! {
             id = "bad",
             name = "Bad",
             description = "x",
             needs = [Gateway],
             gateway_events = ["NOT_ALLOWED_EVENT"],
         },
         item.clone(),
      )
      .is_err()
   );

   assert!(
      expand_plugin_v2(
         quote! {
             id = "bad",
             name = "Bad",
             description = "x",
             hooks = [BogusHook],
         },
         item,
      )
      .is_err()
   );

   assert_eq!(
      parse_grant_v2_variant("local-notifier"),
      Some("LocalNotifier")
   );
   assert_eq!(
      parse_grant_v2_variant("telemetry-policy"),
      Some("TelemetryPolicy")
   );
   assert_eq!(
      parse_grant_v2_variant("TelemetryPolicy"),
      Some("TelemetryPolicy")
   );
   assert_eq!(parse_grant_v2_variant("http-fetch"), Some("HttpFetch"));
   assert_eq!(
      parse_grant_v2_variant("message-actions"),
      Some("MessageActions")
   );
   assert_eq!(
      parse_grant_v2_variant("read-state-actions"),
      Some("ReadStateActions")
   );
   assert_eq!(parse_grant_v2_variant("keybind"), Some("Keybind"));
   assert_eq!(
      parse_grant_v2_variant("downloads-write"),
      Some("DownloadsWrite")
   );
   assert_eq!(
      parse_grant_v2_variant("client-policy"),
      Some("ClientPolicy")
   );
   assert_eq!(parse_grant_v2_variant("ShellExec"), None);
   assert_eq!(parse_hook_flag("ui-layout"), Some("UI_LAYOUT"));
   assert_eq!(parse_hook_flag("http-response"), Some("HTTP_RESPONSE"));
   assert_eq!(parse_hook_flag("keybind"), Some("KEYBIND"));
   assert_eq!(parse_hook_flag("unknown"), None);
}

#[test]
fn plugin_v2_macro_requires_gateway_event_hook_when_hooks_and_events_are_non_empty() {
   let item = quote! { pub struct GwSample; };

   assert!(
      expand_plugin_v2(
         quote! {
             id = "gwBad",
             name = "GwBad",
             description = "missing GatewayEvent",
             needs = [Gateway],
             gateway_events = ["READY"],
             hooks = [AsyncCallbacks],
         },
         item.clone(),
      )
      .is_err()
   );

   assert!(
      expand_plugin_v2(
         quote! {
             id = "gwOk",
             name = "GwOk",
             description = "includes GatewayEvent",
             needs = [Gateway],
             gateway_events = ["READY"],
             hooks = [GatewayEvent, AsyncCallbacks],
         },
         item.clone(),
      )
      .is_ok()
   );

   assert!(
      expand_plugin_v2(
         quote! {
             id = "gwDefaultHooks",
             name = "GwDefaultHooks",
             description = "empty hooks default",
             needs = [Gateway],
             gateway_events = ["READY"],
         },
         item,
      )
      .is_ok()
   );
}
