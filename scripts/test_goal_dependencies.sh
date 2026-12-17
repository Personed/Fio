#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_goal_dependency_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_goal_dependency_test;
CREATE DATABASE fio_goal_dependency_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4116
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_goal_dependency_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_goal_dependency_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
FIO_GITHUB_TEST_MODE=true \
target/debug/fio-server >/tmp/fio-dependency-server.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-dependency-server.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-dependency-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-dependency-headers -o /dev/null "$base/v1/auth/github/start"
  local location
  location=$(extract_header location)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  curl -sS -D /tmp/fio-dependency-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-dependency-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-dependency-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}
api_post() {
  local path="$1" payload="$2" out="$3"
  curl -sS -o "$out" -w '%{http_code}' \
    -X POST -H 'content-type: application/json' \
    -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf" \
    -d "$payload" "$base$path"
}
api_get() {
  local path="$1" out="$2"
  curl -sS -o "$out" -w '%{http_code}' -H "Cookie: fio_session=$owner_session" "$base$path"
}
db_at_workspace() {
  PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_goal_dependency_test -v ON_ERROR_STOP=1 -Atc \
    "SELECT set_config('app.workspace_id', '$workspace', false), set_config('app.user_id', '$user', false); $1" | tail -1
}
post_webhook() {
  local delivery="$1" event="$2" payload="$3" status
  status=$(curl -sS -o /tmp/fio-dependency-webhook-response -w '%{http_code}' -X POST \
    -H 'content-type: application/json' \
    -H "x-github-delivery: $delivery" \
    -H "x-github-event: $event" \
    --data "$payload" \
    "$base/v1/webhooks/github")
  [[ "$status" == "202" ]]
}

login test-github-user
owner_session="$session_cookie"; owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-dependency-session.json -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-session.json"))["workspace_id"])')
user=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-session.json"))["user_id"])')
installation=dddddddd-dddd-dddd-dddd-dddddddddddd
project_motor=11111111-1111-1111-1111-111111111111
project_app=22222222-2222-2222-2222-222222222222
project_other=33333333-3333-3333-3333-333333333333
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_goal_dependency_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', '991001', 'active');
INSERT INTO installation_provider_index (provider, external_id, workspace_id, installation_id)
VALUES ('github', '991001', '$workspace', '$installation');
INSERT INTO installation_repositories (workspace_id, installation_id, external_id, owner_login, name, full_name, default_branch)
VALUES
 ('$workspace', '$installation', '9101', 'octo-org', 'motor', 'octo-org/motor', 'main'),
 ('$workspace', '$installation', '9102', 'octo-org', 'aplicativo', 'octo-org/aplicativo', 'main'),
 ('$workspace', '$installation', '9103', 'octo-org', 'alheio', 'octo-org/alheio', 'main');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status, head_sha)
VALUES
 ('$workspace', '$project_motor', '$installation', '9101', 'octo-org/motor', 'ready', 'active', 'head-motor-1'),
 ('$workspace', '$project_app', '$installation', '9102', 'octo-org/aplicativo', 'ready', 'active', 'head-app-1'),
 ('$workspace', '$project_other', '$installation', '9103', 'octo-org/alheio', 'ready', 'active', 'head-other-1');
COMMIT;
SQL

