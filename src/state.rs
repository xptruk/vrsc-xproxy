// Project Name: vrsc-xproxy
// File: src/state.rs
// Author: Siptruk
// Change Log:
// - v1.3.0: Added resolve_pool_switch and reset_stats helpers to support manual pool failover switching (POST /api/pools/switch) and in-memory stats reset (POST /api/stats/reset).
// - v1.2.5: Added network_enabled flag to InnerState, AppState::new, and StatusSnapshot so /api/status syncs Network (VRSC) KPI card visibility with [network] enabled in config.toml.
// - v1.2.4: Added enable_actual_diff flag to InnerState, AppState::new, and StatusSnapshot so /api/status syncs actual share difficulty visibility with config.toml and skips top_shares recording when disabled.
// - v1.2.3: Increased top_shares retention cap from 5 to 50 (MAX_TOP_SHARES) to support paginated Top 50 Actual Shares view in the dashboard, and added global & per-worker effort_pct calculated against network_difficulty.
// - v1.2.2: Added avg_shares_per_min (global and per-worker, frozen at disconnected_at for offline workers), actual_accepted_diff and top_shares tracking for Actual Share Difficulty (VerusHash v2.3), and pool_ping_ms / ping_ms (TCP ping proxy -> pool), worker ping_ms (TCP_INFO miner -> proxy) with set_pool_ping and set_worker_ping helpers.
// - v1.2.0: Added global network_difficulty, network_hashrate_mh_s, network_block_height, network_updated_at cache, and avg_share_interval_secs (global and per-worker, frozen at disconnected_at for offline workers).
// - v1.0.2: Shortened effective hashrate rolling window (HASHRATE_WINDOW_SECS) from 600s to 300s so short-term hashrate diverges faster from session average.
// - v1.0.1: Added avg_hashrate_mh_s to StatusSnapshot and WorkerSnapshot (locked at disconnected_at for offline workers).
// - v1.0.0: Initial public release with thread-safe state, worker reconnect deduplication, offline retention cap (50), and 6-decimal MH/s hashrate ring buffer.

use crate::config::PoolConfig;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::RwLock;

// Expected hashes per diff-1 share relative to target 0x00000000ffff0000 * 2^192
const HASHES_PER_DIFF1: f64 = 4_295_032_833.0;
// Rolling window (seconds) for effective hashrate estimation (5 minutes)
const HASHRATE_WINDOW_SECS: u64 = 300;
// Minimum elapsed window (seconds) used for smoothing early share spikes
const MIN_HASHRATE_WINDOW_SECS: u64 = 120;
// Maximum number of offline worker records kept in memory
const MAX_OFFLINE_WORKERS: usize = 50;
// Maximum number of top actual share records kept in memory
const MAX_TOP_SHARES: usize = 50;

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Extracts IP host from "IP:PORT" without relying on the ephemeral TCP source port.
fn extract_ip(remote_addr: &str) -> &str {
    remote_addr
        .rsplit_once(':')
        .map(|(ip, _)| ip)
        .unwrap_or(remote_addr)
}

