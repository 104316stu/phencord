//! System clipboard writes through Discord's own GPUI clipboard pipeline (`e.1`).

use super::{app, jobs};

/// Copies `text` to the system clipboard via `ClipboardItem::new_string` ->
/// `App::write_to_clipboard` -> `Task::detach`.
pub(crate) fn copy_text(text: &str) {
    let Some(addrs) = app::addrs() else {
        log::warn!("actions: copy_text skipped (scanner addresses not initialized)");
        return;
    };
    if !addrs.has_update_wrapper()
        || addrs.clipboard_new_string.is_none()
        || addrs.write_to_clipboard.is_none()
        || addrs.task_detach.is_none()
        || addrs.alloc.is_none()
    {
        log::warn!("actions: copy_text skipped (missing scanner addresses)");
        return;
    }
    let owned = text.to_owned();
    let _ = jobs::enqueue(Box::new(move || {
        app::with_app_update(|app_ptr, a| {
            #[cfg(test)]
            if super::tests::record_action_call("copy_text", &owned) {
                return;
            }
            let (Some(new_str_fn), Some(write_fn), Some(detach_fn), Some(loc)) = (
                a.clipboard_new_string,
                a.write_to_clipboard,
                a.task_detach,
                a.location,
            ) else {
                return;
            };
            // SAFETY: Running on UI thread inside App update wrapper. `dstr` is allocated with
            // Discord's allocator and moved into `ClipboardItem`, which is moved into `Task`,
            // which `detach` spawns on GPUI's foreground executor.
            unsafe {
                let Some(dstr) = app::discord_string_from_str(a, &owned) else {
                    log::warn!("actions: copy_text skipped (Discord allocator returned null)");
                    return;
                };
                let mut item = [0u8; 0x80];
                app::call_sret_1(new_str_fn, item.as_mut_ptr(), (&raw const dstr) as usize);

                let mut task = [0u8; 0x20];
                app::call_sret_2(write_fn, task.as_mut_ptr(), app_ptr, item.as_ptr() as usize);

                let detach: unsafe extern "C" fn(*const u8, usize, usize) =
                    std::mem::transmute(detach_fn);
                detach(task.as_ptr(), app_ptr, loc);
            }
        });
    }));
}