create_goal() {
  local outfile="$1" idem="$2" title="$3" project="$4" criterion="$5" wait_json="$6" client_id="${7:-}" recipient_id="${8:-}"
  python3 - "$idem" "$title" "$project" "$criterion" "$wait_json" "$client_id" "$recipient_id" <<'PY' >/tmp/fio-dependency-goal-payload.json
import json,sys
wait=json.loads(sys.argv[5]) if sys.argv[5] != '{}' else {}
payload={'idempotency_key':sys.argv[1],'title':sys.argv[2],'action':'acompanhar dependência','success_condition':'entrega retomada somente quando elegível','project_id':sys.argv[3],'priority':30,'budget_amount':5,'budget_currency':'USD','request_text':'pedido sintético de dependência entre projetos','expected_outcome':'retomar somente a entrega elegível preservando a escolha do dono','request_origin':'manual_paste','criteria':[{'key':sys.argv[4],'description':'critério sintético de dependência','required':True,'expected_proof':{'kind':'check'},'review_policy':'standard'}]}
if wait: payload['wait_condition']=wait
if sys.argv[6]: payload['clients']=[{'client_id':sys.argv[6],'recipient_id':sys.argv[7],'role':'primary'}]
print(json.dumps(payload))
PY
  status=$(api_post "/v1/goals" "$(cat /tmp/fio-dependency-goal-payload.json)" "$outfile")
  [[ "$status" == "201" ]]
}
client_a_payload=$(python3 - <<'PY'
import json
print(json.dumps({'idempotency_key':'cliente-dep-a','external_ref':'cliente-dep-a','display_name':'Cliente Dependencia A','contact_name':'Contato A','contact_email':'contato.a@example.test'}))
PY
)
status=$(api_post "/v1/clients" "$client_a_payload" /tmp/fio-dependency-client-a.json)
[[ "$status" == "201" ]]
client_a=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-client-a.json"))["id"])')
recipient_a=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-client-a.json"))["contact"]["id"])')
client_b_payload=$(python3 - <<'PY'
import json
print(json.dumps({'idempotency_key':'cliente-dep-b','external_ref':'cliente-dep-b','display_name':'Cliente Dependencia B','contact_name':'Contato B','contact_email':'contato.b@example.test'}))
PY
)
status=$(api_post "/v1/clients" "$client_b_payload" /tmp/fio-dependency-client-b.json)
[[ "$status" == "201" ]]
client_b=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-client-b.json"))["id"])')
recipient_b=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-client-b.json"))["contact"]["id"])')

create_goal /tmp/fio-dependency-predecessor.json dep-motor 'Motor com busca corrigida' "$project_motor" correcao '{"type":"event","event":"github.check_run","project_id":"11111111-1111-1111-1111-111111111111","check_name":"motor-tests","sha":"abc111","criterion_key":"correcao"}'
predecessor=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-predecessor.json"))["id"])')
create_goal /tmp/fio-dependency-dependent.json dep-app 'Aplicativo aguardando motor' "$project_app" uso "{\"type\":\"event\",\"event\":\"goal_dependency\",\"predecessor_goal_id\":\"$predecessor\",\"criterion_key\":\"correcao\"}" "$client_a" "$recipient_a"
dependent=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-dependent.json"))["id"])')
create_goal /tmp/fio-dependency-dependent-b.json dep-app-b 'Aplicativo cliente B aguardando motor' "$project_app" uso "{\"type\":\"event\",\"event\":\"goal_dependency\",\"predecessor_goal_id\":\"$predecessor\",\"criterion_key\":\"correcao\"}" "$client_b" "$recipient_b"
dependent_b=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-dependent-b.json"))["id"])')
create_goal /tmp/fio-dependency-stale.json dep-stale 'Aplicativo com escolha vencida' "$project_app" uso "{\"type\":\"event\",\"event\":\"goal_dependency\",\"predecessor_goal_id\":\"$predecessor\",\"criterion_key\":\"correcao\"}"
stale_dependent=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-stale.json"))["id"])')
create_goal /tmp/fio-dependency-stable.json dep-stable 'Aplicativo usando estável' "$project_app" uso "{\"type\":\"event\",\"event\":\"goal_dependency\",\"predecessor_goal_id\":\"$predecessor\",\"criterion_key\":\"correcao\"}"
stable_dependent=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-stable.json"))["id"])')
create_goal /tmp/fio-dependency-other.json dep-other 'Projeto alheio aguardando' "$project_other" uso "{\"type\":\"event\",\"event\":\"goal_dependency\",\"predecessor_goal_id\":\"$predecessor\",\"criterion_key\":\"correcao\"}"
other_goal=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-other.json"))["id"])')
create_goal /tmp/fio-dependency-hold.json dep-hold-ready 'Aplicativo pronto escolhendo esperar' "$project_app" uso '{}'
hold_dependent=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-hold.json"))["id"])')

