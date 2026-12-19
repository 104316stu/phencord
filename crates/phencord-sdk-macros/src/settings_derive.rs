//! Parser and code generator for `#[derive(Settings)]`.

use std::collections::BTreeSet;

use proc_macro2::{
   Span,
   TokenStream,
};
use quote::quote;
use syn::{
   Attribute,
   Data,
   DeriveInput,
   Fields,
   Ident,
   Lit,
   LitBool,
   LitFloat,
   LitInt,
   LitStr,
   Token,
   Type,
   bracketed,
   parenthesized,
   parse::ParseStream,
};

use crate::settings_validate::{
   FieldType,
   MAX_SELECT_OPTIONS,
   MAX_SETTINGS,
   ParsedNum,
   RawDefault,
   SelectOpt,
   SettingAttrs,
   numeric_default_bounds,
   validate_bool_attrs,
   validate_setting_key,
   validate_string_attrs,
};

fn parse_signed_f64(input: ParseStream<'_>) -> syn::Result<ParsedNum> {
   let neg = if input.peek(Token![-]) {
      let _minus: Token![-] = input.parse()?;
      true
   } else {
      false
   };
   let lit: Lit = input.parse()?;
   let (raw, exact_i128, span) = match lit {
      Lit::Float(f) => (f.base10_parse::<f64>()?, None, f.span()),
      Lit::Int(i) => {
         let exact = i
            .base10_parse::<i128>()
            .ok()
            .map(|v| if neg { -v } else { v });
         (i.base10_parse::<f64>()?, exact, i.span())
      },
      other => {
         return Err(syn::Error::new(
            other.span(),
            "expected numeric literal for setting bound/default",
         ));
      },
   };
   let value = if neg { -raw } else { raw };
   if !value.is_finite() {
      return Err(syn::Error::new(
         span,
         "numeric setting value must be finite",
      ));
   }
   Ok(ParsedNum {
      value,
      exact_i128,
      span,
   })
}

fn parse_default(input: ParseStream<'_>) -> syn::Result<RawDefault> {
   if input.peek(LitBool) {
      let b: LitBool = input.parse()?;
      Ok(RawDefault::Bool(b.value(), b.span()))
   } else if input.peek(LitStr) {
      let s: LitStr = input.parse()?;
      Ok(RawDefault::Str(s.value(), s.span()))
   } else if input.peek(Token![-]) || input.peek(LitFloat) || input.peek(LitInt) {
      Ok(RawDefault::Num(parse_signed_f64(input)?))
   } else {
      Err(input.error("expected bool, string, or numeric literal for `default`"))
   }
}

fn parse_options(input: ParseStream<'_>) -> syn::Result<(Vec<SelectOpt>, Span)> {
   let content;
   let bracket = bracketed!(content in input);
   let mut options = Vec::new();
   let mut seen_values = BTreeSet::new();

   while !content.is_empty() {
      let (label, value, span) = if content.peek(syn::token::Paren) {
         let pair;
         let _paren = parenthesized!(pair in content);
         let label: LitStr = pair.parse()?;
         let _comma: Token![,] = pair.parse()?;
         let value: LitStr = pair.parse()?;
         if pair.peek(Token![,]) {
            let _trail: Token![,] = pair.parse()?;
         }
         (label.value(), value.value(), value.span())
      } else {
         let item: LitStr = content.parse()?;
         let val = item.value();
         (val.clone(), val, item.span())
      };
      if !seen_values.insert(value.clone()) {
         return Err(syn::Error::new(
            span,
            format!("duplicate select option value `{value}`"),
         ));
      }
      options.push(SelectOpt { label, value });
      if content.peek(Token![,]) {
         let _comma: Token![,] = content.parse()?;
      } else if !content.is_empty() {
         return Err(content.error("expected `,` between select options"));
      }
   }
   if options.is_empty() {
      return Err(syn::Error::new(
         bracket.span.join(),
         "select `options` must not be empty",
      ));
   }
   if options.len() > MAX_SELECT_OPTIONS {
      return Err(syn::Error::new(
         bracket.span.join(),
         format!("select `options` count must be <= {MAX_SELECT_OPTIONS}"),
      ));
   }
   Ok((options, bracket.span.join()))
}

