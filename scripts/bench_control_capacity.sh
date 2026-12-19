#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

rounds="${BENCH_ROUNDS:-4}"
profiles="${BENCH_PROFILES:-1024 2048}"
out_dir="${BENCH_OUT_DIR:-reports/capacity-$(git rev-parse --short HEAD 2>/dev/null || echo unknown)-$(date -u +%Y%m%dT%H%M%SZ)}"
mkdir -p "$out_dir"

if ! sudo -n true 2>/dev/null; then
  echo "benchmark de cgroup exige sudo sem senha ou execução com capacidades equivalentes" >&2
  exit 2
fi

cargo build -q -p fio-server --example bench_control_load
bench_bin="target/debug/examples/bench_control_load"
server_bin="target/debug/fio-server"
[[ -x "$server_bin" ]] || cargo build -q -p fio-server

json_escape() {
  python3 -c 'import json,sys; print(json.dumps(sys.argv[1]))' "$1"
}

cgroup_value() {
  local path="$1" key="$2"
  case "$key" in
    memory.current|memory.peak|pids.current|pids.peak)
      cat "$path/$key" 2>/dev/null || echo 0
      ;;
    cpu_usage_usec)
      awk '/usage_usec/ {print $2; found=1} END {if (!found) print 0}' "$path/cpu.stat" 2>/dev/null
      ;;
    io_read_bytes)
      awk '{for (i=1;i<=NF;i++) if ($i ~ /^rbytes=/) {split($i,a,"="); sum+=a[2]}} END {print sum+0}' "$path/io.stat" 2>/dev/null
      ;;
    io_write_bytes)
      awk '{for (i=1;i<=NF;i++) if ($i ~ /^wbytes=/) {split($i,a,"="); sum+=a[2]}} END {print sum+0}' "$path/io.stat" 2>/dev/null
      ;;
  esac
}

cgroup_json() {
  local path="$1"
  local oom_kill
  oom_kill="$(awk '/^oom_kill / {print $2; found=1} END {if (!found) print 0}' "$path/memory.events" 2>/dev/null)"
  printf '{"memory_current_bytes":%s,"memory_peak_bytes":%s,"pids_current":%s,"pids_peak":%s,"cpu_usage_usec":%s,"io_read_bytes":%s,"io_write_bytes":%s,"oom_kill":%s}' \
    "$(cgroup_value "$path" memory.current)" \
    "$(cgroup_value "$path" memory.peak)" \
    "$(cgroup_value "$path" pids.current)" \
    "$(cgroup_value "$path" pids.peak)" \
    "$(cgroup_value "$path" cpu_usage_usec)" \
    "$(cgroup_value "$path" io_read_bytes)" \
    "$(cgroup_value "$path" io_write_bytes)" \
    "$oom_kill"
}

