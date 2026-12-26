//! Target-property allowlist and CSS declaration dispatcher for element rules.

use std::collections::BTreeMap;

use super::{
   ElementStyle,
   FlexDir,
   FlexWrapVal,
   PositionVal,
   content::{
      ParsedContent,
      parse_content_url_list,
      parse_content_value,
      parse_object_fit,
      parse_pseudo_effect,
   },
   values::{
      apply_border_shorthand,
      apply_edges_shorthand,
      apply_radii_shorthand,
      has_important,
      parse_align,
      parse_bounded_f32,
      parse_font_family,
      parse_font_weight,
      parse_justify,
      parse_length,
      parse_overflow,
      parse_two_lengths,
      strip_quoted_text,
   },
};
use crate::{
   color::parse_css_color,
   css::resolve_vars_in_value,
   elements::selector::RuleTarget,
};

fn target_allows_prop(target: RuleTarget, prop: &str) -> bool {
   match target {
      RuleTarget::Container | RuleTarget::ContainerHover => {
         prop != "content"
            && prop != "object-fit"
            && prop != "-phencord-effect"
            && prop != "-phencord-pick"
      },
      RuleTarget::Before | RuleTarget::After => true,
      RuleTarget::Text | RuleTarget::Icon => prop == "color",
      RuleTarget::Image => {
         matches!(
            prop,
            "border-radius"
               | "border-top-left-radius"
               | "border-top-right-radius"
               | "border-bottom-right-radius"
               | "border-bottom-left-radius"
               | "opacity"
         )
      },
      RuleTarget::Box => {
         matches!(
            prop,
            "background"
               | "background-color"
               | "background-tint"
               | "border"
               | "border-color"
               | "border-width"
               | "border-top-width"
               | "border-right-width"
               | "border-bottom-width"
               | "border-left-width"
               | "border-inline-width"
               | "border-block-width"
               | "border-inline-start-width"
               | "border-inline-end-width"
               | "border-block-start-width"
               | "border-block-end-width"
               | "border-radius"
               | "border-top-left-radius"
               | "border-top-right-radius"
               | "border-bottom-right-radius"
               | "border-bottom-left-radius"
               | "opacity"
         )
      },
      RuleTarget::Svg => {
         matches!(
            prop,
            "color"
               | "width"
               | "height"
               | "min-width"
               | "min-height"
               | "max-width"
               | "max-height"
               | "margin"
               | "margin-top"
               | "margin-right"
               | "margin-bottom"
               | "margin-left"
               | "margin-inline"
               | "margin-block"
               | "margin-inline-start"
               | "margin-inline-end"
               | "margin-block-start"
               | "margin-block-end"
               | "opacity"
               | "display"
         )
      },
      RuleTarget::Node => {
         matches!(
            prop,
            "width"
               | "height"
               | "min-width"
               | "min-height"
               | "max-width"
               | "max-height"
               | "padding"
               | "padding-top"
               | "padding-right"
               | "padding-bottom"
               | "padding-left"
               | "padding-inline"
               | "padding-block"
               | "padding-inline-start"
               | "padding-inline-end"
               | "padding-block-start"
               | "padding-block-end"
               | "margin"
               | "margin-top"
               | "margin-right"
               | "margin-bottom"
               | "margin-left"
               | "margin-inline"
               | "margin-block"
               | "margin-inline-start"
               | "margin-inline-end"
               | "margin-block-start"
               | "margin-block-end"
               | "inset"
               | "inset-inline"
               | "inset-block"
               | "inset-inline-start"
               | "inset-inline-end"
               | "inset-block-start"
               | "inset-block-end"
               | "top"
               | "right"
               | "bottom"
               | "left"
               | "gap"
               | "row-gap"
               | "column-gap"
               | "position"
               | "display"
               | "flex-direction"
               | "align-items"
               | "align-self"
               | "justify-content"
               | "flex-wrap"
               | "flex-grow"
               | "flex-shrink"
               | "opacity"
               | "overflow"
               | "overflow-x"
               | "overflow-y"
         )
      },
   }
}

