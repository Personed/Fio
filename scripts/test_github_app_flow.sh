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
WHERE datname = 'fio_github_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_github_test;
CREATE DATABASE fio_github_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4102
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_github_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_github_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
FIO_GITHUB_TEST_MODE=true \
GITHUB_CLIENT_ID=test-client \
GITHUB_CLIENT_SECRET=test-secret \
GITHUB_APP_SLUG=fio-test-app \
target/debug/fio-server >/tmp/fio-github-flow.log 2>&1 &
server_pid=$!
cleanup() {
  kill "$server_pid" >/dev/null 2>&1 || true
}
trap cleanup EXIT

for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  if ! kill -0 "$server_pid" >/dev/null 2>&1; then
    cat /tmp/fio-github-flow.log >&2
    exit 1
  fi
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then
    cat /tmp/fio-github-flow.log >&2
    echo "servidor GitHub App não ficou pronto" >&2
    exit 1
  fi
done

expect_status() {
  local expected="$1"
  shift
  local status
  status=$(curl -sS -o /tmp/fio-github-body -w '%{http_code}' "$@")
  if [[ "$status" != "$expected" ]]; then
    echo "status esperado $expected, observado $status; corpo:" >&2
    cat /tmp/fio-github-body >&2
    exit 1
  fi
}

extract_header() {
  tr -d '\r' < /tmp/fio-github-headers | sed -n "s/^$1: //p" | head -1
}

json_eval() {
  python3 -c 'import json,sys; data=json.load(sys.stdin); print(eval(sys.argv[1]))' "$1" < /tmp/fio-github-body
}

post_webhook() {
  local delivery="$1" event="$2" payload="$3"
  curl -sS -o /dev/null -w '%{http_code}' -X POST \
    -H 'content-type: application/json' \
    -H "x-github-delivery: $delivery" \
    -H "x-github-event: $event" \
    --data "$payload" \
    "$base/v1/webhooks/github" | grep -q '^202$'
}

login() {
  local code="$1"
  curl -sS -D /tmp/fio-github-headers -o /dev/null "$base/v1/auth/github/start?return_to=/painel"
  local location cookie
  location=$(extract_header location)
  cookie=$(extract_header set-cookie)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  state_cookie=$(printf '%s' "$cookie" | sed -n 's/fio_auth_state=\([^;]*\).*/\1/p')
  [[ -n "$state" && "$state" == "$state_cookie" ]]
  curl -sS -D /tmp/fio-github-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-github-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-github-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
  [[ -n "$session_cookie" && -n "$csrf_cookie" ]]
}

login test-github-user
owner_session="$session_cookie"
owner_csrf="$csrf_cookie"
owner_cookies="fio_session=$owner_session; fio_csrf=$owner_csrf"

expect_status 401 "$base/v1/integrations/github/install/start"
curl -sS -D /tmp/fio-github-headers -o /dev/null \
  -H "Cookie: $owner_cookies" \
  "$base/v1/integrations/github/install/start?return_to=/projetos"
