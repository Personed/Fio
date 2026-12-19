#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

if pg_isready -h 127.0.0.1 -p 5432 -U fio >/dev/null 2>&1; then
  echo "postgresql local já disponível"
  exit 0
fi

find_pg_bin() {
  local name="$1"
  if command -v "$name" >/dev/null 2>&1; then
    command -v "$name"
    return 0
  fi
  find /usr/lib/postgresql -type f -path "*/bin/$name" 2>/dev/null | sort -V | tail -1
}

initdb_bin="$(find_pg_bin initdb)"
pg_ctl_bin="$(find_pg_bin pg_ctl)"
psql_bin="$(find_pg_bin psql)"

if [[ -z "$initdb_bin" || -z "$pg_ctl_bin" || -z "$psql_bin" ]]; then
  cat >&2 <<'EOF'
PostgreSQL local não encontrado. Instale os pacotes do sistema que fornecem initdb, pg_ctl e psql.
O Fio não usa Docker para desenvolvimento. No Ubuntu/Debian: sudo apt-get install postgresql postgresql-client
EOF
  exit 1
fi

data_dir="ops/postgres-data"
log_file="ops/postgres.log"

if [[ ! -s "$data_dir/PG_VERSION" ]]; then
  rm -rf "$data_dir"
  "$initdb_bin" -D "$data_dir" -U postgres --auth-local=trust --auth-host=scram-sha-256 >/dev/null
fi

if ! "$pg_ctl_bin" -D "$data_dir" status >/dev/null 2>&1; then
  "$pg_ctl_bin" -D "$data_dir" -l "$log_file" -o "-p 5432 -k /tmp -c listen_addresses=127.0.0.1" start >/dev/null
fi

for attempt in $(seq 1 30); do
  if "$psql_bin" -h /tmp -U postgres -d postgres -c 'SELECT 1' >/dev/null 2>&1; then
    break
  fi
  sleep 0.3
done

"$psql_bin" -h /tmp -U postgres -d postgres -v ON_ERROR_STOP=1 <<'SQL' >/dev/null
DO $$
BEGIN
  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'fio') THEN
    CREATE ROLE fio LOGIN PASSWORD 'fio';
  END IF;
END
$$;
SELECT 'CREATE DATABASE fio OWNER fio'
WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = 'fio')\gexec
SQL

echo "postgresql local iniciado sem Docker"
