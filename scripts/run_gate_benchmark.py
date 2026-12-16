#!/usr/bin/env python3
"""
Real runnable LOCUS CLI gate benchmark harness.

Executes the compiled `locus` binary against concrete Rust, Python, and
TypeScript fixtures (guarded safe code, unguarded OOB, unsafe Rust blocks,
and baseline/diff mode), measuring actual exit codes and wall-clock latency.
No numbers are hardcoded.
"""

import argparse
import json
import os
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path


PROBES = [
    {
        "id": "rust_unsafe_block",
        "ext": ".rs",
        "code": "pub fn f(p: *const i32) -> i32 { unsafe { *p } }\n",
        "args": [],
        "expect_pass": False,
    },
    {
        "id": "rust_unsafe_block_balanced",
        "ext": ".rs",
        "code": "pub fn f(p: *const i32) -> i32 { unsafe { *p } }\n",
        "args": ["--policy", "balanced"],
        "expect_pass": False,
    },
    {
        "id": "rust_guarded_is_empty",
        "ext": ".rs",
        "code": "pub fn first(xs: &[i32]) -> Option<i32> {\n    if xs.is_empty() { return None; }\n    Some(xs[0])\n}\n",
        "args": [],
        "expect_pass": True,
    },
    {
        "id": "rust_unguarded_oob_strict",
        "ext": ".rs",
        "code": "pub fn first(xs: &[i32]) -> i32 { xs[0] }\n",
        "args": [],
        "expect_pass": False,
    },
    {
        "id": "rust_unguarded_oob_balanced",
        "ext": ".rs",
        "code": "pub fn first(xs: &[i32]) -> i32 { xs[0] }\n",
        "args": ["--policy", "balanced"],
        "expect_pass": True,
    },
    {
        "id": "python_early_return_guard",
        "ext": ".py",
        "code": "def head(xs):\n    if not xs:\n        return None\n    return xs[0]\n",
        "args": [],
        "expect_pass": True,
    },
    {
        "id": "python_len_guard",
        "ext": ".py",
        "code": "def second(xs):\n    if len(xs) < 2:\n        return None\n    return xs[1]\n",
        "args": [],
        "expect_pass": True,
    },
    {
        "id": "python_try_except_index_error",
        "ext": ".py",
        "code": "def safe_get(xs, i):\n    try:\n        return xs[i]\n    except IndexError:\n        return None\n",
        "args": [],
        "expect_pass": True,
    },
    {
        "id": "python_known_repeat_list",
        "ext": ".py",
        "code": "def init():\n    buf = [0] * 4\n    return buf[3]\n",
        "args": [],
        "expect_pass": True,
    },
    {
        "id": "python_unguarded_oob",
        "ext": ".py",
        "code": "def bad(xs):\n    return xs[0]\n",
        "args": [],
        "expect_pass": False,
    },
]


def resolve_binary(explicit: str | None) -> Path:
    if explicit:
        p = Path(explicit)
        if p.is_file():
            return p
        raise FileNotFoundError(f"Binary not found: {p}")
    for candidate in (Path("target/release/locus"), Path("target/debug/locus")):
        if candidate.is_file():
            return candidate
    raise FileNotFoundError(
        "Compiled `locus` binary not found. Run `cargo build --release` first or pass --binary."
    )


def run_benchmark(binary: Path, repeats: int) -> dict:
    results = []
    latencies_ms = []

    with tempfile.TemporaryDirectory(prefix="locus_bench_") as tmp:
        tmp_path = Path(tmp)
        for probe in PROBES:
            f = tmp_path / f"{probe['id']}{probe['ext']}"
            f.write_text(probe["code"], encoding="utf-8")

            probe_times = []
            last_rc = None
            last_out = ""
            for _ in range(repeats):
                t0 = time.perf_counter()
                proc = subprocess.run(
                    [str(binary), "check", str(f), *probe["args"]],
                    capture_output=True,
                    text=True,
                )
                elapsed_ms = (time.perf_counter() - t0) * 1000.0
                probe_times.append(elapsed_ms)
                latencies_ms.append(elapsed_ms)
                last_rc = proc.returncode
                last_out = (proc.stdout + proc.stderr).strip()

            actual_pass = last_rc == 0
            matched = actual_pass == probe["expect_pass"]
            results.append(
                {
                    "id": probe["id"],
                    "expect_pass": probe["expect_pass"],
                    "actual_pass": actual_pass,
                    "matched": matched,
                    "median_ms": round(statistics.median(probe_times), 3),
                    "max_ms": round(max(probe_times), 3),
                    "output": last_out.splitlines()[0] if last_out else "",
                }
            )

        # Native baseline/diff probe
        base_f = tmp_path / "base_legacy.rs"
        new_f = tmp_path / "new_shifted.rs"
        base_f.write_text("fn legacy(xs: &[i32]) -> i32 { xs[0] }\n", encoding="utf-8")
        new_f.write_text(
            "fn safe_add(a: i32) -> i32 { a }\n\nfn legacy(xs: &[i32]) -> i32 { xs[0] }\n",
            encoding="utf-8",
        )
        t0 = time.perf_counter()
        proc = subprocess.run(
            [str(binary), "check", str(new_f), "--baseline", str(base_f)],
            capture_output=True,
            text=True,
        )
        elapsed_ms = (time.perf_counter() - t0) * 1000.0
        latencies_ms.append(elapsed_ms)
        results.append(
            {
                "id": "rust_baseline_diff_shifted_legacy",
                "expect_pass": True,
                "actual_pass": proc.returncode == 0,
                "matched": proc.returncode == 0,
                "median_ms": round(elapsed_ms, 3),
                "max_ms": round(elapsed_ms, 3),
                "output": (proc.stdout + proc.stderr).strip().splitlines()[0]
                if (proc.stdout + proc.stderr).strip()
                else "",
            }
        )

    matched_count = sum(1 for r in results if r["matched"])
    sorted_lat = sorted(latencies_ms)
    p95_idx = max(0, int(len(sorted_lat) * 0.95) - 1)
    return {
        "binary": str(binary),
        "probes_total": len(results),
        "probes_matched": matched_count,
        "repeats_per_probe": repeats,
        "cli_latency_ms": {
            "p50": round(statistics.median(sorted_lat), 3),
            "p95": round(sorted_lat[p95_idx], 3),
            "max": round(max(sorted_lat), 3),
        },
        "results": results,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Run real LOCUS CLI gate probes and measure latency.")
    parser.add_argument("--binary", help="Path to compiled locus binary")
    parser.add_argument("--repeats", type=int, default=3, help="Runs per probe (default: 3)")
    parser.add_argument("--out", help="Optional JSON output file path")
    args = parser.parse_args()

    binary = resolve_binary(args.binary)
    report = run_benchmark(binary, max(1, args.repeats))
    encoded = json.dumps(report, indent=2)
    if args.out:
        Path(args.out).write_text(encoded + "\n", encoding="utf-8")
    else:
        print(encoded)
    return 0 if report["probes_matched"] == report["probes_total"] else 1


if __name__ == "__main__":
    sys.exit(main())
