//! Windows named-pipe transport with bounded connect, overlapped I/O deadlines, and `CancelIoEx`.
//!
//! All Win32 FFI for local Discord RPC lives in this small private module so the rest of `rpc_ipc`
//! remains `#![forbid(unsafe_code)]`.

use std::ffi::c_void;
use std::io::{self, ErrorKind};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;

const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_BROKEN_PIPE: i32 = 109;
const ERROR_PIPE_BUSY: i32 = 231;
const ERROR_NO_DATA: i32 = 232;
const ERROR_PIPE_NOT_CONNECTED: i32 = 233;
const ERROR_OPERATION_ABORTED: i32 = 995;
const ERROR_IO_PENDING: i32 = 997;

const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 0x0000_0102;
const CANCEL_WAIT_SLICE_MS: u32 = 50;

#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    h_event: *mut c_void,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sec: *mut c_void,
        disp: u32,
        flags: u32,
        tmpl: *mut c_void,
    ) -> *mut c_void;
    fn WaitNamedPipeW(name: *const u16, timeout_ms: u32) -> i32;
    fn CreateEventW(sec: *mut c_void, manual: i32, init: i32, name: *const u16) -> *mut c_void;
    fn SetEvent(event: *mut c_void) -> i32;
    fn ResetEvent(event: *mut c_void) -> i32;
    fn ReadFile(
        file: *mut c_void,
        buf: *mut u8,
        len: u32,
        read: *mut u32,
        ov: *mut c_void,
    ) -> i32;
    fn WriteFile(
        file: *mut c_void,
        buf: *const u8,
        len: u32,
        written: *mut u32,
        ov: *mut c_void,
    ) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
    fn WaitForMultipleObjects(count: u32, handles: *const *mut c_void, all: i32, ms: u32) -> u32;
    fn CancelIoEx(file: *mut c_void, ov: *mut Overlapped) -> i32;
    fn GetOverlappedResult(file: *mut c_void, ov: *mut Overlapped, n: *mut u32, wait: i32) -> i32;
    fn CloseHandle(object: *mut c_void) -> i32;
}

/// Owned Win32 kernel handle closed exactly once on drop.
struct OwnedHandle(*mut c_void);

// SAFETY: Win32 pipe and event handles are process-global kernel objects, not thread-affine.
unsafe impl Send for OwnedHandle {}
// SAFETY: `SetEvent`, `ResetEvent`, `WaitForSingleObject`, and `WaitForMultipleObjects` are
// thread-safe on Win32 event handles; pipe handles are only mutated via `&mut Transport`.
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    fn new(raw: *mut c_void) -> Option<Self> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(Self(raw))
        }
    }

    fn raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: `self.0` was validated non-null and != `INVALID_HANDLE_VALUE` in `new`
        // and is uniquely owned by `self`, so `CloseHandle` runs exactly once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// One-shot cancellation signal that immediately wakes overlapped reads, writes, and connect waits.
pub(super) struct CancelSignal {
    cancelled: AtomicBool,
    event: Option<OwnedHandle>,
}

impl CancelSignal {
    pub(super) fn new() -> Self {
        // SAFETY: Creating an unnamed manual-reset Win32 event initialized to unsignaled.
        let raw = unsafe { CreateEventW(ptr::null_mut(), 1, 0, ptr::null()) };
        Self {
            cancelled: AtomicBool::new(false),
            event: OwnedHandle::new(raw),
        }
    }

    pub(super) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        if let Some(ev) = &self.event {
            // SAFETY: `ev` holds a live manual-reset event handle owned by `self`.
            unsafe {
                let _ = SetEvent(ev.raw());
            }
        }
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    fn wait_slice(&self, dur: Duration) {
        let ms = dur.as_millis().clamp(1, u32::MAX as u128 - 1) as u32;
        if let Some(ev) = &self.event {
            // SAFETY: `ev` is a live event handle; `ms` is strictly `< INFINITE`.
            unsafe {
                let _ = WaitForSingleObject(ev.raw(), ms);
            }
        } else {
            std::thread::sleep(Duration::from_millis(ms as u64));
        }
    }
}

/// Overlapped Windows named-pipe client transport.
pub(super) struct Transport {
    pipe: OwnedHandle,
    io_event: OwnedHandle,
}

