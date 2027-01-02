// Project Name: vrsc-xproxy
// File: src/stratum/upstream.rs
// Author: Siptruk
// Change Log:
// - v1.3.0: Added switch_rx channel (mpsc::Receiver<usize>) and DisconnectReason::ManualSwitch to support instant manual pool switching via POST /api/pools/switch without incrementing failovers.
// - v1.2.5: Replaced random HashMap eviction with FIFO VecDeque<String> for job caching (MAX_CACHED_JOBS = 64), switched sub_ctx.try_read() to sub_ctx.read().await, and added warning logs when actual_diff cannot be computed.
// - v1.2.4: Added enable_actual_diff parameter to run_upstream_loop and handle_connection so VerusHash v2.3 actual_diff computation is skipped when disabled in config.toml.
// - v1.2.2: Wired VerusHash v2.3 FFI helper (compute_actual_diff) into submit_rx.recv() using cached JobContext (last 20 jobs) and extranonce1, forwarded actual_diff into state.record_share, and added periodic background TCP ping task (every 30s) via state.set_pool_ping.
// - v1.0.0: Initial public release with TCP/TLS upstream Stratum client (aws_lc_rs), clean idle EOF handling, 256-bit target parsing, and automatic failover.

use crate::config::PoolConfig;
use crate::state::AppState;
use crate::stratum::{verushash, DownstreamSubmit, SubscribeContext, UpstreamEvent};
use rustls::pki_types::ServerName;
use rustls::ClientConfig;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::ErrorKind;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, RwLock};
use tokio_rustls::TlsConnector;
use tracing::{error, info, warn};

pub type DownstreamReplyTx = mpsc::Sender<(u64, String)>;

// Standard Bitcoin/Verus diff-1 target: 0x00000000ffff0000 * 2^192
const DIFF1_TARGET_F64: f64 = 0x0000_0000_ffff_0000_u64 as f64 * 6.277_101_735_386_681_e57;
const POOL_PING_INTERVAL_SECS: u64 = 30;
const POOL_PING_TIMEOUT_SECS: u64 = 5;
const MAX_CACHED_JOBS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DisconnectReason {
    CleanClose,
    Error,
    ManualSwitch(usize),
}

#[derive(Debug, Clone)]
struct JobContext {
    version: String,
    prevhash: String,
    merkleroot: String,
    reserved: String,
    nbits: String,
}

struct PendingShare {
    worker_id: u64,
    client_req_id: Value,
    sent_at: Instant,
    actual_diff: Option<f64>,
}

fn build_tls_connector() -> TlsConnector {
    let mut root_store = rustls::RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("Failed to configure TLS protocol versions")
        .with_root_certificates(root_store)
        .with_no_client_auth();
    TlsConnector::from(Arc::new(config))
}

async fn send_json_line<W: AsyncWriteExt + Unpin>(writer: &mut W, value: &Value) -> Result<(), String> {
    let mut line = serde_json::to_string(value).map_err(|e| e.to_string())?;
    line.push('\n');
    writer
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("Upstream write error: {}", e))?;
    writer
        .flush()
        .await
        .map_err(|e| format!("Upstream flush error: {}", e))
}

/// Measures raw TCP 3-way handshake RTT from proxy to an upstream pool without TLS/Stratum overhead.
async fn tcp_ping_pool(endpoint: &str) -> Option<u64> {
    let start = Instant::now();
    match tokio::time::timeout(
        Duration::from_secs(POOL_PING_TIMEOUT_SECS),
        TcpStream::connect(endpoint),
    )
    .await
    {
        Ok(Ok(stream)) => {
            let ms = start.elapsed().as_millis() as u64;
            drop(stream);
            Some(ms)
        }
        _ => None,
    }
}

/// Periodically measures TCP ping (proxy -> pool) for every configured pool.
fn spawn_pool_pinger(pools: Vec<PoolConfig>, state: AppState) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(POOL_PING_INTERVAL_SECS));
        loop {
            ticker.tick().await;
            for (idx, pool) in pools.iter().enumerate() {
                let ping_ms = tcp_ping_pool(&pool.endpoint()).await;
                state.set_pool_ping(idx, ping_ms).await;
            }
        }
    });
}