fn parse_setting_attrs(attrs: &[Attribute]) -> syn::Result<SettingAttrs> {
   let mut out = SettingAttrs::default();
   let mut seen = BTreeSet::new();

   for attr in attrs {
      if !attr.path().is_ident("setting") {
         continue;
      }
      attr.parse_args_with(|input: ParseStream<'_>| {
         while !input.is_empty() {
            let key: Ident = input.parse()?;
            let key_str = key.to_string();
            if !seen.insert(key_str.clone()) {
               return Err(syn::Error::new(
                  key.span(),
                  format!("duplicate setting attribute `{key_str}`"),
               ));
            }
            let _eq: Token![=] = input.parse()?;
            match key_str.as_str() {
               "key" => out.key = Some(input.parse()?),
               "label" => out.label = Some(input.parse()?),
               "description" => out.description = Some(input.parse()?),
               "placeholder" => out.placeholder = Some(input.parse()?),
               "unit" => out.unit = Some(input.parse()?),
               "requires_restart" => {
                  out.requires_restart = input.parse::<LitBool>()?.value();
               },
               "default" => out.default = Some(parse_default(input)?),
               "min" => out.min = Some(parse_signed_f64(input)?),
               "max" => out.max = Some(parse_signed_f64(input)?),
               "step" => out.step = Some(parse_signed_f64(input)?),
               "options" => out.options = Some(parse_options(input)?),
               other => {
                  return Err(syn::Error::new(
                     key.span(),
                     format!("unknown setting attribute `{other}`"),
                  ));
               },
            }
            if input.peek(Token![,]) {
               let _comma: Token![,] = input.parse()?;
            } else if !input.is_empty() {
               return Err(input.error("expected `,` between setting attributes"));
            }
         }
         Ok(())
      })?;
   }
   Ok(out)
}

fn classify_type(ty: &Type) -> syn::Result<FieldType> {
   let Type::Path(tp) = ty else {
      return Err(syn::Error::new_spanned(
         ty,
         "unsupported Settings field type (expected bool, String, f64, f32, i64, or u32)",
      ));
   };
   let Some(ident) = tp.path.get_ident() else {
      return Err(syn::Error::new_spanned(
         ty,
         "unsupported Settings field type (expected bool, String, f64, f32, i64, or u32)",
      ));
   };
   match ident.to_string().as_str() {
      "bool" => Ok(FieldType::Bool),
      "String" => Ok(FieldType::String),
      "f64" => Ok(FieldType::F64),
      "f32" => Ok(FieldType::F32),
      "i64" => Ok(FieldType::I64),
      "u32" => Ok(FieldType::U32),
      other => {
         Err(syn::Error::new(
            ident.span(),
            format!(
               "unsupported Settings field type `{other}` (expected bool, String, f64, f32, i64, or u32)"
            ),
         ))
      },
   }
}

