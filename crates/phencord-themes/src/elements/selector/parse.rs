//! Segment, pseudo-class, `:not()`, and pseudo-element parser for Sunbird
//! element selectors.

use super::{
   ChildPos,
   Combinator,
   IdPattern,
   Negation,
   RuleTarget,
   Segment,
   SegmentKind,
};

pub(super) fn tokenize_combinators(input: &str) -> Result<Vec<(Option<Combinator>, &str)>, String> {
   let bytes = input.as_bytes();
   let mut out: Vec<(Option<Combinator>, &str)> = Vec::new();
   let mut i = 0usize;
   let mut pending: Option<Combinator> = None;

   while i < bytes.len() {
      while i < bytes.len() && bytes[i].is_ascii_whitespace() {
         i += 1;
      }
      if i >= bytes.len() {
         break;
      }
      match bytes[i] {
         b'+' | b'~' => {
            return Err("sibling combinators (+ and ~) are not supported".to_owned());
         },
         b'>' => {
            if out.is_empty() || matches!(pending, Some(Combinator::Child)) {
               return Err("unexpected '>' combinator".to_owned());
            }
            pending = Some(Combinator::Child);
            i += 1;
            continue;
         },
         _ => {},
      }

      let start = i;
      let track_angle = bytes[start] != b'#';
      let mut paren = 0usize;
      let mut bracket = 0usize;
      let mut angle = 0usize;
      while i < bytes.len() {
         let b = bytes[i];
         match b {
            b'(' => paren += 1,
            b')' => paren = paren.saturating_sub(1),
            b'[' => bracket += 1,
            b']' => bracket = bracket.saturating_sub(1),
            b'<' if track_angle && paren == 0 && bracket == 0 => angle += 1,
            b'>' if angle > 0 && paren == 0 && bracket == 0 => angle -= 1,
            b'+' | b'~' if paren == 0 && bracket == 0 && angle == 0 => {
               return Err("sibling combinators (+ and ~) are not supported".to_owned());
            },
            b'>' if paren == 0 && bracket == 0 && angle == 0 => break,
            _ if paren == 0 && bracket == 0 && angle == 0 && b.is_ascii_whitespace() => break,
            _ => {},
         }
         i += 1;
      }
      if paren != 0 || bracket != 0 || angle != 0 {
         return Err("unclosed '(', '[', or '<' in selector".to_owned());
      }
      let seg = &input[start..i];
      let comb = if out.is_empty() {
         None
      } else {
         Some(pending.take().unwrap_or(Combinator::Descendant))
      };
      out.push((comb, seg));
      pending = None;
   }

   if pending.is_some() {
      return Err("dangling combinator at end of selector".to_owned());
   }
   Ok(out)
}

fn is_id_pattern_char(b: u8) -> bool {
   b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'*' | b'/' | b'@' | b'<' | b'{' | b'}')
}

fn is_type_name_char(b: u8) -> bool {
   b.is_ascii_alphanumeric() || matches!(b, b'_' | b'<' | b'>')
}

fn parse_child_pos(name: &str, arg: Option<&str>) -> Result<ChildPos, String> {
   match name {
      "first-child" => {
         if arg.is_some() {
            return Err(":first-child does not take arguments".to_owned());
         }
         Ok(ChildPos::Nth(1))
      },
      "last-child" => {
         if arg.is_some() {
            return Err(":last-child does not take arguments".to_owned());
         }
         Ok(ChildPos::NthLast(1))
      },
      "nth-child" | "nth-last-child" => {
         let raw = arg
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!(":{name}() requires an argument"))?;
         let is_last = name == "nth-last-child";
         if raw.eq_ignore_ascii_case("odd") {
            return Ok(if is_last {
               ChildPos::NthLastOdd
            } else {
               ChildPos::NthOdd
            });
         }
         if raw.eq_ignore_ascii_case("even") {
            return Ok(if is_last {
               ChildPos::NthLastEven
            } else {
               ChildPos::NthEven
            });
         }
         if raw.bytes().all(|b| b.is_ascii_digit()) {
            let n: u32 = raw
               .parse()
               .map_err(|_| format!("invalid :{name}({raw}) index"))?;
            if n == 0 {
               return Err(format!(":{name}(0) is invalid (indices are 1-based)"));
            }
            return Ok(if is_last {
               ChildPos::NthLast(n)
            } else {
               ChildPos::Nth(n)
            });
         }
         Err(format!(
            "unsupported :{name}({raw}) expression (only positive integer, odd, or even)"
         ))
      },
      _ => Err(format!("unsupported pseudo-class :{name}")),
   }
}