impl Transport {
    /// Connects to the first available `\\.\pipe\discord-ipc-{0..9}` slot within `deadline`.
    pub(super) fn connect_any_slot(deadline: Instant, cancel: &CancelSignal) -> io::Result<Self> {
        let mut busy: Vec<Vec<u16>> = Vec::new();
        for idx in 0..10 {
            if cancel.is_cancelled() {
                return Err(io::Error::new(ErrorKind::Interrupted, "rpc connect cancelled"));
            }
            let wide = encode_wide(&format!(r"\\.\pipe\discord-ipc-{idx}"));
            match try_open_pipe(&wide) {
                Ok(conn) => return Ok(conn),
                Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) => busy.push(wide),
                Err(_) => {}
            }
        }
        if busy.is_empty() {
            return Err(io::Error::new(ErrorKind::NotFound, "no Discord IPC pipe found"));
        }
        wait_and_open_busy(&busy, deadline, cancel)
    }

    /// Connects to a specific Windows named pipe path within `deadline`.
    #[cfg(test)]
    pub(super) fn connect_path(
        path: &str,
        deadline: Instant,
        cancel: &CancelSignal,
    ) -> io::Result<Self> {
        if cancel.is_cancelled() {
            return Err(io::Error::new(ErrorKind::Interrupted, "rpc connect cancelled"));
        }
        let wide = encode_wide(path);
        match try_open_pipe(&wide) {
            Ok(conn) => Ok(conn),
            Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                wait_and_open_busy(&[wide], deadline, cancel)
            }
            Err(err) => Err(err),
        }
    }

    /// Reads exactly `buf.len()` bytes before `deadline`, cancelling promptly if `cancel` fires.
    pub(super) fn read_exact_deadline(
        &mut self,
        buf: &mut [u8],
        deadline: Instant,
        cancel: &CancelSignal,
    ) -> io::Result<()> {
        let mut done = 0usize;
        while done < buf.len() {
            let chunk = &mut buf[done..];
            let n = self.overlapped_read(chunk, deadline, cancel)?;
            if n == 0 {
                return Err(io::Error::new(ErrorKind::UnexpectedEof, "IPC pipe closed"));
            }
            done += n;
        }
        Ok(())
    }

    /// Writes all bytes of `buf` before `deadline`, cancelling promptly if `cancel` fires.
    pub(super) fn write_all_deadline(
        &mut self,
        buf: &[u8],
        deadline: Instant,
        cancel: &CancelSignal,
    ) -> io::Result<()> {
        let mut done = 0usize;
        while done < buf.len() {
            let chunk = &buf[done..];
            let n = self.overlapped_write(chunk, deadline, cancel)?;
            if n == 0 {
                return Err(io::Error::new(ErrorKind::WriteZero, "IPC pipe wrote 0 bytes"));
            }
            done += n;
        }
        Ok(())
    }

    fn overlapped_read(
        &mut self,
        chunk: &mut [u8],
        deadline: Instant,
        cancel: &CancelSignal,
    ) -> io::Result<usize> {
        let remaining = prepare_wait(deadline, cancel, self.io_event.raw())?;
        let mut ov = new_overlapped(self.io_event.raw());
        let len = chunk.len().min(u32::MAX as usize) as u32;
        let mut immediate = 0u32;
        // SAFETY: `self.pipe` is an overlapped pipe handle; `chunk` and `ov` stay live on the
        // stack until `finish_overlapped` reaps the request via `GetOverlappedResult(..., 1)`.
        let ok = unsafe {
            ReadFile(
                self.pipe.raw(),
                chunk.as_mut_ptr(),
                len,
                &mut immediate,
                (&raw mut ov).cast(),
            )
        };
        finish_overlapped(self.pipe.raw(), self.io_event.raw(), cancel, &mut ov, ok, remaining, true)
    }

    fn overlapped_write(
        &mut self,
        chunk: &[u8],
        deadline: Instant,
        cancel: &CancelSignal,
    ) -> io::Result<usize> {
        let remaining = prepare_wait(deadline, cancel, self.io_event.raw())?;
        let mut ov = new_overlapped(self.io_event.raw());
        let len = chunk.len().min(u32::MAX as usize) as u32;
        let mut immediate = 0u32;
        // SAFETY: `self.pipe` is an overlapped pipe handle; `chunk` and `ov` stay live on the
        // stack until `finish_overlapped` reaps the request via `GetOverlappedResult(..., 1)`.
        let ok = unsafe {
            WriteFile(
                self.pipe.raw(),
                chunk.as_ptr(),
                len,
                &mut immediate,
                (&raw mut ov).cast(),
            )
        };
        finish_overlapped(
            self.pipe.raw(),
            self.io_event.raw(),
            cancel,
            &mut ov,
            ok,
            remaining,
            false,
        )
    }
}

