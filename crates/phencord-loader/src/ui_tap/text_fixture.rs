//! Safe test fixture that constructs a live `UiText` over fake GPUI text-model and `Interactivity`
//! buffers so `#[forbid(unsafe_code)]` plugins can unit-test `on_ui_text` end-to-end.

use std::ptr;

use super::raw::IdPath;
use super::text::{TextContext, UiText};
use super::TapSyms;

const MODEL_RUNS_PTR_OFF: usize = 0xd8;
const MODEL_RUNS_LEN_OFF: usize = 0xe0;
const MODEL_TEXT_OFF: usize = 0xe8;
const RUN_SIZE: usize = 0x90;

unsafe extern "C" fn no_interactivity(_: *mut u8) -> *mut u8 {
    ptr::null_mut()
}

static TEST_SYMS: TapSyms = TapSyms {
    div_layout: 0,
    text_model: None,
    div_interactivity: no_interactivity,
    element_id_off: 0,
    style_off: 0,
    automation_id_off: Some(0x28),
    display_off: None,
};

fn static_shared(s: &str) -> [u64; 3] {
    [0x18u64, s.as_ptr() as u64, s.len() as u64]
}

fn make_interactivity(name: Option<&str>, label: Option<&str>) -> [u8; 0x60] {
    let mut buf = [0u8; 0x60];
    buf[0] = 0xff;
    buf[0x28] = 0xff;
    buf[0x40] = 0xff;
    if let Some(n) = name {
        let ss = static_shared(n);
        // SAFETY: `buf` is 0x60 bytes; writes `ElementId::Name` (`tag = 2`, `SharedString` at +8).
        unsafe {
            let words = buf.as_mut_ptr().cast::<u64>();
            words.write_unaligned(2);
            for (k, w) in ss.into_iter().enumerate() {
                words.add(1 + k).write_unaligned(w);
            }
        }
    }
    if let Some(l) = label {
        let ss = static_shared(l);
        // SAFETY: `buf` is 0x60 bytes; writes `SharedString` at `+0x40` (`automation_id_off + 0x18`).
        unsafe {
            let words = buf.as_mut_ptr().add(0x40).cast::<u64>();
            for (k, w) in ss.into_iter().enumerate() {
                words.add(k).write_unaligned(w);
            }
        }
    }
    buf
}

/// Runs `f` with a synthetic `UiText` carrying `text`, `path` entries as `(id_name, optional_number)`,
/// nearest-first ancestor `divs` as `(id_name, label)`, and `ctx`. Returns the resulting HSLA colour
/// written to the single `TextRun` (initialized to `[0.0; 4]`).
pub(crate) fn with_test_ui_text(
    text: &str,
    path: &[(Option<&str>, Option<u64>)],
    divs: &[(Option<&str>, Option<&str>)],
    ctx: TextContext,
    f: impl FnOnce(&mut UiText<'_>),
) -> [f32; 4] {
    let mut run = [0u8; RUN_SIZE];
    let mut model = [0u8; 0x100];
    let run_ptr = run.as_mut_ptr() as usize;
    model[MODEL_RUNS_PTR_OFF..MODEL_RUNS_PTR_OFF + 8].copy_from_slice(&run_ptr.to_ne_bytes());
    model[MODEL_RUNS_LEN_OFF..MODEL_RUNS_LEN_OFF + 8].copy_from_slice(&1usize.to_ne_bytes());
    let ss = static_shared(text);
    for (k, w) in ss.into_iter().enumerate() {
        let at = MODEL_TEXT_OFF + k * 8;
        model[at..at + 8].copy_from_slice(&w.to_ne_bytes());
    }

    let mut path_buf = vec![0u64; 2 + path.len() * 5];
    for (idx, &(name, num)) in path.iter().enumerate() {
        let at = 2 + idx * 5;
        if let Some(n) = name {
            let s = static_shared(n);
            if let Some(id_num) = num {
                path_buf[at] = 5; // NamedInteger
                path_buf[at + 1] = id_num;
                path_buf[at + 2..at + 5].copy_from_slice(&s);
            } else {
                path_buf[at] = 2; // Name
                path_buf[at + 1..at + 4].copy_from_slice(&s);
            }
        }
    }
    let gid = [path_buf.as_ptr() as u64, path.len() as u64];
    // SAFETY: `gid` points to a valid `Arc<[ElementId]>` over `path_buf`, live across `f`.
    let id_path = (!path.is_empty()).then(|| unsafe { IdPath::read(gid.as_ptr().cast()) }).flatten();

    let mut inter_bufs: Vec<[u8; 0x60]> = divs
        .iter()
        .map(|&(name, label)| make_interactivity(name, label))
        .collect();
    let inter_ptrs: Vec<*mut u8> = inter_bufs.iter_mut().map(|b| b.as_mut_ptr()).collect();

    // SAFETY: `model`, `run`, `path_buf`, and `inter_bufs` outlive `ui_text` and `f`.
    let mut ui_text = unsafe { UiText::new(model.as_mut_ptr(), &TEST_SYMS, &inter_ptrs, id_path, ctx) };
    f(&mut ui_text);

    // SAFETY: `run` starts with a `[f32; 4]` HSLA colour at offset 0.
    unsafe { run.as_ptr().cast::<[f32; 4]>().read_unaligned() }
}
