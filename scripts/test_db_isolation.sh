#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
./scripts/dev_postgres.sh >/dev/null

find_pg_bin() {
  local name="$1"
  if command -v "$name" >/dev/null 2>&1; then
    command -v "$name"
    return 0
  fi
  find /usr/lib/postgresql -type f -path "*/bin/$name" 2>/dev/null | sort -V | tail -1
}
psql_bin="$(find_pg_bin psql)"

admin_psql() {
  if "$psql_bin" -h /tmp -U postgres -d postgres -c 'SELECT 1' >/dev/null 2>&1; then
    "$psql_bin" -h /tmp -U postgres -d postgres "$@"
  elif sudo -n true 2>/dev/null && (cd /tmp && sudo -n -u postgres "$psql_bin" -d postgres -c 'SELECT 1') >/dev/null 2>&1; then
    (cd /tmp && sudo -n -u postgres "$psql_bin" -d postgres "$@")
  else
    echo "sem acesso administrativo local ao PostgreSQL" >&2
    return 1
  fi
}

reset_database() {
  local name="$1"
  admin_psql -v ON_ERROR_STOP=1 -c "DROP DATABASE IF EXISTS $name" >/dev/null
  admin_psql -v ON_ERROR_STOP=1 -c "CREATE DATABASE $name OWNER fio_migrator" >/dev/null
}

run_suite() {
  local name="$1"
  echo "cenário de migração: $name"
  FIO_TEST_DATABASE_URL="postgres://fio_app:fio_app@127.0.0.1:5432/$name" \
  FIO_TEST_MIGRATION_DATABASE_URL="postgres://fio_migrator:fio_migrator@127.0.0.1:5432/$name" \
    cargo test -q -p fio-adapters --test workspace_isolation -- --test-threads=1
  FIO_TEST_DATABASE_URL="postgres://fio_app:fio_app@127.0.0.1:5432/$name" \
    cargo test -q -p fio-adapters --test work_queue -- --test-threads=1
}

reset_database fio_isolation_fresh
run_suite fio_isolation_fresh

reset_database fio_isolation_prior
PGPASSWORD=fio_migrator "$psql_bin" -h 127.0.0.1 -U fio_migrator -d fio_isolation_prior \
  -v ON_ERROR_STOP=1 -f migrations/0001_service_metadata.sql >/dev/null
run_suite fio_isolation_prior

echo "isolamento RLS e fila durável validados em PostgreSQL real com pool limitado"
