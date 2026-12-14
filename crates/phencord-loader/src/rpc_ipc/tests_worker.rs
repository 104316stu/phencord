//! Worker lifecycle, exponential backoff, recovery, and clean shutdown tests for `rpc_ipc`.

use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::protocol::{RpcEndpoint, RpcTimeouts};
use super::tests_server::{
    read_wire_frame, serve_handshake_and_activity, unique_ipc_path, ScriptedServer,
};
use super::worker::{BackoffConfig, ReconnectBackoff, RpcController, RpcTiming};
use super::CustomRpcSnapshot;

#[test]
fn backoff_schedule_doubles_and_caps_above_discord_throttle() {
    let cfg = BackoffConfig::PRODUCTION;
    assert!(cfg.max > Duration::from_secs(30), "cap must stay below 1/30s throttle");
    assert!(
        RpcTimeouts::PRODUCTION.handshake_read > Duration::from_secs(30),
        "handshake deadline must cover Discord's 30 s per-app throttle queue"
    );
    assert!(
        RpcTimeouts::PRODUCTION.frame_read < RpcTimeouts::PRODUCTION.handshake_read,
        "normal frame deadline should be tighter than handshake deadline"
    );

    let mut b = ReconnectBackoff::default();
    let now = Instant::now();
    let seq: Vec<u64> = (0..6)
        .map(|_| b.record_transport_failure(now, &cfg).as_secs())
        .collect();
    assert_eq!(seq, vec![5, 10, 20, 40, 60, 60]);

    b.reset();
    assert_eq!(b.record_refused(now, &cfg), Duration::from_secs(30));
    assert_eq!(b.record_transport_failure(now, &cfg), Duration::from_secs(10));
    b.reset();
    assert_eq!(b.record_transport_failure(now, &cfg), Duration::from_secs(5));
}

#[test]
fn worker_recovers_after_stall_with_exponential_backoff() {
    let seen_activities: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let (done_tx, done_rx) = mpsc::channel();
    let seen1 = Arc::clone(&seen_activities);
    let seen4 = Arc::clone(&seen_activities);

    let srv = ScriptedServer::spawn(
        "backoff-recover",
        vec![
            // Conn 1: healthy SET_ACTIVITY, then stalls on the next PING.
            Box::new(move |s| {
                if let Some(req) = serve_handshake_and_activity(s) {
                    seen1.lock().unwrap().push(req);
                }
                let _ = read_wire_frame(s); // ping -> intentionally no reply
                s.wait_until_client_closes();
            }),
            // Conn 2: stalls on handshake -> triggers backoff #2.
            Box::new(|s| {
                let _ = read_wire_frame(s);
                s.wait_until_client_closes();
            }),
            // Conn 3: stalls on handshake -> triggers backoff #3.
            Box::new(|s| {
                let _ = read_wire_frame(s);
                s.wait_until_client_closes();
            }),
            // Conn 4: recovers cleanly and receives re-sent activity.
            Box::new(move |s| {
                if let Some(req) = serve_handshake_and_activity(s) {
                    seen4.lock().unwrap().push(req);
                    let _ = done_tx.send(());
                }
                s.wait_until_client_closes();
            }),
        ],
    );

    let timing = RpcTiming {
        timeouts: RpcTimeouts {
            connect: Duration::from_millis(300),
            handshake_read: Duration::from_millis(120),
            frame_read: Duration::from_millis(120),
            write: Duration::from_millis(300),
            close: Duration::from_millis(150),
        },
        backoff: BackoffConfig {
            initial: Duration::from_millis(150),
            max: Duration::from_millis(1200),
            refused_retry: Duration::from_millis(400),
            poll_interval: Duration::from_millis(80),
            music_poll_interval: Duration::from_secs(60),
        },
    };
    let ctrl = RpcController::new_for_test(RpcEndpoint::Path(srv.path.clone()), timing);
    ctrl.update_custom_rpc(CustomRpcSnapshot {
        active: true,
        app_id: "123456789".to_owned(),
        activity: Some(json!({ "name": "Phencord", "details": "Recover test" })),
    });

    done_rx
        .recv_timeout(Duration::from_secs(6))
        .expect("worker must recover and re-send activity after stalls");

    ctrl.update_custom_rpc(CustomRpcSnapshot::default());
    assert!(
        ctrl.wait_worker_stopped(Duration::from_secs(2)),
        "worker must stop cleanly on disable"
    );

    let times = srv.connect_times.lock().unwrap().clone();
    assert_eq!(times.len(), 4, "expected 4 connections, got {}", times.len());
    let gap_2_to_3 = times[2].saturating_duration_since(times[1]);
    let gap_3_to_4 = times[3].saturating_duration_since(times[2]);
    assert!(
        gap_3_to_4 > gap_2_to_3 + Duration::from_millis(80),
        "expected growing exponential backoff between retries: gap_2_to_3={gap_2_to_3:?}, gap_3_to_4={gap_3_to_4:?}"
    );
    assert_eq!(
        seen_activities.lock().unwrap().len(),
        2,
        "activity must be sent initially and restored on recovery"
    );
    srv.join();
}

