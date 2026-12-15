//! [`UiText`]: a text Discord just prepared for layout, as `on_ui_text` sees it.

use std::marker::PhantomData;

use crate::plugins::api::{UiColor, UiTarget};

use super::alloc::{drop_shared_string, owned_shared_string};
use super::node::Ancestors;
use super::raw::{shared_str, IdPath};
use super::TapSyms;

/// Text model (`UiTapSigs::text_model_rva`): the runs `Vec<TextRun>` (`cap`, `ptr`, `len`) and the
/// text. `locate_ui_tap` checks these stores before it reports the builder.
const MODEL_RUNS_PTR_OFF: usize = 0xd8;
const MODEL_RUNS_LEN_OFF: usize = 0xe0;
const MODEL_TEXT_OFF: usize = 0xe8;
/// `TextRun`: colour (`Hsla`) at 0, byte length at 0x40.
const RUN_SIZE: usize = 0x90;
const RUN_COLOR_OFF: usize = 0;
const RUN_LEN_OFF: usize = 0x40;
/// Runs Phencord rewrites at most; real texts have a handful.
const MAX_RUNS: usize = 4096;

/// Per-frame layout context of the `Div` immediately enclosing a [`UiText`], captured from the
/// `Div` stack without re-walking siblings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextContext {
    /// 1-based ordinal of the enclosing `Div` among its parent `Div`'s laid-out `Div` children.
    pub div_ordinal: u32,
    /// 1-based ordinal of this text among texts laid out directly inside its enclosing `Div`.
    pub text_ordinal: u32,
    /// Whether the enclosing `Div` matched the reply-bar author slot under `el#BODY` (also set on
    /// 5-child slash-command invokers under `executed-command-line-*`, so callers pair it with the
    /// reply-bar path `…/{}/reveal/el/el`).
    pub is_reply_author: bool,
    /// Byte length of the `member-avatar-*` label seen inside the enclosing `member` `Div`
    /// (`0` if none was seen).
    pub member_avatar_label_len: usize,
}

/// A text right before Discord lays it out. Valid only inside `on_ui_text`. Every change applies
/// at once, so the next plugin sees it.
pub struct UiText<'a> {
    model: *mut u8,
    ancestors: Ancestors<'a>,
    context: TextContext,
    _frame: PhantomData<&'a mut u8>,
}

// Plugin API: not every part has a consumer plugin yet.
#[allow(dead_code)]
impl<'a> UiText<'a> {
    /// # Safety
    /// `model` must be a text model the original builder just filled, used by nobody else for
    /// `'a`, `ancestors` live `Interactivity`s of the `Div`s around it and `path` the live id path
    /// of the nearest of them with an id.
    pub(super) unsafe fn new(
        model: *mut u8,
        syms: &'static TapSyms,
        ancestors: &'a [*mut u8],
        path: Option<IdPath>,
        context: TextContext,
    ) -> Self {
        Self {
            model,
            // SAFETY: forwarded contract.
            ancestors: unsafe { Ancestors::new(ancestors, path, syms) },
            context,
            _frame: PhantomData,
        }
    }

    pub fn text(&self) -> &str {
        // SAFETY: `model` holds an initialised text (see `new`).
        unsafe { shared_str(self.model.add(MODEL_TEXT_OFF)) }.unwrap_or("")
    }

    /// Number of the nearest enclosing element whose id is called `id_name`, for example the
    /// message id from `msg`.
    pub fn ancestor_number(&self, id_name: &str) -> Option<u64> {
        self.ancestors.number(id_name)
    }

    /// Accessibility label of the nearest enclosing element whose id is called `id_name`.
    pub fn ancestor_label(&self, id_name: &str) -> Option<&str> {
        self.ancestors.label(id_name)
    }

    /// Whether an enclosing element is picked by `target`.
    pub fn has_ancestor(&self, target: UiTarget) -> bool {
        self.ancestors.any(target)
    }

    /// Id name of the nearest enclosing element with an id, `member` for a text right inside
    /// `member#<user id>`.
    pub fn nearest_id(&self) -> Option<&str> {
        self.ancestors.nearest_id()
    }

