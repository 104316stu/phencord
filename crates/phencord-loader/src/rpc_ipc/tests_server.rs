//! Fake local Discord IPC server harness for Unix sockets and Windows named pipes (`#[cfg(test)]`).

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

use serde_json::{json, Value};

use super::protocol::{encode_ipc_frame, IPC_OP_FRAME};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub(super) fn unique_ipc_path(tag: &str) -> String {
    let n = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    #[cfg(unix)]
    {
        format!("/tmp/phencord-rpc-{tag}-{pid}-{n}.sock")
    }
    #[cfg(windows)]
    {
        format!(r"\\.\pipe\phencord-rpc-{tag}-{pid}-{n}")
    }
}

/// Reads a single Discord IPC wire frame `[op: u32 LE][len: u32 LE][json]`.
pub(super) fn read_wire_frame<R: Read>(r: &mut R) -> io::Result<(u32, Value)> {
    let mut hdr = [0u8; 8];
    r.read_exact(&mut hdr)?;
    let op = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let len = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    let val = serde_json::from_slice(&body).unwrap_or(Value::Null);
    Ok((op, val))
}

/// Writes a single Discord IPC wire frame.
pub(super) fn write_wire_frame<W: Write>(w: &mut W, op: u32, payload: &Value) -> io::Result<()> {
    let bytes = encode_ipc_frame(op, payload).expect("valid test frame");
    w.write_all(&bytes)?;
    w.flush()
}

pub(super) fn ready_frame() -> Value {
    json!({ "cmd": "DISPATCH", "evt": "READY", "data": {} })
}

pub(super) fn accepted_frame() -> Value {
    json!({ "cmd": "SET_ACTIVITY", "evt": null, "data": {} })
}

/// Bidirectional stream accepted by the fake server.
pub(super) struct ServerStream {
    #[cfg(unix)]
    inner: std::os::unix::net::UnixStream,
    #[cfg(windows)]
    inner: win_pipe_server::PipeServerConn,
}

impl Read for ServerStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Write for ServerStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl ServerStream {
    /// Blocks until the client closes its end (or `max_wait` elapses on Unix).
    pub(super) fn wait_until_client_closes(&mut self) {
        let mut b = [0u8; 1];
        while let Ok(n) = self.read(&mut b) {
            if n == 0 {
                break;
            }
        }
    }
}

pub(super) type ConnHandler = Box<dyn FnOnce(&mut ServerStream) + Send + 'static>;

/// Scripted fake Discord IPC server accepting up to `handlers.len()` sequential connections.
pub(super) struct ScriptedServer {
    pub path: String,
    pub connect_times: Arc<Mutex<Vec<Instant>>>,
    handle: Option<JoinHandle<()>>,
}

impl ScriptedServer {
    pub(super) fn spawn(tag: &str, handlers: Vec<ConnHandler>) -> Self {
        let path = unique_ipc_path(tag);
        let connect_times = Arc::new(Mutex::new(Vec::new()));
        let times_c = Arc::clone(&connect_times);
        let path_c = path.clone();

        #[cfg(unix)]
        let listener = {
            let _ = std::fs::remove_file(&path);
            std::os::unix::net::UnixListener::bind(&path).expect("bind test unix socket")
        };
        #[cfg(windows)]
        let pipe = win_pipe_server::PipeServer::create(&path, 255).expect("create test named pipe");

        let handle = std::thread::spawn(move || {
            #[cfg(unix)]
            {
                let _ = &path_c;
                for handler in handlers {
                    let Ok((stream, _)) = listener.accept() else {
                        break;
                    };
                    times_c.lock().unwrap().push(Instant::now());
                    let mut conn = ServerStream { inner: stream };
                    handler(&mut conn);
                }
            }
            #[cfg(windows)]
            {
                let _ = &path_c;
                let mut pipe = pipe;
                for handler in handlers {
                    let Ok(mut conn) = pipe.accept() else {
                        break;
                    };
                    times_c.lock().unwrap().push(Instant::now());
                    handler(&mut conn);
                    drop(conn);
                }
            }
        });

        Self {
            path,
            connect_times,
            handle: Some(handle),
        }
    }