dep_payload=$(python3 - "$predecessor" "$project_motor" <<'PY'
import json,sys
print(json.dumps({'predecessor_goal_id':sys.argv[1],'criterion_key':'correcao','fact_scope':{'signal_types':['github.check_run'],'project_ids':[sys.argv[2]]},'release_mode':'wait_fix'}))
PY
)
status=$(api_post "/v1/goals/$dependent/dependencies" "$dep_payload" /tmp/fio-dependency-created.json)
[[ "$status" == "201" ]]
python3 - "$predecessor" "$dependent" <<'PY'
import json,sys
row=json.load(open('/tmp/fio-dependency-created.json'))
assert row['predecessor_goal_id']==sys.argv[1], row
assert row['dependent_goal_id']==sys.argv[2], row
assert row['expected_revision']==1, row
assert row['release_condition']=={'result':'proven','revision':'exact'}, row
assert row['fact_scope']['signal_types']==['github.check_run'], row
assert row['revision_vector']['application_protocol']=='goal-dependency-v1', row
assert row['revision_vector']['applications']['predecessor'][0]['head_sha']=='head-motor-1', row
assert row['revision_vector']['applications']['dependent'][0]['head_sha']=='head-app-1', row
PY
status=$(api_post "/v1/goals/$dependent/dependencies" "$dep_payload" /tmp/fio-dependency-repeat.json)
[[ "$status" == "200" ]]
status=$(api_post "/v1/goals/$dependent_b/dependencies" "$dep_payload" /tmp/fio-dependency-created-b.json)
[[ "$status" == "201" ]]
status=$(api_post "/v1/goals/$hold_dependent/dependencies" "$dep_payload" /tmp/fio-dependency-hold-created.json)
[[ "$status" == "201" ]]
hold_after_create=$(db_at_workspace "SELECT state || ':' || version FROM goals WHERE id='$hold_dependent'")
[[ "$hold_after_create" == "waiting_event:2" ]]
hold_history=$(db_at_workspace "SELECT count(*) FROM goal_history WHERE goal_id='$hold_dependent' AND to_state='waiting_event'")
[[ "$hold_history" == "1" ]]
hold_choice_events=$(db_at_workspace "SELECT count(*) FROM dependency_events WHERE dependent_goal_id='$hold_dependent' AND event_type='waiting_for_fix'")
[[ "$hold_choice_events" == "1" ]]
conflict_payload=$(python3 - "$predecessor" "$project_motor" <<'PY'
import json,sys
print(json.dumps({'predecessor_goal_id':sys.argv[1],'criterion_key':'correcao','fact_scope':{'signal_types':['github.check_run'],'project_ids':[sys.argv[2]]},'release_mode':'use_stable'}))
PY
)
status=$(api_post "/v1/goals/$dependent/dependencies" "$conflict_payload" /tmp/fio-dependency-conflict.json)
[[ "$status" == "409" ]]
grep -q dependency_conflict /tmp/fio-dependency-conflict.json
self_payload=$(python3 - "$dependent" <<'PY'
import json,sys
print(json.dumps({'predecessor_goal_id':sys.argv[1],'criterion_key':'uso','fact_scope':{},'release_mode':'wait_fix'}))
PY
)
status=$(api_post "/v1/goals/$dependent/dependencies" "$self_payload" /tmp/fio-dependency-self.json)
[[ "$status" == "409" ]]
grep -q dependency_cycle /tmp/fio-dependency-self.json
reverse_payload=$(python3 - "$dependent" <<'PY'
import json,sys
print(json.dumps({'predecessor_goal_id':sys.argv[1],'criterion_key':'uso','fact_scope':{},'release_mode':'wait_fix'}))
PY
)
status=$(api_post "/v1/goals/$predecessor/dependencies" "$reverse_payload" /tmp/fio-dependency-cycle.json)
[[ "$status" == "409" ]]
grep -q dependency_cycle /tmp/fio-dependency-cycle.json
create_goal /tmp/fio-dependency-race-a.json dep-race-a 'Corrida A' "$project_app" uso '{}'
race_a=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-race-a.json"))["id"])')
create_goal /tmp/fio-dependency-race-b.json dep-race-b 'Corrida B' "$project_motor" uso '{}'
race_b=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-race-b.json"))["id"])')
race_ab=$(python3 - "$race_b" <<'PY'
import json,sys
print(json.dumps({'predecessor_goal_id':sys.argv[1],'criterion_key':'uso','fact_scope':{},'release_mode':'wait_fix'}))
PY
)
race_ba=$(python3 - "$race_a" <<'PY'
import json,sys
print(json.dumps({'predecessor_goal_id':sys.argv[1],'criterion_key':'uso','fact_scope':{},'release_mode':'wait_fix'}))
PY
)
curl -sS -o /tmp/fio-dependency-race-ab.json -w '%{http_code}' -X POST -H 'content-type: application/json' -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf" -d "$race_ab" "$base/v1/goals/$race_a/dependencies" >/tmp/fio-dependency-race-ab.status &
race_ab_pid=$!
curl -sS -o /tmp/fio-dependency-race-ba.json -w '%{http_code}' -X POST -H 'content-type: application/json' -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf" -d "$race_ba" "$base/v1/goals/$race_b/dependencies" >/tmp/fio-dependency-race-ba.status &
race_ba_pid=$!
wait "$race_ab_pid" "$race_ba_pid"
python3 - <<'PY'
statuses=sorted([open('/tmp/fio-dependency-race-ab.status').read(),open('/tmp/fio-dependency-race-ba.status').read()])
assert statuses==['201','409'], statuses
PY
race_edges=$(db_at_workspace "SELECT count(*) FROM dependencies WHERE (predecessor_goal_id='$race_a' AND dependent_goal_id='$race_b') OR (predecessor_goal_id='$race_b' AND dependent_goal_id='$race_a')")
[[ "$race_edges" == "1" ]]

