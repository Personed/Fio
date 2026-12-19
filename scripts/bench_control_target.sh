#!/usr/bin/env bash
set -euo pipefail

repo="${FIO_REPO:-$(cd "$(dirname "$0")/.." && pwd)}"
cd "$repo"

bench_dir="${BENCH_DIR:?defina BENCH_DIR}"
pg_port="${BENCH_PG_PORT:?defina BENCH_PG_PORT}"
api_port="${BENCH_API_PORT:?defina BENCH_API_PORT}"
pg_bin="${PG_BIN:-/usr/lib/postgresql/14/bin}"
pg_data="$bench_dir/postgres-data"
pg_log="$bench_dir/postgres.log"
api_log="$bench_dir/api.log"
ready_file="$bench_dir/READY"
database_url="postgres://ubuntu@127.0.0.1:${pg_port}/fio_bench"

mkdir -p "$bench_dir"
rm -f "$ready_file"

if [[ ! -d "$pg_data" ]]; then
  "$pg_bin/initdb" -D "$pg_data" --auth=trust --no-instructions >/dev/null
fi

cat >> "$pg_data/postgresql.conf" <<EOF
port = $pg_port
listen_addresses = '127.0.0.1'
unix_socket_directories = '$bench_dir'
shared_buffers = '${BENCH_PG_SHARED_BUFFERS:-64MB}'
work_mem = '${BENCH_WORK_MEM:-2MB}'
max_connections = ${BENCH_PG_MAX_CONNECTIONS:-40}
logging_collector = off
fsync = on
EOF

"$pg_bin/postgres" -D "$pg_data" >"$pg_log" 2>&1 &
pg_pid=$!
api_pid=""
supervisor_pid=""
cleanup() {
  if [[ -n "$supervisor_pid" ]]; then kill "$supervisor_pid" 2>/dev/null || true; fi
  if [[ -f "$bench_dir/api.pid" ]]; then kill "$(cat "$bench_dir/api.pid")" 2>/dev/null || true; fi
  kill "$pg_pid" 2>/dev/null || true
  wait "$pg_pid" 2>/dev/null || true
}
trap cleanup EXIT TERM INT

for _ in $(seq 1 100); do
  if "$pg_bin/pg_isready" -h 127.0.0.1 -p "$pg_port" >/dev/null 2>&1; then break; fi
  sleep 0.1
done
"$pg_bin/pg_isready" -h 127.0.0.1 -p "$pg_port" -d postgres >/dev/null
"$pg_bin/psql" -h 127.0.0.1 -p "$pg_port" -U ubuntu -d postgres -v ON_ERROR_STOP=1 >/dev/null <<SQL
CREATE ROLE fio_migrator LOGIN PASSWORD 'fio_migrator';
CREATE ROLE fio_app LOGIN PASSWORD 'fio_app';
SQL
"$pg_bin/createdb" -h 127.0.0.1 -p "$pg_port" -U ubuntu fio_bench 2>/dev/null || true

(
  while true; do
    DATABASE_URL="$database_url" \
    MIGRATION_DATABASE_URL="$database_url" \
    FIO_DB_POOL="${BENCH_DB_POOL:-4}" \
    FIO_BIND="127.0.0.1:${api_port}" \
    FIO_AUTH_TEST_MODE=true \
    "$repo/target/debug/fio-server" >>"$api_log" 2>&1 &
    echo $! >"$bench_dir/api.pid"
    wait $! 2>/dev/null || true
    sleep 0.2
  done
) &
supervisor_pid=$!

api_ready=false
for _ in $(seq 1 200); do
  if curl -fsS "http://127.0.0.1:${api_port}/health/ready" >/dev/null 2>&1; then
    api_ready=true
    break
  fi
  sleep 0.1
done
[[ "$api_ready" == true ]] || { echo "servidor de benchmark não ficou pronto" >&2; exit 1; }

if [[ "${BENCH_SKIP_SEED:-false}" != true ]]; then
  "$pg_bin/psql" "$database_url" -v ON_ERROR_STOP=1 -f "$repo/scripts/bench_seed.sql" >"$bench_dir/seed.log" 2>&1
fi
touch "$ready_file"

while true; do sleep 1; done