fn parse_not_inner(inner: &str) -> Result<Negation, String> {
   let s = inner.trim();
   if s.is_empty() {
      return Err("empty :not()".to_owned());
   }
   if s.contains(',') {
      return Err(":not() takes a single matcher; chain :not(#a):not(#b) instead".to_owned());
   }
   if s == "[id]" {
      return Ok(Negation::HasId);
   }
   if let Some(id_raw) = s.strip_prefix('#') {
      if id_raw.is_empty() || !id_raw.bytes().all(is_id_pattern_char) {
         return Err(format!("invalid ID pattern '#{id_raw}' inside :not()"));
      }
      return Ok(Negation::Id(IdPattern::new(id_raw.to_owned())));
   }
   if let Some(rest) = s.strip_prefix(':') {
      if rest.starts_with(':') {
         return Err("pseudo-elements are not allowed inside :not()".to_owned());
      }
      let (pname, parg) = split_pseudo_call(rest)?;
      let lower = pname.to_ascii_lowercase();
      if lower == "not" {
         return Err("nested :not() is not allowed".to_owned());
      }
      return Ok(Negation::ChildPos(parse_child_pos(&lower, parg)?));
   }
   Err(format!("unsupported matcher '{s}' inside :not()"))
}

fn split_pseudo_call(text: &str) -> Result<(&str, Option<&str>), String> {
   if let Some(open) = text.find('(') {
      let Some(rest) = text[open + 1..].strip_suffix(')') else {
         return Err(format!("unclosed '(' in :{text}"));
      };
      Ok((&text[..open], Some(rest)))
   } else {
      Ok((text, None))
   }
}

fn parse_pseudo_element(name: &str) -> Result<RuleTarget, String> {
   match name.to_ascii_lowercase().as_str() {
      "text" => Ok(RuleTarget::Text),
      "icon" => Ok(RuleTarget::Icon),
      "image" => Ok(RuleTarget::Image),
      "box" => Ok(RuleTarget::Box),
      "before" => Ok(RuleTarget::Before),
      "after" => Ok(RuleTarget::After),
      _ => Err(format!("unsupported pseudo-element ::{name}")),
   }
}

