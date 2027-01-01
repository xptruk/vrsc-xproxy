// Project Name: vrsc-xproxy
// File: src/stratum/downstream.rs
// Author: Siptruk
// Change Log:
// - v1.3.0: Added early non-Verus/multi-algo Stratum filtering (disconnects Ethash/RandomX/CryptoNight clients to protect mux slots) and basic Verus mining.submit payload validation (5 params, 8-hex-char ntime).
// - v1.2.4: Added graceful shutdown and clear capacity-exhaustion warning log when mux_prefix_bytes worker slots are full.
// - v1.2.2: Added lightweight Linux kernel TCP_INFO (tcpi_rtt) reader to track miner -> proxy ping_ms without root/raw sockets or extra dependencies.
// - v1.0.0: Initial public release with downstream TCP Stratum server, idle timeout enforcement, and Verus mining.submit rewrite (params[3]).

use crate::state::AppState;
use crate::stratum::mux::ExtranonceMux;
use crate::stratum::{parse_worker_name, DownstreamSubmit, SubscribeContext, UpstreamEvent};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc, Mutex, RwLock};
use tracing::{debug, info, warn};

pub type WorkerSenderMap = Arc<RwLock<HashMap<u64, mpsc::Sender<String>>>>;

const WORKER_PING_INTERVAL_SECS: u64 = 10;

/// Returns true for known non-Verus / multi-algo mining RPC methods (Ethash, RandomX, CryptoNight).
fn is_non_verus_method(method: &str) -> bool {
    matches!(
        method,
        "eth_submitLogin"
            | "eth_getWork"
            | "eth_submitWork"
            | "eth_submitHashrate"
            | "eth_sign"
            | "login"
            | "getjob"
            | "submit"
            | "keepalived"
    )
}

/// Validates that a downstream mining.submit matches Verus/Equihash ordering:
/// [worker, job_id, ntime (8 hex chars), nonce_tail, solution].
fn is_valid_verus_submit(params: &[Value]) -> bool {
    if params.len() < 5 {
        return false;
    }
    let Some(ntime) = params[2].as_str() else {
        return false;
    };
    if ntime.len() != 8 || !ntime.chars().all(|c| c.is_ascii_hexdigit()) {
        return false;
    }
    let Some(sol) = params[4].as_str() else {
        return false;
    };
    !sol.is_empty() && sol.chars().all(|c| c.is_ascii_hexdigit())
}

/// Reads smoothed TCP RTT (in milliseconds) directly from the Linux kernel TCP_INFO socket option.
/// Zero extra packets, zero root/raw-socket privileges, and zero extra crate dependencies.
#[cfg(target_os = "linux")]
fn tcp_info_rtt_ms(stream: &TcpStream) -> Option<u64> {
    use std::os::unix::io::AsRawFd;

    const IPPROTO_TCP: i32 = 6;
    const TCP_INFO: i32 = 11;
    // Offset of `tcpi_rtt` (u32, microseconds) in Linux's `struct tcp_info`
    const TCPI_RTT_OFFSET: usize = 68;

    #[repr(C)]
    struct TcpInfoBuf([u8; 104]);

    extern "C" {
        fn getsockopt(
            sockfd: i32,
            level: i32,
            optname: i32,
            optval: *mut std::ffi::c_void,
            optlen: *mut u32,
        ) -> i32;
    }

    let mut info = TcpInfoBuf([0u8; 104]);
    let mut len = std::mem::size_of::<TcpInfoBuf>() as u32;
    let fd = stream.as_raw_fd();

    let rc = unsafe {
        getsockopt(
            fd,
            IPPROTO_TCP,
            TCP_INFO,
            (&mut info as *mut TcpInfoBuf).cast(),
            &mut len,
        )
    };
    if rc != 0 || (len as usize) < TCPI_RTT_OFFSET + 4 {
        return None;
    }

    let rtt_bytes = [
        info.0[TCPI_RTT_OFFSET],
        info.0[TCPI_RTT_OFFSET + 1],
        info.0[TCPI_RTT_OFFSET + 2],
        info.0[TCPI_RTT_OFFSET + 3],
    ];
    let rtt_us = u32::from_ne_bytes(rtt_bytes);
    if rtt_us == 0 {
        return None;
    }
    Some((rtt_us as f64 / 1000.0).round() as u64)
}

#[cfg(not(target_os = "linux"))]
fn tcp_info_rtt_ms(_stream: &TcpStream) -> Option<u64> {
    None
}

