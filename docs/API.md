<!--
Project Name: vrsc-xproxy
File: docs/API.md
Author: Siptruk
Change Log:
- v1.2.4: Bumped API version example to 1.2.4, added enable_actual_diff to /api/status, and documented the expected JSON structure and accepted keys for custom [network] API URLs.
- v1.2.3: Bumped API version example to 1.2.3, added effort_pct (nullable f64, accepted_diff / network_difficulty * 100) to /api/status and /api/workers, and updated top_shares[] retention cap from 5 to 50.
- v1.2.2: Bumped API version example to 1.2.2, replaced avg_share_interval_secs with avg_shares_per_min, added ping_ms/pool_ping_ms (Linux TCP_INFO), actual_accepted_diff (VerusHash v2.3 diff-1 scale), and top_shares[] to /api/status.
- v1.2.1: Updated API version example to 1.2.1 and documented network_* fields and avg_share_interval_secs on /api/status and /api/workers.
- v1.2.0: Added global VRSC network metrics and average share submission interval fields.
- v1.0.2: Updated estimated_mh_s rolling window note from 600s to 300s and bumped API example version to 1.0.2.
- v1.0.1: Added avg_hashrate_mh_s to /api/status and /api/workers schemas.
- v1.0.0: Initial public release documenting /api/status, /api/workers, and /api/pools schemas and integration notes.
-->

# JSON API Reference

Base URL defaults to `[http://127.0.0.1:8080](http://127.0.0.1:8080)`. All endpoints are read-only `GET` routes returning `application/json`.

## `GET /api/status`

Global proxy health, share totals, active/inactive worker counts, VRSC network metrics, effort percentage, top 50 actual shares, and hashrate ring buffer.

```json
{
  "version": "1.2.4",
  "uptime_secs": 3600,
  "enable_actual_diff": true,
  "active_pool": "vapor-sg",
  "pool_connected": true,
  "pool_latency_ms": 23,
  "pool_ping_ms": 22,
  "active_workers": 1,
  "inactive_workers": 0,
  "total_hashrate_mh_s": 0.49862,
  "avg_hashrate_mh_s": 0.48125,
  "avg_shares_per_min": 5,
  "accepted": 5,
  "rejected": 0,
  "stale": 0,
  "accepted_diff": 0.0415,
  "actual_accepted_diff": 0.07768789,
  "current_difficulty": 0.00830065,
  "network_hashrate_mh_s": 42000000.0,
  "network_difficulty": 123456.789,
  "network_block_height": 3456789,
  "effort_pct": 0.0001,
  "top_shares": [
    {
      "worker_name": "w1",
      "actual_diff": 0.07768789,
      "timestamp": 1766847490,
      "is_block_found": false
    }
  ],
  "history": [
    { "timestamp": 1766847000, "mh_s": 0.49862 }
  ]
}
```

## `GET /api/workers`

List of connected (`active: true`) and previously connected (`active: false`) workers, sorted with active workers first, followed by worker `id` ascending.

```json
[
  {
    "id": 1,
    "name": "w1",
    "agent": "vaim/0.1.92-linux-x64",
    "remote_addr": "127.0.0.1:43262",
    "slot_prefix": "01",
    "active": true,
    "connected_at": 1766847102,
    "disconnected_at": null,
    "last_share_at": 1766847490,
    "ping_ms": 1,
    "accepted": 5,
    "rejected": 0,
    "stale": 0,
    "accepted_diff": 0.0415,
    "actual_accepted_diff": 0.07768789,
    "hashrate_mh_s": 0.49862,
    "avg_hashrate_mh_s": 0.48125,
    "avg_shares_per_min": 5,
    "effort_pct": 0.0001
  }
]
```

## `GET /api/pools`

Configured upstream pools in failover priority order.

```json
[
  {
    "name": "vapor-sg",
    "endpoint": "sg.vipor.net:5140",
    "tls": true,
    "active": true,
    "connected": true,
    "latency_ms": 23,
    "ping_ms": 22,
    "difficulty": 0.00830065,
    "accepted": 5,
    "rejected": 0,
    "stale": 0,
    "accepted_diff": 0.0415,
    "failovers": 0
  }
]
```