/// Rounds MH/s to 6 decimal places (0.001 KH/s precision) and normalizes -0.0 to 0.0.
fn round_mh_s(val: f64) -> f64 {
    let rounded = (val * 1_000_000.0).round() / 1_000_000.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

/// Rounds difficulty to 4 decimal places.
fn round_diff(val: f64) -> f64 {
    let rounded = (val * 10000.0).round() / 10000.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

/// Rounds share interval seconds to 1 decimal place.
fn round_secs(val: f64) -> f64 {
    let rounded = (val * 10.0).round() / 10.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

/// Rounds shares-per-minute rate to 2 decimal places.
fn round_rate(val: f64) -> f64 {
    let rounded = (val * 100.0).round() / 100.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

/// Rounds effort percentage to 4 decimal places.
fn round_effort(val: f64) -> f64 {
    let rounded = (val * 10_000.0).round() / 10_000.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

fn merge_latest_opt(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct HashratePoint {
    pub timestamp: u64,
    pub mh_s: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TopShare {
    pub worker_name: String,
    pub actual_diff: f64,
    pub pool_name: String,
    pub timestamp: u64,
    pub is_block_found: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkerSnapshot {
    pub id: u64,
    pub name: String,
    pub agent: String,
    pub remote_addr: String,
    pub slot_prefix: String,
    pub active: bool,
    pub ping_ms: Option<u64>,
    pub connected_at: u64,
    pub disconnected_at: Option<u64>,
    pub last_share_at: Option<u64>,
    pub accepted: u64,
    pub rejected: u64,
    pub stale: u64,
    pub accepted_diff: f64,
    pub actual_accepted_diff: f64,
    pub hashrate_mh_s: f64,
    pub avg_hashrate_mh_s: f64,
    pub avg_share_interval_secs: Option<f64>,
    pub avg_shares_per_min: f64,
    pub effort_pct: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct WorkerRecord {
    pub id: u64,
    pub name: String,
    pub agent: String,
    pub remote_addr: String,
    pub slot_prefix: String,
    pub active: bool,
    pub ping_ms: Option<u64>,
    pub connected_at: u64,
    pub disconnected_at: Option<u64>,
    pub last_share_at: Option<u64>,
    pub accepted: u64,
    pub rejected: u64,
    pub stale: u64,
    pub accepted_diff: f64,
    pub actual_accepted_diff: f64,
    pub recent_shares: VecDeque<(u64, f64)>, // (unix_secs, difficulty)
}

impl WorkerRecord {
    pub fn estimated_mh_s(&self, window_secs: u64) -> f64 {
        if !self.active {
            return 0.0;
        }
        let now = now_unix_secs();
        let cutoff = now.saturating_sub(window_secs);
        let diff_sum: f64 = self
            .recent_shares
            .iter()
            .filter(|(ts, _)| *ts >= cutoff)
            .map(|(_, d)| *d)
            .sum();
        if diff_sum <= 0.0 {
            return 0.0;
        }
        let min_window = MIN_HASHRATE_WINDOW_SECS.min(window_secs);
        let elapsed = (now.saturating_sub(self.connected_at)).clamp(min_window, window_secs) as f64;
        (diff_sum * HASHES_PER_DIFF1 / elapsed) / 1_000_000.0
    }

    /// Computes average hashrate across the worker's active duration.
    /// For offline workers, duration is frozen at disconnected_at so the value stays visible.
    pub fn avg_mh_s(&self) -> f64 {
        if self.accepted_diff <= 0.0 {
            return 0.0;
        }
        let end_ts = if self.active {
            now_unix_secs()
        } else {
            self.disconnected_at.unwrap_or_else(now_unix_secs)
        };
        let elapsed = end_ts.saturating_sub(self.connected_at).max(1) as f64;
        (self.accepted_diff * HASHES_PER_DIFF1 / elapsed) / 1_000_000.0
    }

    /// Computes average seconds between accepted shares across the worker's active duration.
    /// For offline workers, duration is frozen at disconnected_at.
    pub fn avg_share_interval_secs(&self) -> Option<f64> {
        if self.accepted == 0 {
            return None;
        }
        let end_ts = if self.active {
            now_unix_secs()
        } else {
            self.disconnected_at.unwrap_or_else(now_unix_secs)
        };
        let elapsed = end_ts.saturating_sub(self.connected_at).max(1) as f64;
        Some(round_secs(elapsed / self.accepted as f64))
    }

    /// Computes average accepted shares per minute across the worker's active duration.
    /// For offline workers, duration is frozen at disconnected_at.
    pub fn avg_shares_per_min(&self) -> f64 {
        if self.accepted == 0 {
            return 0.0;
        }
        let end_ts = if self.active {
            now_unix_secs()
        } else {
            self.disconnected_at.unwrap_or_else(now_unix_secs)
        };
        let elapsed_mins = (end_ts.saturating_sub(self.connected_at).max(1) as f64) / 60.0;
        round_rate(self.accepted as f64 / elapsed_mins)
    }

    pub fn to_snapshot(&self, network_difficulty: Option<f64>) -> WorkerSnapshot {
        let effort_pct = network_difficulty
            .filter(|nd| nd.is_finite() && *nd > 0.0)
            .map(|nd| round_effort((self.accepted_diff / nd) * 100.0));

        WorkerSnapshot {
            id: self.id,
            name: self.name.clone(),
            agent: self.agent.clone(),
            remote_addr: self.remote_addr.clone(),
            slot_prefix: self.slot_prefix.clone(),
            active: self.active,
            ping_ms: self.ping_ms,
            connected_at: self.connected_at,
            disconnected_at: self.disconnected_at,
            last_share_at: self.last_share_at,
            accepted: self.accepted,
            rejected: self.rejected,
            stale: self.stale,
            accepted_diff: round_diff(self.accepted_diff),
            actual_accepted_diff: round_diff(self.actual_accepted_diff),
            hashrate_mh_s: round_mh_s(self.estimated_mh_s(HASHRATE_WINDOW_SECS)),
            avg_hashrate_mh_s: round_mh_s(self.avg_mh_s()),
            avg_share_interval_secs: self.avg_share_interval_secs(),
            avg_shares_per_min: self.avg_shares_per_min(),
            effort_pct,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PoolSnapshot {
    pub name: String,
    pub endpoint: String,
    pub tls: bool,
    pub active: bool,
    pub connected: bool,
    pub latency_ms: Option<u64>,
    pub ping_ms: Option<u64>,
    pub difficulty: f64,
    pub accepted: u64,
    pub rejected: u64,
    pub stale: u64,
    pub accepted_diff: f64,
    pub failovers: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatusSnapshot {
    pub version: &'static str,
    pub uptime_secs: u64,
    pub enable_actual_diff: bool,
    pub network_enabled: bool,
    pub active_pool: Option<String>,
    pub pool_connected: bool,
    pub pool_latency_ms: Option<u64>,
    pub pool_ping_ms: Option<u64>,
    pub active_workers: usize,
    pub inactive_workers: usize,
    pub total_hashrate_mh_s: f64,
    pub avg_hashrate_mh_s: f64,
    pub avg_share_interval_secs: Option<f64>,
    pub avg_shares_per_min: f64,
    pub accepted: u64,
    pub rejected: u64,
    pub stale: u64,
    pub accepted_diff: f64,
    pub actual_accepted_diff: f64,
    pub current_difficulty: f64,
    pub network_difficulty: Option<f64>,
    pub network_hashrate_mh_s: Option<f64>,
    pub network_block_height: Option<u64>,
    pub network_updated_at: Option<u64>,
    pub effort_pct: Option<f64>,
    pub top_shares: Vec<TopShare>,
    pub history: Vec<HashratePoint>,
}

pub struct InnerState {
    pub started_at: u64,
    pub enable_actual_diff: bool,
    pub network_enabled: bool,
    pub active_pool_idx: Option<usize>,
    pub current_difficulty: f64,
    pub network_difficulty: Option<f64>,
    pub network_hashrate_mh_s: Option<f64>,
    pub network_block_height: Option<u64>,
    pub network_updated_at: Option<u64>,
    pub pools: Vec<PoolSnapshot>,
    pub workers: HashMap<u64, WorkerRecord>,
    pub top_shares: Vec<TopShare>,
    pub history: VecDeque<HashratePoint>,
    pub history_capacity: usize,
}

impl InnerState {
    pub fn total_active_mh_s(&self) -> f64 {
        let sum: f64 = self
            .workers
            .values()
            .filter(|w| w.active)
            .map(|w| round_mh_s(w.estimated_mh_s(HASHRATE_WINDOW_SECS)))
            .sum();
        round_mh_s(sum)
    }

    fn enforce_offline_cap(&mut self) {
        let mut offline: Vec<(u64, u64)> = self
            .workers
            .iter()
            .filter(|(_, w)| !w.active)
            .map(|(id, w)| (*id, w.disconnected_at.unwrap_or(w.connected_at)))
            .collect();

        if offline.len() <= MAX_OFFLINE_WORKERS {
            return;
        }

        offline.sort_by_key(|(id, ts)| (*ts, *id));
        let to_remove = offline.len() - MAX_OFFLINE_WORKERS;
        for (id, _) in offline.into_iter().take(to_remove) {
            self.workers.remove(&id);
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    inner: Arc<RwLock<InnerState>>,
}

impl AppState {
    pub fn new(
        pool_cfgs: &[PoolConfig],
        history_capacity: usize,
        enable_actual_diff: bool,
        network_enabled: bool,
    ) -> Self {
        let pools = pool_cfgs
            .iter()
            .map(|p| PoolSnapshot {
                name: p.name.clone(),
                endpoint: p.endpoint(),
                tls: p.tls,
                active: false,
                connected: false,
                latency_ms: None,
                ping_ms: None,
                difficulty: 1.0,
                accepted: 0,
                rejected: 0,
                stale: 0,
                accepted_diff: 0.0,
                failovers: 0,
            })
            .collect();

        Self {
            inner: Arc::new(RwLock::new(InnerState {
                started_at: now_unix_secs(),
                enable_actual_diff,
                network_enabled,
                active_pool_idx: None,
                current_difficulty: 1.0,
                network_difficulty: None,
                network_hashrate_mh_s: None,
                network_block_height: None,
                network_updated_at: None,
                pools,
                workers: HashMap::new(),
                top_shares: Vec::with_capacity(MAX_TOP_SHARES),
                history: VecDeque::with_capacity(history_capacity),
                history_capacity,
            })),
        }
    }

    pub async fn set_network_info(
        &self,
        diff: Option<f64>,
        hashrate_mh_s: Option<f64>,
        block_height: Option<u64>,
    ) {
        let mut st = self.inner.write().await;
        if let Some(d) = diff {
            if d.is_finite() && d > 0.0 {
                st.network_difficulty = Some(round_diff(d));
            }
        }
        if let Some(h) = hashrate_mh_s {
            if h.is_finite() && h > 0.0 {
                st.network_hashrate_mh_s = Some(round_mh_s(h));
            }
        }
        if let Some(b) = block_height {
            if b > 0 {
                st.network_block_height = Some(b);
            }
        }
        if diff.is_some() || hashrate_mh_s.is_some() || block_height.is_some() {
            st.network_updated_at = Some(now_unix_secs());
        }
    }

    pub async fn set_pool_active(&self, idx: usize, connected: bool, latency_ms: Option<u64>) {
        let mut st = self.inner.write().await;
        st.active_pool_idx = if connected { Some(idx) } else { st.active_pool_idx };
        for (i, pool) in st.pools.iter_mut().enumerate() {
            if i == idx {
                pool.active = connected;
                pool.connected = connected;
                if latency_ms.is_some() {
                    pool.latency_ms = latency_ms;
                }
            } else if connected {
                pool.active = false;
                pool.connected = false;
            }
        }
    }

    pub async fn set_pool_ping(&self, idx: usize, ping_ms: Option<u64>) {
        let mut st = self.inner.write().await;
        if let Some(pool) = st.pools.get_mut(idx) {
            pool.ping_ms = ping_ms;
        }
    }

    pub async fn record_pool_failover(&self, idx: usize) {
        let mut st = self.inner.write().await;
        if let Some(pool) = st.pools.get_mut(idx) {
            pool.connected = false;
            pool.active = false;
            pool.failovers += 1;
        }
    }

    /// Resolves a manual pool switch target by name, or advances to the next configured pool when `target` is None/empty.
    pub async fn resolve_pool_switch(&self, target: Option<&str>) -> Result<(usize, String), String> {
        let st = self.inner.read().await;
        if st.pools.is_empty() {
            return Err("No upstream pools configured".to_string());
        }
        let cleaned = target.map(|s| s.trim()).filter(|s| !s.is_empty());
        if let Some(name) = cleaned {
            st.pools
                .iter()
                .enumerate()
                .find(|(_, p)| p.name.eq_ignore_ascii_case(name))
                .map(|(i, p)| (i, p.name.clone()))
                .ok_or_else(|| format!("Pool '{}' not found", name))
        } else {
            let next_idx = match st.active_pool_idx {
                Some(cur) => (cur + 1) % st.pools.len(),
                None => 0,
            };
            Ok((next_idx, st.pools[next_idx].name.clone()))
        }
    }

    /// Resets session share/diff/failover counters, top shares, hashrate history, and removes offline worker records.
    pub async fn reset_stats(&self) {
        let mut st = self.inner.write().await;
        let now = now_unix_secs();
        st.started_at = now;
        for pool in &mut st.pools {
            pool.accepted = 0;
            pool.rejected = 0;
            pool.stale = 0;
            pool.accepted_diff = 0.0;
            pool.failovers = 0;
        }
        st.workers.retain(|_, w| w.active);
        for w in st.workers.values_mut() {
            w.connected_at = now;
            w.last_share_at = None;
            w.accepted = 0;
            w.rejected = 0;
            w.stale = 0;
            w.accepted_diff = 0.0;
            w.actual_accepted_diff = 0.0;
            w.recent_shares.clear();
        }
        st.top_shares.clear();
        st.history.clear();
    }

    pub async fn set_difficulty(&self, diff: f64) {
        let mut st = self.inner.write().await;
        st.current_difficulty = diff;
        if let Some(idx) = st.active_pool_idx {
            if let Some(pool) = st.pools.get_mut(idx) {
                pool.difficulty = diff;
            }
        }
    }

    pub async fn register_worker(&self, id: u64, remote_addr: String, slot_prefix: String) {
        let mut st = self.inner.write().await;
        st.workers.insert(
            id,
            WorkerRecord {
                id,
                name: format!("worker-{}", id),
                agent: "unknown".to_string(),
                remote_addr,
                slot_prefix,
                active: true,
                ping_ms: None,
                connected_at: now_unix_secs(),
                disconnected_at: None,
                last_share_at: None,
                accepted: 0,
                rejected: 0,
                stale: 0,
                accepted_diff: 0.0,
                actual_accepted_diff: 0.0,
                recent_shares: VecDeque::new(),
            },
        );
    }

    pub async fn set_worker_ping(&self, id: u64, ping_ms: Option<u64>) {
        let mut st = self.inner.write().await;
        if let Some(w) = st.workers.get_mut(&id) {
            w.ping_ms = ping_ms;
        }
    }

    /// Updates worker identity and merges cumulative share stats from any matching offline record
    /// sharing the same (name, IP). Does not carry over old recent_shares so hashrate starts fresh.
    pub async fn update_worker_identity(&self, id: u64, name: Option<String>, agent: Option<String>) {
        let mut st = self.inner.write().await;

        let target_ip = match st.workers.get(&id) {
            Some(w) => extract_ip(&w.remote_addr).to_string(),
            None => return,
        };

        let stale_ids: Vec<u64> = if let Some(ref new_name) = name {
            st.workers
                .iter()
                .filter(|(other_id, w)| {
                    **other_id != id
                        && !w.active
                        && w.name == *new_name
                        && extract_ip(&w.remote_addr) == target_ip
                })
                .map(|(other_id, _)| *other_id)
                .collect()
        } else {
            Vec::new()
        };

        let mut merged_accepted = 0u64;
        let mut merged_rejected = 0u64;
        let mut merged_stale = 0u64;
        let mut merged_diff = 0.0f64;
        let mut merged_actual_diff = 0.0f64;
        let mut merged_last_share: Option<u64> = None;

        for old_id in stale_ids {
            if let Some(old) = st.workers.remove(&old_id) {
                merged_accepted += old.accepted;
                merged_rejected += old.rejected;
                merged_stale += old.stale;
                merged_diff += old.accepted_diff;
                merged_actual_diff += old.actual_accepted_diff;
                merged_last_share = merge_latest_opt(merged_last_share, old.last_share_at);
            }
        }

        if let Some(w) = st.workers.get_mut(&id) {
            if let Some(n) = name {
                w.name = n;
            }
            if let Some(a) = agent {
                w.agent = a;
            }
            w.accepted += merged_accepted;
            w.rejected += merged_rejected;
            w.stale += merged_stale;
            w.accepted_diff += merged_diff;
            w.actual_accepted_diff += merged_actual_diff;
            w.last_share_at = merge_latest_opt(w.last_share_at, merged_last_share);
        }
    }

    /// Marks the worker as inactive instead of removing it so history remains visible.
    pub async fn remove_worker(&self, id: u64) {
        let mut st = self.inner.write().await;
        if let Some(w) = st.workers.get_mut(&id) {
            w.active = false;
            w.ping_ms = None;
            w.disconnected_at = Some(now_unix_secs());
            w.recent_shares.clear();
        }
        st.enforce_offline_cap();
    }

    pub async fn record_share(
        &self,
        worker_id: u64,
        accepted: bool,
        is_stale: bool,
        latency_ms: u64,
        actual_diff: Option<f64>,
    ) {
        let mut st = self.inner.write().await;
        let now = now_unix_secs();
        let diff = st.current_difficulty;
        let active_idx = st.active_pool_idx;
        let active_pool_name = active_idx
            .and_then(|i| st.pools.get(i))
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "unknown".to_string());
        let net_diff = st.network_difficulty;
        let track_actual = st.enable_actual_diff;

        if let Some(idx) = active_idx {
            if let Some(pool) = st.pools.get_mut(idx) {
                pool.latency_ms = Some(latency_ms);
                if accepted {
                    pool.accepted += 1;
                    pool.accepted_diff += diff;
                } else if is_stale {
                    pool.stale += 1;
                } else {
                    pool.rejected += 1;
                }
            }
        }

        let mut new_top_share: Option<TopShare> = None;

        if let Some(w) = st.workers.get_mut(&worker_id) {
            if accepted {
                w.accepted += 1;
                w.accepted_diff += diff;
                if track_actual {
                    if let Some(ad) = actual_diff {
                        if ad.is_finite() && ad > 0.0 {
                            w.actual_accepted_diff += ad;
                            new_top_share = Some(TopShare {
                                worker_name: w.name.clone(),
                                actual_diff: round_diff(ad),
                                pool_name: active_pool_name,
                                timestamp: now,
                                is_block_found: net_diff.map(|nd| ad >= nd).unwrap_or(false),
                            });
                        }
                    }
                }
                w.last_share_at = Some(now);
                w.recent_shares.push_back((now, diff));
                let cutoff = now.saturating_sub(HASHRATE_WINDOW_SECS);
                while let Some((ts, _)) = w.recent_shares.front() {
                    if *ts < cutoff {
                        w.recent_shares.pop_front();
                    } else {
                        break;
                    }
                }
            } else if is_stale {
                w.stale += 1;
            } else {
                w.rejected += 1;
            }
        }

        if let Some(entry) = new_top_share {
            st.top_shares.push(entry);
            st.top_shares.sort_by(|a, b| {
                b.actual_diff
                    .partial_cmp(&a.actual_diff)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            st.top_shares.truncate(MAX_TOP_SHARES);
        }
    }

    pub async fn sample_history(&self) {
        let mut st = self.inner.write().await;
        let total_mh_s = st.total_active_mh_s();
        let cap = st.history_capacity;
        if st.history.len() >= cap {
            st.history.pop_front();
        }
        st.history.push_back(HashratePoint {
            timestamp: now_unix_secs(),
            mh_s: total_mh_s,
        });
    }

    pub async fn status_snapshot(&self) -> StatusSnapshot {
        let st = self.inner.read().await;
        let uptime_secs = now_unix_secs().saturating_sub(st.started_at);
        let active_pool = st.active_pool_idx.and_then(|i| st.pools.get(i));
        let (accepted, rejected, stale, accepted_diff) =
            st.pools.iter().fold((0, 0, 0, 0.0), |acc, p| {
                (
                    acc.0 + p.accepted,
                    acc.1 + p.rejected,
                    acc.2 + p.stale,
                    acc.3 + p.accepted_diff,
                )
            });
        let actual_accepted_diff: f64 = st.workers.values().map(|w| w.actual_accepted_diff).sum();
        let active_workers = st.workers.values().filter(|w| w.active).count();
        let inactive_workers = st.workers.len().saturating_sub(active_workers);
        let total_mh_s = st.total_active_mh_s();
        let avg_mh_s = if accepted_diff > 0.0 {
            (accepted_diff * HASHES_PER_DIFF1 / (uptime_secs.max(1) as f64)) / 1_000_000.0
        } else {
            0.0
        };
        let avg_share_interval_secs = if accepted > 0 {
            Some(round_secs(uptime_secs.max(1) as f64 / accepted as f64))
        } else {
            None
        };
        let avg_shares_per_min = if accepted > 0 {
            let elapsed_mins = (uptime_secs.max(1) as f64) / 60.0;
            round_rate(accepted as f64 / elapsed_mins)
        } else {
            0.0
        };
        let effort_pct = st
            .network_difficulty
            .filter(|nd| nd.is_finite() && *nd > 0.0)
            .map(|nd| round_effort((accepted_diff / nd) * 100.0));

        StatusSnapshot {
            version: env!("CARGO_PKG_VERSION"),
            uptime_secs,
            enable_actual_diff: st.enable_actual_diff,
            network_enabled: st.network_enabled,
            active_pool: active_pool.map(|p| p.name.clone()),
            pool_connected: active_pool.map(|p| p.connected).unwrap_or(false),
            pool_latency_ms: active_pool.and_then(|p| p.latency_ms),
            pool_ping_ms: active_pool.and_then(|p| p.ping_ms),
            active_workers,
            inactive_workers,
            total_hashrate_mh_s: total_mh_s,
            avg_hashrate_mh_s: round_mh_s(avg_mh_s),
            avg_share_interval_secs,
            avg_shares_per_min,
            accepted,
            rejected,
            stale,
            accepted_diff: round_diff(accepted_diff),
            actual_accepted_diff: round_diff(actual_accepted_diff),
            current_difficulty: st.current_difficulty,
            network_difficulty: st.network_difficulty,
            network_hashrate_mh_s: st.network_hashrate_mh_s,
            network_block_height: st.network_block_height,
            network_updated_at: st.network_updated_at,
            effort_pct,
            top_shares: st.top_shares.clone(),
            history: st.history.iter().cloned().collect(),
        }
    }

    pub async fn workers_snapshot(&self) -> Vec<WorkerSnapshot> {
        let st = self.inner.read().await;
        let net_diff = st.network_difficulty;
        let mut list: Vec<WorkerSnapshot> = st
            .workers
            .values()
            .map(|w| w.to_snapshot(net_diff))
            .collect();
        // Sort active workers first, then by worker ID ascending
        list.sort_by_key(|w| (!w.active, w.id));
        list
    }

    pub async fn pools_snapshot(&self) -> Vec<PoolSnapshot> {
        let st = self.inner.read().await;
        st.pools.clone()
    }
}