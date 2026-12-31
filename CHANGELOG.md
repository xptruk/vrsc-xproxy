<!--
Project Name: vrsc-xproxy
File: CHANGELOG.md
Author: Siptruk
-->

# Changelog

All notable changes to `vrsc-xproxy` are documented in this file. Entries are ordered descending (newest first).

## v1.2.3 - Dashboard UI Polish, Top 50 Pagination, Rolling 1m Share Rate & Effort (%)

### Added
- Added header **Tooltip toggle** (default `OFF`) to show/hide inline info buttons (`?`) across the dashboard.
- Expanded **Top 5 Actual Shares** to **Top 50 Actual Shares** (`MAX_TOP_SHARES = 50` in `src/state.rs`) with 5-row pagination (`Prev` / `Next`) in `src/web/index.html`.
- Added backend-calculated **Effort (%)** (`effort_pct` against `network_difficulty` using `accepted_diff`) in `src/state.rs`, displayed on the **Total Accepted Share** card and per worker in the **Workers** table.
- Added inline SVG icons inside the combined header **Uptime & Updated** capsule pill.

### Changed
- Renamed **Accepted Share Diff** card to **TOTAL ACCEPTED SHARE**.
- Simplified **WORKERS** card label with colored inactive count.
- Moved **Uptime** into the header pill alongside **Updated**.
- Kept **Active Pool** **Latency** and **Ping** on a single line.
- Updated responsive KPI grid breakpoints (`6x1` / `3x2` / `2x3` / `1x6`).
- Replaced global **Avg Share/min** with rolling **1m Share Rate** computed live every second via `tick()` and `updateShareSub()`.

## v1.2.2 - Actual Share Difficulty (VerusHash v2.3), TCP RTT Ping, Dashboard Formatting & Top Shares Panel

### Added
- Implemented **Actual Share Difficulty** calculation in `src/stratum/verushash.rs` via C FFI (`vrsc_xproxy_hash_v2_3`) with PBaaS merged-mining non-canonical field clearing (`clear_pbaas_non_canonical`) matching `veruscoin/verushash-node`, using `ver_raw | ntime_raw` byte order and **Bitcoin diff-1** scaling (`0x00000000ffff0000...`) consistent with `parse_target_difficulty` in `src/stratum/upstream.rs`.
- Added offline regression test `test_vector_offline` in `src/stratum/verushash.rs` verified against a live 1347-byte (2694-char) `ACCEPTED` share vector.
- Added lightweight Linux kernel `TCP_INFO` (`tcpi_rtt`) reader in `src/stratum/downstream.rs` to measure downstream miner-to-proxy TCP RTT (`ping_ms`) without root privileges, raw sockets, extra network packets, or external crate dependencies (safely returns `None` on non-Linux targets).
- Sampled worker `ping_ms` on connect, every 10 seconds (`WORKER_PING_INTERVAL_SECS`), and on every `mining.submit`, storing the latest value via `state.set_worker_ping(worker_id, ping_ms)`.
- Displayed **Ping** (`pool_ping_ms`) alongside **Latency** (`pool_latency_ms`) on the **Active Pool** card, added a **Ping** column (`ping_ms`) to the **Upstream Pools** table, and displayed per-worker **Ping** (`ping_ms`) under **Agent / Address** in the **Workers** table in `src/web/index.html`.
- Updated inline info tooltips (`?`) for **Active Pool** and **Agent / Address** to document TCP RTT **Ping** from Linux kernel `TCP_INFO`.
- Shortened **Network Diff** display (`K` / `M` / `G` / `T`) with the exact full value shown in the **Network (VRSC)** info tooltip in `src/web/index.html`.
- Replaced **Avg Interval** with integer **Avg Share/min** (global on the **Shares (A / R / S)** card and per worker in the **Workers** table).
- Added **Actual Share Diff** (`actual_accepted_diff`) on the **Accepted Share Diff** card and per worker row.
- Added side-by-side **Top 5 Actual Shares** panel (`top_shares[]`) next to **Hashrate History** in `src/web/index.html`.

### Changed
- Standardized global `en-US` number formatting (comma thousands separator, dot decimal) across dashboard KPIs, tables, and tooltips.
- Merged **Uptime / Offline** timestamp into the **Status** column in the **Workers** table.
- Stacked per-worker **A / R / S**, **Accept Rate**, and **Avg Share/min** under **Shares (A / R / S)**, and renamed **Acc Diff** to **Accepted Share** (`Target` / `Actual`).
- Updated the API documentation link in `README.md` / project references to point to `docs/API.md`.
- Removed one-shot `VECTOR` debug logging from `src/stratum/verushash.rs` after verifying the offline test vector.

### Verified
- Verified `test_vector_offline` passes with `intermediate=516c6cbf25270e26` and `actual_diff = 0.07768789` (exceeding `sg.vipor.net:5140` target `0.00830065`).
- Verified live `TCP_INFO` ping readings render correctly across the dashboard on Linux.

