//! Protocol and transport deadline unit tests for `rpc_ipc` (Unix sockets and Windows named pipes).

use std::io::{ErrorKind, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

fn run_bounded<T: Send + 'static>(
    limit: Duration,
    label: &str,
    f: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        let res = f();
        let _ = tx.send(res);
    });
    match rx.recv_timeout(limit) {
        Ok(res) => {
            let _ = handle.join();
            res
        }
        Err(_) => panic!("{label}: hung past {limit:?} test harness bound"),
    }
}

use super::protocol::{
    send_set_activity, CancelSignal, ConnectError, IpcConn, RpcEndpoint, RpcTimeouts, IPC_OP_FRAME,
};
use super::tests_server::{
    read_wire_frame, ready_frame, unique_ipc_path, write_wire_frame, ScriptedServer,
};
use super::{encode_ipc_frame, is_safe_music_api_url, reply_error, to_ipc_activity_payload};

#[test]
fn encodes_discord_ipc_wire_frame_and_converts_buttons() {
    let raw = json!({
        "name": "Phencord",
        "details": "Coding Rust",
        "state": "In Phoenix",
        "type": 0,
        "buttons": ["Repo"],
        "metadata": { "button_urls": ["https://github.com/aerosstube/phencord"] }
    });
    let ipc = to_ipc_activity_payload(&raw);
    assert_eq!(ipc["buttons"][0]["label"].as_str(), Some("Repo"));
    assert_eq!(
        ipc["buttons"][0]["url"].as_str(),
        Some("https://github.com/aerosstube/phencord")
    );
    assert!(ipc.get("metadata").is_none());

    let frame = encode_ipc_frame(IPC_OP_FRAME, &ipc).expect("valid frame");
    assert_eq!(
        u32::from_le_bytes(frame[0..4].try_into().unwrap()),
        IPC_OP_FRAME
    );
    let len = u32::from_le_bytes(frame[4..8].try_into().unwrap()) as usize;
    assert_eq!(len, frame.len() - 8);
}

#[test]
fn discord_refusals_are_read_from_the_reply() {
    let frame = |v: Value| serde_json::to_vec(&v).unwrap();
    let close = frame(json!({ "code": 4000, "message": "Invalid Client ID" }));
    assert_eq!(
        reply_error(2, &close).as_deref(),
        Some("Invalid Client ID (4000)")
    );
    let error = frame(json!({
        "cmd": "SET_ACTIVITY",
        "evt": "ERROR",
        "data": { "code": 4000, "message": "child \"activity\" fails" },
    }));
    assert_eq!(
        reply_error(IPC_OP_FRAME, &error).as_deref(),
        Some("child \"activity\" fails (4000)")
    );
    let ready = frame(json!({ "cmd": "DISPATCH", "evt": "READY", "data": {} }));
    assert_eq!(reply_error(IPC_OP_FRAME, &ready), None);
    let accepted = frame(json!({ "cmd": "SET_ACTIVITY", "evt": null, "data": {} }));
    assert_eq!(reply_error(IPC_OP_FRAME, &accepted), None);
    assert_eq!(reply_error(4, b"{}"), None);
    assert_eq!(
        reply_error(2, b"not json").as_deref(),
        Some("no reason given")
    );
}

#[test]
fn music_api_url_guard_rejects_ssrf_and_non_https() {
    assert!(is_safe_music_api_url(
        "https://api.listenbrainz.org/1/user/test/playing-now"
    ));
    assert!(is_safe_music_api_url("https://ws.audioscrobbler.com/2.0/"));
    for bad in [
        "http://api.listenbrainz.org/1/user/test",
        "https://localhost/api",
        "https://localhost./api",
        "https://foo.localhost/api",
        "https://intranet/api",
        "https://127.0.0.1/api",
        "https://127.1/api",
        "https://0177.0.0.1/api",
        "https://0x7f.0.0.1/api",
        "https://100.64.0.1/api",
        "https://169.254.169.254/latest/meta-data",
        "https://192.168.1.5/api",
        "https://[::1]/api",
        "https://[::ffff:127.0.0.1]/api",
        "https://[::ffff:169.254.169.254]/api",
        "https://[::127.0.0.1]/api",
        "https://[fd00::1]/api",
        "https://[fe80::1]/api",
        "file:///etc/passwd",
    ] {
        assert!(
            !is_safe_music_api_url(bad),
            "expected music API URL to be rejected: {bad:?}"
        );
    }
}

