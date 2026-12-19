//! Bounded bytecode compiler and backtracking VM for `TextReplace` regular expressions.

use std::collections::HashSet;
use std::sync::Arc;

use crate::regex_parser::{
    ClassItem, RegexAst, RegexFlags, RegexParser, MAX_REGEX_GROUPS, MAX_REGEX_STACK_DEPTH,
};
use crate::rules::{expand_regex_replacement, push_char_capped, MAX_TEXT_REPLACE_OUTPUT_BYTES};

pub(crate) const MAX_REGEX_STEPS: usize = 15_000;
const MAX_REGEX_OPS: usize = 2048;
const MAX_SLOT_COUNT: usize = (MAX_REGEX_GROUPS + 1) * 2;
const UNSET_SLOT: u32 = u32::MAX;

type Slots = [u32; MAX_SLOT_COUNT];

#[derive(Clone, Debug)]
enum RegexOp {
    Char(char),
    Dot,
    Class {
        negated: bool,
        items: Arc<[ClassItem]>,
    },
    AnchorStart,
    AnchorEnd,
    WordBoundary(bool),
    Save(usize),
    Jump(usize),
    Split(usize, usize),
    Match,
}

#[derive(Debug)]
pub(crate) struct CompiledRegex {
    ops: Vec<RegexOp>,
    flags: RegexFlags,
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// One-character case mapping; characters whose mapping is longer stay as they are.
fn single_case(c: char, mut mapped: impl Iterator<Item = char>) -> char {
    match (mapped.next(), mapped.next()) {
        (Some(single), None) => single,
        _ => c,
    }
}

fn case_variants(c: char) -> [char; 2] {
    [
        single_case(c, c.to_lowercase()),
        single_case(c, c.to_uppercase()),
    ]
}

fn chars_match(a: char, b: char, ignore_case: bool) -> bool {
    if a == b {
        return true;
    }
    ignore_case && {
        let (fa, fb) = (case_variants(a), case_variants(b));
        fa[0] == fb[0] || fa[1] == fb[1]
    }
}

fn class_item_matches(item: &ClassItem, c: char, ignore_case: bool) -> bool {
    match *item {
        ClassItem::Single(ch) => chars_match(c, ch, ignore_case),
        ClassItem::Range(lo, hi) => {
            (lo..=hi).contains(&c)
                || (ignore_case && case_variants(c).iter().any(|v| (lo..=hi).contains(v)))
        }
        ClassItem::Digit => c.is_ascii_digit(),
        ClassItem::NonDigit => !c.is_ascii_digit(),
        ClassItem::Word => is_word_char(c),
        ClassItem::NonWord => !is_word_char(c),
        ClassItem::Space => c.is_whitespace(),
        ClassItem::NonSpace => !c.is_whitespace(),
    }
}

fn push_regex_op(ops: &mut Vec<RegexOp>, op: RegexOp) -> Option<()> {
    if ops.len() >= MAX_REGEX_OPS {
        return None;
    }
    ops.push(op);
    Some(())
}

fn compile_ast(ast: &RegexAst, ops: &mut Vec<RegexOp>, compile_steps: &mut usize) -> Option<()> {
    *compile_steps = compile_steps.saturating_add(1);
    if *compile_steps > MAX_REGEX_OPS * 2 || ops.len() >= MAX_REGEX_OPS {
        return None;
    }
    match ast {
        RegexAst::Empty => Some(()),
        RegexAst::Literal(c) => push_regex_op(ops, RegexOp::Char(*c)),
        RegexAst::Dot => push_regex_op(ops, RegexOp::Dot),
        RegexAst::Class { negated, items } => push_regex_op(
            ops,
            RegexOp::Class {
                negated: *negated,
                items: Arc::clone(items),
            },
        ),
        RegexAst::AnchorStart => push_regex_op(ops, RegexOp::AnchorStart),
        RegexAst::AnchorEnd => push_regex_op(ops, RegexOp::AnchorEnd),
        RegexAst::WordBoundary(neg) => push_regex_op(ops, RegexOp::WordBoundary(*neg)),
        RegexAst::Seq(items) => {
            for item in items {
                compile_ast(item, ops, compile_steps)?;
            }
            Some(())
        }
        RegexAst::Group { index, inner } => {
            if let Some(idx) = index {
                push_regex_op(ops, RegexOp::Save(idx * 2))?;
                compile_ast(inner, ops, compile_steps)?;
                push_regex_op(ops, RegexOp::Save(idx * 2 + 1))?;
            } else {
                compile_ast(inner, ops, compile_steps)?;
            }
            Some(())
        }
        RegexAst::Alt(branches) => {
            let mut jump_ends = Vec::with_capacity(branches.len());
            for (i, branch) in branches.iter().enumerate() {
                if i + 1 < branches.len() {
                    let split_idx = ops.len();
                    push_regex_op(ops, RegexOp::Split(0, 0))?;
                    let left_start = ops.len();
                    compile_ast(branch, ops, compile_steps)?;
                    let jump_idx = ops.len();
                    push_regex_op(ops, RegexOp::Jump(0))?;
                    jump_ends.push(jump_idx);
                    let right_start = ops.len();
                    ops[split_idx] = RegexOp::Split(left_start, right_start);
                } else {
                    compile_ast(branch, ops, compile_steps)?;
                }
            }
            let end = ops.len();
            for j in jump_ends {
                ops[j] = RegexOp::Jump(end);
            }
            Some(())
        }
        RegexAst::Repeat {
            inner,
            min,
            max,
            lazy,
        } => {
            if *min > MAX_REGEX_OPS {
                return None;
            }
            for _ in 0..*min {
                if ops.len() >= MAX_REGEX_OPS {
                    return None;
                }
                compile_ast(inner, ops, compile_steps)?;
            }
            match max {
                None => {
                    if ops.len().saturating_add(2) > MAX_REGEX_OPS {
                        return None;
                    }
                    let split_idx = ops.len();
                    push_regex_op(ops, RegexOp::Split(0, 0))?;
                    let body_start = ops.len();
                    compile_ast(inner, ops, compile_steps)?;
                    push_regex_op(ops, RegexOp::Jump(split_idx))?;
                    let exit = ops.len();
                    ops[split_idx] = if *lazy {
                        RegexOp::Split(exit, body_start)
                    } else {
                        RegexOp::Split(body_start, exit)
                    };
                }
                Some(m) => {
                    let extra = m.saturating_sub(*min);
                    if extra > MAX_REGEX_OPS || ops.len().saturating_add(extra) > MAX_REGEX_OPS {
                        return None;
                    }
                    for _ in 0..extra {
                        if ops.len() >= MAX_REGEX_OPS {
                            return None;
                        }
                        let split_idx = ops.len();
                        push_regex_op(ops, RegexOp::Split(0, 0))?;
                        let body_start = ops.len();
                        compile_ast(inner, ops, compile_steps)?;
                        let exit = ops.len();
                        ops[split_idx] = if *lazy {
                            RegexOp::Split(exit, body_start)
                        } else {
                            RegexOp::Split(body_start, exit)
                        };
                    }
                }
            }
            Some(())
        }
    }
}

/// Splits a rule the way Vencord's `stringToRegex` does: an optional leading `/`,
/// the pattern, and `/flags` when everything after the last `/` is a JavaScript
/// flag letter. Without that suffix the whole rest is the pattern and flags are `g`.
pub(crate) fn split_regex_spec(spec: &str) -> (&str, Option<&str>) {
    let body = match spec.strip_prefix('/') {
        Some(rest) if !rest.is_empty() => rest,
        _ => spec,
    };
    match body.rfind('/') {
        Some(i) if i > 0 && body[i + 1..].chars().all(|c| "gimsuvy".contains(c)) => {
            (&body[..i], Some(&body[i + 1..]))
        }
        _ => (body, None),
    }
}

impl CompiledRegex {
    pub(crate) fn parse_spec(spec: &str) -> Option<Self> {
        let (pattern, flag_str) = split_regex_spec(spec);
        let flag_str = flag_str.unwrap_or("g");
        if flag_str.contains('u') && flag_str.contains('v') {
            return None;
        }
        let flags = RegexFlags {
            global: flag_str.contains('g'),
            ignore_case: flag_str.contains('i'),
            multiline: flag_str.contains('m'),
            dot_all: flag_str.contains('s'),
            sticky: flag_str.contains('y'),
        };

        let mut parser = RegexParser::new(pattern);
        let ast = parser.parse_alt(0)?;
        if parser.pos != parser.chars.len() {
            return None;
        }
        let mut ops = Vec::new();
        let mut compile_steps = 0usize;
        push_regex_op(&mut ops, RegexOp::Save(0))?;
        compile_ast(&ast, &mut ops, &mut compile_steps)?;
        push_regex_op(&mut ops, RegexOp::Save(1))?;
        push_regex_op(&mut ops, RegexOp::Match)?;

        Some(Self { ops, flags })
    }

