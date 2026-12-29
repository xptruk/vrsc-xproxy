<!--
Project Name: vrsc-xproxy
File: README.md
Author: Siptruk
Change Log:
- v1.0.0: Initial public release with project overview, quick start guide, and standardized documentation index.
-->

# VRSC-XPROXY

A lightweight, single-binary open-source Stratum proxy for **Verus Coin (VRSC)** written in Rust (`tokio` + `axum` + `rustls`), featuring `extranonce2` worker multiplexing, automatic pool failover, an embedded Light/Dark web dashboard, and JSON endpoints for Telegram bot monitoring.

## Key Features

- **Verus / Equihash Stratum Compatibility:** Correctly handles Verus `mining.submit` parameter ordering (`[worker, job_id, ntime, nonce_tail, solution]`) and normalizes `mining.subscribe`, `set_target` (full 256-bit big-endian), `set_difficulty`, and `WALLET.worker` names.
- **TCP & TLS Upstream with Resilient Failover:** Connects to Verus pools over plain TCP or TLS (`rustls` with `aws_lc_rs` provider), treats idle TLS `UnexpectedEof` as a clean reconnect to the same pool, and fails over automatically across ordered `[[pools]]` entries on errors.
- **Extranonce2 Multiplexer (`mux`):** Carves configurable prefix bytes from upstream `extranonce2` so multiple workers share one upstream connection without nonce collisions.
- **Embedded Web Dashboard:** Static Light/Dark UI compiled into the binary (`include_str!`), featuring an SVG hashrate sparkline, **Active / Offline / All** worker filter tabs, auto-scaling hashrate units (`KH/s`, `MH/s`, `GH/s`, `TH/s`), acceptance rate, and accepted share difficulty.
- **Smart Worker Tracking:** Deduplicates reconnecting offline workers by `(name, IP)` while resetting per-session share rate windows so hashrate starts clean without spikes.
- **JSON Monitoring API:** Exposes `/api/status`, `/api/workers`, and `/api/pools` for easy integration with external bots (e.g., Telegram).
- **Low-Resource Footprint:** In-memory ring buffer for hashrate history and compact release profile tuned for modest hardware (tested on Intel Celeron J3060, 8 GB RAM, Lubuntu 24.04 LTS).

## Quick Start

```bash
cp config.example.toml config.toml
# Edit config.toml and set your VRSC wallet address

export CARGO_TARGET_DIR=/tmp/rust-target
cargo build --release

/tmp/rust-target/release/vrsc-xproxy config.toml
```

- **Downstream Stratum:** `stratum+tcp://127.0.0.1:3333`
- **Web Dashboard:** `http://127.0.0.1:8080`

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

- [Changelog](CHANGELOG.md)

## License

This project is licensed under the **MIT License** - see the [LICENSE](LICENSE) file for details.

## Support the Developers
If you find VRSC-XPROXY useful, consider leaving a tip to buy a cup of coffee

`VRSC: RUFubBSbb5Ru9YtnoJ396DgXFQAwjdAgfZ`

--- 

*© 2026 vrsc-xproxy by Siptruk.*