fn build_field_tokens(
   field_ident: &Ident,
   field_type: &FieldType,
   attrs: SettingAttrs,
   span: Span,
) -> syn::Result<(String, TokenStream, TokenStream)> {
   let key = attrs
      .key
      .as_ref()
      .map_or_else(|| field_ident.to_string(), LitStr::value);
   validate_setting_key(&key, span)?;
   let label = attrs
      .label
      .as_ref()
      .map_or_else(|| field_ident.to_string(), LitStr::value);
   let description = attrs
      .description
      .as_ref()
      .map_or_else(String::new, LitStr::value);
   let requires_restart = attrs.requires_restart;

   let (kind_expr, load_expr) = match field_type {
      FieldType::Bool => {
         let default_val = validate_bool_attrs(&attrs, span)?;
         (
            quote! { ::phencord_sdk::SettingKind::Bool(#default_val) },
            quote! { ::phencord_sdk::read_bool(reader, #key, #default_val) },
         )
      },
      FieldType::String => {
         let default_val = validate_string_attrs(&attrs, span)?;
         if let Some((options, opt_span)) = attrs.options {
            if !options.iter().any(|opt| opt.value == default_val) {
               return Err(syn::Error::new(
                  opt_span,
                  format!("select `default` (`{default_val}`) must match one of `options`"),
               ));
            }
            let opt_structs = options.iter().map(|opt| {
               let opt_label = &opt.label;
               let opt_value = &opt.value;
               quote! {
                   ::phencord_sdk::SelectChoice {
                       label: #opt_label.to_owned(),
                       value: #opt_value.to_owned(),
                   }
               }
            });
            let opt_values: Vec<&str> = options.iter().map(|o| o.value.as_str()).collect();
            (
               quote! {
                   ::phencord_sdk::SettingKind::Select(::phencord_sdk::SelectSpec {
                       default_val: #default_val.to_owned(),
                       options: ::std::vec![#(#opt_structs),*],
                   })
               },
               quote! {
                   ::phencord_sdk::read_select(reader, #key, #default_val, &[#(#opt_values),*])
               },
            )
         } else {
            let placeholder = attrs
               .placeholder
               .as_ref()
               .map_or_else(String::new, LitStr::value);
            (
               quote! {
                   ::phencord_sdk::SettingKind::String(::phencord_sdk::StringSpec {
                       default_val: #default_val.to_owned(),
                       placeholder: #placeholder.to_owned(),
                   })
               },
               quote! {
                   ::phencord_sdk::read_string(reader, #key, #default_val)
               },
            )
         }
      },
      FieldType::F64 | FieldType::F32 | FieldType::I64 | FieldType::U32 => {
         let (default_val, min, max, step) = numeric_default_bounds(field_type, &attrs, span)?;
         let unit = attrs.unit.as_ref().map_or_else(String::new, LitStr::value);
         let read_call = quote! {
             ::phencord_sdk::read_number(reader, #key, #default_val, #min, #max)
         };
         let load_expr = match field_type {
            FieldType::F64 => read_call,
            FieldType::F32 => quote! { (#read_call) as f32 },
            FieldType::I64 => quote! { (#read_call).round() as i64 },
            FieldType::U32 => quote! { (#read_call).round().max(0.0) as u32 },
            FieldType::Bool | FieldType::String => unreachable!(),
         };
         (
            quote! {
                ::phencord_sdk::SettingKind::Number(::phencord_sdk::NumberRange {
                    default_val: #default_val,
                    min: #min,
                    max: #max,
                    step: #step,
                    unit: #unit.to_owned(),
                })
            },
            load_expr,
         )
      },
   };

   let schema_tok = quote! {
       ::phencord_sdk::SettingDef {
           key: #key.to_owned(),
           label: #label.to_owned(),
           description: #description.to_owned(),
           kind: #kind_expr,
           requires_restart: #requires_restart,
       }
   };
   let field_init = quote! { #field_ident: #load_expr };
   Ok((key, schema_tok, field_init))
}

pub(crate) fn expand_settings(input: TokenStream) -> syn::Result<TokenStream> {
   let derive: DeriveInput = syn::parse2(input)?;
   let struct_ident = &derive.ident;
   if !derive.generics.params.is_empty() {
      return Err(syn::Error::new_spanned(
         &derive.generics,
         "`#[derive(Settings)]` does not support generic structs",
      ));
   }
   let Data::Struct(data_struct) = derive.data else {
      return Err(syn::Error::new_spanned(
         derive.ident,
         "`#[derive(Settings)]` only supports structs",
      ));
   };
   let Fields::Named(named) = data_struct.fields else {
      return Err(syn::Error::new_spanned(
         derive.ident,
         "`#[derive(Settings)]` requires a struct with named fields",
      ));
   };
   if named.named.len() > MAX_SETTINGS {
      return Err(syn::Error::new_spanned(
         struct_ident,
         format!("`#[derive(Settings)]` supports at most {MAX_SETTINGS} fields"),
      ));
   }

   let mut seen_keys = BTreeSet::new();
   let mut schema_items = Vec::new();
   let mut load_fields = Vec::new();

   for field in named.named {
      let Some(field_ident) = field.ident else {
         continue;
      };
      let span = field_ident.span();
      let field_type = classify_type(&field.ty)?;
      let attrs = parse_setting_attrs(&field.attrs)?;
      let (key, schema_tok, load_tok) = build_field_tokens(&field_ident, &field_type, attrs, span)?;
      if !seen_keys.insert(key.clone()) {
         return Err(syn::Error::new(
            span,
            format!("duplicate setting key `{key}`"),
         ));
      }
      schema_items.push(schema_tok);
      load_fields.push(load_tok);
   }

   Ok(quote! {
       impl ::phencord_sdk::Settings for #struct_ident {
           fn schema() -> ::std::vec::Vec<::phencord_sdk::SettingDef> {
               ::std::vec![#(#schema_items),*]
           }

           fn load(reader: &dyn ::phencord_sdk::SettingReader) -> Self {
               Self {
                   #(#load_fields),*
               }
           }
       }
   })
}
