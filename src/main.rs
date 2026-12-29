// Project Name: vrsc-xproxy
// File: src/main.rs
// Author: Siptruk
// Change Log:
// - v1.0.0: Initial public release wiring runtime config, shared state, Stratum tasks, history sampler, and Axum web server.

mod config;
mod state;
mod stratum;
mod web;

use crate::config::AppConfig;
use crate::state::AppState;
use crate::stratum::{downstream, upstream, DownstreamSubmit, SubscribeContext, UpstreamEvent};
use std::env;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, RwLock};
use tracing::info;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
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
        "Starting vrsc-xproxy v{} with {} upstream pool(s)",
        env!("CARGO_PKG_VERSION"),
        cfg.pools.len()
    );

    let state = AppState::new(&cfg.pools, cfg.proxy.history_capacity);
    let sub_ctx = Arc::new(RwLock::new(SubscribeContext::default()));
    let (bcast_tx, _) = broadcast::channel::<UpstreamEvent>(128);
    let (submit_tx, submit_rx) = mpsc::channel::<DownstreamSubmit>(256);
    let (reply_tx, reply_rx) = mpsc::channel::<(u64, String)>(256);

    // Periodic hashrate ring-buffer sampling task
    let hist_state = state.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(30));
        loop {
            ticker.tick().await;
            hist_state.sample_history().await;
        }
    });

    let web_state = state.clone();
    let web_addr = cfg.web.listen.clone();
    let web_task = tokio::spawn(async move {
        web::run_web_server(web_addr, web_state).await;
    });

    let up_state = state.clone();
    let up_ctx = sub_ctx.clone();
    let up_bcast = bcast_tx.clone();
    let up_pools = cfg.pools.clone();
    let up_task = tokio::spawn(async move {
        upstream::run_upstream_loop(up_pools, up_state, up_ctx, up_bcast, submit_rx, reply_tx)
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