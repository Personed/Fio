#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
outdir="${1:-reports/kvm-project}"
mkdir -p "$outdir"

if [ ! -e /dev/kvm ]; then
  echo "KVM ausente; prova de projeto exige hardware real e não usa fallback" >&2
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
mkdir -p ops/firecracker
./scripts/fetch_firecracker_assets.sh >/dev/null
./scripts/prepare_agent_rootfs.sh >/dev/null
./scripts/prepare_project_runtime_rootfs.sh >"$outdir/project-runtime-build.txt" 2>&1
repro_rootfs=ops/firecracker/project-runtime-reprocheck.squashfs
rm -f "$repro_rootfs" "$repro_rootfs.runtime-manifest.json" "$repro_rootfs.sha256"
./scripts/prepare_project_runtime_rootfs.sh "$repro_rootfs" >"$outdir/project-runtime-rebuild.txt" 2>&1
runtime_rootfs_sha=$(sha256sum ops/firecracker/project-runtime.squashfs | awk '{print $1}')
runtime_rebuild_sha=$(sha256sum "$repro_rootfs" | awk '{print $1}')
[[ "$runtime_rootfs_sha" == "$runtime_rebuild_sha" ]]
cmp -s ops/firecracker/project-runtime.squashfs "$repro_rootfs"
guest_binary=target/x86_64-unknown-linux-gnu/release/fio-guest-project
guest_binary_sha=$(sha256sum "$guest_binary" | awk '{print $1}')
repro_source=$(mktemp -d /tmp/fio-project-repro-source.XXXXXX)
cp Cargo.toml Cargo.lock "$repro_source/"
cp -a crates "$repro_source/"
(
  cd "$repro_source"
  CARGO_TARGET_DIR="$repro_source/target" RUSTFLAGS='-C target-feature=+crt-static' \
    cargo build -q --release -p fio-guest-project --target x86_64-unknown-linux-gnu
)
guest_rebuild_sha=$(sha256sum "$repro_source/target/x86_64-unknown-linux-gnu/release/fio-guest-project" | awk '{print $1}')
[[ "$guest_binary_sha" == "$guest_rebuild_sha" ]]
cmp -s "$guest_binary" "$repro_source/target/x86_64-unknown-linux-gnu/release/fio-guest-project"
rm -rf "$repro_source"
runtime_rootfs_bytes=$(stat -c%s ops/firecracker/project-runtime.squashfs)
mksquashfs_version=$(mksquashfs -version 2>/dev/null | sed -n '1s/^mksquashfs version //p' | awk '{print $1}')
RUNTIME_ROOTFS_SHA="$runtime_rootfs_sha" RUNTIME_REBUILD_SHA="$runtime_rebuild_sha" RUNTIME_ROOTFS_BYTES="$runtime_rootfs_bytes" MKSQUASHFS_VERSION="$mksquashfs_version" GUEST_BINARY_SHA="$guest_binary_sha" OUTDIR="$outdir" python3 - <<'PY'
import json,os,pathlib
out=pathlib.Path(os.environ['OUTDIR'])
payload={
 'schema':'fio-project-runtime-reproducibility-v1',
 'format':'squashfs-zstd',
 'mksquashfs_version':os.environ['MKSQUASHFS_VERSION'],
 'first_sha256':os.environ['RUNTIME_ROOTFS_SHA'],
 'second_sha256':os.environ['RUNTIME_REBUILD_SHA'],
 'byte_identical':os.environ['RUNTIME_ROOTFS_SHA']==os.environ['RUNTIME_REBUILD_SHA'],
 'size_bytes':int(os.environ['RUNTIME_ROOTFS_BYTES']),
 'guest_binary_sha256':os.environ['GUEST_BINARY_SHA'],
 'guest_binary_path_independent':True,
}
(out/'project-runtime-reproducibility.json').write_text(json.dumps(payload,indent=2)+'\n')
PY
rm -f "$repro_rootfs" "$repro_rootfs.runtime-manifest.json" "$repro_rootfs.sha256"
: > ops/firecracker/empty-package.bin
cargo build --release -q -p fio-firecracker --example run_project_execution --example run_agent_runtime
runner=target/release/examples/run_project_execution
work=ops/jailer-kvm-project


