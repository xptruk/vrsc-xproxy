#!/usr/bin/env python3
# Project Name: vrsc-xproxy
# File: tests/sim_multi_worker.py
# Author: Siptruk
# Change Log:
# - v1.0.0: Initial public release async Python Stratum simulator for testing extranonce2 mux uniqueness and offline worker retention cap.

import argparse
import asyncio
import json
import sys


async def send_json(writer: asyncio.StreamWriter, payload: dict) -> None:
    writer.write((json.dumps(payload) + "\n").encode("utf-8"))
    await writer.drain()


async def run_worker(
    worker_idx: int,
    host: str,
    port: int,
    wallet: str,
    hold_secs: float,
    submit_dummy: bool,
) -> dict:
    worker_name = f"sim_w{worker_idx}"
    result = {
        "worker": worker_name,
        "connected": False,
        "extranonce1": None,
        "extranonce2_size": None,
        "job_id": None,
        "ntime": None,
        "submitted": False,
        "error": None,
    }

    try:
        reader, writer = await asyncio.open_connection(host, port)
        result["connected"] = True

        # 1. mining.subscribe
        await send_json(
            writer,
            {
                "id": 1,
                "method": "mining.subscribe",
                "params": [f"vrsc-sim/1.0-w{worker_idx}"],
            },
        )

        # 2. mining.authorize
        await send_json(
            writer,
            {
                "id": 2,
                "method": "mining.authorize",
                "params": [f"{wallet}.{worker_name}", "x"],
            },
        )

        # 3. Read responses and wait briefly for mining.notify
        deadline = asyncio.get_running_loop().time() + hold_secs
        while asyncio.get_running_loop().time() < deadline:
            remaining = deadline - asyncio.get_running_loop().time()
            try:
                raw = await asyncio.wait_for(reader.readline(), timeout=max(0.2, remaining))
            except asyncio.TimeoutError:
                break

            if not raw:
                break

            line = raw.decode("utf-8", errors="ignore").strip()
            if not line:
                continue

            try:
                msg = json.loads(line)
            except json.JSONDecodeError:
                continue

            if msg.get("id") == 1 and isinstance(msg.get("result"), list):
                res = msg["result"]
                if len(res) >= 3:
                    result["extranonce1"] = res[1]
                    result["extranonce2_size"] = res[2]

            elif msg.get("method") == "mining.notify":
                params = msg.get("params") or []
                if len(params) >= 8:
                    result["job_id"] = params[0]
                    # Verus/Equihash notify typically puts ntime at index 7 or 6
                    result["ntime"] = params[7] if isinstance(params[7], str) else str(params[6])

                    if submit_dummy and not result["submitted"]:
                        # Dummy 54-hex nonce_tail (27 bytes) matching vaim format
                        dummy_en2 = f"{worker_idx:02x}" + ("0" * 52)
                        await send_json(
                            writer,
                            {
                                "id": 10,
                                "method": "mining.submit",
                                "params": [
                                    f"{wallet}.{worker_name}",
                                    result["job_id"],
                                    result["ntime"],
                                    dummy_en2,
                                    "00" * 16,
                                ],
                            },
                        )
                        result["submitted"] = True

        writer.close()
        await writer.wait_closed()
    except Exception as exc:
        result["error"] = str(exc)

    return result


async def main() -> int:
    parser = argparse.ArgumentParser(
        description="Simulate multiple Verus Stratum workers against vrsc-xproxy."
    )
    parser.add_argument("--host", default="127.0.0.1", help="Proxy Stratum host")
    parser.add_argument("--port", type=int, default=3333, help="Proxy Stratum port")
    parser.add_argument("--workers", type=int, default=10, help="Number of concurrent workers")
    parser.add_argument("--wallet", default="RTESTWALLET", help="Dummy wallet prefix")
    parser.add_argument("--hold", type=float, default=6.0, help="Seconds to keep workers connected")
    parser.add_argument(
        "--submit-dummy",
        action="store_true",
        help="Send one dummy mining.submit per worker to verify params[3] mux prefix in logs",
    )
    args = parser.parse_args()

    print(
        f"Spawning {args.workers} simulated workers -> {args.host}:{args.port} "
        f"(hold={args.hold}s, submit_dummy={args.submit_dummy})"
    )

    tasks = [
        run_worker(i, args.host, args.port, args.wallet, args.hold, args.submit_dummy)
        for i in range(1, args.workers + 1)
    ]
    results = await asyncio.gather(*tasks)

    connected = sum(1 for r in results if r["connected"] and not r["error"])
    submitted = sum(1 for r in results if r["submitted"])
    errors = [r for r in results if r["error"]]

    en1_values = [r["extranonce1"] for r in results if r["extranonce1"]]
    unique_en1 = set(en1_values)

    print("\n--- Simulation Summary ---")
    print(f"Connected OK : {connected}/{args.workers}")
    print(f"Dummy Submits: {submitted}/{args.workers}")
    print(f"Unique en1   : {len(unique_en1)} (expected {len(en1_values)} if mux encodes in en1)")
    for r in results[:5]:
        print(
            f"  {r['worker']}: en1={r['extranonce1']} en2_sz={r['extranonce2_size']} "
            f"job={r['job_id']} submitted={r['submitted']} err={r['error']}"
        )
    if args.workers > 5:
        print(f"  ... ({args.workers - 5} more worker(s) omitted)")

    if errors:
        print(f"\nErrors ({len(errors)}):")
        for e in errors[:10]:
            print(f"  {e['worker']}: {e['error']}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))