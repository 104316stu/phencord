//! Real compiled `.wasm` end-to-end and adversarial sandbox tests under
//! Wasmtime Pulley64.

#![forbid(unsafe_code)]

#[path = "wasm_e2e/concurrency.rs"] mod concurrency;
#[path = "wasm_e2e/frozen_v2.rs"] mod frozen_v2;
#[path = "wasm_e2e/full_logs.rs"] mod full_logs;
#[path = "wasm_e2e/gateway_filter.rs"] mod gateway_filter;
#[path = "wasm_e2e/helpers.rs"] mod helpers;
#[path = "wasm_e2e/late_start.rs"] mod late_start;
#[path = "wasm_e2e/many_servers.rs"] mod many_servers;
#[path = "wasm_e2e/people_menu.rs"] mod people_menu;
#[path = "wasm_e2e/pilots.rs"] mod pilots;
#[path = "wasm_e2e/sandbox.rs"] mod sandbox;
#[path = "wasm_e2e/v2_adversarial.rs"] mod v2_adversarial;
#[path = "wasm_e2e/wave3a.rs"] mod wave3a;