    fn match_at(&self, chars: &[char], start_pos: usize, steps: &mut usize) -> Option<Slots> {
        let mut stack: Vec<(usize, usize, Slots)> =
            vec![(0, start_pos, [UNSET_SLOT; MAX_SLOT_COUNT])];
        let mut visited: HashSet<(usize, usize)> = HashSet::new();

        while let Some((mut pc, mut pos, mut slots)) = stack.pop() {
            loop {
                *steps = steps.saturating_add(1);
                if *steps > MAX_REGEX_STEPS {
                    return None;
                }
                let Some(op) = self.ops.get(pc) else {
                    break;
                };
                match op {
                    RegexOp::Char(expected) => {
                        if let Some(&actual) = chars.get(pos) {
                            if chars_match(actual, *expected, self.flags.ignore_case) {
                                pos += 1;
                                pc += 1;
                                continue;
                            }
                        }
                        break;
                    }
                    RegexOp::Dot => {
                        if let Some(&actual) = chars.get(pos) {
                            if self.flags.dot_all || actual != '\n' {
                                pos += 1;
                                pc += 1;
                                continue;
                            }
                        }
                        break;
                    }
                    RegexOp::Class { negated, items } => {
                        if let Some(&actual) = chars.get(pos) {
                            let hit = items
                                .iter()
                                .any(|it| class_item_matches(it, actual, self.flags.ignore_case));
                            if hit != *negated {
                                pos += 1;
                                pc += 1;
                                continue;
                            }
                        }
                        break;
                    }
                    RegexOp::AnchorStart => {
                        let ok = pos == 0
                            || (self.flags.multiline
                                && pos > 0
                                && chars.get(pos - 1) == Some(&'\n'));
                        if ok {
                            pc += 1;
                            continue;
                        }
                        break;
                    }
                    RegexOp::AnchorEnd => {
                        let ok = pos == chars.len()
                            || (self.flags.multiline && chars.get(pos) == Some(&'\n'));
                        if ok {
                            pc += 1;
                            continue;
                        }
                        break;
                    }
                    RegexOp::WordBoundary(negated) => {
                        let prev_word =
                            pos > 0 && chars.get(pos - 1).copied().is_some_and(is_word_char);
                        let next_word = chars.get(pos).copied().is_some_and(is_word_char);
                        if (prev_word != next_word) != *negated {
                            pc += 1;
                            continue;
                        }
                        break;
                    }
                    RegexOp::Save(slot) => {
                        if *slot < slots.len() {
                            slots[*slot] = u32::try_from(pos).unwrap_or(UNSET_SLOT);
                        }
                        pc += 1;
                    }
                    RegexOp::Jump(target) => {
                        // Loop targets are always `Split`, where `visited` memoizes `(pc, pos)`.
                        pc = *target;
                    }
                    RegexOp::Split(first, second) => {
                        // Without backreferences or lookarounds, reachability from `(pc, pos)` is pure.
                        if !visited.insert((pc, pos)) {
                            break;
                        }
                        if stack.len() >= MAX_REGEX_STACK_DEPTH {
                            return None;
                        }
                        // Push fallback (`second`) first so LIFO stack explores `first` first.
                        stack.push((*second, pos, slots));
                        pc = *first;
                    }
                    RegexOp::Match => return Some(slots),
                }
            }
        }
        None
    }