fn encode_wide(path: &str) -> Vec<u16> {
    path.encode_utf16().chain(std::iter::once(0)).collect()
}

fn try_open_pipe(wide_path: &[u16]) -> io::Result<Transport> {
    // SAFETY: `wide_path` is NUL-terminated UTF-16; `FILE_FLAG_OVERLAPPED` enables async I/O.
    let raw_pipe = unsafe {
        CreateFileW(
            wide_path.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            ptr::null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            ptr::null_mut(),
        )
    };
    let pipe = OwnedHandle::new(raw_pipe).ok_or_else(io::Error::last_os_error)?;
    // SAFETY: Creating a manual-reset event bound to `OVERLAPPED::h_event` for this connection.
    let raw_ev = unsafe { CreateEventW(ptr::null_mut(), 1, 0, ptr::null()) };
    let io_event = OwnedHandle::new(raw_ev).ok_or_else(io::Error::last_os_error)?;
    Ok(Transport { pipe, io_event })
}

fn wait_and_open_busy(
    busy_paths: &[Vec<u16>],
    deadline: Instant,
    cancel: &CancelSignal,
) -> io::Result<Transport> {
    loop {
        if cancel.is_cancelled() {
            return Err(io::Error::new(ErrorKind::Interrupted, "rpc connect cancelled"));
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::Error::new(ErrorKind::TimedOut, "named pipe connect timed out"))?;
        let slice_ms = remaining.as_millis().clamp(1, CANCEL_WAIT_SLICE_MS as u128) as u32;
        let round_start = Instant::now();
        let mut any_still_exists = false;
        for wide in busy_paths {
            if cancel.is_cancelled() {
                return Err(io::Error::new(ErrorKind::Interrupted, "rpc connect cancelled"));
            }
            // SAFETY: `wide` is NUL-terminated UTF-16; `slice_ms` is in `1..=50` (never 0 or INFINITE).
            let waited = unsafe { WaitNamedPipeW(wide.as_ptr(), slice_ms) };
            if waited != 0 {
                any_still_exists = true;
                match try_open_pipe(wide) {
                    Ok(conn) => return Ok(conn),
                    Err(e) if matches!(e.raw_os_error(), Some(ERROR_PIPE_BUSY | ERROR_FILE_NOT_FOUND)) => {
                        continue
                    }
                    Err(e) => return Err(e),
                }
            }
            if io::Error::last_os_error().raw_os_error() != Some(ERROR_FILE_NOT_FOUND) {
                any_still_exists = true;
            }
        }
        if !any_still_exists {
            return Err(io::Error::new(ErrorKind::NotFound, "named pipe closed while busy"));
        }
        if round_start.elapsed() < Duration::from_millis(5) {
            if let Some(left) = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
                cancel.wait_slice(left.min(Duration::from_millis(10)));
            }
        }
    }
}

fn prepare_wait(
    deadline: Instant,
    cancel: &CancelSignal,
    io_event: *mut c_void,
) -> io::Result<Duration> {
    if cancel.is_cancelled() {
        return Err(io::Error::new(ErrorKind::Interrupted, "rpc I/O cancelled"));
    }
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or_else(|| io::Error::new(ErrorKind::TimedOut, "rpc I/O timed out"))?;
    // SAFETY: `io_event` is a valid manual-reset event owned by `Transport`.
    unsafe {
        let _ = ResetEvent(io_event);
    }
    Ok(remaining)
}

fn new_overlapped(io_event: *mut c_void) -> Overlapped {
    Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        h_event: io_event,
    }
}

