#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
export DATABASE_URL="${DATABASE_URL:-postgres://fio_app:fio_app@127.0.0.1:5432/fio}"
export MIGRATION_DATABASE_URL="${MIGRATION_DATABASE_URL:-postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio}"
export FIO_BIND="${FIO_BIND:-127.0.0.1:4100}"

./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
target/debug/fio-server > /tmp/fio-e2e.log 2>&1 &
pid=$!
cleanup() {
  kill "$pid" >/dev/null 2>&1 || true
}
trap cleanup EXIT

for attempt in $(seq 1 60); do
  if curl -fsS "http://${FIO_BIND}/health/ready" >/tmp/fio-ready.json 2>/dev/null; then
    echo "readiness: $(cat /tmp/fio-ready.json)"
    exit 0
  fi
  sleep 0.5
done

echo "serviço não ficou pronto; log:" >&2
cat /tmp/fio-e2e.log >&2
exit 1