/// Parses one CSS declaration against `vars` and merges it into `style`.
pub fn apply_declaration(
   target: RuleTarget,
   raw_name: &str,
   raw_value: &str,
   vars: &BTreeMap<String, String>,
   style: &mut ElementStyle,
) -> Result<(), String> {
   let prop = raw_name.trim().to_ascii_lowercase();
   if prop.is_empty() {
      return Err("empty property name".to_owned());
   }
   let resolved = resolve_vars_in_value(raw_value, vars);
   let val = resolved.trim();
   if val.is_empty() {
      return Err(format!("empty value for '{prop}'"));
   }
   let scan = if val.contains('"') || val.contains('\'') {
      strip_quoted_text(val)
   } else {
      val.to_owned()
   };
   if has_important(&scan) {
      return Err(format!(
         "!important is not supported on '{prop}' (later rules win)"
      ));
   }
   if scan.to_ascii_lowercase().contains("calc(") {
      return Err(format!("calc() is not supported on '{prop}'"));
   }
   if !is_known_property(&prop) {
      return Err(format!("unknown property '{prop}'"));
   }
   if !target_allows_prop(target, &prop) {
      return Err(format!(
         "property '{prop}' does not apply to target {target:?}"
      ));
   }

   match prop.as_str() {
      "background" | "background-color" => {
         let c = parse_css_color(val).ok_or_else(|| format!("invalid color '{val}' for {prop}"))?;
         style.background = Some(c);
      },
      "background-tint" => {
         let c = parse_css_color(val)
            .ok_or_else(|| format!("invalid color '{val}' for background-tint"))?;
         style.background_tint = Some(c);
      },
      "color" => {
         let c = parse_css_color(val).ok_or_else(|| format!("invalid color '{val}' for color"))?;
         style.color = Some(c);
      },
      "border-color" => {
         let c = parse_css_color(val)
            .ok_or_else(|| format!("invalid color '{val}' for border-color"))?;
         style.border_color = Some(c);
      },
      "border" => apply_border_shorthand(val, style)?,
      "border-width" => apply_edges_shorthand(val, false, false, &mut style.border_widths)?,
      "border-top-width" | "border-block-start-width" => {
         style.border_widths.top = Some(parse_length(val, false, false)?);
      },
      "border-right-width" | "border-inline-end-width" => {
         style.border_widths.right = Some(parse_length(val, false, false)?);
      },
      "border-bottom-width" | "border-block-end-width" => {
         style.border_widths.bottom = Some(parse_length(val, false, false)?);
      },
      "border-left-width" | "border-inline-start-width" => {
         style.border_widths.left = Some(parse_length(val, false, false)?);
      },
      "border-inline-width" => {
         let (a, b) = parse_two_lengths(val, false, false)?;
         style.border_widths.left = Some(a);
         style.border_widths.right = Some(b);
      },
      "border-block-width" => {
         let (a, b) = parse_two_lengths(val, false, false)?;
         style.border_widths.top = Some(a);
         style.border_widths.bottom = Some(b);
      },
      "border-radius" => apply_radii_shorthand(val, &mut style.corner_radii)?,
      "border-top-left-radius" => {
         style.corner_radii.top_left = Some(parse_length(val, false, false)?);
      },
      "border-top-right-radius" => {
         style.corner_radii.top_right = Some(parse_length(val, false, false)?);
      },
      "border-bottom-right-radius" => {
         style.corner_radii.bottom_right = Some(parse_length(val, false, false)?);
      },
      "border-bottom-left-radius" => {
         style.corner_radii.bottom_left = Some(parse_length(val, false, false)?);
      },
      "padding" => apply_edges_shorthand(val, true, false, &mut style.padding)?,
      "padding-top" | "padding-block-start" => {
         style.padding.top = Some(parse_length(val, true, false)?);
      },
      "padding-right" | "padding-inline-end" => {
         style.padding.right = Some(parse_length(val, true, false)?);
      },
      "padding-bottom" | "padding-block-end" => {
         style.padding.bottom = Some(parse_length(val, true, false)?);
      },
      "padding-left" | "padding-inline-start" => {
         style.padding.left = Some(parse_length(val, true, false)?);
      },
      "padding-inline" => {
         let (a, b) = parse_two_lengths(val, true, false)?;
         style.padding.left = Some(a);
         style.padding.right = Some(b);
      },
      "padding-block" => {
         let (a, b) = parse_two_lengths(val, true, false)?;
         style.padding.top = Some(a);
         style.padding.bottom = Some(b);
      },
      "margin" => apply_edges_shorthand(val, true, true, &mut style.margin)?,
      "margin-top" | "margin-block-start" => {
         style.margin.top = Some(parse_length(val, true, true)?);
      },
      "margin-right" | "margin-inline-end" => {
         style.margin.right = Some(parse_length(val, true, true)?);
      },
      "margin-bottom" | "margin-block-end" => {
         style.margin.bottom = Some(parse_length(val, true, true)?);
      },
      "margin-left" | "margin-inline-start" => {
         style.margin.left = Some(parse_length(val, true, true)?);
      },
      "margin-inline" => {
         let (a, b) = parse_two_lengths(val, true, true)?;
         style.margin.left = Some(a);
         style.margin.right = Some(b);
      },
      "margin-block" => {
         let (a, b) = parse_two_lengths(val, true, true)?;
         style.margin.top = Some(a);
         style.margin.bottom = Some(b);
      },
      "inset" => apply_edges_shorthand(val, true, true, &mut style.inset)?,
      "top" | "inset-block-start" => style.inset.top = Some(parse_length(val, true, true)?),
      "right" | "inset-inline-end" => style.inset.right = Some(parse_length(val, true, true)?),
      "bottom" | "inset-block-end" => style.inset.bottom = Some(parse_length(val, true, true)?),
      "left" | "inset-inline-start" => style.inset.left = Some(parse_length(val, true, true)?),
      "inset-inline" => {
         let (a, b) = parse_two_lengths(val, true, true)?;
         style.inset.left = Some(a);
         style.inset.right = Some(b);
      },
      "inset-block" => {
         let (a, b) = parse_two_lengths(val, true, true)?;
         style.inset.top = Some(a);
         style.inset.bottom = Some(b);
      },
      "width" => style.width = Some(parse_length(val, true, false)?),
      "height" => style.height = Some(parse_length(val, true, false)?),
      "min-width" => style.min_width = Some(parse_length(val, true, false)?),
      "min-height" => style.min_height = Some(parse_length(val, true, false)?),
      "max-width" => style.max_width = Some(parse_length(val, true, false)?),
      "max-height" => style.max_height = Some(parse_length(val, true, false)?),
      "gap" => {
         let (row, col) = parse_two_lengths(val, true, false)?;
         style.row_gap = Some(row);
         style.column_gap = Some(col);
      },
      "row-gap" => style.row_gap = Some(parse_length(val, true, false)?),
      "column-gap" => style.column_gap = Some(parse_length(val, true, false)?),
      "position" => {
         style.position = Some(match val.to_ascii_lowercase().as_str() {
            "relative" => PositionVal::Relative,
            "absolute" => PositionVal::Absolute,
            _ => {
               return Err(format!(
                  "position must be 'relative' or 'absolute', got '{val}'"
               ));
            },
         });
      },
      "display" => {
         if val.eq_ignore_ascii_case("none") {
            style.display_none = true;
         } else {
            return Err(format!("only 'display: none' is supported, got '{val}'"));
         }
      },
      "flex-direction" => {
         style.flex_direction = Some(match val.to_ascii_lowercase().as_str() {
            "row" => FlexDir::Row,
            "column" => FlexDir::Column,
            "row-reverse" => FlexDir::RowReverse,
            "column-reverse" => FlexDir::ColumnReverse,
            _ => return Err(format!("invalid flex-direction '{val}'")),
         });
      },
      "align-items" => style.align_items = Some(parse_align(val, "align-items")?),
      "align-self" => style.align_self = Some(parse_align(val, "align-self")?),
      "justify-content" => style.justify_content = Some(parse_justify(val)?),
      "flex-wrap" => {
         style.flex_wrap = Some(match val.to_ascii_lowercase().as_str() {
            "nowrap" => FlexWrapVal::NoWrap,
            "wrap" => FlexWrapVal::Wrap,
            "wrap-reverse" => FlexWrapVal::WrapReverse,
            _ => return Err(format!("invalid flex-wrap '{val}'")),
         });
      },
      "flex-grow" => style.flex_grow = Some(parse_bounded_f32(val, 0.0, 1000.0, "flex-grow")?),
      "flex-shrink" => {
         style.flex_shrink = Some(parse_bounded_f32(val, 0.0, 1000.0, "flex-shrink")?);
      },
      "opacity" => style.opacity = Some(parse_bounded_f32(val, 0.0, 1.0, "opacity")?),
      "overflow" => {
         let parts: Vec<&str> = val.split_whitespace().collect();
         match parts[..] {
            [a] => {
               let ov = parse_overflow(a)?;
               style.overflow_x = Some(ov);
               style.overflow_y = Some(ov);
            },
            [a, b] => {
               style.overflow_x = Some(parse_overflow(a)?);
               style.overflow_y = Some(parse_overflow(b)?);
            },
            _ => return Err(format!("overflow expects 1 or 2 values, got '{val}'")),
         }
      },
      "overflow-x" => style.overflow_x = Some(parse_overflow(val)?),
      "overflow-y" => style.overflow_y = Some(parse_overflow(val)?),
      "content" => {
         match parse_content_value(val)? {
            ParsedContent::Text(text) => {
               style.content = Some(text);
               style.content_image = None;
               style.content_image_path = None;
            },
            ParsedContent::Image(rel) => {
               style.content = None;
               style.content_image = Some(rel);
               style.content_image_path = None;
            },
         }
      },
      "object-fit" => style.object_fit = Some(parse_object_fit(val)?),
      "-phencord-effect" => style.effect = Some(parse_pseudo_effect(val)?),
      "-phencord-pick" => {
         style.content_picks = parse_content_url_list(val)?;
         style.content_pick_paths.clear();
      },
      "font-family" => style.font_family = Some(parse_font_family(val)?),
      "font-size" => style.font_size = Some(parse_length(val, false, false)?),
      "font-weight" => style.font_weight = Some(parse_font_weight(val)?),
      "line-height" => style.line_height = Some(parse_length(val, false, false)?),
      _ => return Err(format!("unknown property '{prop}'")),
   }
   Ok(())
}