fn finish_overlapped(
    pipe: *mut c_void,
    io_event: *mut c_void,
    cancel: &CancelSignal,
    ov: &mut Overlapped,
    started_ok: i32,
    remaining: Duration,
    is_read: bool,
) -> io::Result<usize> {
    let mut transferred = 0u32;
    if started_ok != 0 {
        // SAFETY: The I/O on `pipe` with `ov` already completed synchronously; `GetOverlappedResult`
        // retrieves the final byte count on overlapped handles.
        let got = unsafe { GetOverlappedResult(pipe, &raw mut *ov, &mut transferred, 1) };
        return if got == 0 {
            Err(map_pipe_error(io::Error::last_os_error(), is_read))
        } else {
            Ok(transferred as usize)
        };
    }

    let err = io::Error::last_os_error();
    if err.raw_os_error() != Some(ERROR_IO_PENDING) {
        return Err(map_pipe_error(err, is_read));
    }

    let outcome = wait_io_or_cancel(io_event, cancel, remaining);
    if outcome == WaitOutcome::Completed {
        // SAFETY: `io_event` was signaled, so `ov` completed; `GetOverlappedResult` reaps it.
        let got = unsafe { GetOverlappedResult(pipe, &raw mut *ov, &mut transferred, 1) };
        return if got == 0 {
            Err(map_pipe_error(io::Error::last_os_error(), is_read))
        } else {
            Ok(transferred as usize)
        };
    }

    // Cancel pending I/O and block in `GetOverlappedResult(..., 1)` until the OS retires `ov` and buffer.
    // SAFETY: `pipe` and `ov` stay live on the stack until `GetOverlappedResult` returns.
    unsafe {
        let _ = CancelIoEx(pipe, &raw mut *ov);
        let _ = GetOverlappedResult(pipe, &raw mut *ov, &mut transferred, 1);
    }
    match outcome {
        WaitOutcome::Cancelled => Err(io::Error::new(ErrorKind::Interrupted, "rpc I/O cancelled")),
        WaitOutcome::TimedOut => Err(io::Error::new(ErrorKind::TimedOut, "rpc I/O timed out")),
        WaitOutcome::Failed(kind) => Err(io::Error::from(kind)),
        WaitOutcome::Completed => unreachable!(),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum WaitOutcome {
    Completed,
    Cancelled,
    TimedOut,
    Failed(ErrorKind),
}

fn wait_io_or_cancel(io_event: *mut c_void, cancel: &CancelSignal, remaining: Duration) -> WaitOutcome {
    if let Some(cancel_ev) = &cancel.event {
        let handles = [io_event, cancel_ev.raw()];
        let timeout_ms = remaining.as_millis().clamp(1, u32::MAX as u128 - 1) as u32;
        // SAFETY: Both handles are live manual-reset events; `timeout_ms` is strictly `< INFINITE`.
        match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, timeout_ms) } {
            WAIT_OBJECT_0 => WaitOutcome::Completed,
            x if x == WAIT_OBJECT_0 + 1 => WaitOutcome::Cancelled,
            WAIT_TIMEOUT => WaitOutcome::TimedOut,
            _ => WaitOutcome::Failed(io::Error::last_os_error().kind()),
        }
    } else {
        let deadline = Instant::now() + remaining;
        loop {
            if cancel.is_cancelled() {
                return WaitOutcome::Cancelled;
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) else {
                return WaitOutcome::TimedOut;
            };
            let slice_ms = left.as_millis().clamp(1, CANCEL_WAIT_SLICE_MS as u128) as u32;
            // SAFETY: `io_event` is a live event handle; `slice_ms` is strictly `< INFINITE`.
            match unsafe { WaitForSingleObject(io_event, slice_ms) } {
                WAIT_OBJECT_0 => return WaitOutcome::Completed,
                WAIT_TIMEOUT => continue,
                _ => return WaitOutcome::Failed(io::Error::last_os_error().kind()),
            }
        }
    }
}

fn map_pipe_error(err: io::Error, is_read: bool) -> io::Error {
    match err.raw_os_error() {
        Some(ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED) => {
            io::Error::new(if is_read { ErrorKind::UnexpectedEof } else { ErrorKind::BrokenPipe }, err)
        }
        Some(ERROR_OPERATION_ABORTED) => io::Error::new(ErrorKind::Interrupted, err),
        _ => err,
    }
}
