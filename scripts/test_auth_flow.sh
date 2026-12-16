#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

psql_bin="$(command -v psql || true)"
if [[ -z "$psql_bin" ]]; then
  for candidate in /usr/lib/postgresql/*/bin/psql; do
    [[ -x "$candidate" ]] && psql_bin="$candidate" && break
  done
fi
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }

admin_psql_db() {
  local database="$1"
  shift
  if "$psql_bin" -h /tmp -U postgres -d "$database" -c 'SELECT 1' >/dev/null 2>&1; then
    "$psql_bin" -h /tmp -U postgres -d "$database" "$@"
  else
    (cd /tmp && sudo -n -u postgres "$psql_bin" -d "$database" "$@")
  fi
}

./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
admin_psql_db postgres -v ON_ERROR_STOP=1 <<'SQL' >/dev/null 2>&1
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_auth_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_auth_test;
CREATE DATABASE fio_auth_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4101
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_auth_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_auth_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
GITHUB_CLIENT_ID=test-client \
GITHUB_CLIENT_SECRET=test-secret \
target/debug/fio-server >/tmp/fio-auth-flow.log 2>&1 &
server_pid=$!
cleanup() {
  kill "$server_pid" >/dev/null 2>&1 || true
}
trap cleanup EXIT

for attempt in $(seq 1 80); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  if ! kill -0 "$server_pid" >/dev/null 2>&1; then
    cat /tmp/fio-auth-flow.log >&2
    exit 1
  fi
  sleep 0.5
  if [[ "$attempt" == 80 ]]; then
    cat /tmp/fio-auth-flow.log >&2
    echo "servidor de autenticação não ficou pronto" >&2
    exit 1
  fi
done

expect_status() {
  local expected="$1"
  shift
  local status
  status=$(curl -sS -o /tmp/fio-auth-body -w '%{http_code}' "$@")
  if [[ "$status" != "$expected" ]]; then
    echo "status esperado $expected, observado $status; corpo:" >&2
    cat /tmp/fio-auth-body >&2
    exit 1
  fi
}

extract_header() {
  local name="$1"
  tr -d '\r' < /tmp/fio-auth-headers | sed -n "s/^${name}: //p" | head -1
}

start_login() {
  curl -sS -D /tmp/fio-auth-headers -o /dev/null "$base/v1/auth/github/start?return_to=/painel"
  local location cookie
  location=$(extract_header location)
  cookie=$(extract_header set-cookie)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  state_cookie=$(printf '%s' "$cookie" | sed -n 's/fio_auth_state=\([^;]*\).*/\1/p')
  [[ -n "$state" && "$state" == "$state_cookie" ]]
}

login_callback() {
  local code="$1"
  curl -sS -D /tmp/fio-auth-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-auth-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-auth-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
  [[ -n "$session_cookie" && -n "$csrf_cookie" ]]
}

json_field() {
  python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1" < /tmp/fio-auth-body
}

start_login
login_callback test-github-user
expect_status 401 \
  -H "Cookie: fio_auth_state=$state" \
  "$base/v1/auth/github/callback?code=test-github-user&state=$state"

first_session="$session_cookie"
first_csrf="$csrf_cookie"
expect_status 200 -H "Cookie: fio_session=$first_session; fio_csrf=$first_csrf" "$base/v1/auth/session"
first_workspace=$(json_field workspace_id)
first_user=$(json_field user_id)
[[ "$(json_field reauthentication_required)" == "False" ]]

expect_status 403 -X POST \
  -H "Cookie: fio_session=$first_session; fio_csrf=$first_csrf" \
  "$base/v1/auth/logout"
expect_status 204 -X POST \
  -H "Cookie: fio_session=$first_session; fio_csrf=$first_csrf" \
  -H "x-fio-csrf: $first_csrf" \
  "$base/v1/auth/logout"
expect_status 401 -H "Cookie: fio_session=$first_session; fio_csrf=$first_csrf" "$base/v1/auth/session"
expect_status 401 -H "Cookie: fio_session=$first_session; fio_csrf=$first_csrf" "$base/v1/auth/session"

start_login
login_callback test-github-user-other
second_session="$session_cookie"
second_csrf="$csrf_cookie"
expect_status 200 \
  -H "Cookie: fio_session=$second_session; fio_csrf=$second_csrf" \
  "$base/v1/auth/session?workspace_id=$first_workspace"
second_workspace=$(json_field workspace_id)
[[ "$second_workspace" != "$first_workspace" ]]
[[ "$second_workspace" != "" ]]

token_hash=$(printf '%s' "$second_session" | sha256sum | awk '{print $1}')
admin_psql_db fio_auth_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
UPDATE auth_session_index SET expires_at_unix = 1
WHERE token_hash = decode('$token_hash', 'hex');
SQL
expect_status 401 -H "Cookie: fio_session=$second_session; fio_csrf=$second_csrf" "$base/v1/auth/session"

start_login
login_callback test-github-user
owner_session="$session_cookie"
expect_status 200 -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field workspace_id)
user=$(json_field user_id)
[[ "$workspace" == "$first_workspace" ]]
[[ "$user" == "$first_user" ]]
preview_token=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef
preview_hash=$(printf '%s' "$preview_token" | sha256sum | awk '{print $1}')
admin_psql_db fio_auth_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
SELECT set_config('app.workspace_id', '$workspace', false), set_config('app.user_id', '$user', false);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa', 'github', 'instalacao-teste', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$workspace', 'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb', 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa', 'repo-teste', 'projeto teste', 'ready', 'active');
INSERT INTO clients (workspace_id, id, external_ref, display_name, responsible_user_id)
VALUES ('$workspace', 'cccccccc-cccc-cccc-cccc-cccccccccccc', 'cliente-teste', 'Cliente teste', '$user');
INSERT INTO recipients (workspace_id, id, client_id, display_name, email, channel)
VALUES ('$workspace', 'dddddddd-dddd-dddd-dddd-dddddddddddd', 'cccccccc-cccc-cccc-cccc-cccccccccccc', 'Destinatário teste', 'destino@example.test', 'email');
INSERT INTO deliveries (workspace_id, id, project_id, source, client_id, recipient_id, title, status)
VALUES ('$workspace', 'eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee', 'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb', 'manual', 'cccccccc-cccc-cccc-cccc-cccccccccccc', 'dddddddd-dddd-dddd-dddd-dddddddddddd', 'entrega teste', 'pending');
INSERT INTO preview_sessions (workspace_id, id, delivery_id, token_hash, expires_at_unix)
VALUES ('$workspace', 'ffffffff-ffff-ffff-ffff-ffffffffffff', 'eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee', decode('$preview_hash', 'hex'), 4102444800);
SQL
expect_status 401 -H "Cookie: fio_session=$preview_token" "$base/v1/auth/session"

cross_count=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_auth_test -tA \
  -c "SELECT set_config('app.workspace_id', '$workspace', false), set_config('app.user_id', '$user', false); SELECT count(*) FROM auth_sessions WHERE user_id <> '$user';" \
  | tail -1 | tr -d '[:space:]')
[[ "$cross_count" == "0" ]]

echo "fluxo de autenticação validado: callback único, isolamento de espaço, CSRF, logout, expiração e separação de prévia"
