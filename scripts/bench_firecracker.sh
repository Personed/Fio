#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
assets_dir="${FIO_ASSETS_DIR:-ops/firecracker}"
mkdir -p reports

if [[ ! -x "$assets_dir/firecracker" || ! -x "$assets_dir/jailer" || ! -f "$assets_dir/vmlinux-6.18.65" || ! -f "$assets_dir/ubuntu-24.04.ext4" ]]; then
  FIO_ASSETS_DIR="$assets_dir" ./scripts/fetch_firecracker_assets.sh >/dev/null
fi

if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  echo "KVM indisponível ou sem permissão; benchmark de execução bloqueado sem fallback ao host" >&2
  exit 2
fi

cargo build -q -p fio-firecracker --example boot_microvm --example bench_microvm_fleet
bench_bin="target/debug/examples/boot_microvm"
fleet_bin="target/debug/examples/bench_microvm_fleet"
if [[ "$(id -u)" -ne 0 ]] && ! sudo -n true 2>/dev/null; then
  echo "o jailer exige root ou capacidades equivalentes; benchmark bloqueado sem fallback ao host" >&2
  exit 2
fi

common_env=(
  "FIO_FIRECRACKER_BIN=$assets_dir/firecracker"
  "FIO_JAILER_BIN=$assets_dir/jailer"
  "FIO_FC_KERNEL=$assets_dir/vmlinux-6.18.65"
  "FIO_FC_ROOTFS=$assets_dir/ubuntu-24.04.ext4"
)

run_once() {
  if [[ "$(id -u)" -eq 0 ]]; then
    env "${common_env[@]}" FIO_FC_WORKDIR=ops/jailer-bench "$bench_bin"
  else
    sudo env "${common_env[@]}" FIO_FC_WORKDIR=ops/jailer-bench "$bench_bin"
  fi
}

rev="$(git rev-parse --short HEAD 2>/dev/null || echo unknown)"
out="reports/bench-firecracker-${rev}.txt"
fleet_json="${out%.txt}-fleet.json"
{
  echo "Fio · benchmark preliminar Firecracker/KVM com jailer"
  echo "revisão: ${rev}"
  echo "data: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "firecracker: $("$assets_dir/firecracker" --version | head -1)"
  echo "jailer: $("$assets_dir/jailer" --version | head -1)"
  echo "kernel convidado: vmlinux-6.18.65"
  echo "rootfs base: ubuntu-24.04.ext4"
  echo "política de rede: desabilitada"
  echo "limites aplicados: cgroup v2 cpu.max, memory.max, pids.max; rlimit fsize/no-file"
  echo
  for attempt in 1 2 3; do
    echo "execução $attempt"
    sudo rm -rf "ops/jailer-bench" 2>/dev/null || rm -rf "ops/jailer-bench"
    run_once
    echo
  done
  echo "frota concorrente"
  sudo rm -rf "ops/jailer-fleet" 2>/dev/null || rm -rf "ops/jailer-fleet"
  if [[ "$(id -u)" -eq 0 ]]; then
    env "${common_env[@]}" FIO_FC_WORKDIR=ops/jailer-fleet FIO_BENCH_VM_CONCURRENCY="${FIO_BENCH_VM_CONCURRENCY:-3}" "$fleet_bin" | tee "$fleet_json"
  else
    sudo env "${common_env[@]}" FIO_FC_WORKDIR=ops/jailer-fleet FIO_BENCH_VM_CONCURRENCY="${FIO_BENCH_VM_CONCURRENCY:-3}" "$fleet_bin" | tee "$fleet_json"
  fi
  echo
  echo "Este benchmark mede boot, memória incremental, concorrência pequena, isolamento de UID/cgroup, inatividade, tempo máximo/cancelamento e destruição. Nó executor dedicado, maiores concorrências e custo monetário final permanecem em F06/F24/F40."
} | tee "$out"
