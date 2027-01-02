// Project Name: vrsc-xproxy
// File: src/main.rs
// Author: Siptruk
// Change Log:
// - v1.3.0: Wired manual pool switch channel (mpsc::channel::<usize>) between web::run_web_server (POST /api/pools/switch) and upstream::run_upstream_loop.
// - v1.3.0: Passed cfg.web.auth_credentials() into web::run_web_server for optional HTTP Basic Auth protection.
// - v1.2.5: Passed cfg.network.enabled into AppState::new for /api/status dashboard auto-hide, enabled ANSI terminal log coloring, and added a periodic 60s metric summary log task.
// - v1.2.4: Passed cfg.proxy.enable_actual_diff into AppState::new and upstream::run_upstream_loop so actual share difficulty computation and UI display follow config.toml.
// - v1.2.1: Added "info" JSON nesting support and unit-aware difficulty parser (e.g. "495.07324471 G"), plus automatic block height fallback from diff_api_url.
// - v1.2.0: Added optional background network fetcher task (spawn_network_fetcher) supporting separate api_url, diff_api_url, and block_api_url, "mininginfo" nesting, string hashrate units, and custom User-Agent.
// - v1.0.0: Initial public release wiring runtime config, shared state, Stratum tasks, history sampler, and Axum web server.

mod config;
mod state;
mod stratum;
mod web;

use crate::config::{AppConfig, NetworkConfig};
use crate::state::AppState;
use crate::stratum::{downstream, upstream, DownstreamSubmit, SubscribeContext, UpstreamEvent};
use serde_json::Value;
use std::env;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, RwLock};
use tracing::{info, warn};

/// Formats hashrate (in MH/s) into a compact human-readable unit for terminal logs.
fn format_hashrate_log(mh: f64) -> String {
    if !mh.is_finite() || mh <= 0.0 {
        return "0.00 KH/s".to_string();
    }
    if mh >= 1_000_000.0 {
        format!("{:.2} TH/s", mh / 1_000_000.0)
    } else if mh >= 1_000.0 {
        format!("{:.2} GH/s", mh / 1_000.0)
    } else if mh >= 1.0 {
        format!("{:.2} MH/s", mh)
    } else {
        format!("{:.2} KH/s", mh * 1_000.0)
    }
}

/// Parses a numeric or unit-suffixed string (e.g. "495.07324471 G") into a plain f64.
fn parse_scaled_number(val: &Value) -> Option<f64> {
    if let Some(n) = val.as_f64() {
        return Some(n);
    }
    if let Some(s) = val.as_str() {
        let lower = s.trim().to_lowercase();
        let mut parts = lower.split_whitespace();
        if let Some(num_str) = parts.next() {
            if let Ok(num) = num_str.replace(',', "").parse::<f64>() {
                let unit = parts.next().unwrap_or("");
                let multiplier = match unit {
                    "t" | "th/s" | "ths" => 1_000_000_000_000.0,
                    "g" | "gh/s" | "ghs" => 1_000_000_000.0,
                    "m" | "mh/s" | "mhs" => 1_000_000.0,
                    "k" | "kh/s" | "khs" => 1_000.0,
                    _ => 1.0,
                };
                return Some(num * multiplier);
            }
        }
    }
    None
}

fn extract_f64_by_keys(val: &Value, keys: &[&str]) -> Option<f64> {
    if let Some(n) = parse_scaled_number(val) {
        return Some(n);
    }
    for k in keys {
        if let Some(v) = val.get(*k) {
            if let Some(n) = parse_scaled_number(v) {
                return Some(n);
            }
        }
    }
    None
}

fn extract_u64_by_keys(val: &Value, keys: &[&str]) -> Option<u64> {
    if let Some(n) = val.as_u64() {
        return Some(n);
    }
    if let Some(s) = val.as_str() {
        if let Ok(n) = s.trim().replace(',', "").parse::<u64>() {
            return Some(n);
        }
    }
    for k in keys {
        if let Some(v) = val.get(*k) {
            if let Some(n) = v.as_u64() {
                return Some(n);
            }
            if let Some(s) = v.as_str() {
                if let Ok(n) = s.trim().replace(',', "").parse::<u64>() {
                    return Some(n);
                }
            }
        }
    }
    None
}

