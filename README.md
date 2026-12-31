<!--
Project Name: vrsc-xproxy
File: README.md
Author: Siptruk
Change Log:
- v1.2.3: Updated feature list for backend-calculated Effort (%) (effort_pct), Top 50 Actual Shares with 5-row pagination, header Tooltip toggle (default OFF), rolling 1m Share Rate, header Uptime & Updated capsule pill, renamed Total Accepted Share card, updated responsive KPI grid breakpoints, and fixed local dashboard URL formatting.
- v1.2.2: Updated feature list for Linux TCP_INFO ping_ms, global en-US formatting, shortened Network Diff, Avg Share/min, Actual Share Diff (VerusHash v2.3 FFI with PBaaS clearing and Bitcoin diff-1 scaling), merged Status/Uptime-Offline and Accepted Share (Target/Actual) columns, and Top 5 Actual Shares panel.
- v1.2.1: Updated feature list to cover VRSC network card, Avg Interval, responsive dashboard with floating tooltips, merged Workers columns, Upstream Pools tooltips, added link to JSON API documentation, and added GitHub/license/Rust badges.
- v1.0.0: Initial public release with project overview, quick start guide, and standardized documentation index.
-->

# VRSC-XPROXY

![Release](https://img.shields.io/github/v/release/xptruk/vrsc-xproxy?style=flat-square)
![License](https://img.shields.io/github/license/xptruk/vrsc-xproxy?style=flat-square)
![Rust](https://img.shields.io/badge/Rust-Edition%202021-orange?style=flat-square&logo=rust)
![Platform](https://img.shields.io/badge/Platform-Linux-lightgrey?style=flat-square&logo=linux)

A lightweight, single-binary open-source Stratum proxy for **Verus Coin (VRSC)** written in Rust (`tokio` + `axum` + `rustls`), featuring `extranonce2` worker multiplexing, automatic pool failover, an embedded Light/Dark web dashboard, VerusHash v2.3 actual share difficulty & effort reporting, and JSON endpoints for Telegram bot monitoring.

## Key Features

- **Verus / Equihash Stratum Compatibility:** Correctly handles Verus `mining.submit` parameter ordering (`[worker, job_id, ntime, nonce_tail, solution]`) and normalizes `mining.subscribe`, `set_target` (full 256-bit big-endian), `set_difficulty`, and `WALLET.worker` names.
- **TCP & TLS Upstream with Resilient Failover:** Connects to Verus pools over plain TCP or TLS (`rustls` with `aws_lc_rs` provider), treats idle TLS `UnexpectedEof` as a clean reconnect to the same pool, and fails over automatically across ordered `[[pools]]` entries on errors.
- **Extranonce2 Multiplexer (`mux`):** Carves configurable prefix bytes from upstream `extranonce2` so multiple workers share one upstream connection without nonce collisions.
- **Actual Share Difficulty (VerusHash v2.3) & Effort (%):** Computes actual share difficulty via C FFI (`src/stratum/verushash.rs`) with PBaaS merged-mining non-canonical field clearing, scaled to Bitcoin diff-1 (`0x00000000ffff0000...`) to match pool target difficulty. Backend also calculates **Effort (%)** (`effort_pct = accepted_diff / network_difficulty × 100%`) globally and per worker. Displays **Target / Actual / Effort** per worker, on the **Total Accepted Share** card, and in the paginated **Top 50 Actual Shares** panel.
- **Linux TCP RTT Ping (`TCP_INFO`):** Measures lightweight TCP round-trip time (`ping_ms`) directly from the Linux kernel without root privileges or raw sockets for the **Active Pool** card (Latency & Ping on one line), **Upstream Pools** table, and per-worker rows (safely returns `null` on non-Linux systems).
- **Global VRSC Network Card & Share Metrics:** Displays cached VRSC network hashrate, shortened difficulty (`K / M / G / T`, with exact value in the `?` tooltip), and block height alongside session average hashrate (`avg_hashrate_mh_s`) and live rolling **1m Share Rate**.
- **Embedded Responsive Web Dashboard:** Static mobile-friendly Light/Dark UI compiled into the binary (`include_str!`) with responsive KPI grid breakpoints (`6×1` / `3×2` / `2×3` / `1×6`), a header **Uptime & Updated** capsule pill, a header **Tooltip toggle** (default `OFF`), global `en-US` number formatting, an interactive SVG hashrate sparkline (with an **Avg** dashed line and **Min / Avg / Max** hover/tap tooltip), a side-by-side **Top 50 Actual Shares** panel with 5-row pagination (`Prev` / `Next`), **Active / Offline / All** worker filter tabs, merged **Status / Uptime-Offline**, **Agent / Address + Ping**, **Hashrate / Avg Hash**, **Shares + Accept Rate + 1m Share Rate**, and **Accepted Share (Target / Actual / Effort)** columns, conditional vertical scrollbar (`>= 3` workers), auto-scaling hashrate units (`KH/s`, `MH/s`, `GH/s`, `TH/s`), and floating metric info tooltips across cards, **Workers**, and **Upstream Pools**.
- **Smart Worker Tracking:** Retains up to 50 offline workers (`MAX_OFFLINE_WORKERS = 50`), deduplicates reconnecting offline workers by `(name, IP)` while resetting per-session share rate windows so hashrate starts clean without spikes, and freezes offline workers' session averages at `disconnected_at`.
- **JSON Monitoring API:** Exposes `/api/status`, `/api/workers`, and `/api/pools` for easy integration with external bots (e.g., Telegram).
- **Low-Resource Footprint:** In-memory ring buffer for hashrate history and compact release profile tuned for modest hardware.

## Quick Start

```bash
cp config.example.toml config.toml
# Edit config.toml and set your VRSC wallet address

export CARGO_TARGET_DIR=/tmp/rust-target
cargo build --release

/tmp/rust-target/release/vrsc-xproxy config.toml
```

### Connecting Miners & Opening the Dashboard

By default, `vrsc-xproxy` binds to `0.0.0.0:3333` (Stratum) and `0.0.0.0:8080` (Dashboard/API), which means it is ready to accept connections from other devices—not just the same PC.

| Setup Scenario | Miner Pool URL (`stratum+tcp://`) | Web Dashboard URL |
| --- | --- | --- |
| **Remote / Public Server (VPS)** *(recommended for multi-rig)* | `stratum+tcp://<PUBLIC_IP>:3333` | `http://<PUBLIC_IP>:8080` |
| **Local Network (LAN / Home Wi-Fi)** | `stratum+tcp://<SERVER_LAN_IP>:3333` | `http://<SERVER_LAN_IP>:8080` |
| **Same PC (Local Only)** | `stratum+tcp://127.0.0.1:3333` | `http://127.0.0.1:8080` |

> **Important for VPS / Remote Use:**
> - Your proxy server must have a **public IP address** (or a domain pointing to it) so external miners can reach port `3333` and you can view the dashboard on port `8080`.
> - Make sure your firewall / cloud security group allows incoming **TCP port `3333`** (for miners) and **TCP port `8080`** (for the dashboard & JSON API).
> - If you run the proxy on a home PC behind a router and want miners from outside your home network to connect, you will need **port forwarding** on your router (or a VPN/tunnel such as Tailscale/ZeroTier).
> - In your miner config, set the user as `YOUR_VRSC_WALLET.worker_name` (or just `worker_name` if your pool/config handles the wallet on the proxy side) and password `x`.

## Run as a systemd Service (Linux)

To run `vrsc-xproxy` 24/7 in the background using standard system paths:

```bash
sudo cp /tmp/rust-target/release/vrsc-xproxy /usr/local/bin/vrsc-xproxy
sudo mkdir -p /etc/vrsc-xproxy
sudo cp config.toml /etc/vrsc-xproxy/config.toml
sudo cp deploy/vrsc-xproxy.service /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now vrsc-xproxy
```

Check status and logs:

```bash
sudo systemctl status vrsc-xproxy
journalctl -u vrsc-xproxy -f
```

## Documentation

- [JSON API Reference](docs/API.md)
- [Changelog](CHANGELOG.md)

## License

This project is licensed under the **MIT License** - see the [LICENSE](LICENSE) file for details.

## Support the Developers
If you find VRSC-XPROXY useful, consider leaving a tip to buy a cup of coffee

`VRSC: RUFubBSbb5Ru9YtnoJ396DgXFQAwjdAgfZ`

---

*© 2026 vrsc-xproxy by Siptruk.*