/// Converts a full 32-byte (64 hex char) big-endian Stratum target into difficulty relative to diff-1.
fn parse_target_difficulty(target_hex: &str) -> Option<f64> {
    let clean = target_hex.trim_start_matches("0x").trim();
    if clean.is_empty() {
        return None;
    }

    let padded = if clean.len() < 64 {
        format!("{:0>64}", clean)
    } else {
        clean[..64].to_string()
    };

    let bytes = hex::decode(&padded).ok()?;
    let mut target_f64 = 0.0_f64;
    for byte in bytes {
        target_f64 = target_f64 * 256.0 + (byte as f64);
    }

    if target_f64 <= 0.0 || !target_f64.is_finite() {
        return None;
    }

    Some((DIFF1_TARGET_F64 / target_f64).max(0.000001))
}

/// Parses mining.set_difficulty params[0] whether encoded as a JSON number or string.
fn parse_difficulty_value(val: &Value) -> Option<f64> {
    let parsed = match val {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }?;

    if parsed > 0.0 && parsed.is_finite() {
        Some(parsed)
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn run_upstream_loop(
    pools: Vec<PoolConfig>,
    enable_actual_diff: bool,
    state: AppState,
    sub_ctx: Arc<RwLock<SubscribeContext>>,
    bcast_tx: broadcast::Sender<UpstreamEvent>,
    mut submit_rx: mpsc::Receiver<DownstreamSubmit>,
    mut switch_rx: mpsc::Receiver<usize>,
    reply_tx: DownstreamReplyTx,
) {
    spawn_pool_pinger(pools.clone(), state.clone());

    let tls_connector = build_tls_connector();
    let mut pool_idx = 0usize;

    loop {
        let pool = &pools[pool_idx];
        info!(
            "Connecting to upstream pool [{}] ({}, tls={})...",
            pool.name,
            pool.endpoint(),
            pool.tls
        );

        let connect_start = Instant::now();
        let tcp_res = tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(pool.endpoint())).await;

        let tcp_stream = match tcp_res {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => {
                warn!("Pool [{}] TCP connect failed: {}", pool.name, e);
                state.record_pool_failover(pool_idx).await;
                pool_idx = (pool_idx + 1) % pools.len();
                tokio::time::sleep(Duration::from_secs(3)).await;
                continue;
            }
            Err(_) => {
                warn!("Pool [{}] TCP connect timed out", pool.name);
                state.record_pool_failover(pool_idx).await;
                pool_idx = (pool_idx + 1) % pools.len();
                tokio::time::sleep(Duration::from_secs(3)).await;
                continue;
            }
        };

        let reason = if pool.tls {
            let server_name = match ServerName::try_from(pool.host.clone()) {
                Ok(n) => n,
                Err(e) => {
                    error!("Invalid TLS server name {}: {}", pool.host, e);
                    state.record_pool_failover(pool_idx).await;
                    pool_idx = (pool_idx + 1) % pools.len();
                    continue;
                }
            };
            match tls_connector.connect(server_name, tcp_stream).await {
                Ok(tls_stream) => {
                    let latency = connect_start.elapsed().as_millis() as u64;
                    let (r, w) = tokio::io::split(tls_stream);
                    handle_connection(
                        pool_idx,
                        pool,
                        enable_actual_diff,
                        latency,
                        BufReader::new(r),
                        w,
                        &state,
                        &sub_ctx,
                        &bcast_tx,
                        &mut submit_rx,
                        &mut switch_rx,
                        &reply_tx,
                    )
                    .await
                }
                Err(e) => {
                    warn!("Pool [{}] TLS handshake failed: {}", pool.name, e);
                    DisconnectReason::Error
                }
            }
        } else {
            let latency = connect_start.elapsed().as_millis() as u64;
            let (r, w) = tokio::io::split(tcp_stream);
            handle_connection(
                pool_idx,
                pool,
                enable_actual_diff,
                latency,
                BufReader::new(r),
                w,
                &state,
                &sub_ctx,
                &bcast_tx,
                &mut submit_rx,
                &mut switch_rx,
                &reply_tx,
            )
            .await
        };

        match reason {
            DisconnectReason::CleanClose => {
                info!(
                    "Pool [{}] closed idle/clean connection; reconnecting to same pool in 3s...",
                    pool.name
                );
                state.set_pool_active(pool_idx, false, None).await;
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
            DisconnectReason::Error => {
                state.record_pool_failover(pool_idx).await;
                pool_idx = (pool_idx + 1) % pools.len();
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
            DisconnectReason::ManualSwitch(target_idx) => {
                let next_idx = target_idx % pools.len();
                info!(
                    "Manual pool switch requested: [{}] -> [{}]",
                    pool.name, pools[next_idx].name
                );
                state.set_pool_active(pool_idx, false, None).await;
                pool_idx = next_idx;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_connection<R, W>(
    pool_idx: usize,
    pool: &PoolConfig,
    enable_actual_diff: bool,
    connect_latency_ms: u64,
    mut reader: BufReader<R>,
    mut writer: W,
    state: &AppState,
    sub_ctx: &Arc<RwLock<SubscribeContext>>,
    bcast_tx: &broadcast::Sender<UpstreamEvent>,
    submit_rx: &mut mpsc::Receiver<DownstreamSubmit>,
    switch_rx: &mut mpsc::Receiver<usize>,
    reply_tx: &DownstreamReplyTx,
) -> DisconnectReason
where
    R: tokio::io::AsyncRead + Unpin,
    W: AsyncWriteExt + Unpin,
{
    let subscribe_msg = json!({
        "id": 1,
        "method": "mining.subscribe",
        "params": [format!("vrsc-xproxy/{}", env!("CARGO_PKG_VERSION"))]
    });
    if let Err(e) = send_json_line(&mut writer, &subscribe_msg).await {
        warn!("Failed to send mining.subscribe to [{}]: {}", pool.name, e);
        return DisconnectReason::Error;
    }

    let auth_msg = json!({
        "id": 2,
        "method": "mining.authorize",
        "params": [pool.auth_user(), pool.password]
    });
    if let Err(e) = send_json_line(&mut writer, &auth_msg).await {
        warn!("Failed to send mining.authorize to [{}]: {}", pool.name, e);
        return DisconnectReason::Error;
    }

    state.set_pool_active(pool_idx, true, Some(connect_latency_ms)).await;
    info!("Connected to upstream pool [{}] ({} ms)", pool.name, connect_latency_ms);

    let mut next_upstream_id: u64 = 100;
    let mut pending_shares: HashMap<u64, PendingShare> = HashMap::new();
    let mut jobs: HashMap<String, JobContext> = HashMap::new();
    let mut job_order: VecDeque<String> = VecDeque::with_capacity(MAX_CACHED_JOBS);
    let mut line_buf = String::new();

    loop {
        line_buf.clear();
        tokio::select! {
            Some(target_idx) = switch_rx.recv() => {
                return DisconnectReason::ManualSwitch(target_idx);
            }
            read_res = reader.read_line(&mut line_buf) => {
                match read_res {
                    Ok(0) => {
                        info!("Upstream pool [{}] closed connection (EOF)", pool.name);
                        return DisconnectReason::CleanClose;
                    }
                    Ok(_) => {
                        let trimmed = line_buf.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let msg: Value = match serde_json::from_str(trimmed) {
                            Ok(v) => v,
                            Err(e) => {
                                warn!("Malformed JSON from upstream: {} ({})", e, trimmed);
                                continue;
                            }
                        };

                        if let Some(method) = msg.get("method").and_then(|m| m.as_str()) {
                            match method {
                                "mining.set_target" => {
                                    match msg.get("params").and_then(|p| p.get(0)).and_then(|v| v.as_str()) {
                                        Some(t) => {
                                            if let Some(d) = parse_target_difficulty(t) {
                                                info!("Pool [{}] set_target={} -> diff={:.8}", pool.name, t, d);
                                                state.set_difficulty(d).await;
                                            } else {
                                                warn!("Pool [{}] unparseable set_target={}", pool.name, t);
                                            }
                                        }
                                        None => {
                                            warn!("Pool [{}] malformed mining.set_target payload: {}", pool.name, trimmed);
                                        }
                                    }
                                    sub_ctx.write().await.last_set_target = Some(trimmed.to_string());
                                }
                                "mining.set_difficulty" => {
                                    match msg.get("params").and_then(|p| p.get(0)).and_then(parse_difficulty_value) {
                                        Some(d) => {
                                            info!("Pool [{}] set_difficulty={:.8}", pool.name, d);
                                            state.set_difficulty(d).await;
                                        }
                                        None => {
                                            warn!("Pool [{}] unparseable mining.set_difficulty payload: {}", pool.name, trimmed);
                                        }
                                    }
                                    sub_ctx.write().await.last_set_difficulty = Some(trimmed.to_string());
                                }
                                "mining.notify" => {
                                    if enable_actual_diff {
                                        if let Some(params) = msg.get("params").and_then(|p| p.as_array()) {
                                            if params.len() >= 7 {
                                                if let (
                                                    Some(job_id),
                                                    Some(version),
                                                    Some(prevhash),
                                                    Some(merkleroot),
                                                    Some(reserved),
                                                    Some(nbits),
                                                ) = (
                                                    params[0].as_str(),
                                                    params[1].as_str(),
                                                    params[2].as_str(),
                                                    params[3].as_str(),
                                                    params[4].as_str(),
                                                    params[6].as_str(),
                                                ) {
                                                    let job_key = job_id.to_string();
                                                    if !jobs.contains_key(&job_key) {
                                                        if job_order.len() >= MAX_CACHED_JOBS {
                                                            if let Some(oldest_key) = job_order.pop_front() {
                                                                jobs.remove(&oldest_key);
                                                            }
                                                        }
                                                        job_order.push_back(job_key.clone());
                                                    }
                                                    jobs.insert(
                                                        job_key,
                                                        JobContext {
                                                            version: version.to_string(),
                                                            prevhash: prevhash.to_string(),
                                                            merkleroot: merkleroot.to_string(),
                                                            reserved: reserved.to_string(),
                                                            nbits: nbits.to_string(),
                                                        },
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    sub_ctx.write().await.last_notify = Some(trimmed.to_string());
                                }
                                other => {
                                    info!("Pool [{}] unhandled method '{}': {}", pool.name, other, trimmed);
                                }
                            }
                            let _ = bcast_tx.send(UpstreamEvent {
                                raw_line: trimmed.to_string(),
                                method: method.to_string(),
                            });
                            continue;
                        }

                        if let Some(id) = msg.get("id").and_then(|v| v.as_u64()) {
                            if id == 1 {
                                if let Some(res) = msg.get("result").and_then(|r| r.as_array()) {
                                    let mut ctx = sub_ctx.write().await;
                                    if let Some(en1) = res.get(1).and_then(|v| v.as_str()) {
                                        ctx.extranonce1 = en1.to_string();
                                    }
                                    if let Some(en2_sz) = res.get(2).and_then(|v| v.as_u64()) {
                                        ctx.extranonce2_size = en2_sz as usize;
                                    }
                                    info!(
                                        "Subscribed to [{}]: extranonce1={}, extranonce2_size={}",
                                        pool.name, ctx.extranonce1, ctx.extranonce2_size
                                    );
                                }
                                continue;
                            }
                            if id == 2 {
                                let ok = msg.get("result").and_then(|v| v.as_bool()).unwrap_or(false);
                                info!("Authorized on [{}]: {}", pool.name, ok);
                                continue;
                            }
                            if let Some(pending) = pending_shares.remove(&id) {
                                let latency_ms = pending.sent_at.elapsed().as_millis() as u64;
                                let accepted = msg.get("result").and_then(|v| v.as_bool()).unwrap_or(false);
                                let err_text = msg
                                    .get("error")
                                    .map(|e| e.to_string().to_lowercase())
                                    .unwrap_or_default();
                                let is_stale = !accepted && err_text.contains("stale");

                                state
                                    .record_share(
                                        pending.worker_id,
                                        accepted,
                                        is_stale,
                                        latency_ms,
                                        pending.actual_diff,
                                    )
                                    .await;
                                if accepted {
                                    info!("ACCEPTED share from worker #{} ({} ms)", pending.worker_id, latency_ms);
                                } else {
                                    warn!("REJECTED share from worker #{} ({}): {}", pending.worker_id, latency_ms, err_text);
                                }

                                let reply = json!({
                                    "id": pending.client_req_id,
                                    "result": msg.get("result").cloned().unwrap_or(Value::Bool(false)),
                                    "error": msg.get("error").cloned().unwrap_or(Value::Null),
                                });
                                if let Ok(serialized) = serde_json::to_string(&reply) {
                                    let _ = reply_tx.send((pending.worker_id, serialized)).await;
                                }
                            }
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::UnexpectedEof => {
                        info!(
                            "Upstream pool [{}] closed TLS connection without close_notify (treating as clean EOF)",
                            pool.name
                        );
                        return DisconnectReason::CleanClose;
                    }
                    Err(e) => {
                        warn!("Upstream read error from [{}]: {}", pool.name, e);
                        return DisconnectReason::Error;
                    }
                }
            }
            Some(submit) = submit_rx.recv() => {
                let up_id = next_upstream_id;
                next_upstream_id += 1;
                let mut payload = submit.payload;
                payload["id"] = Value::from(up_id);
                if let Some(params) = payload.get_mut("params").and_then(|p| p.as_array_mut()) {
                    if let Some(first) = params.get_mut(0) {
                        *first = Value::String(pool.auth_user());
                    }
                }

                let actual_diff: Option<f64> = if enable_actual_diff {
                    match payload.get("params").and_then(|p| p.as_array()) {
                        Some(params) if params.len() >= 5 => {
                            let job_id = params[1].as_str();
                            let ntime = params[2].as_str();
                            let nonce_tail = params[3].as_str();
                            let solution = params[4].as_str();
                            if let (Some(job_id), Some(ntime), Some(nonce_tail), Some(solution)) =
                                (job_id, ntime, nonce_tail, solution)
                            {
                                if let Some(job) = jobs.get(job_id) {
                                    let en1 = {
                                        let ctx = sub_ctx.read().await;
                                        ctx.extranonce1.clone()
                                    };
                                    let ad = verushash::compute_actual_diff(
                                        &job.version,
                                        &job.prevhash,
                                        &job.merkleroot,
                                        &job.reserved,
                                        ntime,
                                        &job.nbits,
                                        &en1,
                                        nonce_tail,
                                        solution,
                                    );
                                    if ad.is_none() {
                                        warn!(
                                            "Failed to compute actual_diff for worker #{} (job_id={})",
                                            submit.worker_id, job_id
                                        );
                                    }
                                    ad
                                } else {
                                    warn!(
                                        "Job context missing for actual_diff (worker #{}, job_id={}, cached={})",
                                        submit.worker_id,
                                        job_id,
                                        jobs.len()
                                    );
                                    None
                                }
                            } else {
                                warn!("Non-string submit params for worker #{}", submit.worker_id);
                                None
                            }
                        }
                        _ => None,
                    }
                } else {
                    None
                };

                if let Err(e) = send_json_line(&mut writer, &payload).await {
                    warn!("Failed to forward share to [{}]: {}", pool.name, e);
                    return DisconnectReason::Error;
                }
                pending_shares.insert(
                    up_id,
                    PendingShare {
                        worker_id: submit.worker_id,
                        client_req_id: submit.client_req_id,
                        sent_at: Instant::now(),
                        actual_diff,
                    },
                );
            }
        }
    }
}