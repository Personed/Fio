#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
outdir="${1:-reports/kvm-agent}"
mkdir -p "$outdir" ops/firecracker
./scripts/fetch_firecracker_assets.sh >/dev/null
: > ops/firecracker/empty-package.bin

if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  echo "KVM indisponível; prova real bloqueada sem fallback ao host" >&2
  exit 2
fi
if [[ "$(id -u)" -ne 0 ]] && ! sudo -n true 2>/dev/null; then
  echo "a prova com jailer exige sudo não interativo ou root" >&2
  exit 2
fi

./scripts/prepare_agent_rootfs.sh >/dev/null
cargo build -q -p fio-firecracker --example run_agent_runtime
runner="target/debug/examples/run_agent_runtime"
work="ops/jailer-kvm-agent"

run_as_root() {
  if [[ "$(id -u)" -eq 0 ]]; then
    env "$@"
  else
    sudo env "$@"
  fi
}

run_mode() {
  local mode="$1" output="$2"
  sudo rm -rf "$work" 2>/dev/null || rm -rf "$work"
  run_as_root FIO_FC_WORKDIR="$work" "$runner" "$mode" >"$outdir/$output"
}

run_mode single single.json
run_mode sequence sequence.json
run_mode concurrent concurrent.json
run_mode cancel-start cancel-start.json
run_mode idle idle.json

sudo rm -rf "$work" 2>/dev/null || rm -rf "$work"
run_as_root FIO_FC_WORKDIR="$work" "$runner" orphan-leave >"$outdir/orphan-leave.json"
run_as_root FIO_FC_WORKDIR="$work" "$runner" reconcile >"$outdir/reconcile.json"

for behavior in wrong_model invalid_json truncated unavailable; do
  sudo rm -rf "$work" 2>/dev/null || rm -rf "$work"
  if run_as_root FIO_TEST_MODEL_BEHAVIOR="$behavior" FIO_FC_WORKDIR="$work" "$runner" single >"$outdir/model-$behavior.json" 2>"$outdir/model-$behavior.err"; then
    echo "falha: comportamento inválido $behavior foi aceito" >&2
    exit 1
  fi
done

sudo rm -rf "$work" 2>/dev/null || rm -rf "$work"
if run_as_root FIO_KVM_PATH=/dev/null FIO_FC_WORKDIR="$work" "$runner" single >"$outdir/no-kvm.json" 2>"$outdir/no-kvm.err"; then
  echo "falha: execução prosseguiu com KVM inválido" >&2
  exit 1
fi

python3 - "$outdir" <<'PY'
import json, pathlib, sys
out=pathlib.Path(sys.argv[1])
def load(name):
    return json.loads((out/name).read_text())
single=load('single.json')
assert single['proposal']['proposal_kind']=='read_first'
assert single['destroyed_at_epoch_seconds']>0
sequence=load('sequence.json')
assert sequence['distinct_microvms'] is True
assert sequence['second_restored'] is True
concurrent=load('concurrent.json')
assert concurrent['distinct_microvms'] is True
assert concurrent['distinct_workspaces'] is True
cancel=load('cancel-start.json')
assert cancel['cancelled_immediately_after_start'] is True
idle=load('idle.json')
assert idle['removed_by_inactivity'] is True
orphan=load('orphan-leave.json')
reconcile=load('reconcile.json')
assert reconcile['recovered_orphans']>=1
assert not pathlib.Path(orphan['workdir']).exists()
for behavior in ['wrong_model','invalid_json','truncated','unavailable']:
    err=(out/f'model-{behavior}.err').read_text(errors='replace')
    assert 'modelo' in err.lower(), behavior
err=(out/'no-kvm.err').read_text()
assert 'KVM' in err or 'kvm' in err
print(json.dumps({
  'single_boot_ms': single['boot_config_ms'],
  'single_total_ms': single['total_ms'],
  'sequence_restored': sequence['second_restored'],
  'concurrent_distinct': concurrent['distinct_microvms'],
  'idle_removed': idle['removed_by_inactivity'],
  'orphans_reconciled': reconcile['recovered_orphans'],
  'invalid_model_behaviors_rejected': 4,
  'no_kvm_fallback': True,
}, indent=2))
PY

echo "prova KVM do agente validada em $outdir"
