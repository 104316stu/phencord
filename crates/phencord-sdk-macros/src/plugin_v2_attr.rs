//! Validation and codegen helpers for ABI v2 plugin attributes (`#[plugin(...,
//! abi = 2)]` / `#[plugin_v2(...)]`).

use std::collections::BTreeSet;

use proc_macro2::{
   Span,
   TokenStream,
};
use quote::{
   format_ident,
   quote,
};
use syn::{
   Ident,
   LitStr,
   Token,
   bracketed,
   parse::ParseStream,
};

/// Maximum explicit Gateway event subscriptions allowed in `PluginManifestV2`.
pub(crate) const MAX_GATEWAY_EVENTS: usize = 64;

/// Keep synchronized with `phencord_sdk::types_v2::ALLOWED_GATEWAY_EVENTS`.
pub(crate) const ALLOWED_GATEWAY_EVENTS: &[&str] = &[
   "READY",
   "READY_SUPPLEMENTAL",
   "GUILD_CREATE",
   "GUILD_UPDATE",
   "GUILD_DELETE",
   "GUILD_MEMBER_UPDATE",
   "GUILD_MEMBER_ADD",
   "GUILD_MEMBER_LIST_UPDATE",
   "GUILD_MEMBERS_CHUNK",
   "GUILD_ROLE_CREATE",
   "GUILD_ROLE_UPDATE",
   "GUILD_ROLE_DELETE",
   "CHANNEL_CREATE",
   "CHANNEL_UPDATE",
   "CHANNEL_DELETE",
   "CALL_CREATE",
   "CALL_UPDATE",
   "CALL_DELETE",
   "VOICE_STATE_UPDATE",
   "VOICE_STATE_UPDATE_BATCH",
   "PASSIVE_UPDATE_V2",
   "STREAM_CREATE",
   "STREAM_DELETE",
   "PRESENCE_UPDATE",
   "MESSAGE_CREATE",
   "MESSAGE_UPDATE",
   "MESSAGE_DELETE",
   "MESSAGE_REACTION_ADD",
   "MESSAGE_REACTION_REMOVE",
   "MESSAGE_REACTION_REMOVE_ALL",
   "MESSAGE_REACTION_REMOVE_EMOJI",
   "PHENCORD_MESSAGE_PAGE",
   "RELATIONSHIP_ADD",
   "RELATIONSHIP_REMOVE",
   "RELATIONSHIP_UPDATE",
   "USER_SETTINGS_PROTO_UPDATE",
   "USER_UPDATE",
   "SESSIONS_REPLACE",
   "TYPING_START",
   "MESSAGE_ACK",
];

