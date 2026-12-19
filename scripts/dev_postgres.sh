#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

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

if ! pg_isready -h 127.0.0.1 -p 5432 >/dev/null 2>&1 && ! pg_isready >/dev/null 2>&1; then
  if [[ ! -s "$data_dir/PG_VERSION" ]]; then
    rm -rf "$data_dir"
    "$initdb_bin" -D "$data_dir" -U postgres --auth-local=trust --auth-host=scram-sha-256 >/dev/null
  fi
  if ! "$pg_ctl_bin" -D "$data_dir" status >/dev/null 2>&1; then
    "$pg_ctl_bin" -D "$data_dir" -l "$log_file" -o "-p 5432 -k /tmp -c listen_addresses=127.0.0.1" start >/dev/null
  fi
fi

for attempt in $(seq 1 30); do
  if pg_isready -h 127.0.0.1 -p 5432 >/dev/null 2>&1 || pg_isready >/dev/null 2>&1; then
    break
  fi
  sleep 0.3
done

admin_psql_db() {
  local database="$1"
  shift
  if "$psql_bin" -h /tmp -U postgres -d "$database" -c 'SELECT 1' >/dev/null 2>&1; then
    "$psql_bin" -h /tmp -U postgres -d "$database" "$@"
  elif sudo -n true 2>/dev/null && (cd /tmp && sudo -n -u postgres "$psql_bin" -d "$database" -c 'SELECT 1') >/dev/null 2>&1; then
    (cd /tmp && sudo -n -u postgres "$psql_bin" -d "$database" "$@")
  else
    echo "sem acesso administrativo local ao PostgreSQL para criar papéis fio_migrator/fio_app" >&2
    return 1
  fi
}

admin_psql() {
  admin_psql_db postgres "$@"
}

admin_psql -v ON_ERROR_STOP=1 <<'SQL' >/dev/null
DO $$
BEGIN
  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'fio') THEN
    CREATE ROLE fio LOGIN PASSWORD 'fio';
  END IF;
  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'fio_migrator') THEN
    CREATE ROLE fio_migrator LOGIN PASSWORD 'fio_migrator';
  END IF;
  IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'fio_app') THEN
    CREATE ROLE fio_app LOGIN PASSWORD 'fio_app';
  END IF;
END
$$;
ALTER ROLE fio_migrator LOGIN PASSWORD 'fio_migrator';
ALTER ROLE fio_app LOGIN PASSWORD 'fio_app';
SELECT 'CREATE DATABASE fio OWNER fio_migrator'
WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = 'fio')\gexec
ALTER DATABASE fio OWNER TO fio_migrator;
REASSIGN OWNED BY fio TO fio_migrator;
SQL

admin_psql_db fio -v ON_ERROR_STOP=1 <<'SQL' >/dev/null
REASSIGN OWNED BY fio TO fio_migrator;
ALTER TABLE IF EXISTS _sqlx_migrations OWNER TO fio_migrator;
ALTER TABLE IF EXISTS service_metadata OWNER TO fio_migrator;
SQL

echo "postgresql local iniciado sem Docker"