sudo rm -rf ops/jailer-kvm-project ops/jailer-kvm-agent 2>/dev/null || true
run_as_root FIO_FC_WORKDIR=ops/jailer-kvm-agent target/release/examples/run_agent_runtime single >"$outdir/agent-concurrent.json" 2>"$outdir/agent-concurrent.err" &
agent_pid=$!
run_as_root FIO_FC_WORKDIR=ops/jailer-kvm-project "$runner" success >"$outdir/project-concurrent.json" 2>"$outdir/project-concurrent.err" &
project_pid=$!
wait "$agent_pid"
wait "$project_pid"

for mode in success large args package package-bad package-link package-checksum artifact artifact-link artifact-denied runtime runtime-browser runtime-pipeline runtime-pipeline-failure runtime-pipeline-timeout runtime-sequence v29 sequence timeout cpu memory disk network fork tamper; do
  sudo rm -rf "$work" "$outdir/$mode-artifacts" 2>/dev/null || rm -rf "$work" "$outdir/$mode-artifacts"
  run_as_root FIO_ARTIFACT_EXPORT_DIR="$outdir/$mode-artifacts" FIO_FC_WORKDIR="$work" "$runner" "$mode" >"$outdir/$mode.json" 2>"$outdir/$mode.err"
done

sudo rm -rf "$work" 2>/dev/null || rm -rf "$work"
run_as_root FIO_FC_WORKDIR="$work" "$runner" orphan-leave >"$outdir/orphan-leave.json" 2>"$outdir/orphan-leave.err"
run_as_root FIO_FC_WORKDIR="$work" "$runner" reconcile >"$outdir/reconcile.json" 2>"$outdir/reconcile.err"

sudo rm -rf "$work" 2>/dev/null || rm -rf "$work"
if run_as_root FIO_KVM_PATH=/dev/null FIO_FC_WORKDIR="$work" "$runner" success >"$outdir/no-kvm.json" 2>"$outdir/no-kvm.err"; then
  echo "falha: execução de projeto prosseguiu com KVM inválido" >&2
  exit 1
fi