bad_scope=$(python3 - "$predecessor" <<'PY'
import json,sys
print(json.dumps({'predecessor_goal_id':sys.argv[1],'criterion_key':'correcao','fact_scope':{'shell':'rm -rf /'},'release_mode':'wait_fix'}))
PY
)
status=$(api_post "/v1/goals/$stale_dependent/dependencies" "$bad_scope" /tmp/fio-dependency-bad-scope.json)
[[ "$status" == "400" ]]
missing_criterion=$(python3 - "$predecessor" <<'PY'
import json,sys
print(json.dumps({'predecessor_goal_id':sys.argv[1],'criterion_key':'inexistente','fact_scope':{},'release_mode':'wait_fix'}))
PY
)
status=$(api_post "/v1/goals/$stale_dependent/dependencies" "$missing_criterion" /tmp/fio-dependency-missing-criterion.json)
[[ "$status" == "409" ]]
status=$(api_post "/v1/goals/$stale_dependent/dependencies" "$dep_payload" /tmp/fio-dependency-stale-created.json)
[[ "$status" == "201" ]]
stable_payload=$(python3 - "$predecessor" "$project_motor" <<'PY'
import json,sys
print(json.dumps({'predecessor_goal_id':sys.argv[1],'criterion_key':'correcao','fact_scope':{'signal_types':['github.check_run'],'project_ids':[sys.argv[2]]},'release_mode':'use_stable'}))
PY
)
status=$(api_post "/v1/goals/$stable_dependent/dependencies" "$stable_payload" /tmp/fio-dependency-stable-created.json)
[[ "$status" == "201" ]]
stable_initial=$(db_at_workspace "SELECT state || ':' || version FROM goals WHERE id='$stable_dependent'")
[[ "$stable_initial" == "ready:2" ]]
choice_count=$(db_at_workspace "SELECT count(*) FROM dependency_events WHERE dependent_goal_id='$stable_dependent' AND event_type='choice_applied'")
[[ "$choice_count" == "1" ]]
db_at_workspace "UPDATE dependencies SET expected_revision=expected_revision+1 WHERE dependent_goal_id='$stale_dependent'" >/dev/null