fn is_known_property(prop: &str) -> bool {
   matches!(
      prop,
      "background"
         | "background-color"
         | "background-tint"
         | "color"
         | "border"
         | "border-color"
         | "border-width"
         | "border-top-width"
         | "border-right-width"
         | "border-bottom-width"
         | "border-left-width"
         | "border-inline-width"
         | "border-block-width"
         | "border-inline-start-width"
         | "border-inline-end-width"
         | "border-block-start-width"
         | "border-block-end-width"
         | "border-radius"
         | "border-top-left-radius"
         | "border-top-right-radius"
         | "border-bottom-right-radius"
         | "border-bottom-left-radius"
         | "padding"
         | "padding-top"
         | "padding-right"
         | "padding-bottom"
         | "padding-left"
         | "padding-inline"
         | "padding-block"
         | "padding-inline-start"
         | "padding-inline-end"
         | "padding-block-start"
         | "padding-block-end"
         | "margin"
         | "margin-top"
         | "margin-right"
         | "margin-bottom"
         | "margin-left"
         | "margin-inline"
         | "margin-block"
         | "margin-inline-start"
         | "margin-inline-end"
         | "margin-block-start"
         | "margin-block-end"
         | "inset"
         | "inset-inline"
         | "inset-block"
         | "inset-inline-start"
         | "inset-inline-end"
         | "inset-block-start"
         | "inset-block-end"
         | "top"
         | "right"
         | "bottom"
         | "left"
         | "width"
         | "height"
         | "min-width"
         | "min-height"
         | "max-width"
         | "max-height"
         | "gap"
         | "row-gap"
         | "column-gap"
         | "position"
         | "display"
         | "flex-direction"
         | "align-items"
         | "align-self"
         | "justify-content"
         | "flex-wrap"
         | "flex-grow"
         | "flex-shrink"
         | "opacity"
         | "overflow"
         | "overflow-x"
         | "overflow-y"
         | "content"
         | "object-fit"
         | "-phencord-effect"
         | "-phencord-pick"
         | "font-family"
         | "font-size"
         | "font-weight"
         | "line-height"
   )
}