install_location=$(extract_header location)
[[ "$install_location" == /v1/integrations/github/callback* ]]
install_state=$(printf '%s' "$install_location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
[[ -n "$install_state" ]]

curl -sS -D /tmp/fio-github-headers -o /dev/null \
  -H "Cookie: $owner_cookies" \
  "$base$install_location"
[[ "$(extract_header location)" == "/projetos" ]]
expect_status 401 \
  -H "Cookie: $owner_cookies" \
  "$base$install_location"

expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/integrations/github/installations"
[[ "$(json_eval 'len(data)')" == "1" ]]
installation_id=$(json_eval 'data[0]["id"]')
[[ "$(json_eval 'data[0]["external_id"]')" == "987001" ]]
[[ "$(json_eval 'data[0]["repositories"]')" == "1" ]]
[[ "$(json_eval 'data[0]["missing_permissions"]')" == "[]" ]]

curl -sS -D /tmp/fio-github-headers -o /dev/null \
  -H "Cookie: $owner_cookies" \
  "$base/v1/integrations/github/install/start?return_to=/projetos&test_installation_id=987002"
second_location=$(extract_header location)
curl -sS -o /dev/null -H "Cookie: $owner_cookies" "$base$second_location"
expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/integrations/github/installations"
[[ "$(json_eval 'len(data)')" == "2" ]]
second_state=$(python3 -c 'import json; data=json.load(open("/tmp/fio-github-body")); print(next(row["plan_state"] for row in data if row["external_id"]=="987002"))')
[[ "$second_state" == "plan_limited" ]]
[[ "$(python3 -c 'import json; data=json.load(open("/tmp/fio-github-body")); print(next(row["plan_state"] for row in data if row["external_id"]=="987001"))')" == "included" ]]

expect_status 200 \
  -H "Cookie: $owner_cookies" \
  "$base/v1/integrations/github/installations/$installation_id/repositories"
[[ "$(json_eval 'len(data)')" == "1" ]]
[[ "$(json_eval 'data[0]["full_name"]')" == "octo-org/alpha" ]]
if grep -q 'octo-org/beta' /tmp/fio-github-body; then
  echo "repositório não concedido apareceu na listagem" >&2
  exit 1
fi

expect_status 403 -X POST \
  -H "Cookie: $owner_cookies" \
  "$base/v1/integrations/github/installations/$installation_id/sync"
expect_status 200 -X POST \
  -H "Cookie: $owner_cookies" \
  -H "x-fio-csrf: $owner_csrf" \
  "$base/v1/integrations/github/installations/$installation_id/sync"
[[ "$(json_eval 'data["synchronized_repositories"]')" == "1" ]]

curl -sS -o /dev/null -w '%{http_code}' -X POST \
  -H 'content-type: application/json' \
  -H 'x-github-delivery: delivery-rename-1' \
  -H 'x-github-event: repository' \
  --data '{"action":"renamed","installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado","default_branch":"main"}}' \
  "$base/v1/webhooks/github" | grep -q '^202$'
sleep 1
expect_status 200 \
  -H "Cookie: $owner_cookies" \
  "$base/v1/integrations/github/installations/$installation_id/repositories"
[[ "$(json_eval 'data[0]["full_name"]')" == "octo-org/alpha-renomeado" ]]
[[ "$(json_eval 'data[0]["access_state"]')" == "renamed" ]]

curl -sS -o /dev/null -w '%{http_code}' -X POST \
  -H 'content-type: application/json' \
  -H 'x-github-delivery: delivery-remove-1' \
  -H 'x-github-event: installation_repositories' \
  --data '{"action":"removed","installation":{"id":987001},"repositories_removed":[{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"}]}' \
  "$base/v1/webhooks/github" | grep -q '^202$'
sleep 1
expect_status 200 \
  -H "Cookie: $owner_cookies" \
  "$base/v1/integrations/github/installations/$installation_id/repositories"
[[ "$(json_eval 'data[0]["access_state"]')" == "removed" ]]

expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/auth/session"
owner_workspace=$(json_eval 'data["workspace_id"]')
owner_user=$(json_eval 'data["user_id"]')
project_id=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_github_test -tA \
  -c "SELECT set_config('app.workspace_id', '$owner_workspace', false); SELECT id FROM projects WHERE installation_id = '$installation_id' LIMIT 1" \
  | tail -1 | tr -d '[:space:]')
[[ -n "$project_id" ]]
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_github_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
SELECT set_config('app.workspace_id', '$owner_workspace', false), set_config('app.user_id', '$owner_user', false);
INSERT INTO goals (workspace_id, id, title, state, version)
VALUES ('$owner_workspace', '99999999-9999-9999-9999-999999999999', 'objetivo afetado', 'ready', 1);
INSERT INTO goal_revisions (workspace_id, goal_id, revision, title)
VALUES ('$owner_workspace', '99999999-9999-9999-9999-999999999999', 1, 'objetivo afetado');
INSERT INTO goal_projects (workspace_id, goal_id, revision, project_id, role)
VALUES ('$owner_workspace', '99999999-9999-9999-9999-999999999999', 1, '$project_id', 'target');
SQL

curl -sS -o /dev/null -w '%{http_code}' -X POST \
  -H 'content-type: application/json' \
  -H 'x-github-delivery: delivery-suspend-1' \
  -H 'x-github-event: installation' \
  --data '{"action":"suspend","installation":{"id":987001}}' \
  "$base/v1/webhooks/github" | grep -q '^202$'