pub(super) fn parse_segment(
   part: &str,
   combinator: Option<Combinator>,
   is_last: bool,
) -> Result<(Segment, RuleTarget), String> {
   let bytes = part.as_bytes();
   if bytes.is_empty() {
      return Err("empty selector segment".to_owned());
   }
   if bytes[0] == b'.' {
      return Err(format!(
         "class selector '{part}' is not supported (no classes)"
      ));
   }

   let (mut kind, mut pos) = if bytes[0] == b'#' {
      let mut end = 1usize;
      while end < bytes.len() && is_id_pattern_char(bytes[end]) {
         end += 1;
      }
      let pat = &part[1..end];
      if pat.is_empty() {
         return Err("empty '#' ID selector".to_owned());
      }
      (SegmentKind::Id(IdPattern::new(pat.to_owned())), end)
   } else if bytes[0] == b'*' {
      (SegmentKind::Any, 1usize)
   } else if bytes[0].is_ascii_alphabetic() || bytes[0] == b'_' {
      parse_tag_or_type(part, is_last)?
   } else {
      return Err(format!("unexpected token at '{part}'"));
   };

   let mut positions = Vec::new();
   let mut negations = Vec::new();
   let mut hover = false;
   let mut pseudo_elem: Option<RuleTarget> = None;

   while pos < bytes.len() {
      if hover {
         return Err(":hover must appear at the very end of the selector".to_owned());
      }
      if pseudo_elem.is_some() {
         return Err("nothing may follow a pseudo-element".to_owned());
      }
      match bytes[pos] {
         b'#' => {
            return Err(format!(
               "ID cannot be combined with a tag in '{part}'; write the #id alone"
            ));
         },
         b'.' => {
            return Err(format!("class selector in '{part}' is not supported"));
         },
         b'[' => {
            let Some(rel_end) = part[pos..].find(']') else {
               return Err(format!("unclosed '[' in '{part}'"));
            };
            let attr = part[pos + 1..pos + rel_end].trim();
            if attr != "id" {
               return Err(format!("unsupported attribute selector '[{attr}]'"));
            }
            match &mut kind {
               SegmentKind::Div {
                  has_id: Some(false),
               } => {
                  return Err("conflicting [id] and :not([id]) on 'div'".to_owned());
               },
               SegmentKind::Div { has_id } => *has_id = Some(true),
               _ => return Err("[id] is only supported on 'div'".to_owned()),
            }
            pos += rel_end + 1;
         },
         b':' if bytes.get(pos + 1) == Some(&b':') => {
            if !is_last {
               return Err("pseudo-elements may only appear at the end of a selector".to_owned());
            }
            let pname = &part[pos + 2..];
            if pname.is_empty() || !pname.bytes().all(|b| b.is_ascii_alphabetic()) {
               return Err(format!("invalid pseudo-element '::{pname}'"));
            }
            pseudo_elem = Some(parse_pseudo_element(pname)?);
            pos = bytes.len();
         },
         b':' => {
            let next_pos = find_pseudo_end(part, pos + 1)?;
            let raw_pseudo = &part[pos + 1..next_pos];
            let (pname, parg) = split_pseudo_call(raw_pseudo)?;
            let lower = pname.to_ascii_lowercase();
            match lower.as_str() {
               "hover" => {
                  if parg.is_some() {
                     return Err(":hover does not take arguments".to_owned());
                  }
                  if !is_last {
                     return Err(":hover may only appear at the end of a selector".to_owned());
                  }
                  hover = true;
               },
               "not" => {
                  let inner = parg.ok_or_else(|| ":not() requires an argument".to_owned())?;
                  let neg = parse_not_inner(inner)?;
                  if matches!(neg, Negation::HasId) {
                     match &mut kind {
                        SegmentKind::Div { has_id: Some(true) } => {
                           return Err("conflicting [id] and :not([id]) on 'div'".to_owned());
                        },
                        SegmentKind::Div { has_id } => *has_id = Some(false),
                        _ => return Err(":not([id]) is only supported on 'div'".to_owned()),
                     }
                  } else {
                     negations.push(neg);
                  }
               },
               "first-child" | "last-child" | "nth-child" | "nth-last-child" => {
                  positions.push(parse_child_pos(&lower, parg)?);
               },
               "focus" | "active" => {
                  return Err(format!(
                     ":{lower} is not supported; :hover is the only state"
                  ));
               },
               _ => return Err(format!("unsupported pseudo-class :{pname}")),
            }
            pos = next_pos;
         },
         _ => return Err(format!("unexpected trailing syntax in '{part}'")),
      }
   }

   validate_segment(
      part,
      kind,
      positions,
      negations,
      combinator,
      is_last,
      hover,
      pseudo_elem,
   )
}

