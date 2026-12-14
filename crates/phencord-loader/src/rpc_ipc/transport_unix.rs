//! Unix domain socket transport with non-blocking connect deadline, whole-frame `poll` deadlines,
//! and instant self-pipe cancellation on macOS and Linux.
//!
//! All POSIX FFI for local Discord RPC lives in this small private module so the rest of `rpc_ipc`
//! remains `#![forbid(unsafe_code)]`.

use std::io::{self, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Retry slice when a Unix socket reports `EAGAIN` (full listen backlog on Linux).
const CONNECT_RETRY_SLICE: Duration = Duration::from_millis(25);
/// Fallback `poll` slice when self-pipe allocation fails (degenerate FD-exhaustion case).
const CANCEL_FALLBACK_SLICE_MS: i32 = 50;

/// One-shot cancellation signal that immediately wakes `poll(2)` on Unix.
pub(super) struct CancelSignal {
    cancelled: AtomicBool,
    wake_pipe: Option<(OwnedFd, OwnedFd)>,
}

impl CancelSignal {
    pub(super) fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            wake_pipe: create_wake_pipe(),
        }
    }

    pub(super) fn cancel(&self) {
        if !self.cancelled.swap(true, Ordering::AcqRel) {
            if let Some((_, write_fd)) = &self.wake_pipe {
                let byte = 1u8;
                // SAFETY: `write_fd` is a live non-blocking pipe owned by `self`; writing 1 byte
                // wakes any thread polling `read_fd` without blocking.
                unsafe {
                    let _ = libc::write(write_fd.as_raw_fd(), (&raw const byte).cast(), 1);
                }
            }
        }
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    fn wake_raw_fd(&self) -> Option<RawFd> {
        self.wake_pipe.as_ref().map(|(r, _)| r.as_raw_fd())
    }

    fn wait_slice(&self, dur: Duration) {
        if self.is_cancelled() {
            return;
        }
        let ms = dur.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
        if let Some(rfd) = self.wake_raw_fd() {
            let mut pfd = libc::pollfd {
                fd: rfd,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `pfd` points to a valid 1-element `pollfd` with a live pipe fd.
            unsafe {
                let _ = libc::poll(&raw mut pfd, 1, ms);
            }
        } else {
            std::thread::sleep(dur);
        }
    }
}

fn create_wake_pipe() -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [-1 as libc::c_int; 2];
    // SAFETY: `fds` is a valid 2-int buffer for `pipe(2)`.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: `pipe(2)` succeeded and returned two newly allocated open file descriptors.
    let read_fd = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    // SAFETY: Same as above for the write end.
    let write_fd = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    if set_nonblock_cloexec(read_fd.as_raw_fd()).is_err()
        || set_nonblock_cloexec(write_fd.as_raw_fd()).is_err()
    {
        return None;
    }
    Some((read_fd, write_fd))
}

/// Non-blocking Unix domain socket client transport.
pub(super) struct Transport {
    fd: OwnedFd,
}

impl Transport {
    /// Connects to the first available `discord-ipc-{0..9}` Unix socket within `deadline`.
    pub(super) fn connect_any_slot(deadline: Instant, cancel: &CancelSignal) -> io::Result<Self> {
        let paths = candidate_socket_paths();
        let mut busy: Vec<String> = Vec::new();
        for path in &paths {
            if cancel.is_cancelled() {
                return Err(io::Error::new(ErrorKind::Interrupted, "rpc connect cancelled"));
            }
            match try_connect_once(path) {
                ConnectAttempt::Connected(conn) => return Ok(conn),
                ConnectAttempt::InProgress(fd) => {
                    if let Ok(conn) = finish_in_progress(fd, deadline, cancel) {
                        return Ok(conn);
                    }
                    busy.push(path.clone());
                }
                ConnectAttempt::Busy => busy.push(path.clone()),
                ConnectAttempt::Failed(_) => {}
            }
        }
        if busy.is_empty() {
            return Err(io::Error::new(ErrorKind::NotFound, "no Discord IPC socket found"));
        }
        retry_busy_paths(&busy, deadline, cancel)
    }