sleep 1
goal_state=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_github_test -tA \
  -c "SELECT set_config('app.workspace_id', '$owner_workspace', false); SELECT state FROM goals WHERE id = '99999999-9999-9999-9999-999999999999'" \
  | tail -1 | tr -d '[:space:]')
[[ "$goal_state" == "paused" ]]
expect_status 409 -X POST \
  -H "Cookie: $owner_cookies" \
  -H "x-fio-csrf: $owner_csrf" \
  "$base/v1/integrations/github/installations/$installation_id/sync"

curl -sS -o /dev/null -w '%{http_code}' -X POST \
  -H 'content-type: application/json' \
  -H 'x-github-delivery: delivery-unsuspend-1' \
  -H 'x-github-event: installation' \
  --data '{"action":"unsuspend","installation":{"id":987001}}' \
  "$base/v1/webhooks/github" | grep -q '^202$'
sleep 1
expect_status 200 -X POST \
  -H "Cookie: $owner_cookies" \
  -H "x-fio-csrf: $owner_csrf" \
  "$base/v1/integrations/github/installations/$installation_id/sync"


for attempt in 1 2 3; do
  expect_status 200 -X POST \
    -H "Cookie: $owner_cookies" \
    -H "x-fio-csrf: $owner_csrf" \
    "$base/v1/integrations/github/installations/$installation_id/sync"
done
expect_status 429 -X POST \
  -H "Cookie: $owner_cookies" \
  -H "x-fio-csrf: $owner_csrf" \
  "$base/v1/integrations/github/installations/$installation_id/sync"
cursor_state=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_github_test -tA \
  -c "SELECT set_config('app.workspace_id', '$owner_workspace', false); SELECT calls_in_window || ':' || (backoff_until_unix > 0) || ':' || cursor FROM integration_cursors WHERE installation_id = '$installation_id' AND resource = 'repositories'" \
  | tail -1 | tr -d '[:space:]')
[[ "$cursor_state" == 5:t*repositories:v1 ]]

# Webhook durável: duplicata não cria novo evento/trabalho e eventos invertidos marcam a versão antiga como obsoleta.
curl -sS -o /dev/null -w '%{http_code}' -X POST \
  -H 'content-type: application/json' \
  -H 'x-github-delivery: delivery-rename-1' \
  -H 'x-github-event: repository' \
  --data '{"action":"renamed","installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado","default_branch":"main"}}' \
  "$base/v1/webhooks/github" | grep -q '^202$'
sleep 1
rename_count=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_github_test -tA \
  -c "SELECT set_config('app.workspace_id', '$owner_workspace', false); SELECT count(*) FROM github_events WHERE delivery_id = 'delivery-rename-1'" \
  | tail -1 | tr -d '[:space:]')
[[ "$rename_count" == "1" ]]

curl -sS -o /dev/null -w '%{http_code}' -X POST \
  -H 'content-type: application/json' \
  -H 'x-github-delivery: delivery-pr-new' \
  -H 'x-github-event: pull_request' \
  --data '{"action":"synchronize","number":7,"installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"pull_request":{"state":"open","updated_at":"2026-01-02T00:00:00Z","head":{"sha":"novo-sha"},"base":{"sha":"base-sha","ref":"main"}}}' \
  "$base/v1/webhooks/github" | grep -q '^202$'
curl -sS -o /dev/null -w '%{http_code}' -X POST \
  -H 'content-type: application/json' \
  -H 'x-github-delivery: delivery-pr-old' \
  -H 'x-github-event: pull_request' \
  --data '{"action":"synchronize","number":7,"installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"pull_request":{"state":"open","updated_at":"2026-01-01T00:00:00Z","head":{"sha":"sha-antigo"},"base":{"sha":"base-sha","ref":"main"}}}' \
  "$base/v1/webhooks/github" | grep -q '^202$'
sleep 1
obsolete_states=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_github_test -tA \
  -c "SELECT set_config('app.workspace_id', '$owner_workspace', false); SELECT delivery_id || ':' || obsolete FROM github_events WHERE delivery_id IN ('delivery-pr-new','delivery-pr-old') ORDER BY delivery_id" \
  | tr '\n' ' ')
[[ "$obsolete_states" == *"delivery-pr-new:f"* ]]
[[ "$obsolete_states" == *"delivery-pr-old:t"* ]]
sha_count=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_github_test -tA \
  -c "SELECT set_config('app.workspace_id', '$owner_workspace', false); SELECT count(*) FROM github_events WHERE delivery_id = 'delivery-pr-new' AND sha = 'novo-sha'" \
  | tail -1 | tr -d '[:space:]')