    #[cfg(test)]
    pub(crate) fn replace_in(
        &self,
        input: &str,
        replacement: &str,
        protected: &[(usize, usize)],
    ) -> String {
        let mut total_steps = 0usize;
        self.replace_in_with_budget(input, replacement, protected, &mut total_steps)
    }

    /// Replaces matches using a caller-owned step budget shared across chunks and rules.
    pub(crate) fn replace_in_with_budget(
        &self,
        input: &str,
        replacement: &str,
        protected: &[(usize, usize)],
        total_steps: &mut usize,
    ) -> String {
        let chars: Vec<char> = input.chars().collect();
        let offsets: Vec<usize> = input
            .char_indices()
            .map(|(i, _)| i)
            .chain([input.len()])
            .collect();
        let allowed = |start: usize, end: usize| {
            let (b0, b1) = (offsets[start], offsets[end]);
            !protected.iter().any(|&(p0, p1)| {
                if b0 == b1 {
                    p0 < b0 && b0 < p1
                } else {
                    b0 < p1 && p0 < b1
                }
            })
        };
        let mut out = String::with_capacity(input.len().min(MAX_TEXT_REPLACE_OUTPUT_BYTES));
        let mut pos = 0usize;
        let mut replaced_any = false;

        while pos <= chars.len() && out.len() < MAX_TEXT_REPLACE_OUTPUT_BYTES {
            if (replaced_any && !self.flags.global) || *total_steps > MAX_REGEX_STEPS {
                for &c in &chars[pos..] {
                    if !push_char_capped(&mut out, c, MAX_TEXT_REPLACE_OUTPUT_BYTES) {
                        break;
                    }
                }
                break;
            }
            let found = self
                .match_at(&chars, pos, total_steps)
                .map(|slots| {
                    let slot_opt = |i: usize| (slots[i] != UNSET_SLOT).then_some(slots[i] as usize);
                    let m_start = slot_opt(0).unwrap_or(pos);
                    let m_end = slot_opt(1).unwrap_or(pos);
                    (slots, m_start, m_end.clamp(m_start, chars.len()))
                })
                .filter(|&(_, m_start, m_end)| allowed(m_start, m_end));
            if found.is_none() && self.flags.sticky {
                for &c in &chars[pos..] {
                    if !push_char_capped(&mut out, c, MAX_TEXT_REPLACE_OUTPUT_BYTES) {
                        break;
                    }
                }
                break;
            }
            if let Some((slots, m_start, m_end)) = found {
                let opt_slots: [Option<usize>; MAX_SLOT_COUNT] =
                    slots.map(|v| (v != UNSET_SLOT).then_some(v as usize));
                expand_regex_replacement(
                    replacement,
                    &chars,
                    &opt_slots,
                    &mut out,
                    MAX_TEXT_REPLACE_OUTPUT_BYTES,
                );
                replaced_any = true;
                if m_end > m_start {
                    pos = m_end;
                } else {
                    if let Some(&c) = chars.get(pos) {
                        let _ = push_char_capped(&mut out, c, MAX_TEXT_REPLACE_OUTPUT_BYTES);
                    }
                    pos += 1;
                }
            } else if *total_steps > MAX_REGEX_STEPS {
                for &c in &chars[pos..] {
                    if !push_char_capped(&mut out, c, MAX_TEXT_REPLACE_OUTPUT_BYTES) {
                        break;
                    }
                }
                break;
            } else if let Some(&c) = chars.get(pos) {
                let _ = push_char_capped(&mut out, c, MAX_TEXT_REPLACE_OUTPUT_BYTES);
                pos += 1;
            } else {
                break;
            }
        }
        out
    }
}
