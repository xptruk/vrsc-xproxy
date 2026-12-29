<!--
Project Name: vrsc-xproxy
File: README.md
Author: Siptruk
Change Log:
- v1.2.1: Updated feature list to cover VRSC network card, Avg Interval, responsive dashboard with floating tooltips, merged Workers columns, Upstream Pools tooltips, added link to JSON API documentation, and added GitHub/license/Rust badges.
- v1.0.0: Initial public release with project overview, quick start guide, and standardized documentation index.
-->

# VRSC-XPROXY

![Release](https://img.shields.io/github/v/release/xptruk/vrsc-xproxy?style=flat-square)
![License](https://img.shields.io/github/license/xptruk/vrsc-xproxy?style=flat-square)
![Rust](https://img.shields.io/badge/Rust-Edition%202021-orange?style=flat-square&logo=rust)
![Platform](https://img.shields.io/badge/Platform-Linux-lightgrey?style=flat-square&logo=linux)

A lightweight, single-binary open-source Stratum proxy for **Verus Coin (VRSC)** written in Rust (`tokio` + `axum` + `rustls`), featuring `extranonce2` worker multiplexing, automatic pool failover, an embedded Light/Dark web dashboard, and JSON endpoints for Telegram bot monitoring.

## Key Features

- **Verus / Equihash Stratum Compatibility:** Correctly handles Verus `mining.submit` parameter ordering (`[worker, job_id, ntime, nonce_tail, solution]`) and normalizes `mining.subscribe`, `set_target` (full 256-bit big-endian), `set_difficulty`, and `WALLET.worker` names.
- **TCP & TLS Upstream with Resilient Failover:** Connects to Verus pools over plain TCP or TLS (`rustls` with `aws_lc_rs` provider), treats idle TLS `UnexpectedEof` as a clean reconnect to the same pool, and fails over automatically across ordered `[[pools]]` entries on errors.
- **Extranonce2 Multiplexer (`mux`):** Carves configurable prefix bytes from upstream `extranonce2` so multiple workers share one upstream connection without nonce collisions.
- **Global VRSC Network Card & Share Metrics:** Displays cached VRSC network hashrate, difficulty, and block height alongside session average hashrate (`avg_hashrate_mh_s`) and average share submission interval (`Avg Interval`, global and per-worker).
- **Embedded Responsive Web Dashboard:** Static mobile-friendly Light/Dark UI compiled into the binary (`include_str!`), featuring an interactive SVG hashrate sparkline (with an **Avg** dashed line and **Min / Avg / Max** hover/tap tooltip), **Active / Offline / All** worker filter tabs, merged **Agent / Address** and **Hashrate / Avg Hash** columns, conditional vertical scrollbar (`>= 3` workers), auto-scaling hashrate units (`KH/s`, `MH/s`, `GH/s`, `TH/s`), acceptance rate, accepted share difficulty, and floating metric info tooltips across cards, **Workers**, and **Upstream Pools**.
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

- **Downstream Stratum:** `stratum+tcp://127.0.0.1:3333`
- **Web Dashboard:** `[http://127.0.0.1:8080](http://127.0.0.1:8080)`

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

- [JSON API Reference](docs/04_API.md)
- [Changelog](CHANGELOG.md)

## License

This project is licensed under the **MIT License** - see the [LICENSE](LICENSE) file for details.

## Support the Developers
If you find VRSC-XPROXY useful, consider leaving a tip to buy a cup of coffee

`VRSC: RUFubBSbb5Ru9YtnoJ396DgXFQAwjdAgfZ`

---

*© 2026 vrsc-xproxy by Siptruk.*