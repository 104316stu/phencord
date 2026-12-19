//! Validation helpers and bounds for `#[derive(Settings)]`.

use proc_macro2::Span;
use syn::LitStr;

pub(crate) const MAX_SETTING_KEY_LEN: usize = 128;
pub(crate) const MAX_SETTINGS: usize = 128;
pub(crate) const MAX_SELECT_OPTIONS: usize = 128;
/// Exact safe integer range representable without rounding in IEEE-754 `f64`
/// (`2^53`).
const MAX_SAFE_I64: f64 = 9_007_199_254_740_992.0;
const MAX_SAFE_I64_INT: i128 = 1_i128 << 53;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ParsedNum {
   pub value:      f64,
   pub exact_i128: Option<i128>,
   pub span:       Span,
}

#[derive(Clone, Debug)]
pub(crate) struct SelectOpt {
   pub label: String,
   pub value: String,
}

#[derive(Clone, Debug)]
pub(crate) enum RawDefault {
   Bool(bool, Span),
   Str(String, Span),
   Num(ParsedNum),
}

#[derive(Clone, Debug)]
pub(crate) enum FieldType {
   Bool,
   String,
   F64,
   F32,
   I64,
   U32,
}

#[derive(Default)]
pub(crate) struct SettingAttrs {
   pub key:              Option<LitStr>,
   pub label:            Option<LitStr>,
   pub description:      Option<LitStr>,
   pub placeholder:      Option<LitStr>,
   pub unit:             Option<LitStr>,
   pub requires_restart: bool,
   pub default:          Option<RawDefault>,
   pub min:              Option<ParsedNum>,
   pub max:              Option<ParsedNum>,
   pub step:             Option<ParsedNum>,
   pub options:          Option<(Vec<SelectOpt>, Span)>,
}

pub(crate) fn validate_setting_key(key: &str, span: Span) -> syn::Result<()> {
   if key.trim().is_empty() || key.len() > MAX_SETTING_KEY_LEN {
      return Err(syn::Error::new(
         span,
         format!("setting `key` must be non-empty and <= {MAX_SETTING_KEY_LEN} bytes"),
      ));
   }
   Ok(())
}

pub(crate) fn validate_bool_attrs(attrs: &SettingAttrs, span: Span) -> syn::Result<bool> {
   if attrs.options.is_some()
      || attrs.min.is_some()
      || attrs.max.is_some()
      || attrs.step.is_some()
      || attrs.placeholder.is_some()
      || attrs.unit.is_some()
   {
      return Err(syn::Error::new(
         span,
         "bool setting does not accept `options`, `min`, `max`, `step`, `placeholder`, or `unit`",
      ));
   }
   match attrs.default {
      Some(RawDefault::Bool(b, _)) => Ok(b),
      Some(RawDefault::Str(_, bad_span) | RawDefault::Num(ParsedNum { span: bad_span, .. })) => {
         Err(syn::Error::new(
            bad_span,
            "bool setting `default` must be true or false",
         ))
      },
      None => Ok(false),
   }
}

pub(crate) fn validate_string_attrs(attrs: &SettingAttrs, span: Span) -> syn::Result<String> {
   if attrs.min.is_some() || attrs.max.is_some() || attrs.step.is_some() || attrs.unit.is_some() {
      return Err(syn::Error::new(
         span,
         "String setting does not accept `min`, `max`, `step`, or `unit`",
      ));
   }
   if attrs.options.is_some() && attrs.placeholder.is_some() {
      return Err(syn::Error::new(
         span,
         "select setting does not accept `placeholder`",
      ));
   }
   match &attrs.default {
      Some(RawDefault::Str(s, _)) => Ok(s.clone()),
      Some(RawDefault::Bool(_, bad_span) | RawDefault::Num(ParsedNum { span: bad_span, .. })) => {
         Err(syn::Error::new(
            *bad_span,
            "String setting `default` must be a string literal",
         ))
      },
      None => Ok(String::new()),
   }
}

pub(crate) fn numeric_default_bounds(
   field_type: &FieldType,
   attrs: &SettingAttrs,
   span: Span,
) -> syn::Result<(f64, f64, f64, f64)> {
   if attrs.options.is_some() || attrs.placeholder.is_some() {
      return Err(syn::Error::new(
         span,
         "numeric setting does not accept `options` or `placeholder`",
      ));
   }
   let default_num = match attrs.default {
      Some(RawDefault::Num(n)) => n,
      Some(RawDefault::Bool(_, bad_span) | RawDefault::Str(_, bad_span)) => {
         return Err(syn::Error::new(
            bad_span,
            "numeric setting `default` must be a number",
         ));
      },
      None => return Err(syn::Error::new(span, "numeric setting requires `default`")),
   };
   let min_num = attrs
      .min
      .ok_or_else(|| syn::Error::new(span, "numeric setting requires `min`"))?;
   let max_num = attrs
      .max
      .ok_or_else(|| syn::Error::new(span, "numeric setting requires `max`"))?;
   let default_val = default_num.value;
   let min = min_num.value;
   let max = max_num.value;
   let step = attrs.step.map_or(1.0, |s| s.value);
   if min > max {
      return Err(syn::Error::new(
         span,
         format!("numeric setting `min` ({min}) must be <= `max` ({max})"),
      ));
   }
   if !(step.is_finite() && step > 0.0) {
      return Err(syn::Error::new(
         span,
         "numeric setting `step` must be finite and > 0",
      ));
   }
   if default_val < min || default_val > max {
      return Err(syn::Error::new(
         span,
         format!("numeric setting `default` ({default_val}) must lie within {min}..={max}"),
      ));
   }
   validate_numeric_type_range(field_type, default_num, min_num, max_num, span)?;
   Ok((default_val, min, max, step))
}

fn validate_numeric_type_range(
   field_type: &FieldType,
   default_num: ParsedNum,
   min_num: ParsedNum,
   max_num: ParsedNum,
   span: Span,
) -> syn::Result<()> {
   let (label, lo, hi) = match field_type {
      FieldType::F64 => return Ok(()),
      FieldType::F32 => ("f32", f32::MIN as f64, f32::MAX as f64),
      FieldType::I64 => {
         for num in [default_num, min_num, max_num] {
            if let Some(int_val) = num.exact_i128 {
               if !(-MAX_SAFE_I64_INT..=MAX_SAFE_I64_INT).contains(&int_val) {
                  return Err(syn::Error::new(
                     num.span,
                     format!(
                        "`i64` integer literal {int_val} must fit within \
                                 -{MAX_SAFE_I64_INT}..={MAX_SAFE_I64_INT}"
                     ),
                  ));
               }
            }
         }
         ("i64", -MAX_SAFE_I64, MAX_SAFE_I64)
      },
      FieldType::U32 => ("u32", 0.0, u32::MAX as f64),
      FieldType::Bool | FieldType::String => return Ok(()),
   };
   for num in [default_num, min_num, max_num] {
      if num.value < lo || num.value > hi {
         return Err(syn::Error::new(
            span,
            format!("`{label}` setting bounds and default must fit within {lo}..={hi}"),
         ));
      }
   }
   Ok(())
}