OUTDIR="$outdir" python3 - <<'PY'
import json, os, pathlib
out=pathlib.Path(os.environ['OUTDIR'])
def load(name): return json.loads((out/name).read_text())
success=load('success.json')
assert success['result']['exit_code']==42
assert success['result']['stdout']=='probe-ok\n'
assert success['destroyed_at_epoch_seconds']>0
large=load('large.json')
assert large['result']['exit_code']==43
assert large['result']['stdout']=='large-ok\n'
assert large['destroyed_at_epoch_seconds']>0
args=load('args.json')
assert args['result']['exit_code']==45
assert args['result']['stdout']=='args-ok\n'
assert args['destroyed_at_epoch_seconds']>0
package=load('package.json')
assert package['result']['exit_code']==44
assert package['result']['stdout']=='package-ok\n'
assert package['destroyed_at_epoch_seconds']>0
package_bad=load('package-bad.json')
assert package_bad['result']['exit_code'] is None
assert 'inseguro' in package_bad['result']['stderr']
assert package_bad['destroyed_at_epoch_seconds']>0
package_link=load('package-link.json')
assert package_link['result']['exit_code'] is None
assert 'tipo não permitido' in package_link['result']['stderr']
assert package_link['destroyed_at_epoch_seconds']>0
package_checksum=load('package-checksum.json')
assert package_checksum['result']['exit_code'] is None
assert 'checksum' in package_checksum['result']['stderr']
assert package_checksum['destroyed_at_epoch_seconds']>0
artifact=load('artifact.json')
assert artifact['result']['exit_code']==46
assert artifact['result']['stdout']=='artifact-ok\n'
assert artifact['result']['artifact_count']==1
assert len(artifact['artifact_files'])==1
blob=artifact['artifact_files'][0]
assert blob['path']=='blob.bin'
assert blob['size_bytes']==122880
import hashlib
assert blob['sha256']==hashlib.sha256(bytes(122880)).hexdigest()
assert artifact['result']['artifact_bytes']>122880
assert artifact['destroyed_at_epoch_seconds']>0
artifact_link=load('artifact-link.json')
assert artifact_link['result']['exit_code']==47
assert artifact_link['result']['artifact_count']==0
assert artifact_link['artifact_files']==[]
assert 'link simbólico' in artifact_link['result']['stderr']
assert artifact_link['destroyed_at_epoch_seconds']>0
artifact_denied=load('artifact-denied.json')
assert artifact_denied['result']['exit_code']==46
assert artifact_denied['result']['artifact_count']==0
assert artifact_denied['artifact_files']==[]
assert artifact_denied['result']['stderr']==''
assert artifact_denied['destroyed_at_epoch_seconds']>0
runtime=load('runtime.json')
assert runtime['result']['exit_code']==48
assert runtime['result']['stdout']=='runtime-ok\n'
assert runtime['result']['artifact_count']==1
assert runtime['artifact_files'][0]['path']=='runtime.txt'
assert runtime['artifact_files'][0]['size_bytes']==len('v22.12.0\nruntime-arg\nroot-ro=true\ntmp-rw=true\nresidue=false\n')
assert runtime['destroyed_at_epoch_seconds']>0
runtime_sequence=load('runtime-sequence.json')
assert runtime_sequence['distinct_microvms'] is True
assert runtime_sequence['first']['result']['exit_code']==48
assert runtime_sequence['second']['result']['exit_code']==48
assert runtime_sequence['first']['microvm_id']!=runtime_sequence['second']['microvm_id']
pipeline=load('runtime-pipeline.json')
assert pipeline['result']['exit_code']==53
assert [command['entry_name'] for command in pipeline['result']['commands']]==['prepare.js','test.js','report.js']
assert [command['stdout'] for command in pipeline['result']['commands']]==['pipeline-prepare-ok\n','pipeline-test-ok\n','pipeline-report-ok\n']
assert all(not command['timed_out'] for command in pipeline['result']['commands'])
assert any(file['path']=='pipeline-report.json' for file in pipeline['artifact_files'])
assert pipeline['destroyed_at_epoch_seconds']>0
pipeline_failure=load('runtime-pipeline-failure.json')
assert pipeline_failure['result']['exit_code']==7
assert [command['entry_name'] for command in pipeline_failure['result']['commands']]==['prepare.js','fail.js']
assert pipeline_failure['result']['commands'][1]['exit_code']==7
assert all(file['path']!='never.txt' for file in pipeline_failure['artifact_files'])
assert pipeline_failure['destroyed_at_epoch_seconds']>0
pipeline_timeout=load('runtime-pipeline-timeout.json')
assert pipeline_timeout['result']['timed_out'] is True
assert [command['entry_name'] for command in pipeline_timeout['result']['commands']]==['wait.js','slow.js']
assert pipeline_timeout['result']['commands'][0]['exit_code']==0
assert pipeline_timeout['result']['commands'][1]['timed_out'] is True
assert all(file['path']!='after-timeout.txt' for file in pipeline_timeout['artifact_files'])
assert pipeline_timeout['destroyed_at_epoch_seconds']>0
browser=load('runtime-browser.json')
assert browser['result']['exit_code']==50
assert browser['result']['stdout']=='browser-ok\n'
assert browser['result']['artifact_count']==3
browser_paths={item['path']:item for item in browser['artifact_files']}
assert 'assertions.json' in browser_paths
assert 'tela.png' in browser_paths
videos=[item for item in browser['artifact_files'] if item['path']=='video.webm']
assert len(videos)==1
assert videos[0]['size_bytes']>1000
assert browser['destroyed_at_epoch_seconds']>0
v29=load('v29.json')
assert v29['result']['exit_code']==51
assert v29['result']['stdout']=='v29-ok\n'
assert v29['result']['artifact_count']==12
assert len([item for item in v29['artifact_files'] if item['path'].endswith('.webm')])==2
assert all(item['size_bytes']>1000 for item in v29['artifact_files'] if item['path'].endswith('.webm'))
assert len([item for item in v29['artifact_files'] if item['path'].endswith('.png')])==8
assert v29['destroyed_at_epoch_seconds']>0
sequence=load('sequence.json')
assert sequence['distinct_microvms'] is True
assert sequence['first']['microvm_id']!=sequence['second']['microvm_id']
timeout=load('timeout.json')
assert timeout['result']['timed_out'] is True
cpu=load('cpu.json')
assert cpu['result']['timed_out'] is False
assert cpu['result']['exit_code'] is None
assert cpu['total_ms'] < 5000
memory=load('memory.json')
assert memory['result']['exit_code']==14
assert memory['result']['stdout']=='memory-blocked\n'
disk=load('disk.json')
assert disk['result']['timed_out'] is False
assert disk['result']['exit_code'] is None
assert disk['result']['stdout']=='disk-start\n'
assert disk['total_ms'] < 5000
network=load('network.json')
assert network['result']['exit_code']==13
assert network['result']['stdout']=='network-blocked\n'
fork=load('fork.json')
assert fork['result']['timed_out'] is True
tamper=load('tamper.json')
assert tamper['rejected'] is True
assert 'digest' in tamper['reason']
orphan=load('orphan-leave.json')
reconcile=load('reconcile.json')
assert reconcile['recovered_orphans']>=1
assert not pathlib.Path(orphan['workdir']).exists()
reproducibility=load('project-runtime-reproducibility.json')
assert reproducibility['format']=='squashfs-zstd'
assert reproducibility['byte_identical'] is True
assert reproducibility['first_sha256']==reproducibility['second_sha256']
assert len(reproducibility['first_sha256'])==64
assert reproducibility['size_bytes']>0
assert reproducibility['guest_binary_path_independent'] is True
assert len(reproducibility['guest_binary_sha256'])==64
agent_concurrent=load('agent-concurrent.json')
project_concurrent=load('project-concurrent.json')
assert agent_concurrent['microvm_id'] != project_concurrent['microvm_id']
assert agent_concurrent['proposal']['proposal_kind']=='read_first'
assert project_concurrent['result']['exit_code']==42
err=(out/'no-kvm.err').read_text()
assert 'KVM' in err or 'kvm' in err
print(json.dumps({
  'success_exit': success['result']['exit_code'],
  'large_streamed_exit': large['result']['exit_code'],
  'contract_args_exit': args['result']['exit_code'],
  'package_exit': package['result']['exit_code'],
  'package_traversal_rejected': package_bad['result']['exit_code'] is None,
  'package_link_rejected': package_link['result']['exit_code'] is None,
  'package_checksum_rejected': package_checksum['result']['exit_code'] is None,
  'artifact_chunked_exit': artifact['result']['exit_code'],
  'artifact_file_bytes': blob['size_bytes'],
  'artifact_link_rejected': artifact_link['result']['artifact_count']==0,
  'artifact_policy_denied': artifact_denied['result']['artifact_count']==0,
  'runtime_node_exit': runtime['result']['exit_code'],
  'runtime_pipeline_exit': pipeline['result']['exit_code'],
  'runtime_pipeline_command_count': len(pipeline['result']['commands']),
  'runtime_pipeline_failure_stopped': len(pipeline_failure['result']['commands'])==2,
  'runtime_pipeline_total_deadline': len(pipeline_timeout['result']['commands'])==2 and pipeline_timeout['result']['commands'][1]['timed_out'],
  'runtime_browser_exit': browser['result']['exit_code'],
  'runtime_browser_video_bytes': videos[0]['size_bytes'],
  'runtime_workdisk_reset': runtime_sequence['first']['result']['exit_code']==48 and runtime_sequence['second']['result']['exit_code']==48,
  'runtime_rootfs_format': reproducibility['format'],
  'runtime_rootfs_reproducible': reproducibility['byte_identical'],
  'runtime_rootfs_sha256': reproducibility['first_sha256'],
  'runtime_rootfs_size_bytes': reproducibility['size_bytes'],
  'runtime_guest_binary_reproducible': reproducibility['guest_binary_path_independent'],
  'v29_exit': v29['result']['exit_code'],
  'v29_artifact_count': v29['result']['artifact_count'],
  'agent_project_concurrent_distinct': True,
  'sequence_distinct_microvms': sequence['distinct_microvms'],
  'timeout_destroyed': timeout['result']['timed_out'] and bool(timeout['destroyed_at_epoch_seconds']),
  'cpu_limited': cpu['result']['timed_out'] is False and cpu['result']['exit_code'] is None,
  'memory_blocked': memory['result']['stdout'].strip()=='memory-blocked',
  'disk_limited': disk['result']['stdout'].strip()=='disk-start' and disk['result']['exit_code'] is None,
  'network_blocked': network['result']['stdout'].strip()=='network-blocked',
  'fork_saturation_contained': fork['result']['timed_out'] and bool(fork['destroyed_at_epoch_seconds']),
  'tamper_rejected': tamper['rejected'],
  'orphans_reconciled': reconcile['recovered_orphans'],
  'no_kvm_fallback': True,
}, indent=2))
PY
echo "prova KVM de projeto validada em $outdir"