payload='{"action":"completed","installation":{"id":991001},"repository":{"id":9101,"name":"motor","full_name":"octo-org/motor","default_branch":"main"},"check_run":{"name":"motor-tests","status":"completed","conclusion":"success","head_sha":"abc111","updated_at":"2026-01-03T00:10:00Z","details_url":"https://example.test/checks/motor"}}'
post_webhook dependency-check-success check_run "$payload"
dependent_state=''
for attempt in $(seq 1 30); do
  dependent_state=$(db_at_workspace "SELECT state || ':' || version FROM goals WHERE id='$dependent'")
  dependent_b_state=$(db_at_workspace "SELECT state || ':' || version FROM goals WHERE id='$dependent_b'")
  hold_state=$(db_at_workspace "SELECT state || ':' || version FROM goals WHERE id='$hold_dependent'")
  [[ "$dependent_state" == "ready:2" && "$dependent_b_state" == "ready:2" && "$hold_state" == "ready:3" ]] && break
  sleep 0.5
done
[[ "$dependent_state" == "ready:2" ]]
[[ "$dependent_b_state" == "ready:2" ]]
[[ "$hold_state" == "ready:3" ]]
kill -9 "$server_pid" >/dev/null 2>&1 || true
wait "$server_pid" >/dev/null 2>&1 || true
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_goal_dependency_test MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_goal_dependency_test FIO_BIND="$bind" FIO_AUTH_TEST_MODE=true FIO_GITHUB_TEST_MODE=true target/debug/fio-server >/tmp/fio-dependency-server-restart.log 2>&1 &
server_pid=$!
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-dependency-server-restart.log >&2; exit 1; fi
done
post_webhook dependency-check-success check_run "$payload"
sleep 1
predecessor_state=$(db_at_workspace "SELECT state FROM goals WHERE id='$predecessor'")
[[ "$predecessor_state" == "verifying" ]]
stale_state=$(db_at_workspace "SELECT state || ':' || version FROM goals WHERE id='$stale_dependent'")
[[ "$stale_state" == "waiting_event:1" ]]
other_state=$(db_at_workspace "SELECT state || ':' || version FROM goals WHERE id='$other_goal'")
[[ "$other_state" == "waiting_event:1" ]]
release_count=$(db_at_workspace "SELECT count(*) FROM dependency_events WHERE dependent_goal_id IN ('$dependent','$dependent_b','$hold_dependent') AND event_type='released'")
[[ "$release_count" == "3" ]]
client_a_count=$(db_at_workspace "SELECT count(*) FROM goal_clients WHERE goal_id='$dependent' AND client_id='$client_a' AND recipient_id='$recipient_a'")
client_b_count=$(db_at_workspace "SELECT count(*) FROM goal_clients WHERE goal_id='$dependent_b' AND client_id='$client_b' AND recipient_id='$recipient_b'")
cross_client_count=$(db_at_workspace "SELECT count(*) FROM goal_clients WHERE (goal_id='$dependent' AND client_id='$client_b') OR (goal_id='$dependent_b' AND client_id='$client_a')")
[[ "$client_a_count" == "1" && "$client_b_count" == "1" && "$cross_client_count" == "0" ]]
shared_effects=$(db_at_workspace "SELECT (SELECT count(*) FROM conversation_messages) + (SELECT count(*) FROM human_decisions) + (SELECT count(*) FROM tool_grants)")
[[ "$shared_effects" == "0" ]]
reject_count=$(db_at_workspace "SELECT count(*) FROM dependency_events WHERE dependent_goal_id='$stale_dependent' AND event_type='rejected'")
[[ "$reject_count" == "1" ]]
stable_final=$(db_at_workspace "SELECT state || ':' || version FROM goals WHERE id='$stable_dependent'")
[[ "$stable_final" == "ready:2" ]]
correction_count=$(db_at_workspace "SELECT count(*) FROM dependency_events WHERE dependent_goal_id='$stable_dependent' AND event_type='correction_registered'")
[[ "$correction_count" == "1" ]]
other_events=$(db_at_workspace "SELECT count(*) FROM dependency_events WHERE dependent_goal_id='$other_goal'")
[[ "$other_events" == "0" ]]
history_count=$(db_at_workspace "SELECT count(*) FROM goal_history WHERE goal_id='$dependent' AND to_state='ready'")
[[ "$history_count" == "1" ]]
model_calls=$(db_at_workspace "SELECT count(*) FROM model_invocations WHERE goal_id IN ('$dependent','$stale_dependent','$other_goal')")
[[ "$model_calls" == "0" ]]
status=$(api_get "/v1/goals/$dependent/dependencies" /tmp/fio-dependency-list.json)
[[ "$status" == "200" ]]
python3 - "$dependent" <<'PY'
import json,sys
body=json.load(open('/tmp/fio-dependency-list.json'))
assert len(body['dependencies'])==1, body
assert body['dependencies'][0]['dependent_goal_id']==sys.argv[1], body
released=[event for event in body['events'] if event['event_type']=='released']
assert len(released)==1, body
assert released[0]['payload']['model_invocations']==0, released
assert released[0]['payload']['revision_vector']['service_revision'], released
PY