[[ "$sha_count" == "1" ]]

post_webhook delivery-push-1 push '{"ref":"refs/heads/main","before":"antes","after":"depois","installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"head_commit":{"timestamp":"2026-01-02T00:00:00Z"}}'
post_webhook delivery-check-1 check_run '{"action":"completed","installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"check_run":{"name":"testes","status":"completed","conclusion":"success","head_sha":"depois","updated_at":"2026-01-02T00:01:00Z","details_url":"https://example.test/checks/1"}}'
post_webhook delivery-issue-1 issues '{"action":"reopened","number":9,"installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"issue":{"number":9,"html_url":"https://example.test/issues/9"},"issues":{"updated_at":"2026-01-02T00:02:00Z"}}'
post_webhook delivery-review-1 pull_request_review '{"action":"submitted","installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"review":{"state":"approved","html_url":"https://example.test/reviews/1"},"pull_request_review":{"updated_at":"2026-01-02T00:03:00Z"}}'
post_webhook delivery-deploy-1 deployment_status '{"action":"created","installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"deployment":{"sha":"depois","environment":"homologacao"},"deployment_status":{"state":"success","updated_at":"2026-01-02T00:04:00Z","target_url":"https://example.test/deploy/1"}}'
sleep 1
normalized_count=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_github_test -tA \
  -c "SELECT set_config('app.workspace_id', '$owner_workspace', false); SELECT count(*) FROM github_events WHERE delivery_id IN ('delivery-push-1','delivery-check-1','delivery-issue-1','delivery-review-1','delivery-deploy-1')" \
  | tail -1 | tr -d '[:space:]')
[[ "$normalized_count" == "5" ]]
check_sha=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_github_test -tA \
  -c "SELECT set_config('app.workspace_id', '$owner_workspace', false); SELECT count(*) FROM github_events WHERE delivery_id = 'delivery-check-1' AND sha = 'depois'" \
  | tail -1 | tr -d '[:space:]')
[[ "$check_sha" == "1" ]]
duplicate_inbox=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_github_test -tA \
  -c "SELECT set_config('app.workspace_id', '$owner_workspace', false); SELECT count(*) FROM inbox_events WHERE source_delivery_id = 'delivery-rename-1'" \
  | tail -1 | tr -d '[:space:]')
[[ "$duplicate_inbox" == "1" ]]
duplicate_jobs=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_github_test -tA \
  -c "SELECT set_config('app.workspace_id', '$owner_workspace', false); SELECT count(*) FROM jobs WHERE dedupe_key = 'github:delivery-rename-1'" \
  | tail -1 | tr -d '[:space:]')
[[ "$duplicate_jobs" == "1" ]]

post_webhook delivery-push-head-new push '{"ref":"refs/heads/main","before":"depois","after":"head-novo","installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"head_commit":{"timestamp":"2026-01-02T00:05:00Z"}}'
post_webhook delivery-pr-stale-open pull_request '{"action":"synchronize","number":7,"installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"pull_request":{"state":"open","html_url":"https://example.test/pull/7","updated_at":"2026-01-02T00:01:30Z","head":{"sha":"sha-antigo"},"base":{"sha":"base-sha","ref":"main"}},"sender":{"type":"User"}}'
post_webhook delivery-pr-closed-unmerged pull_request '{"action":"closed","number":7,"installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"pull_request":{"state":"closed","merged":false,"html_url":"https://example.test/pull/7","updated_at":"2026-01-02T00:06:00Z","head":{"sha":"head-pr"},"base":{"sha":"base-sha","ref":"main"}},"sender":{"type":"Bot"}}'
sleep 1
project_id=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_github_test -tA \
  -c "SELECT set_config('app.workspace_id', '$owner_workspace', false); SELECT id FROM projects WHERE external_id = '11'" \
  | tail -1 | tr -d '[:space:]')
[[ -n "$project_id" ]]
expect_status 200 -H "Cookie: $owner_cookies" \
  "$base/v1/projects/$project_id/facts/summary"
python3 - <<'PY2'
import json
with open('/tmp/fio-github-body') as f:
    data=json.load(f)
