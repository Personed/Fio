#!/usr/bin/env python3
"""Amostra cgroups v2 de microVMs Firecracker durante um lote de benchmark."""

import json
import os
import sys
import time
from pathlib import Path
from typing import Optional

CGROUP_PARENT = Path("/sys/fs/cgroup/fio")


def usage_usec(path: Path) -> Optional[int]:
    try:
        for line in (path / "cpu.stat").read_text().splitlines():
            if line.startswith("usage_usec "):
                return int(line.split()[1])
    except (OSError, ValueError):
        pass
    return None


def memory_current(path: Path) -> Optional[int]:
    try:
        return int((path / "memory.current").read_text().strip())
    except (OSError, ValueError):
        return None


def main() -> int:
    if len(sys.argv) < 5:
        print("uso: project_runtime_cgroup_monitor.py SAIDA BASELINE ROOTFS PID...", file=sys.stderr)
        return 2
    output = Path(sys.argv[1])
    baseline = set(Path(sys.argv[2]).read_text().split())
    rootfs = Path(sys.argv[3])
    pids = [int(value) for value in sys.argv[4:]]
    per_microvm = {}
    aggregate_memory_peak = 0
    rootfs_hardlinks_initial = os.stat(rootfs).st_nlink
    rootfs_hardlinks_max = rootfs_hardlinks_initial
    samples = 0
    started = time.monotonic()

    def scan() -> None:
        nonlocal aggregate_memory_peak, rootfs_hardlinks_max, samples
        total_memory = 0
        try:
            rootfs_hardlinks_max = max(rootfs_hardlinks_max, os.stat(rootfs).st_nlink)
        except OSError:
            pass
        try:
            names = os.listdir(CGROUP_PARENT)
        except OSError:
            names = []
        for name in names:
            if name in baseline:
                continue
            path = CGROUP_PARENT / name
            memory = memory_current(path)
            cpu_usec = usage_usec(path)
            if memory is None or cpu_usec is None:
                continue
            current = per_microvm.setdefault(
                name,
                {"memory_peak_bytes": 0, "cpu_usage_usec_max": 0, "samples": 0},
            )
            current["memory_peak_bytes"] = max(current["memory_peak_bytes"], memory)
            current["cpu_usage_usec_max"] = max(current["cpu_usage_usec_max"], cpu_usec)
            current["samples"] += 1
            total_memory += memory
        aggregate_memory_peak = max(aggregate_memory_peak, total_memory)
        samples += 1

    while any(os.path.exists(f"/proc/{pid}") for pid in pids):
        scan()
        time.sleep(0.02)
    scan()
    payload = {
        "schema": "fio-project-runtime-cgroup-monitor-v1",
        "sample_interval_ms": 20,
        "duration_ms": round((time.monotonic() - started) * 1000),
        "samples": samples,
        "aggregate_memory_peak_bytes": aggregate_memory_peak,
        "rootfs_hardlinks_initial": rootfs_hardlinks_initial,
        "rootfs_hardlinks_max": rootfs_hardlinks_max,
        "per_microvm": per_microvm,
    }
    output.write_text(json.dumps(payload, indent=2) + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
