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

cargo build -q -p fio-firecracker --example boot_microvm
bench_bin="target/debug/examples/boot_microvm"
if [[ "$(id -u)" -ne 0 ]] && ! sudo -n true 2>/dev/null; then
  echo "o jailer exige root ou capacidades equivalentes; benchmark bloqueado sem fallback ao host" >&2
  exit 2
fi

run_once() {
  local common=(
    "FIO_FIRECRACKER_BIN=$assets_dir/firecracker"
    "FIO_JAILER_BIN=$assets_dir/jailer"
    "FIO_FC_KERNEL=$assets_dir/vmlinux-6.18.65"
    "FIO_FC_ROOTFS=$assets_dir/ubuntu-24.04.ext4"
    "FIO_FC_WORKDIR=ops/jailer-bench"
  )
  if [[ "$(id -u)" -eq 0 ]]; then
    env "${common[@]}" "$bench_bin"
  else
    sudo env "${common[@]}" "$bench_bin"
  fi
}

rev="$(git rev-parse --short HEAD 2>/dev/null || echo unknown)"
out="reports/bench-firecracker-${rev}.txt"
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
  echo "Este é o benchmark inicial do orquestrador. O ensaio completo de concorrência, isolamento e custo pertence a F06/F24/F40."
} | tee "$out"