#[allow(clippy::too_many_arguments)]
fn validate_segment(
   part: &str,
   kind: SegmentKind,
   positions: Vec<ChildPos>,
   negations: Vec<Negation>,
   combinator: Option<Combinator>,
   is_last: bool,
   hover: bool,
   pseudo_elem: Option<RuleTarget>,
) -> Result<(Segment, RuleTarget), String> {
   if matches!(kind, SegmentKind::TypeName(_)) && is_last && pseudo_elem.is_none() {
      return Err(
         "a component type name cannot be the styled target (add '> div' or a child)".to_owned(),
      );
   }
   if matches!(kind, SegmentKind::Svg | SegmentKind::Node) && !is_last {
      return Err("svg and node can only appear at the end of a selector".to_owned());
   }
   if matches!(kind, SegmentKind::Svg | SegmentKind::Node)
      && (!positions.is_empty() || negations.iter().any(|n| matches!(n, Negation::ChildPos(_))))
   {
      return Err("svg and node do not have child-position pseudo-classes".to_owned());
   }
   if hover {
      if !matches!(kind, SegmentKind::Id(_)) {
         return Err(":hover is only supported on a container with an #id".to_owned());
      }
      if pseudo_elem.is_some() {
         return Err(":hover cannot be combined with a pseudo-element".to_owned());
      }
   }
   if let Some(pe) = pseudo_elem {
      if matches!(
         kind,
         SegmentKind::Svg | SegmentKind::Node | SegmentKind::TypeName(_)
      ) {
         return Err(format!("pseudo-element cannot be attached to '{part}'"));
      }
      return Ok((
         Segment {
            kind,
            positions,
            negations,
            combinator,
         },
         pe,
      ));
   }

   let target = match kind {
      SegmentKind::Svg => RuleTarget::Svg,
      SegmentKind::Node => RuleTarget::Node,
      _ if hover => RuleTarget::ContainerHover,
      _ => RuleTarget::Container,
   };
   Ok((
      Segment {
         kind,
         positions,
         negations,
         combinator,
      },
      target,
   ))
}

fn parse_tag_or_type(part: &str, is_last: bool) -> Result<(SegmentKind, usize), String> {
   let bytes = part.as_bytes();
   let mut end = 0usize;
   let mut has_path_sep = false;

   while end < bytes.len() {
      if is_type_name_char(bytes[end]) || bytes[end] == b'-' {
         end += 1;
      } else if bytes[end] == b':' && bytes.get(end + 1) == Some(&b':') {
         let after = &part[end + 2..];
         if !has_path_sep
            && is_lower_tag(&part[..end])
            && ((is_known_pseudo_prefix(after)
               && (is_last || after.bytes().all(|b| !b.is_ascii_uppercase())))
               || (is_last && !after.contains("::")))
         {
            break;
         }
         has_path_sep = true;
         end += 2;
      } else {
         break;
      }
   }

   let ident = &part[..end];
   if !has_path_sep {
      match ident {
         "div" => return Ok((SegmentKind::Div { has_id: None }, end)),
         "svg" => return Ok((SegmentKind::Svg, end)),
         "node" => return Ok((SegmentKind::Node, end)),
         "img" => return Err("img tag is not supported; use #id::image instead".to_owned()),
         _ => {},
      }
      if ident.starts_with(|c: char| c.is_ascii_uppercase()) {
         return Ok((SegmentKind::TypeName(ident.to_owned()), end));
      }
      return Err(format!(
         "unknown element '{ident}' (IDs must be written '#{ident}')"
      ));
   }

   if ident.ends_with("::") || ident.contains('-') {
      return Err(format!("invalid component type name '{ident}'"));
   }
   Ok((SegmentKind::TypeName(ident.to_owned()), end))
}

fn is_lower_tag(s: &str) -> bool {
   matches!(s, "div" | "svg" | "node")
}

fn is_known_pseudo_prefix(after: &str) -> bool {
   let lower = after.to_ascii_lowercase();
   matches!(
      lower.as_str(),
      "text" | "icon" | "image" | "box" | "before" | "after"
   )
}

fn find_pseudo_end(s: &str, start: usize) -> Result<usize, String> {
   let bytes = s.as_bytes();
   let mut i = start;
   let mut paren = 0usize;
   while i < bytes.len() {
      match bytes[i] {
         b'(' => paren += 1,
         b')' => {
            if paren == 0 {
               return Err(format!("unexpected ')' in '{s}'"));
            }
            paren -= 1;
            i += 1;
            if paren == 0 {
               return Ok(i);
            }
            continue;
         },
         b':' | b'[' | b'#' | b'.' if paren == 0 => return Ok(i),
         _ => {},
      }
      i += 1;
   }
   if paren != 0 {
      return Err(format!("unclosed '(' in '{s}'"));
   }
   Ok(i)
}