/// Parses hashrate values whether numeric (H/s) or human-readable strings (e.g. "97.37 GH/s").
fn parse_hashrate_to_mh_s(val: &Value, keys: &[&str]) -> Option<f64> {
    for k in keys {
        if let Some(v) = val.get(*k) {
            if let Some(h_s) = parse_scaled_number(v) {
                return Some(h_s / 1_000_000.0);
            }
        }
    }
    None
}

fn unwrap_network_root(json: &Value) -> &Value {
    json.get("mininginfo")
        .or_else(|| json.get("info"))
        .or_else(|| json.get("result"))
        .unwrap_or(json)
}

async fn spawn_network_fetcher(net_cfg: NetworkConfig, state: AppState) {
    let has_any_url = !net_cfg.api_url.trim().is_empty()
        || !net_cfg.diff_api_url.trim().is_empty()
        || !net_cfg.block_api_url.trim().is_empty();
    if !net_cfg.enabled || !has_any_url {
        return;
    }

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent(format!("vrsc-xproxy/{}", env!("CARGO_PKG_VERSION")))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            warn!("Failed to initialize network HTTP client: {}", e);
            return;
        }
    };

    let interval = Duration::from_secs(net_cfg.refresh_secs.max(60));
    let mut ticker = tokio::time::interval(interval);

    info!(
        "VRSC network info fetcher enabled (api_url={}, diff_api_url={}, block_api_url={}, interval={}s)",
        net_cfg.api_url,
        net_cfg.diff_api_url,
        net_cfg.block_api_url,
        interval.as_secs()
    );

    loop {
        ticker.tick().await;
        let mut diff: Option<f64> = None;
        let mut net_mh_s: Option<f64> = None;
        let mut block_height: Option<u64> = None;

        if !net_cfg.api_url.trim().is_empty() {
            match client.get(&net_cfg.api_url).send().await {
                Ok(resp) => match resp.json::<Value>().await {
                    Ok(json) => {
                        let root = unwrap_network_root(&json);

                        diff = extract_f64_by_keys(root, &["difficulty", "network_difficulty", "diff"]);
                        net_mh_s = if let Some(mh) = extract_f64_by_keys(root, &["network_hashrate_mh_s"]) {
                            Some(mh)
                        } else {
                            parse_hashrate_to_mh_s(root, &["networkhashps", "network_hashrate", "hashrate"])
                        };
                        block_height = extract_u64_by_keys(root, &["blocks", "blockheight", "block_height", "height"]);
                    }
                    Err(e) => warn!("Failed to parse network API JSON: {}", e),
                },
                Err(e) => warn!("Network API fetch failed: {}", e),
            }
        }

        if !net_cfg.diff_api_url.trim().is_empty() {
            match client.get(&net_cfg.diff_api_url).send().await {
                Ok(resp) => match resp.json::<Value>().await {
                    Ok(json) => {
                        let root = unwrap_network_root(&json);
                        if let Some(d) = extract_f64_by_keys(root, &["difficulty", "network_difficulty", "diff"]) {
                            diff = Some(d);
                        } else {
                            warn!("Difficulty API response missing expected field: {}", json);
                        }
                        if block_height.is_none() {
                            block_height = extract_u64_by_keys(root, &["blocks", "blockheight", "block_height", "height"]);
                        }
                    }
                    Err(e) => warn!("Failed to parse difficulty API JSON: {}", e),
                },
                Err(e) => warn!("Difficulty API fetch failed: {}", e),
            }
        }

        if !net_cfg.block_api_url.trim().is_empty() {
            match client.get(&net_cfg.block_api_url).send().await {
                Ok(resp) => match resp.json::<Value>().await {
                    Ok(json) => {
                        let root = unwrap_network_root(&json);
                        if let Some(b) = extract_u64_by_keys(root, &["blocks", "blockheight", "block_height", "height"]) {
                            block_height = Some(b);
                        }
                        if diff.is_none() {
                            diff = extract_f64_by_keys(root, &["difficulty", "network_difficulty", "diff"]);
                        }
                        if net_mh_s.is_none() {
                            net_mh_s = parse_hashrate_to_mh_s(root, &["networkhashps", "network_hashrate", "hashrate"]);
                        }
                    }
                    Err(e) => warn!("Failed to parse block API JSON: {}", e),
                },
                Err(e) => warn!("Block API fetch failed: {}", e),
            }
        }

        if diff.is_some() || net_mh_s.is_some() || block_height.is_some() {
            state.set_network_info(diff, net_mh_s, block_height).await;
            info!(
                "Updated VRSC network info: diff={:?}, hashrate_mh_s={:?}, block={:?}",
                diff, net_mh_s, block_height
            );
        } else {
            warn!("Network API response missing expected difficulty/hashrate/block fields");
        }
    }
}