pub(crate) fn parse_grant_v2_variant(name: &str) -> Option<&'static str> {
   match name {
      "open-url" | "OpenUrl" => Some("OpenUrl"),
      "ui-tap-layout" | "UiTapLayout" => Some("UiTapLayout"),
      "ui-tap-text" | "UiTapText" => Some("UiTapText"),
      "ui-tap-mouse" | "UiTapMouse" => Some("UiTapMouse"),
      "context-menus" | "ContextMenus" => Some("ContextMenus"),
      "settings-panel-snapshot" | "SettingsPanelSnapshot" => Some("SettingsPanelSnapshot"),
      "composer-read" | "ComposerRead" => Some("ComposerRead"),
      "composer-write" | "ComposerWrite" => Some("ComposerWrite"),
      "picker-send" | "PickerSend" => Some("PickerSend"),
      "upload-filename" | "UploadFilename" => Some("UploadFilename"),
      "discord-rest-read" | "DiscordRestRead" => Some("DiscordRestRead"),
      "discord-rest-write" | "DiscordRestWrite" => Some("DiscordRestWrite"),
      "discord-rest-intercept" | "DiscordRestIntercept" => Some("DiscordRestIntercept"),
      "attachment-fetch" | "AttachmentFetch" => Some("AttachmentFetch"),
      "discord-store-read" | "DiscordStoreRead" => Some("DiscordStoreRead"),
      "client-ui-policy" | "ClientUiPolicy" => Some("ClientUiPolicy"),
      "client-experiments" | "ClientExperiments" => Some("ClientExperiments"),
      "input-policy" | "InputPolicy" => Some("InputPolicy"),
      "typing-policy" | "TypingPolicy" => Some("TypingPolicy"),
      "message-alert-policy" | "MessageAlertPolicy" => Some("MessageAlertPolicy"),
      "presence-control" | "PresenceControl" => Some("PresenceControl"),
      "system-badge" | "SystemBadge" => Some("SystemBadge"),
      "clipboard-write" | "ClipboardWrite" => Some("ClipboardWrite"),
      "navigation" | "Navigation" => Some("Navigation"),
      "local-timezone" | "LocalTimezone" => Some("LocalTimezone"),
      "timers" | "Timers" => Some("Timers"),
      "media-control" | "MediaControl" => Some("MediaControl"),
      "rpc-ipc" | "RpcIpc" => Some("RpcIpc"),
      "local-notifier" | "LocalNotifier" => Some("LocalNotifier"),
      "telemetry-policy" | "TelemetryPolicy" => Some("TelemetryPolicy"),
      "http-fetch" | "HttpFetch" => Some("HttpFetch"),
      "message-actions" | "MessageActions" => Some("MessageActions"),
      "read-state-actions" | "ReadStateActions" => Some("ReadStateActions"),
      "keybind" | "Keybind" => Some("Keybind"),
      "downloads-write" | "DownloadsWrite" => Some("DownloadsWrite"),
      "client-policy" | "ClientPolicy" => Some("ClientPolicy"),
      _ => None,
   }
}

pub(crate) fn parse_hook_flag(name: &str) -> Option<&'static str> {
   match name {
      "gateway-event" | "GatewayEvent" | "GATEWAY_EVENT" => Some("GATEWAY_EVENT"),
      "outgoing-message" | "OutgoingMessage" | "OUTGOING_MESSAGE" => Some("OUTGOING_MESSAGE"),
      "edit-message" | "EditMessage" | "EDIT_MESSAGE" => Some("EDIT_MESSAGE"),
      "incoming-message" | "IncomingMessage" | "INCOMING_MESSAGE" => Some("INCOMING_MESSAGE"),
      "voice-event" | "VoiceEvent" | "VOICE_EVENT" => Some("VOICE_EVENT"),
      "ui-action" | "UiAction" | "UI_ACTION" => Some("UI_ACTION"),
      "tick" | "Tick" | "TICK" => Some("TICK"),
      "url-eval" | "UrlEval" | "URL_EVAL" => Some("URL_EVAL"),
      "ui-layout" | "UiLayout" | "UI_LAYOUT" => Some("UI_LAYOUT"),
      "ui-text" | "UiText" | "UI_TEXT" => Some("UI_TEXT"),
      "ui-mouse" | "UiMouse" | "UI_MOUSE" => Some("UI_MOUSE"),
      "picker-send" | "PickerSend" | "PICKER_SEND" => Some("PICKER_SEND"),
      "upload-filename" | "UploadFilename" | "UPLOAD_FILENAME" => Some("UPLOAD_FILENAME"),
      "async-callbacks" | "AsyncCallbacks" | "ASYNC_CALLBACKS" => Some("ASYNC_CALLBACKS"),
      "menu-contributor" | "MenuContributor" | "MENU_CONTRIBUTOR" => Some("MENU_CONTRIBUTOR"),
      "timer-callback" | "TimerCallback" | "TIMER_CALLBACK" => Some("TIMER_CALLBACK"),
      "http-response" | "HttpResponse" | "HTTP_RESPONSE" => Some("HTTP_RESPONSE"),
      "keybind" | "Keybind" | "KEYBIND" => Some("KEYBIND"),
      _ => None,
   }
}

