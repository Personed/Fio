#!/usr/bin/env python3
"""Consolida e valida o benchmark de concorrência do runtime de projeto."""

import json
import math
import statistics
import sys
from collections import defaultdict
from pathlib import Path

EXPECTED_EXIT = {"runtime": 48, "runtime-browser": 50}


def percentile(values, percent):
    if not values:
        return 0
    ordered = sorted(values)
    index = max(0, min(len(ordered) - 1, math.ceil(len(ordered) * percent / 100) - 1))
    return ordered[index]


def read_json(path):
    return json.loads(path.read_text())


def main() -> int:
    if len(sys.argv) != 4:
        print("uso: summarize_project_runtime_fleet.py BATCHES REPORT ROOTFS", file=sys.stderr)
        return 2
    batches_dir = Path(sys.argv[1])
    report_path = Path(sys.argv[2])
    rootfs = Path(sys.argv[3])
    batches = []
    failures = []
    grouped = defaultdict(list)

    for batch_dir in sorted(path for path in batches_dir.iterdir() if path.is_dir()):
        meta = read_json(batch_dir / "meta.json")
        monitor = read_json(batch_dir / "monitor.json")
        runs = []
        microvm_ids = set()
        for run_file in sorted(batch_dir.glob("run-*.json")):
            output = read_json(run_file)
            microvm_id = output["microvm_id"]
            microvm_ids.add(microvm_id)
            sample = monitor["per_microvm"].get(microvm_id, {})
            memory_peak = sample.get("memory_peak_bytes")
            cpu_usec = sample.get("cpu_usage_usec_max")
            run = {
                "microvm_id": microvm_id,
                "exit_code": output["result"]["exit_code"],
                "boot_config_ms": output["boot_config_ms"],
                "channel_ms": output["channel_ms"],
                "total_ms": output["total_ms"],
                "destroyed_at_epoch_seconds": output.get("destroyed_at_epoch_seconds", 0),
                "sampled_memory_peak_bytes": memory_peak,
                "cpu_seconds": None if cpu_usec is None else cpu_usec / 1_000_000,
            }
            expected_exit = EXPECTED_EXIT[meta["mode"]]
            if run["exit_code"] != expected_exit:
                failures.append(f"{batch_dir.name}/{run_file.name}: exit {run['exit_code']} != {expected_exit}")
            if memory_peak is None or cpu_usec is None:
                failures.append(f"{batch_dir.name}/{run_file.name}: cgroup não amostrado")
            if not run["destroyed_at_epoch_seconds"]:
                failures.append(f"{batch_dir.name}/{run_file.name}: sem recibo de destruição")
            runs.append(run)
        if len(microvm_ids) != len(runs):
            failures.append(f"{batch_dir.name}: microVMs não são distintas")
        hardlinks_max = monitor.get("rootfs_hardlinks_max", 0)
        if hardlinks_max < meta["concurrency"] + 1:
            failures.append(
                f"{batch_dir.name}: rootfs não compartilhada por hard link "
                f"({hardlinks_max} < {meta['concurrency'] + 1})"
            )
        batch = {
            **meta,
            "runs": runs,
            "aggregate_memory_peak_bytes": monitor["aggregate_memory_peak_bytes"],
            "rootfs_hardlinks_max": hardlinks_max,
            "monitor_samples": monitor["samples"],
        }
        batches.append(batch)
        grouped[(meta["mode"], meta["concurrency"])].append(batch)

    groups = []
    for (mode, concurrency), items in sorted(grouped.items()):
        runs = [run for batch in items for run in batch["runs"]]
        boot = [run["boot_config_ms"] for run in runs]
        total = [run["total_ms"] for run in runs]
        memory = [run["sampled_memory_peak_bytes"] for run in runs if run["sampled_memory_peak_bytes"] is not None]
        cpu = [run["cpu_seconds"] for run in runs if run["cpu_seconds"] is not None]
        aggregate_memory = [batch["aggregate_memory_peak_bytes"] for batch in items]
        memory_limit = 768 * 1024 * 1024
        if memory and max(memory) > memory_limit:
            failures.append(f"{mode}x{concurrency}: memória amostrada acima de 768 MiB")
        groups.append({
            "mode": mode,
            "concurrency": concurrency,
            "waves": len(items),
            "runs": len(runs),
            "succeeded": sum(1 for run in runs if run["exit_code"] == EXPECTED_EXIT[mode]),
            "boot_p50_ms": percentile(boot, 50),
            "boot_p95_ms": percentile(boot, 95),
            "boot_max_ms": max(boot, default=0),
            "total_p50_ms": percentile(total, 50),
            "total_p95_ms": percentile(total, 95),
            "total_max_ms": max(total, default=0),
            "sampled_memory_p50_bytes": percentile(memory, 50),
            "sampled_memory_p95_bytes": percentile(memory, 95),
            "sampled_memory_max_bytes": max(memory, default=0),
            "aggregate_memory_peak_max_bytes": max(aggregate_memory, default=0),
            "cpu_seconds_p50": percentile(cpu, 50),
            "cpu_seconds_p95": percentile(cpu, 95),
            "cpu_seconds_max": max(cpu, default=0),
            "cpu_seconds_total": round(sum(cpu), 6),
            "cpu_seconds_per_execution_mean": round(statistics.mean(cpu), 6) if cpu else 0,
        })

    import hashlib
    digest = hashlib.sha256()
    rootfs_size = 0
    with rootfs.open("rb") as rootfs_file:
        while chunk := rootfs_file.read(1024 * 1024):
            rootfs_size += len(chunk)
            digest.update(chunk)
    environment_path = batches_dir.parent / "environment.json"
    environment = read_json(environment_path) if environment_path.exists() else None
    report = {
        "schema": "fio-project-runtime-fleet-benchmark-v1",
        "environment": environment,
        "rootfs_sha256": digest.hexdigest(),
        "rootfs_size_bytes": rootfs_size,
        "measurement_limits": [
            "memória é pico amostrado a cada 20 ms, não contador hardware/cgroup de pico",
            "cpu_seconds vem de cpu.stat usage_usec do cgroup inteiro e aproxima o custo de vCPU consumido",
            "benchmark em um único nó de desenvolvimento, sem separação física nem preço monetário de provedor",
        ],
        "groups": groups,
        "batches": batches,
    }
    report_path.write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps({"groups": groups, "failures": failures}, indent=2))
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