## v1.2.1 - Dashboard Tooltip & Layout Polish

### Added
- Inline hover/tap info tooltips (`?`) for all **Upstream Pools** table columns (`Endpoint`, `TLS`, `Status`, `Latency`, `Shares`, `Acc Diff`, `Failovers`) in `src/web/index.html`.
- Floating fixed-position tooltip portal (`#floatingTooltip`) so metric info popovers are never clipped by table scroll containers or screen edges.

### Changed
- Merged **Agent** and **Address** into a single stacked **Agent / Address** column in the **Workers** table in `src/web/index.html`.
- Merged **Hashrate** and **Avg Hashrate** into a single stacked **Hashrate / Avg Hash** column in the **Workers** table in `src/web/index.html`.
- Restored all **Workers** table column tooltips (`Uptime / Offline`, `Agent / Address`, `Hashrate / Avg Hash`, `Acc / Rej / Stale`, `Avg Interval`, `Acc Diff`, `Prefix`).
- Kept conditional thin transparent vertical scrollbar on the **Workers** table (enabled when 3 or more rows are displayed).

### Removed
- Removed the **Updated** timestamp line from the **Network (VRSC)** card in `src/web/index.html` to keep the card compact (displaying hashrate, difficulty, and block height).

## v1.2.0 - Global VRSC Network Card & Average Share Interval

### Added
- Global **Network (VRSC)** dashboard card displaying network hashrate, difficulty, and block height polled from the URLs configured in `[network]`.
- Average share submission interval (`Avg Interval`) displayed globally on the **Shares (A / R / S)** card and per worker in the **Workers** table.

## v1.1.0 - Dashboard UX & Mobile Responsiveness

### Added
- Responsive mobile-friendly CSS layout (`@media` breakpoints and touch-friendly table scrolling) in `src/web/index.html`.
- Inline hover/tap metric info tooltips (`?`) explaining **Total Hashrate**, **Avg Hashrate**, **Current Diff**, **Shares (A/R/S)**, **Accepted Share Diff**, and **Hashrate History**.
- **Min**, **Avg**, and **Max** summary displayed inside the interactive SVG sparkline hover/tap tooltip.
- **Uptime / Offline** column in the **Workers** table showing active duration (`now - connected_at`) or offline timestamp (`disconnected_at`).

## v1.0.2 - Shorter Hashrate Rolling Window

### Changed
- Shortened `HASHRATE_WINDOW_SECS` in `src/state.rs` from `600s` (10 minutes) to `300s` (5 minutes) while keeping `MIN_HASHRATE_WINDOW_SECS` at `120s`, allowing short-term `hashrate_mh_s` to diverge faster from session `avg_hashrate_mh_s` without introducing first-share spikes.

## v1.0.1 - Average Hashrate & Dashboard Card Polish

### Added
- Added `avg_hashrate_mh_s` field (6-decimal MH/s precision) to `/api/status` (`accepted_diff / uptime_secs`) and `/api/workers` in `src/state.rs`.
- Frozen offline workers' `avg_hashrate_mh_s` duration at `disconnected_at` so their last session average remains visible in the **Offline** and **All** tabs.
- Displayed global `Avg:` hashrate on the **Total Hashrate** card and added an **Avg Hashrate** column to the **Workers** table in `src/web/index.html`.

### Changed
- Moved **Current Diff** display from the **Total Hashrate** card to the **Active Pool** card in `src/web/index.html`.

### Verified
- Verified downstream compatibility with `ccminer` alongside `vaim`.

## v0.1.6 - Dashboard Sparkline UX Improvements

### Changed
- Replaced the raw `Samples` counter in the **Hashrate History** chart header with a human-readable time range (e.g., `Last 12m`, `Last 1h 5m`) in `src/web/index.html`.

### Added
- Added interactive hover/touch tooltip points (timestamp + auto-scaled hashrate) with a vertical crosshair line on the SVG sparkline in `src/web/index.html`.

### Fixed
- Excluded zero startup samples (recorded before the miner submits its first share) when computing the displayed `Min` hashrate label in `src/web/index.html`, while keeping the chart Y-axis baseline anchored at `0`.

### Verified
- Confirmed live dashboard displays the lowest active non-zero hashrate in `Min` instead of remaining locked at `0.00 KH/s`.

## v0.1.5 - Retention Cap, Multi-Worker Simulation & Failover Verification

### Added
- Added `MAX_OFFLINE_WORKERS = 50` retention cap in `src/state.rs` to evict the oldest offline worker records automatically and bound RAM usage on 24/7 deployments.
- Added async Python Stratum simulator (`tests/sim_multi_worker.py`) to test concurrent worker connections, unique `extranonce` prefix allocation, and offline retention limits.