run_phase() {
  local phase="$1" seconds="$2" http_workers="$3" queue_workers="$4"
  local bench_dir="$5" database_url="$6" api_port="$7" round_dir="$8" cgroup="$9"
  local phase_out="$round_dir/${phase}.jsonl"
  local samples_out="$round_dir/${phase}.samples.jsonl"

  : > "$samples_out"
  if [[ "$phase" == recovery && -f "$bench_dir/api.pid" ]]; then
    local restart_started restart_elapsed
    restart_started="$(date +%s%3N)"
    kill "$(cat "$bench_dir/api.pid")" 2>/dev/null || true
    for _ in $(seq 1 300); do
      if curl -fsS "http://127.0.0.1:${api_port}/health/ready" >/dev/null 2>&1; then break; fi
      sleep 0.1
    done
    restart_elapsed=$(( $(date +%s%3N) - restart_started ))
    printf '{"restart_recovery_ms":%s}
' "$restart_elapsed" > "$round_dir/restart-recovery.json"
  fi
  BENCH_PHASE="$phase" \
  BENCH_SECONDS="$seconds" \
  BENCH_HTTP_WORKERS="$http_workers" \
  BENCH_QUEUE_WORKERS="$queue_workers" \
  BENCH_HTTP_RPS="$([[ "$phase" == burst ]] && echo "${BENCH_BURST_HTTP_RPS:-20}" || echo "${BENCH_LOAD_HTTP_RPS:-5}")" \
  BENCH_QUEUE_RPS="$([[ "$phase" == burst ]] && echo "${BENCH_BURST_QUEUE_RPS:-20}" || echo "${BENCH_LOAD_QUEUE_RPS:-2}")" \
  BENCH_API_BASE="http://127.0.0.1:${api_port}" \
  DATABASE_URL="$database_url" \
    "$bench_bin" > "$phase_out" 2>"$round_dir/${phase}.stderr" &
  local load_pid=$!
  local before
  before="$(cgroup_json "$cgroup")"
  while kill -0 "$load_pid" 2>/dev/null; do
    printf '%s\n' "$(cgroup_json "$cgroup")" >> "$samples_out"
    sleep 0.5
  done
  wait "$load_pid"
  local after
  after="$(cgroup_json "$cgroup")"
  local connections wal_bytes
  connections="$(psql "$database_url" -Atc 'SELECT count(*) FROM pg_stat_activity' 2>/dev/null || echo 0)"
  wal_bytes="$(psql "$database_url" -Atc 'SELECT wal_bytes FROM pg_stat_wal' 2>/dev/null || echo 0)"
  printf '{"before":%s,"after":%s,"connections":%s,"wal_bytes":%s,"load":%s}\n' \
    "$before" "$after" "$connections" "$wal_bytes" "$(cat "$phase_out")" \
    > "$round_dir/${phase}.combined.json"
}

run_round() {
  local mib="$1" round="$2" index="$3"
  local unit="fio-cap-${mib}-r${round}-$$"
  local bench_dir="/tmp/${unit}"
  local round_dir="$out_dir/${mib}MiB/round-${round}"
  local pg_port=$((45400 + index * 20 + round * 2))
  local api_port=$((46400 + index * 20 + round * 2))
  local database_url="postgres://ubuntu@127.0.0.1:${pg_port}/fio_bench"
  mkdir -p "$round_dir"
  rm -rf "$bench_dir"
  sudo systemctl stop "${unit}.scope" >/dev/null 2>&1 || true

  local db_pool="${BENCH_DB_POOL:-4}"
  local shared_buffers="${BENCH_PG_SHARED_BUFFERS:-64MB}"
  case "$round" in
    2) db_pool=2 ;;
    3) db_pool=8 ;;
    4) shared_buffers=128MB ;;
  esac
  cat > "$round_dir/variant.json" <<EOF
{"round":$round,"database_pool":$db_pool,"postgres_shared_buffers":"$shared_buffers","dimension":"$([[ $round == 1 ]] && echo baseline || { [[ $round == 4 ]] && echo postgres_shared_buffers || echo database_pool; })"}
EOF

  sudo systemd-run \
    --unit="$unit" \
    --uid=ubuntu \
    --scope \
    --property=MemoryMax="${mib}M" \
    --property=MemorySwapMax=0 \
    --property=CPUQuota=100% \
    --property=TasksMax=512 \
    env \
      "FIO_REPO=$PWD" \
      "BENCH_DIR=$bench_dir" \
      "BENCH_PG_PORT=$pg_port" \
      "BENCH_API_PORT=$api_port" \
      "BENCH_DB_POOL=$db_pool" \
      "BENCH_PG_SHARED_BUFFERS=$shared_buffers" \
      "BENCH_WORK_MEM=${BENCH_WORK_MEM:-2MB}" \
      "BENCH_PG_MAX_CONNECTIONS=${BENCH_PG_MAX_CONNECTIONS:-40}" \
      "BENCH_SKIP_SEED=${BENCH_SKIP_SEED:-false}" \
      ./scripts/bench_control_target.sh \
      >"$round_dir/systemd-run.log" 2>&1 &
  local runner_pid=$!

  for _ in $(seq 1 6000); do
    [[ -f "$bench_dir/READY" ]] && break
    if ! kill -0 "$runner_pid" 2>/dev/null; then break; fi
    sleep 0.1
  done
  if [[ ! -f "$bench_dir/READY" ]]; then
    echo "alvo ${mib}MiB rodada ${round} não ficou pronto" >&2
    cat "$round_dir/systemd-run.log" >&2 || true
    cat "$bench_dir/postgres.log" >&2 2>/dev/null || true
    cat "$bench_dir/api.log" >&2 2>/dev/null || true
    sudo systemctl stop "${unit}.scope" >/dev/null 2>&1 || true
    return 1
  fi

  local cgroup="/sys/fs/cgroup/system.slice/${unit}.scope"
  cgroup_json "$cgroup" > "$round_dir/cgroup-start.json"

  run_phase rest "${BENCH_REST_SECONDS:-600}" 0 0 "$bench_dir" "$database_url" "$api_port" "$round_dir" "$cgroup"
  run_phase load "${BENCH_LOAD_SECONDS:-900}" 5 2 "$bench_dir" "$database_url" "$api_port" "$round_dir" "$cgroup"
  run_phase burst "${BENCH_BURST_SECONDS:-60}" 20 20 "$bench_dir" "$database_url" "$api_port" "$round_dir" "$cgroup"
  run_phase recovery "${BENCH_RECOVERY_SECONDS:-600}" 0 0 "$bench_dir" "$database_url" "$api_port" "$round_dir" "$cgroup"

  cgroup_json "$cgroup" > "$round_dir/cgroup-end.json"
  psql "$database_url" -Atc 'SELECT count(*) FROM pg_stat_activity' > "$round_dir/connections.txt" 2>/dev/null || echo 0 > "$round_dir/connections.txt"
  psql "$database_url" -Atc 'SELECT wal_bytes FROM pg_stat_wal' > "$round_dir/wal-bytes.txt" 2>/dev/null || echo 0 > "$round_dir/wal-bytes.txt"

  sudo systemctl stop "${unit}.scope" >/dev/null 2>&1 || true
  wait "$runner_pid" 2>/dev/null || true
  rm -rf "$bench_dir"
}

