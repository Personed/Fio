#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
outdir="${1:-reports/project-runtime-fleet}"
batches_dir=""
report="$outdir/project-runtime-fleet-benchmark.json"
waves="${FIO_BENCH_PROJECT_WAVES:-5}"
concurrencies="${FIO_BENCH_PROJECT_CONCURRENCIES:-1 2}"
modes="${FIO_BENCH_PROJECT_MODES:-runtime runtime-browser}"
bench_tmp="$(mktemp -d /tmp/fprtb.XXXXXX)"
cleanup_bench_tmp() {
  rm -rf "$bench_tmp" 2>/dev/null || sudo -n rm -rf "$bench_tmp" 2>/dev/null || true
}
trap cleanup_bench_tmp EXIT

if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  echo "KVM indisponível ou sem permissão; benchmark de runtime bloqueado sem fallback ao host" >&2
  exit 2
fi
if [ "$(id -u)" -ne 0 ] && ! sudo -n true 2>/dev/null; then
  echo "sudo sem senha ou root é necessário para o jailer Firecracker" >&2
  exit 2
fi
run_as_root() {
  if [ "$(id -u)" -eq 0 ]; then env "$@"; else sudo -n env "$@"; fi
}

./scripts/build_project_probes.sh >/dev/null
mkdir -p ops/firecracker "$outdir"
batches_dir="$(mktemp -d "$outdir/batches.XXXXXX")"
./scripts/fetch_firecracker_assets.sh >/dev/null
if [[ "${FIO_BENCH_REBUILD_ROOTFS:-true}" == "true" ]] \
  || [[ ! -f ops/firecracker/project-runtime.squashfs ]] \
  || ! python3 -c 'import json,sys; json.load(open(sys.argv[1]))' ops/firecracker/project-runtime.squashfs.runtime-manifest.json 2>/dev/null; then
  ./scripts/prepare_project_runtime_rootfs.sh >"$outdir/project-runtime-build.txt" 2>&1
fi
cp --reflink=auto ops/firecracker/project-runtime.squashfs "$bench_tmp/project-runtime.squashfs"
cmp -s ops/firecracker/project-runtime.squashfs "$bench_tmp/project-runtime.squashfs"
cargo build --release -q -p fio-firecracker --example run_project_execution
runner=target/release/examples/run_project_execution
OUTDIR="$outdir" MODES="$modes" CONCURRENCIES="$concurrencies" WAVES="$waves" python3 - <<'PYENV'
import json,os,platform,subprocess
from pathlib import Path
out=Path(os.environ['OUTDIR'])
meminfo=Path('/proc/meminfo').read_text()
mem_total=int(next(line.split()[1] for line in meminfo.splitlines() if line.startswith('MemTotal:')))*1024
def version(binary):
    try:
        return subprocess.check_output([binary,'--version'],text=True,stderr=subprocess.DEVNULL).splitlines()[0]
    except Exception:
        return 'indisponível'
payload={
 'schema':'fio-project-runtime-fleet-environment-v1',
 'host_kernel':platform.release(),
 'host_cpu_count':os.cpu_count(),
 'host_memory_total_bytes':mem_total,
 'firecracker_version':version('ops/firecracker/firecracker'),
 'jailer_version':version('ops/firecracker/jailer'),
 'guest_kernel_asset':'vmlinux-6.18.65',
 'modes':os.environ['MODES'].split(),
 'concurrencies':[int(value) for value in os.environ['CONCURRENCIES'].split()],
 'waves':int(os.environ['WAVES']),
 'execution_limits':{'vcpu_count':2,'memory_mib':768,'disk_mib':128,'cgroup_process_limit':128,'payload_process_limit':96},
}
(out/'environment.json').write_text(json.dumps(payload,indent=2)+'\n')
PYENV

run_batch() {
  local mode="$1"
  local concurrency="$2"
  local wave="$3"
  local batch="$batches_dir/${mode}-c${concurrency}-w${wave}"
  local jailer
  jailer="$(mktemp -d "$bench_tmp/jb.XXXXXX")"
  local runner_failed=0
  rm -rf "$batch"
  mkdir -p "$batch"
  cat >"$batch/meta.json" <<META
{"mode":"$mode","concurrency":$concurrency,"wave":$wave}
META
  find /sys/fs/cgroup/fio -mindepth 1 -maxdepth 1 -printf '%f\n' 2>/dev/null | sort >"$batch/cgroup-baseline.txt" || true
  local pids=()
  local index
  for index in $(seq 1 "$concurrency"); do
    run_as_root FIO_FC_WORKDIR="$jailer" \
      FIO_FC_PROJECT_RUNTIME_ROOTFS="$bench_tmp/project-runtime.squashfs" \
      "$runner" "$mode" >"$batch/run-$index.json" 2>"$batch/run-$index.err" &
    pids+=("$!")
  done
  python3 scripts/project_runtime_cgroup_monitor.py \
    "$batch/monitor.json" "$batch/cgroup-baseline.txt" \
    "$bench_tmp/project-runtime.squashfs" "${pids[@]}" &
  local monitor_pid=$!
  local pid
  for pid in "${pids[@]}"; do
    if ! wait "$pid"; then
      runner_failed=1
    fi
  done
  if ! wait "$monitor_pid"; then
    runner_failed=1
  fi
  rm -rf "$jailer" 2>/dev/null || sudo -n rm -rf "$jailer" 2>/dev/null || true
  if [[ "$runner_failed" != "0" ]]; then
    echo "falha no lote $batch" >&2
    for index in $(seq 1 "$concurrency"); do
      tail -20 "$batch/run-$index.err" >&2 || true
    done
    exit 1
  fi
}

for mode in $modes; do
  for concurrency in $concurrencies; do
    for wave in $(seq 1 "$waves"); do
      run_batch "$mode" "$concurrency" "$wave"
    done
  done
done

python3 scripts/summarize_project_runtime_fleet.py \
  "$batches_dir" "$report" ops/firecracker/project-runtime.squashfs \
  >"$outdir/summary.txt"

echo "benchmark de runtime de projeto validado em $report"