pub(crate) fn parse_named_enum_array(
   input: ParseStream<'_>,
   kind: &str,
   parser: fn(&str) -> Option<&'static str>,
) -> syn::Result<Vec<String>> {
   let content;
   let _bracket = bracketed!(content in input);
   let mut values = Vec::new();
   let mut seen = BTreeSet::new();

   while !content.is_empty() {
      let (raw, span) = if content.peek(LitStr) {
         let lit: LitStr = content.parse()?;
         (lit.value(), lit.span())
      } else {
         let ident: Ident = content.parse()?;
         (ident.to_string(), ident.span())
      };
      let canonical =
         parser(&raw).ok_or_else(|| syn::Error::new(span, format!("unknown {kind} `{raw}`")))?;
      if !seen.insert(canonical) {
         return Err(syn::Error::new(
            span,
            format!("duplicate {kind} `{canonical}`"),
         ));
      }
      values.push(canonical.to_owned());

      if content.peek(Token![,]) {
         let _comma: Token![,] = content.parse()?;
      } else if !content.is_empty() {
         return Err(content.error(format!("expected `,` between {kind} entries")));
      }
   }
   Ok(values)
}

pub(crate) fn validate_gateway_events(
   events: &[LitStr],
   needs: &[String],
   hooks: &[String],
) -> syn::Result<()> {
   if !events.is_empty() && !needs.iter().any(|g| g == "Gateway") {
      return Err(syn::Error::new(
         events[0].span(),
         "`gateway_events` requires `Gateway` in `needs`",
      ));
   }
   if !events.is_empty() && !hooks.is_empty() && !hooks.iter().any(|h| h == "GATEWAY_EVENT") {
      return Err(syn::Error::new(
         events[0].span(),
         "`gateway_events` requires `GatewayEvent` when `hooks` is non-empty",
      ));
   }
   if events.len() > MAX_GATEWAY_EVENTS {
      return Err(syn::Error::new(
         Span::call_site(),
         format!("plugin `gateway_events` count must be <= {MAX_GATEWAY_EVENTS}"),
      ));
   }
   let mut seen = BTreeSet::new();
   for ev in events {
      let val = ev.value();
      if !ALLOWED_GATEWAY_EVENTS.contains(&val.as_str()) {
         return Err(syn::Error::new(
            ev.span(),
            format!("unknown or disallowed gateway event `{val}`"),
         ));
      }
      if !seen.insert(val.clone()) {
         return Err(syn::Error::new(
            ev.span(),
            format!("duplicate gateway event `{val}`"),
         ));
      }
   }
   Ok(())
}

pub(crate) fn emit_v2_impl(
   item_struct: &syn::DeriveInput,
   base_fields: TokenStream,
   needs_v2: &[String],
   gateway_events: &[LitStr],
   hooks: &[String],
) -> TokenStream {
   let struct_ident = &item_struct.ident;
   let needs_v2_idents: Vec<Ident> = needs_v2.iter().map(|v| format_ident!("{v}")).collect();
   let hooks_expr = if hooks.is_empty() {
      quote! { ::phencord_sdk::ImplementedHooks::EMPTY }
   } else {
      let hook_idents: Vec<Ident> = hooks.iter().map(|h| format_ident!("{h}")).collect();
      quote! {
          ::phencord_sdk::ImplementedHooks::EMPTY
              #(.union(::phencord_sdk::ImplementedHooks::#hook_idents))*
      }
   };

   quote! {
       #item_struct

       impl #struct_ident {
           /// Returns the base v0.1 manifest descriptor (with `abi_version = 2`).
           pub fn manifest() -> ::phencord_sdk::PluginManifest {
               ::phencord_sdk::PluginManifest {
                   abi_version: ::phencord_sdk::ABI_VERSION_V2,
                   #base_fields
               }
           }

           /// Returns the validated ABI v2 manifest for this plugin.
           pub fn manifest_v2() -> ::phencord_sdk::PluginManifestV2 {
               ::phencord_sdk::PluginManifestV2 {
                   base: Self::manifest(),
                   needs_v2: ::std::vec![#(::phencord_sdk::GrantV2::#needs_v2_idents),*],
                   gateway_events: ::std::vec![#(#gateway_events.to_owned()),*],
                   hooks: #hooks_expr,
               }
           }
       }

       #[cfg(target_arch = "wasm32")]
       #[allow(unsafe_code)]
       mod __phencord_wasm_export {
           ::phencord_sdk::export_plugin_v2!(super::#struct_ident);
       }
   }
}
