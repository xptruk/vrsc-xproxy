// Project Name: vrsc-xproxy
// File: src/web/mod.rs
// Author: Siptruk
// Change Log:
// - v1.0.0: Initial public release with Axum HTTP server serving embedded dashboard and JSON API routes.

use crate::state::AppState;
use axum::extract::State;
use axum::response::Html;
use axum::routing::get;
use axum::{Json, Router};
use tokio::net::TcpListener;
use tracing::info;

const INDEX_HTML: &str = include_str!("index.html");

async fn index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn api_status(State(state): State<AppState>) -> Json<crate::state::StatusSnapshot> {
    Json(state.status_snapshot().await)
}

async fn api_workers(State(state): State<AppState>) -> Json<Vec<crate::state::WorkerSnapshot>> {
    Json(state.workers_snapshot().await)
}

async fn api_pools(State(state): State<AppState>) -> Json<Vec<crate::state::PoolSnapshot>> {
    Json(state.pools_snapshot().await)
}

pub async fn run_web_server(bind_addr: String, state: AppState) {
    let app = Router::new()
        .route("/", get(index))
        .route("/api/status", get(api_status))
        .route("/api/workers", get(api_workers))
        .route("/api/pools", get(api_pools))
        .with_state(state);

    let listener = TcpListener::bind(&bind_addr)
        .await
        .expect("Failed to bind web dashboard port");
    info!("Web dashboard listening on http://{}", bind_addr);
    axum::serve(listener, app).await.expect("Web server failed");
}