#[allow(clippy::too_many_arguments)]
pub async fn run_downstream_server(
    bind_addr: String,
    mux_prefix_bytes: usize,
    client_timeout_secs: u64,
    state: AppState,
    sub_ctx: Arc<RwLock<SubscribeContext>>,
    bcast_tx: broadcast::Sender<UpstreamEvent>,
    submit_tx: mpsc::Sender<DownstreamSubmit>,
    mut reply_rx: mpsc::Receiver<(u64, String)>,
) {
    let listener = TcpListener::bind(&bind_addr)
        .await
        .expect("Failed to bind downstream Stratum TCP port");
    info!(
        "Downstream Stratum server listening on {} (timeout={}s)",
        bind_addr, client_timeout_secs
    );

    let mux = Arc::new(Mutex::new(ExtranonceMux::new(mux_prefix_bytes)));
    let worker_senders: WorkerSenderMap = Arc::new(RwLock::new(HashMap::new()));

    // Route upstream share replies back to their originating downstream worker
    let senders_for_replies = worker_senders.clone();
    tokio::spawn(async move {
        while let Some((worker_id, json_line)) = reply_rx.recv().await {
            if let Some(tx) = senders_for_replies.read().await.get(&worker_id).cloned() {
                let _ = tx.send(json_line).await;
            }
        }
    });

    let mut next_worker_id: u64 = 1;
    loop {
        match listener.accept().await {
            Ok((mut stream, addr)) => {
                let worker_id = next_worker_id;
                next_worker_id += 1;

                let (prefix, max_slots, prefix_bytes) = {
                    let mut m = mux.lock().await;
                    (m.allocate_prefix(), m.max_slots(), m.prefix_bytes())
                };
                let prefix = match prefix {
                    Some(p) => p,
                    None => {
                        warn!(
                            "Worker slot capacity full (mux_prefix_bytes={}, max_slots={}); rejecting connection from {}",
                            prefix_bytes, max_slots, addr
                        );
                        let _ = stream.shutdown().await;
                        continue;
                    }
                };

                let state_c = state.clone();
                let sub_ctx_c = sub_ctx.clone();
                let bcast_rx = bcast_tx.subscribe();
                let submit_tx_c = submit_tx.clone();
                let mux_c = mux.clone();
                let senders_c = worker_senders.clone();

                tokio::spawn(async move {
                    handle_worker(
                        worker_id,
                        stream,
                        addr.to_string(),
                        prefix,
                        client_timeout_secs,
                        state_c,
                        sub_ctx_c,
                        bcast_rx,
                        submit_tx_c,
                        mux_c,
                        senders_c,
                    )
                    .await;
                });
            }
            Err(e) => {
                warn!("Downstream accept error: {}", e);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_worker(
    worker_id: u64,
    stream: TcpStream,
    remote_addr: String,
    slot_prefix: String,
    client_timeout_secs: u64,
    state: AppState,
    sub_ctx: Arc<RwLock<SubscribeContext>>,
    mut bcast_rx: broadcast::Receiver<UpstreamEvent>,
    submit_tx: mpsc::Sender<DownstreamSubmit>,
    mux: Arc<Mutex<ExtranonceMux>>,
    worker_senders: WorkerSenderMap,
) {
    let initial_ping = tcp_info_rtt_ms(&stream);
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let (reply_tx, mut reply_rx) = mpsc::channel::<String>(64);
    let read_timeout = Duration::from_secs(client_timeout_secs.max(30));
    let mut ping_ticker = tokio::time::interval(Duration::from_secs(WORKER_PING_INTERVAL_SECS));

    worker_senders.write().await.insert(worker_id, reply_tx);
    state
        .register_worker(worker_id, remote_addr.clone(), slot_prefix.clone())
        .await;
    if initial_ping.is_some() {
        state.set_worker_ping(worker_id, initial_ping).await;
    }
    info!(
        "Worker #{} connected from {} (prefix={})",
        worker_id, remote_addr, slot_prefix
    );

    let mut line_buf = String::new();
    loop {
        line_buf.clear();
        tokio::select! {
            _ = ping_ticker.tick() => {
                if let Some(ms) = tcp_info_rtt_ms(reader.get_ref().as_ref()) {
                    state.set_worker_ping(worker_id, Some(ms)).await;
                }
            }
            read_res = tokio::time::timeout(read_timeout, reader.read_line(&mut line_buf)) => {
                match read_res {
                    Err(_) => {
                        warn!(
                            "Worker #{} timed out after {}s without activity",
                            worker_id,
                            read_timeout.as_secs()
                        );
                        break;
                    }
                    Ok(Ok(0)) => break,
                    Ok(Ok(_)) => {
                        let trimmed = line_buf.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let req: Value = match serde_json::from_str(trimmed) {
                            Ok(v) => v,
                            Err(_) => {
                                warn!("Worker #{} ({}) sent non-JSON line; ignoring", worker_id, remote_addr);
                                continue;
                            }
                        };
                        let req_id = req.get("id").cloned().unwrap_or(Value::Null);
                        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");

                        if is_non_verus_method(method) {
                            warn!(
                                "Rejected non-Verus protocol method '{}' from worker #{} ({}); freeing mux slot",
                                method, worker_id, remote_addr
                            );
                            let err_resp = json!({
                                "id": req_id,
                                "result": Value::Null,
                                "error": [20, "Unsupported protocol: Verus/Equihash Stratum only", Value::Null]
                            });
                            let _ = write_line(&mut write_half, &err_resp.to_string()).await;
                            break;
                        }

                        match method {
                            "mining.subscribe" => {
                                if let Some(agent) = req.get("params").and_then(|p| p.get(0)).and_then(|v| v.as_str()) {
                                    state.update_worker_identity(worker_id, None, Some(agent.to_string())).await;
                                }
                                let ctx = sub_ctx.read().await.clone();
                                let (worker_en1, worker_en2_sz) = mux
                                    .lock()
                                    .await
                                    .derive_worker_extranonce(&ctx.extranonce1, ctx.extranonce2_size, &slot_prefix);

                                let resp = json!({
                                    "id": req_id,
                                    "result": [
                                        [["mining.set_difficulty", "1"], ["mining.notify", "1"]],
                                        worker_en1,
                                        worker_en2_sz
                                    ],
                                    "error": Value::Null
                                });
                                if write_line(&mut write_half, &resp.to_string()).await.is_err() {
                                    break;
                                }
                                if let Some(t) = ctx.last_set_target {
                                    let _ = write_line(&mut write_half, &t).await;
                                }
                                if let Some(d) = ctx.last_set_difficulty {
                                    let _ = write_line(&mut write_half, &d).await;
                                }
                                if let Some(n) = ctx.last_notify {
                                    let _ = write_line(&mut write_half, &n).await;
                                }
                            }
                            "mining.authorize" => {
                                let raw_user = req
                                    .get("params")
                                    .and_then(|p| p.get(0))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("");
                                let parsed_name = parse_worker_name(raw_user, worker_id);
                                state.update_worker_identity(worker_id, Some(parsed_name), None).await;

                                let resp = json!({
                                    "id": req_id,
                                    "result": true,
                                    "error": Value::Null
                                });
                                if write_line(&mut write_half, &resp.to_string()).await.is_err() {
                                    break;
                                }
                            }
                            "mining.submit" => {
                                if let Some(ms) = tcp_info_rtt_ms(reader.get_ref().as_ref()) {
                                    state.set_worker_ping(worker_id, Some(ms)).await;
                                }
                                let mut payload = req.clone();
                                let up_en2_sz = sub_ctx.read().await.extranonce2_size;
                                let valid_submit = payload
                                    .get("params")
                                    .and_then(|p| p.as_array())
                                    .map(|p| is_valid_verus_submit(p))
                                    .unwrap_or(false);
                                if !valid_submit {
                                    warn!(
                                        "Dropped invalid Verus mining.submit from worker #{} ({})",
                                        worker_id, remote_addr
                                    );
                                    let err_resp = json!({
                                        "id": req_id,
                                        "result": false,
                                        "error": [20, "Invalid Verus mining.submit format", Value::Null]
                                    });
                                    let _ = write_line(&mut write_half, &err_resp.to_string()).await;
                                    continue;
                                }
                                if let Some(params) = payload.get_mut("params").and_then(|p| p.as_array_mut()) {
                                    // Verus / Equihash Stratum submit params:
                                    // [worker, job_id, ntime, nonce_tail (extranonce2), solution]
                                    let job_id = params.get(1).and_then(|v| v.as_str()).unwrap_or("-").to_string();
                                    let ntime = params.get(2).and_then(|v| v.as_str()).unwrap_or("-").to_string();
                                    if let Some(en2_val) = params.get_mut(3) {
                                        if let Some(en2_str) = en2_val.as_str() {
                                            let merged = mux.lock().await.rewrite_submit_extranonce2(
                                                up_en2_sz,
                                                &slot_prefix,
                                                en2_str,
                                            );
                                            info!(
                                                "Worker #{} submit job={} ntime={} en2={}->{}",
                                                worker_id, job_id, ntime, en2_str, merged
                                            );
                                            *en2_val = Value::String(merged);
                                        }
                                    }
                                }
                                let _ = submit_tx
                                    .send(DownstreamSubmit {
                                        worker_id,
                                        client_req_id: req_id,
                                        payload,
                                    })
                                    .await;
                            }
                            _ => {
                                let resp = json!({
                                    "id": req_id,
                                    "result": true,
                                    "error": Value::Null
                                });
                                let _ = write_line(&mut write_half, &resp.to_string()).await;
                            }
                        }
                    }
                    Ok(Err(_)) => break,
                }
            }
            Ok(ev) = bcast_rx.recv() => {
                debug!("Worker #{} forwarding upstream event: {}", worker_id, ev.method);
                if write_line(&mut write_half, &ev.raw_line).await.is_err() {
                    break;
                }
            }
            Some(reply_line) = reply_rx.recv() => {
                if write_line(&mut write_half, &reply_line).await.is_err() {
                    break;
                }
            }
        }
    }

    worker_senders.write().await.remove(&worker_id);
    state.remove_worker(worker_id).await;
    mux.lock().await.release_prefix(&slot_prefix);
    info!("Worker #{} disconnected ({})", worker_id, remote_addr);
}

async fn write_line<W: AsyncWriteExt + Unpin>(writer: &mut W, line: &str) -> Result<(), std::io::Error> {
    writer.write_all(line.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await
}