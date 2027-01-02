// Project Name: vrsc-xproxy
// File: src/web/mod.rs
// Author: Siptruk
// Change Log:
// - v1.3.0: Added POST /api/pools/switch (manual pool failover switching via switch_tx) and POST /api/stats/reset (in-memory stats reset), both protected by optional HTTP Basic Auth middleware.
// - v1.3.0: Added optional HTTP Basic Auth middleware protecting the dashboard, JSON API, and SSE /api/events stream when auth_user and auth_pass are configured under [web], using a built-in Base64 encoder (zero extra crate dependencies).
// - v1.2.5: Added optional /api/events Server-Sent Events (SSE) stream pushing status, workers, and pools snapshots every 2s as an alternative to 4s HTTP polling.
// - v1.0.0: Initial public release with Axum HTTP server serving embedded dashboard and JSON API routes.

use crate::state::AppState;
use axum::extract::{Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tracing::info;

const INDEX_HTML: &str = include_str!("index.html");

#[derive(Clone)]
struct WebState {
    app: AppState,
    switch_tx: mpsc::Sender<usize>,
}

#[derive(Serialize)]
struct SsePayload {
    status: crate::state::StatusSnapshot,
    workers: Vec<crate::state::WorkerSnapshot>,
    pools: Vec<crate::state::PoolSnapshot>,
}

#[derive(Deserialize, Default)]
struct SwitchPoolRequest {
    name: Option<String>,
}

#[derive(Serialize)]
struct ActionResponse {
    ok: bool,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    target_pool: Option<String>,
}

/// Minimal standard Base64 encoder (RFC 4648) to avoid adding an extra crate dependency.
fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((input.len() + 2) / 3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;

        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

async fn basic_auth_middleware(
    State(expected_header): State<Option<Arc<String>>>,
    req: Request,
    next: Next,
) -> Response {
    let Some(expected) = expected_header else {
        return next.run(req).await;
    };

    let provided = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());

    if provided == Some(expected.as_str()) {
        return next.run(req).await;
    }

    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Basic realm=\"vrsc-xproxy\"")],
        "Unauthorized",
    )
        .into_response()
}

async fn index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn api_status(State(ws): State<WebState>) -> Json<crate::state::StatusSnapshot> {
    Json(ws.app.status_snapshot().await)
}

async fn api_workers(State(ws): State<WebState>) -> Json<Vec<crate::state::WorkerSnapshot>> {
    Json(ws.app.workers_snapshot().await)
}

async fn api_pools(State(ws): State<WebState>) -> Json<Vec<crate::state::PoolSnapshot>> {
    Json(ws.app.pools_snapshot().await)
}

async fn api_pools_switch(
    State(ws): State<WebState>,
    payload: Option<Json<SwitchPoolRequest>>,
) -> (StatusCode, Json<ActionResponse>) {
    let target_name = payload.and_then(|Json(p)| p.name);
    match ws.app.resolve_pool_switch(target_name.as_deref()).await {
        Ok((idx, name)) => match ws.switch_tx.send(idx).await {
            Ok(()) => {
                info!("Manual pool switch queued via API -> [{}]", name);
                (
                    StatusCode::OK,
                    Json(ActionResponse {
                        ok: true,
                        message: format!("Switching to pool '{}'", name),
                        target_pool: Some(name),
                    }),
                )
            }
            Err(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ActionResponse {
                    ok: false,
                    message: "Upstream switch channel closed".to_string(),
                    target_pool: None,
                }),
            ),
        },
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(ActionResponse {
                ok: false,
                message: err,
                target_pool: None,
            }),
        ),
    }
}

async fn api_stats_reset(State(ws): State<WebState>) -> Json<ActionResponse> {
    ws.app.reset_stats().await;
    info!("Session statistics reset via API");
    Json(ActionResponse {
        ok: true,
        message: "Statistics reset successfully".to_string(),
        target_pool: None,
    })
}

async fn api_events(
    State(ws): State<WebState>,
) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let stream = futures_util::stream::unfold(ws.app, |st| async move {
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

pub async fn run_web_server(
    bind_addr: String,
    auth_creds: Option<(String, String)>,
    state: AppState,
    switch_tx: mpsc::Sender<usize>,
) {
    let expected_header = auth_creds.map(|(user, pass)| {
        let token = base64_encode(format!("{}:{}", user, pass).as_bytes());
        Arc::new(format!("Basic {}", token))
    });

    let auth_enabled = expected_header.is_some();
    let web_state = WebState {
        app: state,
        switch_tx,
    };

    let app = Router::new()
        .route("/", get(index))
        .route("/api/status", get(api_status))
        .route("/api/workers", get(api_workers))
        .route("/api/pools", get(api_pools))
        .route("/api/pools/switch", post(api_pools_switch))
        .route("/api/stats/reset", post(api_stats_reset))
        .route("/api/events", get(api_events))
        .layer(middleware::from_fn_with_state(
            expected_header,
            basic_auth_middleware,
        ))
        .with_state(web_state);

    let listener = TcpListener::bind(&bind_addr)
        .await
        .expect("Failed to bind web dashboard port");
    info!(
        "Web dashboard listening on http://{} (basic_auth={})",
        bind_addr, auth_enabled
    );
    axum::serve(listener, app).await.expect("Web server failed");
}