    /// Element id names along the nearest enclosing id path, from root to nearest (`None` for
    /// unnamed ids such as `view:…`).
    pub fn id_path(
        &self,
    ) -> impl DoubleEndedIterator<Item = Option<&str>> + ExactSizeIterator + '_ {
        self.ancestors.id_path()
    }

    /// Enclosing `Div` frames from nearest to outermost as `(id_name, label)`. Lazy: reads
    /// `Interactivity` pointers only as iterated.
    pub fn ancestor_divs(&self) -> impl Iterator<Item = (Option<&str>, Option<&str>)> + '_ {
        self.ancestors.div_chain()
    }

    /// Layout context captured from the `Div` stack for this text.
    pub fn context(&self) -> TextContext {
        self.context
    }

    /// Whether the whole text is drawn in the theme's plain text colours, as Discord draws a name
    /// without a role colour.
    pub fn has_plain_color(&self) -> bool {
        self.drawn_in(&crate::theme_hook::plain_text_colors())
    }

    /// Whether every run is drawn in one of `colors`.
    fn drawn_in(&self, colors: &[[f32; 4]]) -> bool {
        let Some((ptr, n)) = self.runs() else {
            return false;
        };
        (0..n).all(|i| {
            // SAFETY: `ptr` points at `n` initialised `TextRun`s.
            let have = unsafe {
                ptr.add(i * RUN_SIZE + RUN_COLOR_OFF)
                    .cast::<[f32; 4]>()
                    .read_unaligned()
            };
            colors.iter().any(|&c| same_color(have, c))
        })
    }

    fn runs(&self) -> Option<(*mut u8, usize)> {
        // SAFETY: `model` is an initialised model (see `new`).
        let (ptr, len) = unsafe {
            (
                self.model
                    .add(MODEL_RUNS_PTR_OFF)
                    .cast::<*mut u8>()
                    .read_unaligned(),
                self.model
                    .add(MODEL_RUNS_LEN_OFF)
                    .cast::<usize>()
                    .read_unaligned(),
            )
        };
        (!ptr.is_null() && (1..=MAX_RUNS).contains(&len)).then_some((ptr, len))
    }

    fn run_lens(&self) -> Option<Vec<usize>> {
        let (ptr, n) = self.runs()?;
        // SAFETY: `ptr` points at `n` initialised `TextRun`s.
        Some(
            (0..n)
                .map(|i| unsafe {
                    ptr.add(i * RUN_SIZE + RUN_LEN_OFF)
                        .cast::<usize>()
                        .read_unaligned()
                })
                .collect(),
        )
    }

    /// Replaces text and run lengths together; the runs must cover the new text exactly.
    fn replace(&mut self, text: &str, lens: &[usize]) -> bool {
        let Some((ptr, n)) = self.runs() else {
            return false;
        };
        if lens.len() != n || lens.iter().sum::<usize>() != text.len() {
            return false;
        }
        let Some(ss) = owned_shared_string(text) else {
            return false;
        };
        // SAFETY: the model owns its text and its `n` runs; the old text is dropped exactly once
        // and replaced by one Discord's allocator owns.
        unsafe {
            let slot = self.model.add(MODEL_TEXT_OFF);
            drop_shared_string(slot);
            slot.cast::<crate::gpui::SharedString>().write_unaligned(ss);
            for (i, len) in lens.iter().enumerate() {
                ptr.add(i * RUN_SIZE + RUN_LEN_OFF)
                    .cast::<usize>()
                    .write_unaligned(*len);
            }
        }
        true
    }

    /// Replaces the whole text. With several differently styled runs the styles are spread over
    /// the new text in proportion; returns `false` (and changes nothing) when that is impossible.
    pub fn set_text(&mut self, text: &str) -> bool {
        let Some(lens) = self.run_lens() else {
            return false;
        };
        if lens.iter().sum::<usize>() != self.text().len() {
            return false;
        }
        match spread_runs(&lens, text) {
            Some(new) => self.replace(text, &new),
            None => false,
        }
    }

    /// Adds text at the end, in the style of the last run.
    pub fn append(&mut self, suffix: &str) -> bool {
        let Some(mut lens) = self.run_lens() else {
            return false;
        };
        let joined = format!("{}{suffix}", self.text());
        if let Some(last) = lens.last_mut() {
            *last += suffix.len();
        }
        self.replace(&joined, &lens)
    }

    /// Adds text at the start, in the style of the first run.
    pub fn prepend(&mut self, prefix: &str) -> bool {
        let Some(mut lens) = self.run_lens() else {
            return false;
        };
        let joined = format!("{prefix}{}", self.text());
        lens[0] += prefix.len();
        self.replace(&joined, &lens)
    }

    /// Colours the whole text.
    pub fn set_color(&mut self, color: UiColor) -> bool {
        let Some((ptr, n)) = self.runs() else {
            return false;
        };
        let hsla = crate::gpui::ui_color(color);
        for i in 0..n {
            // SAFETY: `ptr` points at `n` initialised `TextRun`s owned by the model.
            unsafe {
                ptr.add(i * RUN_SIZE + RUN_COLOR_OFF)
                    .cast::<[f32; 4]>()
                    .write_unaligned(hsla);
            }
        }
        true
    }
}