#[test]
fn worker_shuts_down_promptly_while_blocked_in_read_and_respawns() {
    let (blocked_tx, blocked_rx) = mpsc::channel();
    let (recovered_tx, recovered_rx) = mpsc::channel();

    let srv = ScriptedServer::spawn(
        "shutdown-read",
        vec![
            // Conn 1: reads handshake and stalls forever (client timeout is 10s).
            Box::new(move |s| {
                let _ = read_wire_frame(s);
                let _ = blocked_tx.send(());
                s.wait_until_client_closes();
            }),
            // Conn 2: after re-enable, serves healthy handshake + activity.
            Box::new(move |s| {
                if serve_handshake_and_activity(s).is_some() {
                    let _ = recovered_tx.send(());
                }
                s.wait_until_client_closes();
            }),
        ],
    );

    let timing = RpcTiming {
        timeouts: RpcTimeouts {
            connect: Duration::from_secs(2),
            handshake_read: Duration::from_secs(10),
            frame_read: Duration::from_secs(10),
            write: Duration::from_secs(2),
            close: Duration::from_millis(200),
        },
        backoff: BackoffConfig {
            initial: Duration::from_secs(10),
            max: Duration::from_secs(60),
            refused_retry: Duration::from_secs(30),
            poll_interval: Duration::from_secs(5),
            music_poll_interval: Duration::from_secs(60),
        },
    };
    let ctrl = RpcController::new_for_test(RpcEndpoint::Path(srv.path.clone()), timing);
    let active_snap = CustomRpcSnapshot {
        active: true,
        app_id: "123456789".to_owned(),
        activity: Some(json!({ "name": "Phencord", "details": "Shutdown test" })),
    };

    ctrl.update_custom_rpc(active_snap.clone());
    blocked_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("worker must reach blocked handshake read");
    std::thread::sleep(Duration::from_millis(40));

    let t0 = Instant::now();
    ctrl.update_custom_rpc(CustomRpcSnapshot::default());
    assert!(
        ctrl.wait_worker_stopped(Duration::from_secs(2)),
        "worker must abort 10s read and exit promptly when disabled"
    );
    let stop_elapsed = t0.elapsed();
    assert!(
        stop_elapsed < Duration::from_millis(1200),
        "shutdown took {stop_elapsed:?}, expected immediate cancellation far below 10s timeout"
    );

    ctrl.update_custom_rpc(active_snap);
    recovered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("re-enabled worker must respawn and publish activity");
    ctrl.update_custom_rpc(CustomRpcSnapshot::default());
    assert!(ctrl.wait_worker_stopped(Duration::from_secs(2)));
    srv.join();
}

#[test]
fn worker_shuts_down_promptly_while_sleeping_in_backoff() {
    let missing = unique_ipc_path("missing-backoff");
    let timing = RpcTiming {
        timeouts: RpcTimeouts {
            connect: Duration::from_millis(100),
            handshake_read: Duration::from_millis(100),
            frame_read: Duration::from_millis(100),
            write: Duration::from_millis(100),
            close: Duration::from_millis(100),
        },
        backoff: BackoffConfig {
            initial: Duration::from_secs(10),
            max: Duration::from_secs(60),
            refused_retry: Duration::from_secs(30),
            poll_interval: Duration::from_secs(5),
            music_poll_interval: Duration::from_secs(60),
        },
    };
    let ctrl = RpcController::new_for_test(RpcEndpoint::Path(missing), timing);
    ctrl.update_custom_rpc(CustomRpcSnapshot {
        active: true,
        app_id: "123456789".to_owned(),
        activity: Some(json!({ "name": "Phencord" })),
    });
    std::thread::sleep(Duration::from_millis(120));

    let t0 = Instant::now();
    ctrl.update_custom_rpc(CustomRpcSnapshot::default());
    assert!(
        ctrl.wait_worker_stopped(Duration::from_secs(1)),
        "worker must wake from 10s backoff and exit on disable"
    );
    assert!(
        t0.elapsed() < Duration::from_millis(500),
        "backoff shutdown took {:?}",
        t0.elapsed()
    );
}

#[test]
fn worker_shuts_down_promptly_while_blocked_in_frame_read() {
    let (blocked_tx, blocked_rx) = mpsc::channel();
    let srv = ScriptedServer::spawn(
        "shutdown-frame",
        vec![Box::new(move |s| {
            let _ = read_wire_frame(s);
            let _ = super::tests_server::write_wire_frame(
                s,
                super::protocol::IPC_OP_FRAME,
                &super::tests_server::ready_frame(),
            );
            // Receive SET_ACTIVITY and intentionally never answer.
            let _ = read_wire_frame(s);
            let _ = blocked_tx.send(());
            s.wait_until_client_closes();
        })],
    );

    let timing = RpcTiming {
        timeouts: RpcTimeouts {
            connect: Duration::from_secs(2),
            handshake_read: Duration::from_secs(10),
            frame_read: Duration::from_secs(10),
            write: Duration::from_secs(2),
            close: Duration::from_secs(5),
        },
        backoff: BackoffConfig {
            initial: Duration::from_secs(10),
            max: Duration::from_secs(60),
            refused_retry: Duration::from_secs(30),
            poll_interval: Duration::from_secs(5),
            music_poll_interval: Duration::from_secs(60),
        },
    };
    let ctrl = RpcController::new_for_test(RpcEndpoint::Path(srv.path.clone()), timing);
    ctrl.update_custom_rpc(CustomRpcSnapshot {
        active: true,
        app_id: "123456789".to_owned(),
        activity: Some(json!({ "name": "Phencord", "details": "Frame stall" })),
    });
    blocked_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("worker must reach blocked SET_ACTIVITY read");
    std::thread::sleep(Duration::from_millis(40));

    let t0 = Instant::now();
    ctrl.update_custom_rpc(CustomRpcSnapshot::default());
    assert!(
        ctrl.wait_worker_stopped(Duration::from_secs(2)),
        "worker must abort 10s SET_ACTIVITY read and exit promptly without stalling on close"
    );
    assert!(
        t0.elapsed() < Duration::from_millis(1200),
        "frame-read shutdown took {:?}",
        t0.elapsed()
    );
    srv.join();
}