    /// Connects to a specific Unix domain socket path within `deadline`.
    #[cfg(test)]
    pub(super) fn connect_path(
        path: &str,
        deadline: Instant,
        cancel: &CancelSignal,
    ) -> io::Result<Self> {
        if cancel.is_cancelled() {
            return Err(io::Error::new(ErrorKind::Interrupted, "rpc connect cancelled"));
        }
        if deadline.checked_duration_since(Instant::now()).is_none_or(|d| d.is_zero()) {
            return Err(io::Error::new(ErrorKind::TimedOut, "unix socket connect timed out"));
        }
        match try_connect_once(path) {
            ConnectAttempt::Connected(conn) => Ok(conn),
            ConnectAttempt::InProgress(fd) => finish_in_progress(fd, deadline, cancel),
            ConnectAttempt::Busy => retry_busy_paths(&[path.to_owned()], deadline, cancel),
            ConnectAttempt::Failed(err) => Err(err),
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
            poll_fd(self.fd.as_raw_fd(), libc::POLLIN, deadline, cancel)?;
            // SAFETY: `self.fd` is a live non-blocking socket; `&mut buf[done..]` is valid writable memory.
            let n = unsafe {
                libc::read(
                    self.fd.as_raw_fd(),
                    buf[done..].as_mut_ptr().cast(),
                    buf.len() - done,
                )
            };
            if n > 0 {
                done += n as usize;
            } else if n == 0 {
                return Err(io::Error::new(ErrorKind::UnexpectedEof, "IPC socket closed"));
            } else {
                let err = io::Error::last_os_error();
                if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) {
                    continue;
                }
                return Err(err);
            }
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
            poll_fd(self.fd.as_raw_fd(), libc::POLLOUT, deadline, cancel)?;
            let n = write_no_sigpipe(self.fd.as_raw_fd(), &buf[done..]);
            if n > 0 {
                done += n as usize;
            } else if n == 0 {
                return Err(io::Error::new(ErrorKind::WriteZero, "IPC socket wrote 0 bytes"));
            } else {
                let err = io::Error::last_os_error();
                if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) {
                    continue;
                }
                return Err(err);
            }
        }
        Ok(())
    }
}

enum ConnectAttempt {
    Connected(Transport),
    InProgress(OwnedFd),
    Busy,
    Failed(io::Error),
}

fn candidate_socket_paths() -> Vec<String> {
    let mut dirs: Vec<String> = Vec::new();
    for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Ok(v) = std::env::var(var) {
            let t = v.trim_end_matches('/').to_owned();
            if !t.is_empty() && !dirs.contains(&t) {
                dirs.push(t);
            }
        }
    }
    if !dirs.iter().any(|d| d == "/tmp") {
        dirs.push("/tmp".to_owned());
    }
    let mut paths = Vec::with_capacity(dirs.len() * 10);
    for dir in &dirs {
        for idx in 0..10 {
            paths.push(format!("{dir}/discord-ipc-{idx}"));
        }
    }
    paths
}

fn build_sockaddr_un(path: &str) -> io::Result<(libc::sockaddr_un, libc::socklen_t)> {
    let bytes = path.as_bytes();
    // SAFETY: `sockaddr_un` is a plain C POD struct where all-zero is a valid initial state.
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if bytes.is_empty() || bytes.contains(&0) || bytes.len() >= addr.sun_path.len() {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "invalid Unix socket path length",
        ));
    }
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    #[cfg(target_vendor = "apple")]
    {
        addr.sun_len = std::mem::size_of::<libc::sockaddr_un>() as u8;
    }
    for (dst, &b) in addr.sun_path.iter_mut().zip(bytes.iter()) {
        *dst = b as libc::c_char;
    }
    Ok((addr, std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t))
}

fn open_nonblocking_unix_socket() -> io::Result<OwnedFd> {
    // SAFETY: Standard POSIX `socket(AF_UNIX, SOCK_STREAM, 0)` call.
    let raw = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a valid newly created socket descriptor uniquely owned by `fd`.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    set_nonblock_cloexec(fd.as_raw_fd())?;
    #[cfg(target_vendor = "apple")]
    {
        let on: libc::c_int = 1;
        // SAFETY: `fd` is a valid socket; `&on` points to a `c_int` matching `SO_NOSIGPIPE`.
        unsafe {
            let _ = libc::setsockopt(
                fd.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_NOSIGPIPE,
                (&raw const on).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );
        }
    }
    Ok(fd)
}

fn try_connect_once(path: &str) -> ConnectAttempt {
    let (addr, addr_len) = match build_sockaddr_un(path) {
        Ok(a) => a,
        Err(e) => return ConnectAttempt::Failed(e),
    };
    let fd = match open_nonblocking_unix_socket() {
        Ok(f) => f,
        Err(e) => return ConnectAttempt::Failed(e),
    };
    // SAFETY: `fd` is a live non-blocking AF_UNIX socket and `addr` is a valid `sockaddr_un`.
    let rc = unsafe {
        libc::connect(
            fd.as_raw_fd(),
            (&raw const addr).cast::<libc::sockaddr>(),
            addr_len,
        )
    };
    if rc == 0 {
        return ConnectAttempt::Connected(Transport { fd });
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::EINPROGRESS) {
        ConnectAttempt::InProgress(fd)
    } else if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) {
        ConnectAttempt::Busy
    } else {
        ConnectAttempt::Failed(err)
    }
}