/// New run lengths for `text` that keep the old proportions, every run at least one character and
/// every boundary on a character boundary.
fn spread_runs(old: &[usize], text: &str) -> Option<Vec<usize>> {
    let total: usize = old.iter().sum();
    match old.len() {
        0 => return None,
        1 => return Some(vec![text.len()]),
        _ if total == 0 => return None,
        _ => {}
    }
    let mut out = Vec::with_capacity(old.len());
    let (mut prev, mut cum) = (0usize, 0usize);
    for (i, len) in old.iter().enumerate() {
        cum += len;
        let end = if i + 1 == old.len() {
            text.len()
        } else {
            let mut cut = (cum as u128 * text.len() as u128 / total as u128) as usize;
            cut = cut.max(next_char(text, prev)?);
            while !text.is_char_boundary(cut) {
                cut += 1;
            }
            cut
        };
        if end <= prev || end > text.len() {
            return None;
        }
        out.push(end - prev);
        prev = end;
    }
    Some(out)
}

/// Colours equal up to rounding; the hue does not count for greys.
fn same_color(a: [f32; 4], b: [f32; 4]) -> bool {
    const EPS: f32 = 0.002;
    let close = |x: f32, y: f32| (x - y).abs() <= EPS;
    let hue = close(a[0], b[0]) || (a[0] - b[0]).abs() >= 1.0 - EPS || (a[1] <= EPS && b[1] <= EPS);
    hue && close(a[1], b[1]) && close(a[2], b[2]) && close(a[3], b[3])
}

/// The first character boundary after `at`, if `at` is not the end.
fn next_char(text: &str, at: usize) -> Option<usize> {
    text.get(at..)?.chars().next().map(|c| at + c.len_utf8())
}

#[cfg(test)]
mod tests {
    use super::{same_color, spread_runs, TextContext, UiText};
    use super::{MODEL_RUNS_LEN_OFF, MODEL_RUNS_PTR_OFF, RUN_COLOR_OFF, RUN_SIZE};
    use crate::ui_tap::TapSyms;

    unsafe extern "C" fn no_interactivity(_: *mut u8) -> *mut u8 {
        std::ptr::null_mut()
    }

    static SYMS: TapSyms = TapSyms {
        div_layout: 0,
        text_model: None,
        div_interactivity: no_interactivity,
        element_id_off: 0,
        style_off: 0,
        automation_id_off: None,
        display_off: None,
    };