meta="$out_dir/metadata.json"
cat > "$meta" <<EOF
{
  "revision": "$(git rev-parse HEAD 2>/dev/null || echo unknown)",
  "date_utc": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "host_kernel": "$(uname -r)",
  "rustc": "$(rustc --version)",
  "postgres": "$(psql --version | head -1)",
  "cpu_quota": "100%",
  "profiles_mib": [1024, 2048],
  "rounds_per_profile": $rounds,
  "phase_seconds": {
    "rest": ${BENCH_REST_SECONDS:-600},
    "load": ${BENCH_LOAD_SECONDS:-900},
    "burst": ${BENCH_BURST_SECONDS:-60},
    "recovery": ${BENCH_RECOVERY_SECONDS:-600}
  },
  "rates": {
    "load_http_rps": ${BENCH_LOAD_HTTP_RPS:-5},
    "load_queue_rps": ${BENCH_LOAD_QUEUE_RPS:-2},
    "burst_http_rps": ${BENCH_BURST_HTTP_RPS:-20},
    "burst_queue_rps": ${BENCH_BURST_QUEUE_RPS:-20}
  },
  "database_pool": ${BENCH_DB_POOL:-4},
  "postgres_shared_buffers": "${BENCH_PG_SHARED_BUFFERS:-64MB}",
  "postgres_work_mem": "${BENCH_WORK_MEM:-2MB}",
  "postgres_max_connections": ${BENCH_PG_MAX_CONNECTIONS:-40},
  "seed": "100 espaços, 300 projetos, 1000 objetivos em espera e 100000 eventos históricos sintéticos",
  "seed_skipped": ${BENCH_SKIP_SEED:-false},
  "model_cost": "zero neste ensaio; nenhuma inferência executada",
  "executor_boundary": "este ensaio mede controle+PostgreSQL; Firecracker é medido separadamente"
}
EOF

index=0
for mib in $profiles; do
  for round in $(seq 1 "$rounds"); do
    echo "perfil ${mib} MiB · rodada ${round}"
    run_round "$mib" "$round" "$index"
  done
  index=$((index + 1))
done

python3 scripts/render_capacity_report.py "$out_dir" > "$out_dir/SUMMARY.md"
echo "relatório: $out_dir/SUMMARY.md"