evaluation=data['evaluation']
assert data['project']['head_sha'] == 'head-novo'
assert evaluation['head_sha'] == 'head-novo'
assert evaluation['check_state'] == 'unknown'
assert evaluation['outdated_green_checks'] == 1
assert evaluation['missing'] == ['resultado de check para HEAD atual']
assert 'HEAD' in evaluation['next_action']
facts=data['facts']
pr=[fact for fact in facts if fact['type']=='pull_request' and fact['key']=='pull_request:7']
assert pr and pr[0]['state'] == 'closed_unmerged'
assert pr[0]['author_kind'] == 'automation'
assert pr[0]['details'].get('url') == 'https://example.test/pull/7'
assert any(fact['type']=='issue' and fact['state']=='open' for fact in facts)
assert any(fact['type']=='check' and fact['sha']=='depois' and fact['details'].get('url') for fact in facts)
assert any(fact['type']=='branch' and fact['sha']=='head-novo' for fact in facts)
PY2

GOAL_BASE="$base" GOAL_SESSION="$owner_session" GOAL_CSRF="$owner_csrf" GOAL_PROJECT="$project_id" python3 - <<'PYG' > /tmp/fio-goal-signal-ids.json
import http.client, json, os
conn=http.client.HTTPConnection('127.0.0.1:4102')
cookies=f"fio_session={os.environ['GOAL_SESSION']}; fio_csrf={os.environ['GOAL_CSRF']}"
project=os.environ['GOAL_PROJECT']
def create(key,check,sha):
    payload={
      'idempotency_key':'goal-signal-'+key,
      'title':'Objetivo de sinal '+key,
      'action':'acompanhar check nomeado',
      'success_condition':'sinal correto registrado uma vez',
      'project_id':project,
      'wait_condition':{'type':'event','event':'github.check_run','check_name':check,'sha':sha,'criterion_key':'c1'},
      'criteria':[{'key':'c1','description':'check específico comprovado','expected_proof':{'kind':'check'}}]
    }
    body=json.dumps(payload)
    conn.request('POST','/v1/goals',body=body,headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['GOAL_CSRF']})
    response=conn.getresponse(); data=json.loads(response.read().decode())
    assert response.status == 201, (response.status,data)
    return data['id']
print(json.dumps({
 'success':create('success','validacao-tecnica','head-novo'),
 'failure':create('failure','build','head-novo'),
 'outdated':create('outdated','validacao-tecnica','sha-antigo'),
 'absent':create('absent','nunca-chega','head-outro')
}))
PYG
goal_success_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-goal-signal-ids.json"))["success"])')
goal_failure_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-goal-signal-ids.json"))["failure"])')
goal_outdated_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-goal-signal-ids.json"))["outdated"])')
goal_absent_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-goal-signal-ids.json"))["absent"])')

# O objetivo sobrevive ao navegador fechado e à reinicialização do servidor; somente a fila durável o acorda.
kill "$server_pid" >/dev/null 2>&1 || true
wait "$server_pid" >/dev/null 2>&1 || true
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_github_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_github_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
FIO_GITHUB_TEST_MODE=true \
GITHUB_CLIENT_ID=test-client \
GITHUB_CLIENT_SECRET=test-secret \
GITHUB_APP_SLUG=fio-test-app \
target/debug/fio-server >/tmp/fio-github-flow-restart.log 2>&1 &
server_pid=$!
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-github-flow-restart.log >&2; exit 1; fi
done

post_webhook delivery-goal-check-success check_run '{"action":"completed","installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"check_run":{"name":"validacao-tecnica","status":"completed","conclusion":"success","head_sha":"head-novo","updated_at":"2026-01-02T00:08:00Z","details_url":"https://example.test/checks/tecnica"}}'
post_webhook delivery-goal-check-failure check_run '{"action":"completed","installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"check_run":{"name":"build","status":"completed","conclusion":"failure","head_sha":"head-novo","updated_at":"2026-01-02T00:08:30Z","details_url":"https://example.test/checks/build"}}'
post_webhook delivery-goal-revision-replaced push '{"ref":"refs/heads/main","before":"head-novo","after":"head-outro","installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"head_commit":{"timestamp":"2026-01-02T00:09:00Z"}}'
post_webhook delivery-goal-check-success check_run '{"action":"completed","installation":{"id":987001},"repository":{"id":11,"name":"alpha-renomeado","full_name":"octo-org/alpha-renomeado"},"check_run":{"name":"validacao-tecnica","status":"completed","conclusion":"success","head_sha":"head-novo","updated_at":"2026-01-02T00:08:00Z","details_url":"https://example.test/checks/tecnica"}}'
sleep 1

expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/goals/$goal_success_id"
[[ "$(json_eval 'data["state"]')" == "verifying" ]]
[[ "$(json_eval 'data["version"]')" == "2" ]]
expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/goals/$goal_success_id/signals"
python3 - <<'PYS'
import json
rows=json.load(open('/tmp/fio-github-body'))
assert len(rows) == 1, rows
row=rows[0]
assert row['result'] == 'proven'
assert row['evidence_kind'] == 'check'
assert row['sha'] == 'head-novo'
assert row['proof']['evidence_scope'] == 'check_especifico'
assert 'teste_funcional' in row['proof']['does_not_prove']
assert row['proof']['url'] == 'https://example.test/checks/tecnica'
PYS
expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/goals/$goal_failure_id"
[[ "$(json_eval 'data["state"]')" == "waiting_decision" ]]
expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/goals/$goal_failure_id/signals"
python3 - <<'PYF'
import json
rows=json.load(open('/tmp/fio-github-body'))
assert len(rows) == 1 and rows[0]['result'] == 'blocked'
assert rows[0]['proof']['next_revision'] == 'head-novo'
PYF
expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/goals/$goal_outdated_id"
[[ "$(json_eval 'data["state"]')" == "waiting_decision" ]]
expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/goals/$goal_outdated_id/signals"
python3 - <<'PYO'
import json
rows=json.load(open('/tmp/fio-github-body'))
assert len(rows) == 1 and rows[0]['result'] == 'outdated'
assert rows[0]['proof']['replacement_sha'] == 'head-outro'
assert rows[0]['proof']['next_revision'] == 'head-outro'
assert 'revisão observada substituída' in rows[0]['proof']['reason']
PYO
expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/goals/$goal_absent_id"
[[ "$(json_eval 'data["state"]')" == "waiting_event" ]]
[[ "$(json_eval 'data["next_step"]')" == "aguardar evento persistido" ]]
expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/goals/$goal_absent_id/signals"
[[ "$(python3 -c 'import json,sys; print(len(json.load(sys.stdin)))' < /tmp/fio-github-body)" == "0" ]]

expect_status 400 -X POST \
  -H 'content-type: application/json' \
  --data '{"action":"suspend","installation":{"id":987001}}' \
  "$base/v1/webhooks/github"

curl -sS -o /dev/null -w '%{http_code}' -X POST \
  -H 'content-type: application/json' \
  -H 'x-github-delivery: delivery-delete-1' \
  -H 'x-github-event: installation' \
  --data '{"action":"deleted","installation":{"id":987001}}' \
  "$base/v1/webhooks/github" | grep -q '^202$'
sleep 1
expect_status 409 -X POST \
  -H "Cookie: $owner_cookies" \
  -H "x-fio-csrf: $owner_csrf" \
  "$base/v1/integrations/github/installations/$installation_id/sync"
expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/integrations/github/installations"
[[ "$(json_eval 'data[0]["access_state"]')" == "revoked" ]]
obsolete_facts=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_github_test -tA \
  -c "SELECT set_config('app.workspace_id', '$owner_workspace', false); SELECT count(*) FROM project_facts WHERE project_id = '$project_id' AND obsolete = false" \
  | tail -1 | tr -d '[:space:]')
[[ "$obsolete_facts" == "0" ]]
expect_status 200 -H "Cookie: $owner_cookies" \
  "$base/v1/projects/$project_id/facts/summary"
python3 - <<'PY3'
import json
with open('/tmp/fio-github-body') as f:
    data=json.load(f)
assert data['facts']
assert all(fact['obsolete'] for fact in data['facts'])
assert data['evaluation']['open_pull_requests'] == 0
PY3