    /// `drawn_in(plain)` over a model whose runs are drawn in `runs`.
    fn runs_in(runs: &[[f32; 4]], plain: &[[f32; 4]]) -> bool {
        let mut buf = vec![0u8; RUN_SIZE * runs.len()];
        for (i, c) in runs.iter().enumerate() {
            let at = i * RUN_SIZE + RUN_COLOR_OFF;
            for (k, part) in c.iter().enumerate() {
                buf[at + k * 4..at + k * 4 + 4].copy_from_slice(&part.to_ne_bytes());
            }
        }
        let mut model = vec![0u8; 0x100];
        let ptr = buf.as_mut_ptr() as usize;
        model[MODEL_RUNS_PTR_OFF..MODEL_RUNS_PTR_OFF + 8].copy_from_slice(&ptr.to_ne_bytes());
        model[MODEL_RUNS_LEN_OFF..MODEL_RUNS_LEN_OFF + 8]
            .copy_from_slice(&runs.len().to_ne_bytes());
        // SAFETY: `model` holds `runs.len()` runs at `buf`, both live through the call, and
        // there is nothing around the text.
        let text = unsafe { UiText::new(model.as_mut_ptr(), &SYMS, &[], None, TextContext::default()) };
        text.drawn_in(plain)
    }

    #[test]
    fn a_text_is_plain_only_when_every_run_has_a_plain_colour() {
        let (white, grey) = ([0.0, 0.0, 1.0, 1.0], [0.6458, 0.0408, 0.6157, 1.0]);
        let role = [0.0156, 0.7808, 0.5706, 1.0];
        let plain = [white, grey];
        assert!(runs_in(&[white], &plain));
        assert!(runs_in(&[grey, white], &plain));
        assert!(!runs_in(&[role], &plain));
        assert!(!runs_in(&[white, role], &plain));
        assert!(!runs_in(&[role, grey], &plain));
        assert!(!runs_in(&[], &plain));
        // Before Discord read its theme nothing is plain.
        assert!(!runs_in(&[white], &[]));
    }

    #[test]
    fn colours_match_up_to_rounding() {
        let grey = [0.667, 0.043, 0.955, 1.0];
        assert!(same_color(grey, [0.6671, 0.0431, 0.9549, 1.0]));
        assert!(same_color([0.0, 0.0, 0.5, 1.0], [0.7, 0.001, 0.5, 1.0]));
        assert!(same_color([0.0005, 0.6, 0.5, 1.0], [0.9995, 0.6, 0.5, 1.0]));
        assert!(!same_color(grey, [0.404, 0.632, 0.490, 1.0]));
        assert!(!same_color(grey, [0.667, 0.043, 0.955, 0.5]));
        assert!(!same_color([0.2, 0.6, 0.5, 1.0], [0.25, 0.6, 0.5, 1.0]));
        assert!(!same_color([0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 0.0, 1.0]));
        assert!(!same_color(grey, [0.667, 0.8, 0.955, 1.0]));
    }

    #[test]
    fn single_run_takes_the_whole_text() {
        assert_eq!(spread_runs(&[5], "longer text"), Some(vec![11]));
        assert_eq!(spread_runs(&[5], ""), Some(vec![0]));
    }

    #[test]
    fn several_runs_keep_proportions_on_char_boundaries() {
        assert_eq!(spread_runs(&[2, 2], "abcdef"), Some(vec![3, 3]));
        let lens = spread_runs(&[1, 3], "привет").unwrap();
        assert_eq!(lens.iter().sum::<usize>(), "привет".len());
        let mut at = 0;
        for len in &lens {
            assert!(*len > 0);
            at += len;
            assert!("привет".is_char_boundary(at));
        }
    }

    #[test]
    fn refuses_when_runs_cannot_each_get_a_character() {
        assert_eq!(spread_runs(&[1, 1, 1], "ab"), None);
        assert_eq!(spread_runs(&[], "ab"), None);
        assert_eq!(spread_runs(&[0, 0], "ab"), None);
    }

