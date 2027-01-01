// Project Name: vrsc-xproxy
// File: src/web/mod.rs
// Author: Siptruk
// Change Log:
// - v1.2.5: Added optional /api/events Server-Sent Events (SSE) stream pushing status, workers, and pools snapshots every 2s as an alternative to 4s HTTP polling.
// - v1.0.0: Initial public release with Axum HTTP server serving embedded dashboard and JSON API routes.

use crate::state::AppState;
use axum::extract::State;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::Html;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use std::convert::Infallible;
use std::time::Duration;
use tokio::net::TcpListener;
use tracing::info;

const INDEX_HTML: &str = include_str!("index.html");

#[derive(Serialize)]
struct SsePayload {
    status: crate::state::StatusSnapshot,
    workers: Vec<crate::state::WorkerSnapshot>,
    pools: Vec<crate::state::PoolSnapshot>,
}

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

async fn api_events(
    State(state): State<AppState>,
) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let stream = futures_util::stream::unfold(state, |st| async move {
        let payload = SsePayload {
            status: st.status_snapshot().await,
            workers: st.workers_snapshot().await,
            pools: st.pools_snapshot().await,
        };
        let json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
        let event = Event::default().data(json);
        tokio::time::sleep(Duration::from_secs(2)).await;
        Some((Ok(event), st))
    });

    Sse::new(stream).keep_alive(KeepAlive::default())
}

pub async fn run_web_server(bind_addr: String, state: AppState) {
    let app = Router::new()
        .route("/", get(index))
        .route("/api/status", get(api_status))
        .route("/api/workers", get(api_workers))
        .route("/api/pools", get(api_pools))
        .route("/api/events", get(api_events))
        .with_state(state);

    let listener = TcpListener::bind(&bind_addr)
        .await
        .expect("Failed to bind web dashboard port");
    info!("Web dashboard listening on http://{}", bind_addr);
    axum::serve(listener, app).await.expect("Web server failed");
}