# Franquia de integrações: inclusão é explícita, capacidade ocupa uma vez e
# exclusão não promove outra integração automaticamente.
expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/integrations/github/installations"
second_installation=$(python3 -c 'import json; data=json.load(open("/tmp/fio-github-body")); print(next(row["id"] for row in data if row["external_id"]=="987002"))')
[[ "$(python3 -c 'import json; data=json.load(open("/tmp/fio-github-body")); print(next(row["plan_state"] for row in data if row["external_id"]=="987002"))')" == "plan_limited" ]]
expect_status 200 -X POST -H "Cookie: $owner_cookies" -H "x-fio-csrf: $owner_csrf" -H 'content-type: application/json' \
  --data '{"include":true,"idempotency_key":"integration-choice-second","reason":"teste de franquia"}' \
  "$base/v1/integrations/github/installations/$second_installation/plan"
[[ "$(json_eval 'data["plan_state"]')" == "included" ]]
curl -sS -D /tmp/fio-github-headers -o /dev/null -H "Cookie: $owner_cookies" \
  "$base/v1/integrations/github/install/start?return_to=/projetos&test_installation_id=987003"
third_location=$(extract_header location)
curl -sS -o /dev/null -H "Cookie: $owner_cookies" "$base$third_location"
expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/integrations/github/installations"
third_installation=$(python3 -c 'import json; data=json.load(open("/tmp/fio-github-body")); print(next(row["id"] for row in data if row["external_id"]=="987003"))')
[[ "$(python3 -c 'import json; data=json.load(open("/tmp/fio-github-body")); print(next(row["plan_state"] for row in data if row["external_id"]=="987003"))')" == "plan_limited" ]]
expect_status 409 -X POST -H "Cookie: $owner_cookies" -H "x-fio-csrf: $owner_csrf" -H 'content-type: application/json' \
  --data '{"include":true,"idempotency_key":"integration-choice-third-denied","reason":"capacidade ocupada"}' \
  "$base/v1/integrations/github/installations/$third_installation/plan"
[[ "$(json_eval 'data["error"]')" == "integration_plan_capacity" ]]
expect_status 200 -X POST -H "Cookie: $owner_cookies" -H "x-fio-csrf: $owner_csrf" -H 'content-type: application/json' \
  --data '{"include":false,"idempotency_key":"integration-choice-second-out","reason":"substituir integração"}' \
  "$base/v1/integrations/github/installations/$second_installation/plan"
expect_status 200 -X POST -H "Cookie: $owner_cookies" -H "x-fio-csrf: $owner_csrf" -H 'content-type: application/json' \
  --data '{"include":true,"idempotency_key":"integration-choice-third-in","reason":"substituir integração"}' \
  "$base/v1/integrations/github/installations/$third_installation/plan"
[[ "$(json_eval 'data["plan_state"]')" == "included" ]]
expect_status 200 -X POST -H "Cookie: $owner_cookies" -H "x-fio-csrf: $owner_csrf" -H 'content-type: application/json' \
  --data '{"include":true,"idempotency_key":"integration-choice-third-in","reason":"substituir integração"}' \
  "$base/v1/integrations/github/installations/$third_installation/plan"
[[ "$(json_eval 'data["idempotent_replay"]')" == "True" ]]
expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/integrations/github/installations"
[[ "$(python3 -c 'import json; data=json.load(open("/tmp/fio-github-body")); print(next(row["plan_state"] for row in data if row["external_id"]=="987002"))')" == "plan_limited" ]]

# Libera a vaga antes da disputa para produzir exatamente um vencedor.
expect_status 200 -X POST -H "Cookie: $owner_cookies" -H "x-fio-csrf: $owner_csrf" -H 'content-type: application/json' \
  --data '{"include":false,"idempotency_key":"integration-choice-third-out-race","reason":"preparar disputa"}' \
  "$base/v1/integrations/github/installations/$third_installation/plan"

# Duas inclusões simultâneas disputam uma única vaga; o lock do servidor
# precisa produzir exatamente uma inclusão e uma capacidade 409.
curl -sS -D /tmp/fio-github-headers -o /dev/null -H "Cookie: $owner_cookies" \
  "$base/v1/integrations/github/install/start?return_to=/projetos&test_installation_id=987004"