    #[test]
    fn id_path_yields_names_and_preserves_unnamed_entries_in_both_directions() {
        let shared = |s: &str| [0x18u64, s.as_ptr() as u64, s.len() as u64];
        // `ArcInner<[ElementId]>`: 2 count words + 4 ElementIds (5 words each):
        // `{}/reveal#1`, `el#1`, `view:5v719` (tag 0 -> None), `el#2`.
        let mut inner = [0u64; 2 + 4 * 5];
        let set_named_int = |buf: &mut [u64], idx: usize, name: &str, num: u64| {
            let at = 2 + idx * 5;
            buf[at] = 5;
            buf[at + 1] = num;
            buf[at + 2..at + 5].copy_from_slice(&shared(name));
        };
        set_named_int(&mut inner, 0, "{}/reveal", 1);
        set_named_int(&mut inner, 1, "el", 1);
        // Entry 2 stays tag 0 (`View`), which `id_path` must keep as `None`.
        set_named_int(&mut inner, 3, "el", 2);
        let gid = [inner.as_ptr() as u64, 4];
        let mut model = [0u8; 0x100];
        // SAFETY: `gid` points to a valid `Arc<[ElementId]>` over `inner`, live through the test.
        let path = unsafe { crate::ui_tap::raw::IdPath::read(gid.as_ptr().cast()) };
        // SAFETY: `model` is a live buffer; `id_path` only reads `path`.
        let text = unsafe { UiText::new(model.as_mut_ptr(), &SYMS, &[], path, TextContext::default()) };
        let expected = [Some("{}/reveal"), Some("el"), None, Some("el")];
        assert_eq!(text.id_path().len(), 4);
        assert_eq!(text.id_path().collect::<Vec<_>>(), expected);
        assert_eq!(
            text.id_path().rev().collect::<Vec<_>>(),
            expected.into_iter().rev().collect::<Vec<_>>()
        );
        // SAFETY: `model` is a live buffer and there is no id path.
        let empty = unsafe { UiText::new(model.as_mut_ptr(), &SYMS, &[], None, TextContext::default()) };
        assert_eq!(empty.id_path().len(), 0);
        assert_eq!(empty.id_path().next_back(), None);
    }

    #[test]
    fn ancestor_divs_yields_id_names_and_labels_nearest_first() {
        static LABEL_SYMS: TapSyms = TapSyms {
            div_layout: 0,
            text_model: None,
            div_interactivity: no_interactivity,
            element_id_off: 0,
            style_off: 0,
            automation_id_off: Some(0x28),
            display_off: None,
        };
        let shared = |s: &str| [0x18u64, s.as_ptr() as u64, s.len() as u64];
        let make_inter = |name: Option<&str>, label: Option<&str>| {
            let mut buf = [0u8; 0x60];
            buf[0] = 0xff; // Option<ElementId>::None
            buf[0x28] = 0xff; // automation None
            buf[0x40] = 0xff; // label None
            if let Some(n) = name {
                let words = buf.as_mut_ptr().cast::<u64>();
                // SAFETY: `buf` is 0x60 bytes, writing 40-byte NamedInteger at 0.
                unsafe {
                    words.write_unaligned(5);
                    words.add(1).write_unaligned(42);
                    let ss = shared(n);
                    for (k, w) in ss.into_iter().enumerate() {
                        words.add(2 + k).write_unaligned(w);
                    }
                }
            }
            if let Some(l) = label {
                let ss = shared(l);
                // SAFETY: `buf` is 0x60 bytes, writing 24-byte SharedString at 0x40.
                unsafe {
                    let words = buf.as_mut_ptr().add(0x40).cast::<u64>();
                    for (k, w) in ss.into_iter().enumerate() {
                        words.add(k).write_unaligned(w);
                    }
                }
            }
            buf
        };
        let mut inner_unnamed = make_inter(None, None);
        let mut el_named = make_inter(Some("el"), Some("Bob"));
        let mut body_el = make_inter(Some("el"), None);
        let inters = [
            inner_unnamed.as_mut_ptr(),
            el_named.as_mut_ptr(),
            body_el.as_mut_ptr(),
        ];
        let mut model = [0u8; 0x100];
        // SAFETY: `model` and `inters` are live valid buffers for the call.
        let text = unsafe {
            UiText::new(
                model.as_mut_ptr(),
                &LABEL_SYMS,
                &inters,
                None,
                TextContext::default(),
            )
        };
        assert_eq!(
            text.ancestor_divs().collect::<Vec<_>>(),
            vec![(None, None), (Some("el"), Some("Bob")), (Some("el"), None)]
        );
    }
}