    pub(super) fn join(mut self) {
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Drop for ScriptedServer {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Serves a healthy handshake + single `SET_ACTIVITY` reply, returning the received activity JSON.
pub(super) fn serve_handshake_and_activity(stream: &mut ServerStream) -> Option<Value> {
    let _ = read_wire_frame(stream).ok()?;
    write_wire_frame(stream, IPC_OP_FRAME, &ready_frame()).ok()?;
    let (_op, req) = read_wire_frame(stream).ok()?;
    write_wire_frame(stream, IPC_OP_FRAME, &accepted_frame()).ok()?;
    Some(req)
}

#[cfg(windows)]
pub(super) mod win_pipe_server {
    use std::ffi::c_void;
    use std::io::{self, Read, Write};
    use std::ptr;
    use std::time::Duration;

    use super::ServerStream;

    const PIPE_ACCESS_DUPLEX: u32 = 3;
    const PIPE_TYPE_BYTE: u32 = 0;
    const PIPE_READMODE_BYTE: u32 = 0;
    const PIPE_WAIT: u32 = 0;
    const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;
    const ERROR_PIPE_CONNECTED: i32 = 535;
    const ERROR_BROKEN_PIPE: i32 = 109;
    const ERROR_NO_DATA: i32 = 232;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateNamedPipeW(
            name: *const u16,
            open_mode: u32,
            pipe_mode: u32,
            max_instances: u32,
            out_buf: u32,
            in_buf: u32,
            default_timeout: u32,
            sec_attr: *mut c_void,
        ) -> *mut c_void;
        fn ConnectNamedPipe(pipe: *mut c_void, overlapped: *mut c_void) -> i32;
        fn DisconnectNamedPipe(pipe: *mut c_void) -> i32;
        fn ReadFile(
            file: *mut c_void,
            buf: *mut u8,
            len: u32,
            read: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn WriteFile(
            file: *mut c_void,
            buf: *const u8,
            len: u32,
            written: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn FlushFileBuffers(file: *mut c_void) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }

    pub(super) struct PipeServer {
        handle: *mut c_void,
    }

    // SAFETY: Test-only Win32 pipe handle moved cleanly to the fake server thread.
    unsafe impl Send for PipeServer {}

    impl PipeServer {
        pub(super) fn create(path: &str, max_instances: u32) -> io::Result<Self> {
            let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: `wide` is NUL-terminated UTF-16; valid named pipe flags for test server.
            let h = unsafe {
                CreateNamedPipeW(
                    wide.as_ptr(),
                    PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    max_instances,
                    4096,
                    4096,
                    50,
                    ptr::null_mut(),
                )
            };
            if h.is_null() || h == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { handle: h })
        }

        pub(super) fn accept(&mut self) -> io::Result<ServerStream> {
            // SAFETY: `self.handle` is a valid server-side named pipe handle.
            let ok = unsafe { ConnectNamedPipe(self.handle, ptr::null_mut()) };
            if ok == 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() != Some(ERROR_PIPE_CONNECTED) {
                    return Err(err);
                }
            }
            Ok(ServerStream {
                inner: PipeServerConn {
                    handle: self.handle,
                },
            })
        }
    }

    impl Drop for PipeServer {
        fn drop(&mut self) {
            // SAFETY: `self.handle` is uniquely owned by `PipeServer` and closed once on drop.
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }

    pub(super) struct PipeServerConn {
        handle: *mut c_void,
    }

    impl Read for PipeServerConn {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let mut got = 0u32;
            // SAFETY: `self.handle` is a live connected server pipe; `buf` is valid writable memory.
            let ok = unsafe {
                ReadFile(
                    self.handle,
                    buf.as_mut_ptr(),
                    buf.len().min(u32::MAX as usize) as u32,
                    &mut got,
                    ptr::null_mut(),
                )
            };
            if ok == 0 {
                let err = io::Error::last_os_error();
                if matches!(err.raw_os_error(), Some(ERROR_BROKEN_PIPE | ERROR_NO_DATA)) {
                    return Ok(0);
                }
                return Err(err);
            }
            Ok(got as usize)
        }
    }

    impl Write for PipeServerConn {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut written = 0u32;
            // SAFETY: `self.handle` is a live connected server pipe; `buf` is valid readable memory.
            let ok = unsafe {
                WriteFile(
                    self.handle,
                    buf.as_ptr(),
                    buf.len().min(u32::MAX as usize) as u32,
                    &mut written,
                    ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(written as usize)
        }

        fn flush(&mut self) -> io::Result<()> {
            // SAFETY: `self.handle` is a live connected server pipe.
            let _ = unsafe { FlushFileBuffers(self.handle) };
            Ok(())
        }
    }

    impl Drop for PipeServerConn {
        fn drop(&mut self) {
            // SAFETY: Disconnects the current client so the server handle can accept the next one.
            unsafe {
                let _ = FlushFileBuffers(self.handle);
                let _ = DisconnectNamedPipe(self.handle);
            }
        }
    }

    /// Creates a 1-instance named pipe, holds the single slot busy for `hold_for`, then accepts
    /// a second client if `accept_second` is true.
    pub(in crate::rpc_ipc) fn spawn_busy_single_instance_pipe(
        path: String,
        hold_for: Duration,
        accept_second: bool,
    ) -> (std::thread::JoinHandle<()>, std::thread::JoinHandle<()>) {
        let mut pipe = PipeServer::create(&path, 1).expect("create 1-instance pipe");
        let (tx, rx) = std::sync::mpsc::channel();
        let path_c = path.clone();

        let server = std::thread::spawn(move || {
            let first = pipe.accept().expect("accept holder");
            let _ = tx.send(());
            std::thread::sleep(hold_for);
            drop(first);
            if accept_second {
                if let Ok(mut second) = pipe.accept() {
                    second.wait_until_client_closes();
                }
            }
        });

        let holder = std::thread::spawn(move || {
            let holder_file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path_c)
                .expect("holder open pipe");
            std::thread::sleep(hold_for + Duration::from_millis(50));
            drop(holder_file);
        });

        rx.recv_timeout(Duration::from_secs(2))
            .expect("busy pipe holder accepted");
        (server, holder)
    }
}
