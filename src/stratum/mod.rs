// Project Name: vrsc-xproxy
// File: src/stratum/mod.rs
// Author: Siptruk
// Change Log:
// - v1.2.2: Exposed the verushash submodule for VerusHash v2.3 actual share difficulty calculation.
// - v1.0.0: Initial public release with shared Stratum event/submit structs and WALLET.worker parser.

pub mod downstream;
pub mod mux;
pub mod upstream;
pub mod verushash;

use serde_json::Value;

#[derive(Debug, Clone)]
pub struct UpstreamEvent {
    pub raw_line: String,
    pub method: String,
}

#[derive(Debug)]
pub struct DownstreamSubmit {
    pub worker_id: u64,
    pub client_req_id: Value,
    pub payload: Value,
}

#[derive(Debug, Clone)]
pub struct SubscribeContext {
    pub extranonce1: String,
    pub extranonce2_size: usize,
    pub last_set_target: Option<String>,
    pub last_set_difficulty: Option<String>,
    pub last_notify: Option<String>,
}

impl Default for SubscribeContext {
    fn default() -> Self {
        Self {
            extranonce1: "00000000".to_string(),
            extranonce2_size: 4,
            last_set_target: None,
            last_set_difficulty: None,
            last_notify: None,
        }
    }
}

/// Extract clean worker label from Stratum authorize string (e.g., "WALLET.rig01" -> "rig01").
pub fn parse_worker_name(raw_user: &str, fallback_id: u64) -> String {
    let trimmed = raw_user.trim();
    if trimmed.is_empty() {
        return format!("worker-{}", fallback_id);
    }
    if let Some((_, suffix)) = trimmed.split_once('.') {
        let clean = suffix.trim();
        if !clean.is_empty() {
            return clean.to_string();
        }
    }
    trimmed.to_string()
}