create_goal /tmp/fio-dependency-revoked-predecessor.json dep-revoked-predecessor 'Motor com acesso revogado' "$project_motor" correcao '{"type":"event","event":"github.check_run","project_id":"11111111-1111-1111-1111-111111111111","check_name":"motor-tests","sha":"def222","criterion_key":"correcao"}'
revoked_predecessor=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-revoked-predecessor.json"))["id"])')
create_goal /tmp/fio-dependency-revoked-dependent.json dep-revoked-dependent 'Aplicativo com acesso revogado' "$project_app" uso "{\"type\":\"event\",\"event\":\"goal_dependency\",\"predecessor_goal_id\":\"$revoked_predecessor\",\"criterion_key\":\"correcao\"}"
revoked_dependent=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-revoked-dependent.json"))["id"])')
create_goal /tmp/fio-dependency-safe-predecessor.json dep-safe-predecessor 'Aplicativo base independente' "$project_app" uso '{"type":"event","event":"github.check_run","project_id":"22222222-2222-2222-2222-222222222222","check_name":"app-tests","sha":"aaa222","criterion_key":"uso"}'
safe_predecessor=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-safe-predecessor.json"))["id"])')
create_goal /tmp/fio-dependency-safe-dependent.json dep-safe-dependent 'Aplicativo independente aguardando' "$project_app" uso "{\"type\":\"event\",\"event\":\"goal_dependency\",\"predecessor_goal_id\":\"$safe_predecessor\",\"criterion_key\":\"uso\"}"
safe_dependent=$(python3 -c 'import json; print(json.load(open("/tmp/fio-dependency-safe-dependent.json"))["id"])')
safe_payload=$(python3 - "$safe_predecessor" "$project_app" <<'PY'
import json,sys
print(json.dumps({'predecessor_goal_id':sys.argv[1],'criterion_key':'uso','fact_scope':{'signal_types':['github.check_run'],'project_ids':[sys.argv[2]]},'release_mode':'wait_fix'}))
PY
)
status=$(api_post "/v1/goals/$safe_dependent/dependencies" "$safe_payload" /tmp/fio-dependency-safe-created.json)
[[ "$status" == "201" ]]

revoked_payload=$(python3 - "$revoked_predecessor" "$project_motor" <<'PY'
import json,sys
print(json.dumps({'predecessor_goal_id':sys.argv[1],'criterion_key':'correcao','fact_scope':{'signal_types':['github.check_run'],'project_ids':[sys.argv[2]]},'release_mode':'wait_fix'}))
PY
)
status=$(api_post "/v1/goals/$revoked_dependent/dependencies" "$revoked_payload" /tmp/fio-dependency-revoked-created.json)
[[ "$status" == "201" ]]
remove_payload='{"action":"removed","installation":{"id":991001},"repositories_removed":[{"id":9103,"name":"alheio","full_name":"octo-org/alheio","default_branch":"main"},{"id":9101,"name":"motor","full_name":"octo-org/motor","default_branch":"main"}]}'
post_webhook dependency-repository-removed installation_repositories "$remove_payload"
removed_status=''
for attempt in $(seq 1 30); do
  removed_status=$(db_at_workspace "SELECT status || ':' || version FROM dependencies WHERE dependent_goal_id='$revoked_dependent'")
  [[ "$removed_status" == "removed:2" ]] && break
  sleep 0.5
