//! Parser, validator, and code generator for `#[phencord_sdk::plugin(...)]`.

use std::collections::BTreeSet;

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{bracketed, Data, DeriveInput, Ident, LitBool, LitInt, LitStr, Token};

use crate::plugin_v2_attr::{
    emit_v2_impl, parse_grant_v2_variant, parse_hook_flag, parse_named_enum_array,
    validate_gateway_events,
};

const MAX_PLUGIN_ID_LEN: usize = 64;
const MAX_NAME_LEN: usize = 128;
const MAX_VERSION_LEN: usize = 64;
const MAX_DESCRIPTION_LEN: usize = 1024;
const MAX_AUTHORS: usize = 16;
const MAX_DEPS: usize = 32;

/// Must stay in sync with `phencord_sdk::types::ALL_PLUGIN_TAGS`.
const ALLOWED_TAGS: &[&str] = &[
    "Utility",
    "Appearance",
    "Chat",
    "Customisation",
    "Servers",
    "Media",
    "Emotes",
    "Notifications",
    "Shortcuts",
    "Voice",
    "Developers",
    "Friends",
    "Activity",
    "Roles",
    "Privacy",
    "Organisation",
    "Fun",
    "Accessibility",
    "Commands",
    "Console",
    "Reactions",
];

#[derive(Debug)]
pub(crate) struct PluginArgs {
    pub id: LitStr,
    pub name: LitStr,
    pub description: LitStr,
    pub version: Option<LitStr>,
    pub authors: Vec<LitStr>,
    pub tags: Vec<LitStr>,
    pub default_enabled: bool,
    pub requires_restart: bool,
    pub deps: Vec<LitStr>,
    pub needs: Vec<String>,
    pub abi: Option<u32>,
    pub needs_v2: Vec<String>,
    pub gateway_events: Vec<LitStr>,
    pub hooks: Vec<String>,
}

impl Parse for PluginArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut id: Option<LitStr> = None;
        let mut name: Option<LitStr> = None;
        let mut description: Option<LitStr> = None;
        let mut version: Option<LitStr> = None;
        let mut authors: Vec<LitStr> = Vec::new();
        let mut tags: Vec<LitStr> = Vec::new();
        let mut default_enabled = false;
        let mut requires_restart = false;
        let mut deps: Vec<LitStr> = Vec::new();
        let mut needs: Vec<String> = Vec::new();
        let mut abi: Option<u32> = None;
        let mut needs_v2: Vec<String> = Vec::new();
        let mut gateway_events: Vec<LitStr> = Vec::new();
        let mut hooks: Vec<String> = Vec::new();
        let mut seen_keys = BTreeSet::new();

        while !input.is_empty() {
            let key: Ident = input.parse()?;
            let key_str = key.to_string();
            if !seen_keys.insert(key_str.clone()) {
                return Err(syn::Error::new(
                    key.span(),
                    format!("duplicate attribute `{key_str}`"),
                ));
            }
            let _eq: Token![=] = input.parse()?;
            match key_str.as_str() {
                "id" => id = Some(input.parse()?),
                "name" => name = Some(input.parse()?),
                "description" => description = Some(input.parse()?),
                "version" => version = Some(input.parse()?),
                "authors" => authors = parse_str_array(input)?,
                "tags" => tags = parse_str_array(input)?,
                "default_enabled" => default_enabled = input.parse::<LitBool>()?.value(),
                "requires_restart" => requires_restart = input.parse::<LitBool>()?.value(),
                "deps" => deps = parse_str_array(input)?,
                "needs" => needs = parse_grant_array(input)?,
                "abi" => {
                    let lit: LitInt = input.parse()?;
                    let value = lit.base10_parse::<u32>()?;
                    if value != 1 && value != 2 {
                        return Err(syn::Error::new(
                            lit.span(),
                            format!("unsupported plugin `abi = {value}` (expected 1 or 2)"),
                        ));
                    }
                    abi = Some(value);
                }
                "needs_v2" => {
                    needs_v2 = parse_named_enum_array(input, "grant_v2", parse_grant_v2_variant)?;
                }
                "gateway_events" => gateway_events = parse_str_array(input)?,
                "hooks" => {
                    hooks = parse_named_enum_array(input, "implemented_hook", parse_hook_flag)?;
                }
                other => {
                    return Err(syn::Error::new(
                        key.span(),
                        format!(
                            "unknown plugin attribute `{other}` (expected id, name, description, \
                             version, authors, tags, default_enabled, requires_restart, deps, needs, \
                             abi, needs_v2, gateway_events, hooks)"
                        ),
                    ));
                }
            }
            if input.peek(Token![,]) {
                let _comma: Token![,] = input.parse()?;
            } else if !input.is_empty() {
                return Err(input.error("expected `,` between plugin attributes"));
            }
        }

        let args = Self {
            id: id.ok_or_else(|| syn::Error::new(Span::call_site(), "missing required `id`"))?,
            name: name
                .ok_or_else(|| syn::Error::new(Span::call_site(), "missing required `name`"))?,
            description: description.ok_or_else(|| {
                syn::Error::new(Span::call_site(), "missing required `description`")
            })?,
            version,
            authors,
            tags,
            default_enabled,
            requires_restart,
            deps,
            needs,
            abi,
            needs_v2,
            gateway_events,
            hooks,
        };
        validate_args(&args)?;
        Ok(args)
    }
}