fn finish_in_progress(
    fd: OwnedFd,
    deadline: Instant,
    cancel: &CancelSignal,
) -> io::Result<Transport> {
    poll_fd(fd.as_raw_fd(), libc::POLLOUT, deadline, cancel)?;
    let mut so_err: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: `fd` is a live socket; `so_err` and `len` are valid writable storage for `SO_ERROR`.
    let rc = unsafe {
        libc::getsockopt(
            fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_ERROR,
            (&raw mut so_err).cast(),
            &raw mut len,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    if so_err != 0 {
        return Err(io::Error::from_raw_os_error(so_err));
    }
    Ok(Transport { fd })
}

fn retry_busy_paths(
    busy_paths: &[String],
    deadline: Instant,
    cancel: &CancelSignal,
) -> io::Result<Transport> {
    loop {
        if cancel.is_cancelled() {
            return Err(io::Error::new(ErrorKind::Interrupted, "rpc connect cancelled"));
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(io::Error::new(ErrorKind::TimedOut, "unix socket connect timed out"));
        };
        if remaining.is_zero() {
            return Err(io::Error::new(ErrorKind::TimedOut, "unix socket connect timed out"));
        }
        cancel.wait_slice(remaining.min(CONNECT_RETRY_SLICE));
        if cancel.is_cancelled() {
            return Err(io::Error::new(ErrorKind::Interrupted, "rpc connect cancelled"));
        }
        let mut any_busy = false;
        let mut last_err = None;
        for path in busy_paths {
            match try_connect_once(path) {
                ConnectAttempt::Connected(conn) => return Ok(conn),
                ConnectAttempt::InProgress(fd) => match finish_in_progress(fd, deadline, cancel) {
                    Ok(conn) => return Ok(conn),
                    Err(e) if e.kind() == ErrorKind::Interrupted => return Err(e),
                    Err(e) if e.kind() == ErrorKind::TimedOut => return Err(e),
                    Err(e) => last_err = Some(e),
                },
                ConnectAttempt::Busy => any_busy = true,
                ConnectAttempt::Failed(e) => last_err = Some(e),
            }
        }
        if !any_busy {
            return Err(last_err.unwrap_or_else(|| {
                io::Error::new(ErrorKind::TimedOut, "unix socket connect timed out")
            }));
        }
    }
}

fn set_nonblock_cloexec(fd: RawFd) -> io::Result<()> {
    // SAFETY: `fd` is a valid open file descriptor owned by the caller.
    unsafe {
        let fl = libc::fcntl(fd, libc::F_GETFL);
        if fl < 0 || libc::fcntl(fd, libc::F_SETFL, fl | libc::O_NONBLOCK) < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd_flags = libc::fcntl(fd, libc::F_GETFD);
        if fd_flags < 0 || libc::fcntl(fd, libc::F_SETFD, fd_flags | libc::FD_CLOEXEC) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn write_no_sigpipe(fd: RawFd, buf: &[u8]) -> isize {
    #[cfg(target_os = "linux")]
    // SAFETY: `fd` is a live connected Unix socket; `buf` is valid readable memory; `MSG_NOSIGNAL`
    // suppresses `SIGPIPE` in the host process.
    unsafe {
        libc::send(fd, buf.as_ptr().cast(), buf.len(), libc::MSG_NOSIGNAL)
    }
    #[cfg(not(target_os = "linux"))]
    // SAFETY: `fd` is a live connected Unix socket with `SO_NOSIGPIPE`; `buf` is valid readable memory.
    unsafe {
        libc::write(fd, buf.as_ptr().cast(), buf.len())
    }
}

fn poll_fd(
    fd: RawFd,
    events: libc::c_short,
    deadline: Instant,
    cancel: &CancelSignal,
) -> io::Result<()> {
    loop {
        if cancel.is_cancelled() {
            return Err(io::Error::new(ErrorKind::Interrupted, "rpc I/O cancelled"));
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::Error::new(ErrorKind::TimedOut, "rpc I/O timed out"))?;
        let raw_ms = remaining.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
        let (rc, sock_revents, wake_revents) = if let Some(wfd) = cancel.wake_raw_fd() {
            let mut fds = [
                libc::pollfd {
                    fd,
                    events,
                    revents: 0,
                },
                libc::pollfd {
                    fd: wfd,
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            // SAFETY: Both descriptors are live; `fds` has length 2 matching `nfds = 2`.
            let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, raw_ms) };
            (rc, fds[0].revents, fds[1].revents)
        } else {
            let slice_ms = raw_ms.min(CANCEL_FALLBACK_SLICE_MS);
            let mut pfd = libc::pollfd {
                fd,
                events,
                revents: 0,
            };
            // SAFETY: `pfd` points to 1 valid `pollfd` with a live socket descriptor.
            let rc = unsafe { libc::poll(&raw mut pfd, 1, slice_ms) };
            (rc, pfd.revents, 0)
        };

        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if wake_revents != 0 || cancel.is_cancelled() {
            return Err(io::Error::new(ErrorKind::Interrupted, "rpc I/O cancelled"));
        }
        if rc == 0 {
            if cancel.wake_raw_fd().is_some()
                || deadline.checked_duration_since(Instant::now()).is_none_or(|d| d.is_zero())
            {
                return Err(io::Error::new(ErrorKind::TimedOut, "rpc I/O timed out"));
            }
            continue;
        }
        if sock_revents != 0 {
            return Ok(());
        }
    }
}