/// Logs a concise periodic status summary for terminal / journald monitoring.
async fn spawn_status_summary_logger(state: AppState) {
    let mut ticker = tokio::time::interval(Duration::from_secs(60));
    ticker.tick().await; // skip immediate startup tick
    loop {
        ticker.tick().await;
        let st = state.status_snapshot().await;
        let pool_name = st.active_pool.as_deref().unwrap_or("disconnected");
        let ping_text = st
            .pool_ping_ms
            .map(|ms| format!("{}ms", ms))
            .unwrap_or_else(|| "-".to_string());
        info!(
            "SUMMARY | pool={} (ping={}) | workers={}/{} | hashrate={} (avg={}) | shares={}/{}/{} | diff={:.4}",
            pool_name,
            ping_text,
            st.active_workers,
            st.inactive_workers,
            format_hashrate_log(st.total_hashrate_mh_s),
            format_hashrate_log(st.avg_hashrate_mh_s),
            st.accepted,
            st.rejected,
            st.stale,
            st.current_difficulty
        );
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_ansi(true)
        .with_target(true)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    let cfg_path = env::args()
        .nth(1)
        .unwrap_or_else(|| "config.toml".to_string());
    let cfg = AppConfig::load(&cfg_path).unwrap_or_else(|e| {
        eprintln!("Configuration error ({}): {}", cfg_path, e);
        std::process::exit(1);
    });

    info!(
        "Starting vrsc-xproxy v{} with {} upstream pool(s) (enable_actual_diff={}, network_enabled={})",
        env!("CARGO_PKG_VERSION"),
        cfg.pools.len(),
        cfg.proxy.enable_actual_diff,
        cfg.network.enabled
    );

    let state = AppState::new(
        &cfg.pools,
        cfg.proxy.history_capacity,
        cfg.proxy.enable_actual_diff,
        cfg.network.enabled,
    );
    let sub_ctx = Arc::new(RwLock::new(SubscribeContext::default()));
    let (bcast_tx, _) = broadcast::channel::<UpstreamEvent>(128);
    let (submit_tx, submit_rx) = mpsc::channel::<DownstreamSubmit>(256);
    let (reply_tx, reply_rx) = mpsc::channel::<(u64, String)>(256);
    let (switch_tx, switch_rx) = mpsc::channel::<usize>(16);

    // Periodic hashrate ring-buffer sampling task
    let hist_state = state.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(30));
        loop {
            ticker.tick().await;
            hist_state.sample_history().await;
        }
    });

    // Periodic 60s terminal summary log
    tokio::spawn(spawn_status_summary_logger(state.clone()));

    // Optional periodic global VRSC network difficulty, hashrate & block height fetcher
    tokio::spawn(spawn_network_fetcher(cfg.network.clone(), state.clone()));

    let web_state = state.clone();
    let web_addr = cfg.web.listen.clone();
    let web_auth = cfg.web.auth_credentials();
    let web_task = tokio::spawn(async move {
        web::run_web_server(web_addr, web_auth, web_state, switch_tx).await;
    });

    let up_state = state.clone();
    let up_ctx = sub_ctx.clone();
    let up_bcast = bcast_tx.clone();
    let up_pools = cfg.pools.clone();
    let enable_actual_diff = cfg.proxy.enable_actual_diff;
    let up_task = tokio::spawn(async move {
        upstream::run_upstream_loop(
            up_pools,
            enable_actual_diff,
            up_state,
            up_ctx,
            up_bcast,
            submit_rx,
            switch_rx,
            reply_tx,
        )
        .await;
    });

    let down_task = tokio::spawn(async move {
        downstream::run_downstream_server(
            cfg.proxy.listen,
            cfg.proxy.mux_prefix_bytes,
            cfg.proxy.client_timeout_secs,
            state,
            sub_ctx,
            bcast_tx,
            submit_tx,
            reply_rx,
        )
        .await;
    });

    let _ = tokio::try_join!(web_task, up_task, down_task);
}