## Custom `[network]` External API Schema

When configuring custom URLs in `config.toml` under `[network]` (`api_url`, `diff_api_url`, `block_api_url`), the proxy unwraps the JSON payload using the first matching root object: `mininginfo`, `info`, `result`, or the top-level JSON itself.

| Metric | Accepted JSON Keys | Expected Format / Units |
| --- | --- | --- |
| Difficulty | `difficulty`, `network_difficulty`, `diff` (or plain numeric/string root) | Number or unit-suffixed string (`K`, `M`, `G`, `T`, e.g., `"495.07324471 G"`) |
| Network Hashrate | `network_hashrate_mh_s`, `networkhashps`, `network_hashrate`, `hashrate` | `network_hashrate_mh_s` in **MH/s**; all others in **H/s** or unit-suffixed strings (e.g., `"97.37 GH/s"`) |
| Block Height | `blocks`, `blockheight`, `block_height`, `height` (or plain numeric/string root) | Integer or comma-formatted numeric string |

Example compatible response:

```json
{
  "mininginfo": {
    "blocks": 3812491,
    "difficulty": "495.07324471 G",
    "networkhashps": "34.82 TH/s"
  }
}
```

## Integration Notes

- Hashrate fields (`total_hashrate_mh_s`, `avg_hashrate_mh_s`, `hashrate_mh_s`, `network_hashrate_mh_s`, and `history[].mh_s`) are always reported in **MH/s** rounded to 6 decimal places (`0.001 KH/s` precision) so totals match the sum of active workers. UI layers handle auto-scaling to `KH/s`, `MH/s`, `GH/s`, or `TH/s`.
- `enable_actual_diff` reflects `proxy.enable_actual_diff` from `config.toml` (restart required). When `false`, actual share difficulty computation and `top_shares` recording are skipped, and the dashboard hides global/per-worker **Actual** rows and the **Top 50 Actual Shares** panel.
- `estimated_mh_s` estimates effective hashrate from accepted shares using a 5-minute rolling window (`300s`) and a `120s` minimum elapsed window (`MIN_HASHRATE_WINDOW_SECS`) to prevent first-share spikes.
- `avg_hashrate_mh_s` is calculated from `accepted_diff / duration_secs` and is frozen at `disconnected_at` for offline workers.
- `avg_shares_per_min` represents the average accepted share submission rate per minute (replaced `avg_share_interval_secs` in `v1.2.2`).
- `ping_ms` (and `pool_ping_ms`) is read directly from the Linux kernel via `TCP_INFO` (`tcpi_rtt`) without root privileges or raw sockets, and returns `null` on non-Linux platforms.
- `accepted_diff` sums the upstream pool's assigned `current_difficulty` (derived from full 256-bit big-endian `mining.set_target` or `mining.set_difficulty`) for each accepted share.
- `actual_accepted_diff` sums the actual VerusHash v2.3 difficulty of each accepted share (with PBaaS non-canonical field clearing), scaled to Bitcoin diff-1 (`0x00000000ffff0000...`) to match `current_difficulty` and `accepted_diff`.
- `effort_pct` (global on `/api/status` and per-worker on `/api/workers`) is calculated in the backend as `(accepted_diff / network_difficulty) * 100`, rounded to 4 decimal places. Returns `null` when `network_difficulty` is unavailable.
- `top_shares[]` contains up to the top 50 highest actual-difficulty shares observed since proxy startup (`MAX_TOP_SHARES = 50`).
- Reconnecting offline workers matching the same `(name, IP)` merge their cumulative share stats (`accepted`, `rejected`, `stale`, `accepted_diff`, `last_share_at`) without carrying over old `recent_shares`.
- On idle TLS close (`ErrorKind::UnexpectedEof`), the proxy retries the same pool cleanly without incrementing `failovers`.