done
[[ "$removed_status" == "removed:2" ]]
removed_events=$(db_at_workspace "SELECT count(*) FROM dependency_events WHERE dependent_goal_id='$revoked_dependent' AND event_type='removed'")
[[ "$removed_events" == "1" ]]
post_webhook dependency-repository-removed installation_repositories "$remove_payload"
sleep 1
removed_events=$(db_at_workspace "SELECT count(*) FROM dependency_events WHERE dependent_goal_id='$revoked_dependent' AND event_type='removed'")
[[ "$removed_events" == "1" ]]
revoked_check='{"action":"completed","installation":{"id":991001},"repository":{"id":9101,"name":"motor","full_name":"octo-org/motor","default_branch":"main"},"check_run":{"name":"motor-tests","status":"completed","conclusion":"success","head_sha":"def222","updated_at":"2026-01-03T00:20:00Z","details_url":"https://example.test/checks/motor-revogado"}}'
post_webhook dependency-check-after-revoke check_run "$revoked_check"
sleep 1
revoked_state=$(db_at_workspace "SELECT state || ':' || version FROM goals WHERE id='$revoked_dependent'")
[[ "$revoked_state" == "waiting_event:1" ]]
revoked_releases=$(db_at_workspace "SELECT count(*) FROM dependency_events WHERE dependent_goal_id='$revoked_dependent' AND event_type='released'")
[[ "$revoked_releases" == "0" ]]
active_count=$(db_at_workspace "SELECT count(*) FROM dependencies WHERE dependent_goal_id='$safe_dependent' AND status='active'")
[[ "$active_count" == "1" ]]
removed_original=$(db_at_workspace "SELECT status FROM dependencies WHERE dependent_goal_id='$dependent'")
[[ "$removed_original" == "removed" ]]
original_state=$(db_at_workspace "SELECT state || ':' || version FROM goals WHERE id='$dependent'")
[[ "$original_state" == "ready:2" ]]
status=$(api_get "/v1/goals/$revoked_dependent/dependencies" /tmp/fio-dependency-revoked-list.json)
[[ "$status" == "200" ]]
python3 - <<'PY'
import json
body=json.load(open('/tmp/fio-dependency-revoked-list.json'))
assert body['dependencies'][0]['status']=='removed', body
assert any(event['event_type']=='removed' for event in body['events']), body
assert not any(event['event_type']=='released' for event in body['events']), body
PY

login test-github-user-other
other_session="$session_cookie"
code=$(curl -sS -o /tmp/fio-dependency-other-workspace.json -w '%{http_code}' -H "Cookie: fio_session=$other_session" "$base/v1/goals/$dependent/dependencies")
[[ "$code" == "404" || "$code" == "200" ]]
if [[ "$code" == "200" ]]; then
  python3 - <<'PY'
import json
body=json.load(open('/tmp/fio-dependency-other-workspace.json'))
assert body['dependencies']==[], body
assert body['events']==[], body
PY
fi

echo "dependências F20 validadas: vínculo versionado com escopo/condição/vetor, idempotência, conflito, ciclo/self inclusive em corrida e escopo inválido, prova compatível acordando três dependentes elegíveis sem transferência, revisão vencida recusada, caminho wait_fix colocando objetivo pronto em espera e caminho use_stable preservando versão e registrando correção, queda abrupta/reinício com evento repetido deduplicado, remoção por acesso revogado sem retomada posterior, projeto alheio inalterado e isolamento"