#[test]
fn silent_server_hits_read_deadline() {
    let srv = ScriptedServer::spawn(
        "silent",
        vec![Box::new(|s| {
            let _ = read_wire_frame(s);
            s.wait_until_client_closes();
        })],
    );
    let endpoint = RpcEndpoint::Path(srv.path.clone());
    let timeouts = RpcTimeouts {
        connect: Duration::from_millis(500),
        handshake_read: Duration::from_millis(180),
        frame_read: Duration::from_millis(180),
        write: Duration::from_millis(500),
        close: Duration::from_millis(200),
    };
    let t0 = Instant::now();
    let res = run_bounded(Duration::from_secs(2), "silent_server_hits_read_deadline", move || {
        let cancel = CancelSignal::new();
        IpcConn::connect_and_handshake(&endpoint, "12345", &timeouts, &cancel)
    });
    let elapsed = t0.elapsed();

    match res {
        Err(ConnectError::Transport(err)) => {
            assert_eq!(err.kind(), ErrorKind::TimedOut, "expected TimedOut, got {err:?}");
        }
        Ok(_) => panic!("silent server must not succeed"),
        Err(other) => panic!("expected Transport(TimedOut), got {other:?}"),
    }
    assert!(
        elapsed >= Duration::from_millis(120) && elapsed < Duration::from_millis(1500),
        "silent read returned in unexpected time: {elapsed:?}"
    );
    srv.join();
}

#[test]
fn half_frame_and_trickle_server_hits_whole_frame_deadline() {
    let srv = ScriptedServer::spawn(
        "half",
        vec![
            // Conn 1: 4 bytes of 8-byte header then silent.
            Box::new(|s| {
                let _ = s.write_all(&1u32.to_le_bytes());
                let _ = s.flush();
                s.wait_until_client_closes();
            }),
            // Conn 2: header declaring 32-byte body + 1 byte every 60 ms (exceeds 220 ms deadline).
            Box::new(|s| {
                let mut partial = Vec::new();
                partial.extend_from_slice(&IPC_OP_FRAME.to_le_bytes());
                partial.extend_from_slice(&32u32.to_le_bytes());
                partial.extend_from_slice(b"0123456789abcdef");
                for &b in &partial {
                    if s.write_all(&[b]).is_err() {
                        break;
                    }
                    let _ = s.flush();
                    std::thread::sleep(Duration::from_millis(60));
                }
                s.wait_until_client_closes();
            }),
        ],
    );
    let endpoint = RpcEndpoint::Path(srv.path.clone());
    for case in ["partial-header", "trickle-body"] {
        let ep = endpoint.clone();
        let t0 = Instant::now();
        let err = run_bounded(Duration::from_secs(2), case, move || {
            let cancel = CancelSignal::new();
            let mut conn = IpcConn::connect_endpoint(&ep, Duration::from_secs(1), &cancel)
                .expect("connect half-frame server");
            conn.read_frame(Duration::from_millis(220), &cancel)
                .expect_err("half frame must time out")
        });
        let elapsed = t0.elapsed();
        assert_eq!(
            err.kind(),
            ErrorKind::TimedOut,
            "{case}: expected TimedOut, got {err:?}"
        );
        assert!(
            elapsed >= Duration::from_millis(150) && elapsed < Duration::from_millis(1500),
            "{case}: unexpected elapsed {elapsed:?}"
        );
    }
    srv.join();
}