fn parse_str_array(input: ParseStream<'_>) -> syn::Result<Vec<LitStr>> {
    let content;
    let _bracket = bracketed!(content in input);
    let items: Punctuated<LitStr, Token![,]> =
        content.parse_terminated(syn::parse::Parse::parse, Token![,])?;
    Ok(items.into_iter().collect())
}

fn parse_grant_array(input: ParseStream<'_>) -> syn::Result<Vec<String>> {
    let content;
    let _bracket = bracketed!(content in input);
    let mut grants = Vec::new();
    let mut seen = BTreeSet::new();

    while !content.is_empty() {
        let (raw, span) = if content.peek(LitStr) {
            let lit: LitStr = content.parse()?;
            (lit.value(), lit.span())
        } else {
            let ident: Ident = content.parse()?;
            (ident.to_string(), ident.span())
        };
        let canonical = parse_grant_variant(&raw).ok_or_else(|| {
            syn::Error::new(
                span,
                format!(
                    "unknown grant `{raw}` (expected one of: Gateway, OutgoingMessage, EditMessage, \
                     IncomingMessage, DynamicTheme, Notifications, LocalStore, Sound, VoiceVolume, \
                     VoiceCallIdle, VoiceJoin, StreamerMode, Narrator, UiSurface, Time)"
                ),
            )
        })?;
        if !seen.insert(canonical) {
            return Err(syn::Error::new(
                span,
                format!("duplicate grant `{canonical}`"),
            ));
        }
        grants.push(canonical.to_owned());

        if content.peek(Token![,]) {
            let _comma: Token![,] = content.parse()?;
        } else if !content.is_empty() {
            return Err(content.error("expected `,` between grants"));
        }
    }
    Ok(grants)
}

pub(crate) fn is_valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_PLUGIN_ID_LEN
        && !id.contains("..")
        && !id.starts_with('/')
        && !id.ends_with('/')
        && id.split('/').all(|seg| !seg.is_empty() && seg != ".")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
}

pub(crate) fn is_valid_tag(tag: &str) -> bool {
    ALLOWED_TAGS.contains(&tag)
}

pub(crate) fn parse_grant_variant(name: &str) -> Option<&'static str> {
    match name {
        "gateway" | "Gateway" => Some("Gateway"),
        "outgoing-message" | "OutgoingMessage" => Some("OutgoingMessage"),
        "edit-message" | "EditMessage" => Some("EditMessage"),
        "incoming-message" | "IncomingMessage" => Some("IncomingMessage"),
        "dynamic-theme" | "DynamicTheme" => Some("DynamicTheme"),
        "notifications" | "Notifications" => Some("Notifications"),
        "local-store" | "LocalStore" => Some("LocalStore"),
        "sound" | "Sound" => Some("Sound"),
        "voice-volume" | "VoiceVolume" => Some("VoiceVolume"),
        "voice-call-idle" | "VoiceCallIdle" => Some("VoiceCallIdle"),
        "voice-join" | "VoiceJoin" => Some("VoiceJoin"),
        "streamer-mode" | "StreamerMode" => Some("StreamerMode"),
        "narrator" | "Narrator" => Some("Narrator"),
        "ui-surface" | "UiSurface" => Some("UiSurface"),
        "time" | "Time" => Some("Time"),
        _ => None,
    }
}