### Verified
- Verified 20/20 concurrent simulated workers connect with 20 unique `extranonce1` prefixes (`en2_sz=3`) and zero errors.
- Verified 60/60 simulated workers connect cleanly and cap `inactive_workers` at exactly `50` in `/api/status` after disconnect.
- Verified live upstream failover drill succeeds cleanly to backup pool (`luckpool-ap`, `45 ms` latency).

### Deferred
- Deferred compatibility testing for `ccminer`, `SRBMiner-Multi`, `VerusMiner9000`, and `yaccfe` due to upstream Verus version mismatches; current live testing uses `vaim`.

## v0.1.4 - Hashrate Precision, Clean Reconnect & TLS Idle Handling

### Fixed
- Fixed MH/s rounding mismatch between total hashrate, worker rows, and sparkline history in `src/state.rs` by rounding to 6 decimal places (`0.001 KH/s` precision).
- Stopped carrying over old `recent_shares` on worker reconnect (and cleared `recent_shares` on disconnect) in `src/state.rs` to eliminate >1 MH/s spikes while preserving cumulative share totals (`accepted`, `rejected`, `stale`, `accepted_diff`, `last_share_at`).
- Handled `rustls` `ErrorKind::UnexpectedEof` (peer closing idle TLS connection without `close_notify`) as a clean EOF in `src/stratum/upstream.rs`.
- Retried the same upstream pool on clean/idle close (`DisconnectReason::CleanClose`) instead of immediately failing over or incrementing `failovers`.

### Verified
- Confirmed idle disconnects on `sg.vipor.net:5140` reconnect cleanly to `vapor-sg` with `failovers: 0`.

## v0.1.3 - Dashboard Tabs, Auto-Scaling & Target Calibration

### Added
- Separate **Active**, **Offline**, and **All** worker filter tabs with live counts in `src/web/index.html`.
- Automatic hashrate unit scaling (`KH/s`, `MH/s`, `GH/s`, `TH/s`) across KPI cards, sparkline meta, and worker table in `src/web/index.html`.
- Full 256-bit (64 hex char) big-endian `parse_target_difficulty` conversion and `INFO` logging for `mining.set_target` / `mining.set_difficulty` in `src/stratum/upstream.rs`.
- Offline worker deduplication in `src/state.rs` matching `(name, IP)` without relying on ephemeral TCP source ports.

### Changed
- Calibrated `estimated_mh_s` in `src/state.rs` using exact `HASHES_PER_DIFF1` (`4_295_032_833.0`, i.e., `2^64 / 0xffff0000`).
- Raised minimum hashrate estimation window to `120s` (`MIN_HASHRATE_WINDOW_SECS`) to smooth early share spikes.

### Verified
- Confirmed `sg.vipor.net:5140` target `00000078787878...` converts accurately to `diff=0.00830065`.

## v0.1.2 - Dashboard & Worker Retention

### Added
- Active vs. offline worker state retention in `src/state.rs` (`active`, `disconnected_at`) instead of deleting disconnected workers immediately.
- Accumulated `accepted_diff` tracking per worker, per pool, and globally in `/api/status`.
- Zero-dependency SVG hashrate sparkline, formatted uptime, acceptance rate, and failover count columns in `src/web/index.html`.
- Project documentation suite (`README.md`, `CHANGELOG.md`, `docs/00_coding_guidelines.md`–`docs/04_API.md`).

### Changed
- Sorted `/api/workers` output with active workers first, followed by worker ID ascending.

## v0.1.1 - Verus Submit Fix & Compiler Cleanup

### Fixed
- Fixed Verus/Equihash `mining.submit` parameter indexing by prepending the `extranonce2` mux prefix to `params[3]` (`nonce_tail`) instead of `params[2]` (`ntime`).
- Resolved `rustls` runtime `CryptoProvider` panic and deprecation warning by explicitly using `rustls::crypto::aws_lc_rs::default_provider()`.
- Cleared remaining compiler warnings by enforcing `proxy.client_timeout_secs` on downstream worker reads and logging `UpstreamEvent.method` at `debug` level.

### Verified
- Confirmed live `ACCEPTED` shares (5/5, 22-67 ms latency) with `vaim/0.1.92` mining through `vrsc-xproxy` to `sg.vipor.net:5140` (TLS).

## v0.1.0 - Initial Prototype

### Added
- Initial modular Rust project structure (`config.rs`, `state.rs`, `stratum/{mod,upstream,downstream,mux}.rs`, `web/{mod.rs,index.html}`).
- Upstream TCP/TLS Stratum client with automatic failover across configured `[[pools]]`.
- Local downstream TCP Stratum server with `extranonce2` prefix allocator and recycler.
- Axum HTTP server serving embedded Light/Dark dashboard and `/api/status`, `/api/workers`, `/api/pools`.
- Compact release profile (`opt-level = "s"`, `lto = "thin"`, `strip = true`, `panic = "abort"`).