#[test]
fn handshake_uses_longer_deadline_than_normal_frame() {
    let srv = ScriptedServer::spawn(
        "hs-vs-frame",
        vec![Box::new(|s| {
            let _ = read_wire_frame(s);
            std::thread::sleep(Duration::from_millis(240));
            let _ = write_wire_frame(s, IPC_OP_FRAME, &ready_frame());
            let _ = read_wire_frame(s);
            s.wait_until_client_closes();
        })],
    );
    let endpoint = RpcEndpoint::Path(srv.path.clone());
    let timeouts = RpcTimeouts {
        connect: Duration::from_secs(1),
        handshake_read: Duration::from_millis(700),
        frame_read: Duration::from_millis(120),
        write: Duration::from_secs(1),
        close: Duration::from_millis(200),
    };

    let (err, elapsed) = run_bounded(Duration::from_secs(2), "hs-vs-frame", move || {
        let cancel = CancelSignal::new();
        let mut conn = IpcConn::connect_and_handshake(&endpoint, "999", &timeouts, &cancel)
            .expect("throttled handshake within handshake_read must succeed");
        let mut nonce = 0u64;
        let t0 = Instant::now();
        let err = send_set_activity(
            &mut conn,
            Some(&json!({"name": "Test"})),
            &mut nonce,
            &timeouts,
            &cancel,
        )
        .expect_err("stalled SET_ACTIVITY must hit frame_read deadline");
        let elapsed = t0.elapsed();
        drop(conn);
        (err, elapsed)
    });
    assert_eq!(err.kind(), ErrorKind::TimedOut);
    assert!(
        elapsed >= Duration::from_millis(80) && elapsed < Duration::from_millis(600),
        "frame_read elapsed {elapsed:?} (should not wait for handshake_read)"
    );
    srv.join();
}

#[test]
fn connect_deadline_bounds_busy_endpoint() {
    let cancel = CancelSignal::new();

    #[cfg(windows)]
    {
        use super::tests_server::win_pipe_server::spawn_busy_single_instance_pipe;

        let path1 = unique_ipc_path("busy-timeout");
        let (srv1, holder1) =
            spawn_busy_single_instance_pipe(path1.clone(), Duration::from_millis(2500), false);
        let t0 = Instant::now();
        let err = run_bounded(Duration::from_millis(1500), "busy-pipe-connect", move || {
            let c = CancelSignal::new();
            IpcConn::connect_endpoint(&RpcEndpoint::Path(path1), Duration::from_millis(200), &c)
                .err()
                .expect("busy pipe must time out")
        });
        let elapsed = t0.elapsed();
        assert_eq!(err.kind(), ErrorKind::TimedOut, "expected TimedOut, got {err:?}");
        assert!(
            elapsed >= Duration::from_millis(140) && elapsed < Duration::from_millis(1000),
            "connect deadline elapsed {elapsed:?}"
        );
        let _ = srv1.join();
        let _ = holder1.join();

        let path2 = unique_ipc_path("busy-recover");
        let (srv2, holder2) =
            spawn_busy_single_instance_pipe(path2.clone(), Duration::from_millis(120), true);
        let conn = run_bounded(Duration::from_secs(2), "busy-pipe-recover", move || {
            let c = CancelSignal::new();
            IpcConn::connect_endpoint(&RpcEndpoint::Path(path2), Duration::from_millis(1000), &c)
                .expect("pipe freeing before deadline must connect")
        });
        drop(conn);
        let _ = srv2.join();
        let _ = holder2.join();
        let _ = cancel;
    }

    #[cfg(unix)]
    {
        let path = unique_ipc_path("expired-connect");
        let err = IpcConn::connect_endpoint(&RpcEndpoint::Path(path), Duration::ZERO, &cancel)
            .err()
            .expect("zero connect deadline must time out");
        assert_eq!(err.kind(), ErrorKind::TimedOut);

        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            let path_full = unique_ipc_path("linux-backlog");
            let _ = std::fs::remove_file(&path_full);
            let listener = std::os::unix::net::UnixListener::bind(&path_full).expect("bind");
            // SAFETY: Valid listening socket fd; tighten backlog to 1 to force `EAGAIN` on 3rd client.
            unsafe {
                libc::listen(listener.as_raw_fd(), 1);
            }
            let _c1 = std::os::unix::net::UnixStream::connect(&path_full).expect("c1");
            let _c2 = std::os::unix::net::UnixStream::connect(&path_full).expect("c2");
            let p_c = path_full.clone();
            let t0 = Instant::now();
            let err = run_bounded(Duration::from_millis(1500), "linux-backlog", move || {
                let c = CancelSignal::new();
                IpcConn::connect_endpoint(&RpcEndpoint::Path(p_c), Duration::from_millis(180), &c)
                    .err()
                    .expect("full backlog must time out")
            });
            let elapsed = t0.elapsed();
            let _ = std::fs::remove_file(&path_full);
            assert_eq!(err.kind(), ErrorKind::TimedOut);
            assert!(
                elapsed >= Duration::from_millis(120) && elapsed < Duration::from_millis(1200),
                "Linux connect backlog elapsed {elapsed:?}"
            );
        }
    }
}