fn validate_args(args: &PluginArgs) -> syn::Result<()> {
    let id_val = args.id.value();
    if !is_valid_plugin_id(&id_val) {
        return Err(syn::Error::new(
            args.id.span(),
            format!(
                "invalid plugin id `{id_val}`: must match ^[a-zA-Z0-9._/-]{{1,{MAX_PLUGIN_ID_LEN}}}$ \
                 with no `..`, `.`, or empty path segments"
            ),
        ));
    }
    let name_val = args.name.value();
    if name_val.trim().is_empty() || name_val.len() > MAX_NAME_LEN {
        return Err(syn::Error::new(
            args.name.span(),
            format!("plugin `name` must be non-empty and <= {MAX_NAME_LEN} bytes"),
        ));
    }
    if args.description.value().len() > MAX_DESCRIPTION_LEN {
        return Err(syn::Error::new(
            args.description.span(),
            format!("plugin `description` must be <= {MAX_DESCRIPTION_LEN} bytes"),
        ));
    }
    if let Some(version) = &args.version {
        let ver_val = version.value();
        if ver_val.trim().is_empty() || ver_val.len() > MAX_VERSION_LEN {
            return Err(syn::Error::new(
                version.span(),
                format!("plugin `version` must be non-empty and <= {MAX_VERSION_LEN} bytes"),
            ));
        }
    }
    if args.authors.len() > MAX_AUTHORS {
        return Err(syn::Error::new(
            Span::call_site(),
            format!("plugin `authors` count must be <= {MAX_AUTHORS}"),
        ));
    }
    let mut seen_tags = BTreeSet::new();
    for tag in &args.tags {
        let val = tag.value();
        if !is_valid_tag(&val) {
            return Err(syn::Error::new(
                tag.span(),
                format!("unknown plugin tag `{val}`: must be one of ALL_PLUGIN_TAGS"),
            ));
        }
        if !seen_tags.insert(val.clone()) {
            return Err(syn::Error::new(
                tag.span(),
                format!("duplicate plugin tag `{val}`"),
            ));
        }
    }
    if args.deps.len() > MAX_DEPS {
        return Err(syn::Error::new(
            Span::call_site(),
            format!("plugin `deps` count must be <= {MAX_DEPS}"),
        ));
    }
    let mut seen_deps = BTreeSet::new();
    for dep in &args.deps {
        let val = dep.value();
        if !is_valid_plugin_id(&val) {
            return Err(syn::Error::new(
                dep.span(),
                format!("invalid plugin dependency id `{val}`"),
            ));
        }
        if val == id_val {
            return Err(syn::Error::new(
                dep.span(),
                format!("plugin `{id_val}` cannot depend on itself"),
            ));
        }
        if !seen_deps.insert(val.clone()) {
            return Err(syn::Error::new(
                dep.span(),
                format!("duplicate plugin dependency `{val}`"),
            ));
        }
    }
    let has_v2_attrs =
        !args.needs_v2.is_empty() || !args.gateway_events.is_empty() || !args.hooks.is_empty();
    if args.abi == Some(1) && has_v2_attrs {
        return Err(syn::Error::new(
            Span::call_site(),
            "`abi = 1` cannot be combined with `needs_v2`, `gateway_events`, or `hooks`",
        ));
    }
    validate_gateway_events(&args.gateway_events, &args.needs)?;
    Ok(())
}

pub(crate) fn expand_plugin(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    expand_plugin_with_default_abi(attr, item, false)
}

pub(crate) fn expand_plugin_v2(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    expand_plugin_with_default_abi(attr, item, true)
}

fn expand_plugin_with_default_abi(
    attr: TokenStream,
    item: TokenStream,
    force_v2: bool,
) -> syn::Result<TokenStream> {
    let args: PluginArgs = syn::parse2(attr)?;
    if force_v2 && args.abi == Some(1) {
        return Err(syn::Error::new(
            Span::call_site(),
            "`#[phencord_sdk::plugin_v2]` cannot be used with `abi = 1`",
        ));
    }
    let item_struct: DeriveInput = syn::parse2(item)?;
    if !matches!(item_struct.data, Data::Struct(_)) {
        return Err(syn::Error::new_spanned(
            &item_struct.ident,
            "`#[phencord_sdk::plugin]` can only be applied to a struct",
        ));
    }
    if !item_struct.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &item_struct.generics,
            "`#[phencord_sdk::plugin]` does not support generic structs",
        ));
    }
    let struct_ident = &item_struct.ident;

    let id = &args.id;
    let name = &args.name;
    let description = &args.description;
    let version_expr = match &args.version {
        Some(v) => quote! { #v.to_owned() },
        None => quote! { env!("CARGO_PKG_VERSION").to_owned() },
    };
    let authors = &args.authors;
    let tags = &args.tags;
    let default_enabled = args.default_enabled;
    let requires_restart = args.requires_restart;
    let deps = &args.deps;
    let needs_idents: Vec<Ident> = args
        .needs
        .iter()
        .map(|variant| format_ident!("{variant}"))
        .collect();

    let base_fields = quote! {
        id: #id.to_owned(),
        name: #name.to_owned(),
        version: #version_expr,
        description: #description.to_owned(),
        authors: ::std::vec![#(#authors.to_owned()),*],
        tags: ::std::vec![#(#tags.to_owned()),*],
        default_enabled: #default_enabled,
        requires_restart: #requires_restart,
        dependencies: ::std::vec![#(#deps.to_owned()),*],
        needs: ::std::vec![#(::phencord_sdk::Grant::#needs_idents),*],
        settings: <<Self as ::phencord_sdk::Plugin>::Settings as ::phencord_sdk::Settings>::schema(),
    };

    let use_v2 = force_v2
        || args.abi == Some(2)
        || !args.needs_v2.is_empty()
        || !args.gateway_events.is_empty()
        || !args.hooks.is_empty();
    if use_v2 {
        return Ok(emit_v2_impl(
            &item_struct,
            base_fields,
            &args.needs_v2,
            &args.gateway_events,
            &args.hooks,
        ));
    }

    Ok(quote! {
        #item_struct

        impl #struct_ident {
            /// Returns the validated manifest for this plugin, including its `Settings::schema()`.
            pub fn manifest() -> ::phencord_sdk::PluginManifest {
                ::phencord_sdk::PluginManifest {
                    abi_version: ::phencord_sdk::ABI_VERSION,
                    #base_fields
                }
            }
        }

        #[cfg(target_arch = "wasm32")]
        #[allow(unsafe_code)]
        mod __phencord_wasm_export {
            ::phencord_sdk::export_plugin!(super::#struct_ident);
        }
    })
}