fourth_location=$(extract_header location)
curl -sS -o /dev/null -H "Cookie: $owner_cookies" "$base$fourth_location"
expect_status 200 -H "Cookie: $owner_cookies" "$base/v1/integrations/github/installations"
fourth_installation=$(python3 -c 'import json; data=json.load(open("/tmp/fio-github-body")); print(next(row["id"] for row in data if row["external_id"]=="987004"))')
# A quarta conexão pode ocupar a vaga livre; removê-la explicitamente deixa
# duas integrações excedentes para disputar a vaga sem alterar dados externos.
[[ "$(python3 -c 'import json; data=json.load(open("/tmp/fio-github-body")); print(next(row["plan_state"] for row in data if row["external_id"]=="987004"))')" == "included" ]]
expect_status 200 -X POST -H "Cookie: $owner_cookies" -H "x-fio-csrf: $owner_csrf" -H 'content-type: application/json' \
  --data '{"include":false,"idempotency_key":"integration-choice-fourth-out-race","reason":"preparar disputa"}' \
  "$base/v1/integrations/github/installations/$fourth_installation/plan"
export FIO_RACE_BASE="$base" FIO_RACE_COOKIES="$owner_cookies" FIO_RACE_CSRF="$owner_csrf" FIO_RACE_SECOND="$second_installation" FIO_RACE_FOURTH="$fourth_installation"
python3 - <<'PYR'
import concurrent.futures,http.client,json,os
base=os.environ['FIO_RACE_BASE']; cookies=os.environ['FIO_RACE_COOKIES']; csrf=os.environ['FIO_RACE_CSRF']
ids=[os.environ['FIO_RACE_SECOND'],os.environ['FIO_RACE_FOURTH']]
def include(item):
    installation,key_suffix=item
    conn=http.client.HTTPConnection('127.0.0.1:4102')
    body=json.dumps({'include':True,'idempotency_key':'integration-race-'+key_suffix,'reason':'disputa de franquia'})
    conn.request('POST',f'/v1/integrations/github/installations/{installation}/plan',body=body,headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':csrf})
    response=conn.getresponse(); payload=response.read().decode(); conn.close()
    try: parsed=json.loads(payload)
    except json.JSONDecodeError: parsed={}
    return response.status,parsed
with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
    results=list(pool.map(include,zip(ids,['second','fourth'])))
statuses=sorted(row[0] for row in results)
if statuses != [200,409]: raise SystemExit(f'disputa de integrações divergiu: {results}')
if not any(row[0]==409 and row[1].get('error')=='integration_plan_capacity' for row in results): raise SystemExit(f'perdedor sem capacidade explícita: {results}')
print('integration_race_statuses='+json.dumps(statuses))
PYR

login test-github-user-other
# Uma instalação sem os escopos mínimos expõe a matriz e as permissões ausentes sem pedir escrita.
curl -sS -D /tmp/fio-github-headers -o /dev/null \
  -H "Cookie: fio_session=$session_cookie; fio_csrf=$csrf_cookie" \
  "$base/v1/integrations/github/install/start?test_installation_id=test-installation-empty"
limited_location=$(extract_header location)
curl -sS -o /dev/null \
  -H "Cookie: fio_session=$session_cookie; fio_csrf=$csrf_cookie" \
  "$base$limited_location"
expect_status 200 -H "Cookie: fio_session=$session_cookie; fio_csrf=$csrf_cookie" "$base/v1/integrations/github/installations"
[[ "$(json_eval 'data[0]["missing_permissions"]')" == "['contents', 'issues', 'pull_requests', 'checks', 'deployments']" ]]

other_session="$session_cookie"
other_csrf="$csrf_cookie"
other_cookies="fio_session=$other_session; fio_csrf=$other_csrf"
expect_status 200 -H "Cookie: $other_cookies" "$base/v1/integrations/github/installations"
[[ "$(json_eval 'len(data)')" == "1" ]]
[[ "$(json_eval 'data[0]["external_id"]')" == "test-installation-empty" ]]
expect_status 404 \
  -H "Cookie: $other_cookies" \
  "$base/v1/integrations/github/installations/$installation_id/repositories"
expect_status 404 \
  -H "Cookie: $other_cookies" \
  "$base/v1/projects/$project_id/facts/summary"

cat > /tmp/fio-github-flow-result.json <<EOF
{"second_integration_initial_state":"$second_state","integration_capacity_error":"integration_plan_capacity","integration_idempotent_replay":true,"third_integration_selection_reached_included":true,"integration_race_statuses":[200,409]}
EOF
echo "fluxo GitHub App validado: estado único, concessão mínima, sincronização, renomeação, remoção, suspensão, revogação e isolamento de espaços"
