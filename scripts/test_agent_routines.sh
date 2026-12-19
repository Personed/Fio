#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_agent_routine_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_agent_routine_test;
CREATE DATABASE fio_agent_routine_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4117
base="http://${bind}"
server_pid=""
start_server() {
  DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_agent_routine_test \
  MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_agent_routine_test \
  FIO_BIND="$bind" \
  FIO_AUTH_TEST_MODE=true \
  FIO_GITHUB_TEST_MODE=true \
  target/debug/fio-server >/tmp/fio-routine-server.log 2>&1 &
  server_pid=$!
  local ok=0
  for attempt in $(seq 1 150); do
    if curl -fsS "$base/health/ready" >/dev/null 2>&1; then ok=1; break; fi
    sleep 0.2
  done
  if [[ "$ok" != 1 ]]; then cat /tmp/fio-routine-server.log >&2; exit 1; fi
}
stop_server() {
  if [[ -n "$server_pid" ]]; then kill "$server_pid" >/dev/null 2>&1 || true; wait "$server_pid" >/dev/null 2>&1 || true; server_pid=""; fi
}
trap stop_server EXIT
start_server

header_value() { tr -d '\r' < "$1" | sed -n "s/^$2: //p" | head -1; }
login() {
  local code="$1" prefix="$2"
  curl -sS -D "/tmp/fio-routine-${prefix}-start-headers" -o /dev/null "$base/v1/auth/github/start"
  local location state
  location=$(header_value "/tmp/fio-routine-${prefix}-start-headers" location)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-fA-F-]\+\).*/\1/p')
  [[ -n "$state" ]]
  curl -sS -D "/tmp/fio-routine-${prefix}-headers" -o /dev/null \
    -H "Cookie: fio_auth_state=$state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  eval "${prefix}_session=$(tr -d '\r' < "/tmp/fio-routine-${prefix}-headers" | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)"
  eval "${prefix}_csrf=$(tr -d '\r' < "/tmp/fio-routine-${prefix}-headers" | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)"
}
api() {
  local method="$1" path="$2" payload="$3" out="$4"
  curl -sS -o "$out" -w '%{http_code}' \
    -X "$method" -H 'content-type: application/json' \
    -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf" \
    ${payload:+-d "$payload"} "$base$path"
}
api_get() {
  local path="$1" out="$2"
  curl -sS -o "$out" -w '%{http_code}' -H "Cookie: fio_session=$owner_session" "$base$path"
}
api_other_get() {
  local path="$1" out="$2"
  curl -sS -o "$out" -w '%{http_code}' -H "Cookie: fio_session=$other_session" "$base$path"
}
post_webhook() {
  local delivery="$1" event="$2" payload="$3" status
  status=$(curl -sS -o /tmp/fio-routine-webhook-response -w '%{http_code}' -X POST \
    -H 'content-type: application/json' \
    -H "x-github-delivery: $delivery" \
    -H "x-github-event: $event" \
    --data "$payload" \
    "$base/v1/webhooks/github")
  [[ "$status" == "202" ]]
}
db_at_workspace() {
  PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_agent_routine_test -v ON_ERROR_STOP=1 -Atc \
    "SELECT set_config('app.workspace_id', '$workspace', false), set_config('app.user_id', '$user', false); $1" | tail -1
}
json_field() { python3 - "$1" "$2" <<'PY'
import json,sys
value=json.load(open(sys.argv[1]))
for part in sys.argv[2].split('.'):
    value=value[int(part)] if part.isdigit() else value[part]
print('' if value is None else value)
PY
}

login test-github-user owner
curl -sS -o /tmp/fio-routine-session.json -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field /tmp/fio-routine-session.json workspace_id)
user=$(json_field /tmp/fio-routine-session.json user_id)
login test-github-user-other other

installation=dddddddd-dddd-dddd-dddd-dddddddddddd
project_a=11111111-1111-1111-1111-111111111111
project_b=22222222-2222-2222-2222-222222222222
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_agent_routine_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', '992001', 'active');
INSERT INTO installation_provider_index (provider, external_id, workspace_id, installation_id)
VALUES ('github', '992001', '$workspace', '$installation');
INSERT INTO installation_repositories (workspace_id, installation_id, external_id, owner_login, name, full_name, default_branch)
VALUES
 ('$workspace', '$installation', '9201', 'octo-org', 'alpha', 'octo-org/alpha', 'main'),
 ('$workspace', '$installation', '9202', 'octo-org', 'beta', 'octo-org/beta', 'main');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status, head_sha)
VALUES
 ('$workspace', '$project_a', '$installation', '9201', 'octo-org/alpha', 'ready', 'active', 'head-alpha-1'),
 ('$workspace', '$project_b', '$installation', '9202', 'octo-org/beta', 'ready', 'active', 'head-beta-1');
COMMIT;
SQL

create_goal() {
  local outfile="$1" idem="$2" title="$3" project="$4" priority="$5"
  python3 - "$idem" "$title" "$project" "$priority" <<'PY' >/tmp/fio-routine-goal-payload.json
import json,sys
print(json.dumps({
 'idempotency_key':sys.argv[1], 'title':sys.argv[2], 'action':'acompanhar rotina sintética',
 'success_condition':'notificação única e retomada sem modelo', 'project_id':sys.argv[3],
 'priority':int(sys.argv[4]), 'budget_amount':5, 'budget_currency':'USD',
 'criteria':[{'key':'rotina','description':'critério sintético de rotina','required':True,'expected_proof':{'kind':'check'},'review_policy':'standard'}]
}))
PY
  local status
  status=$(api POST "/v1/goals" "$(cat /tmp/fio-routine-goal-payload.json)" "$outfile")
  [[ "$status" == "201" ]]
}
create_waiting_goal() {
  local outfile="$1" idem="$2" title="$3" project="$4"
  python3 - "$idem" "$title" "$project" <<'PY' >/tmp/fio-routine-goal-payload.json
import json,sys
print(json.dumps({
 'idempotency_key':sys.argv[1], 'title':sys.argv[2], 'action':'acompanhar rotina sintética',
 'success_condition':'notificação única e retomada sem modelo', 'project_id':sys.argv[3],
 'priority':45, 'budget_amount':5, 'budget_currency':'USD',
 'wait_condition':{'type':'event','event':'third-party-review'},
 'criteria':[{'key':'rotina','description':'critério sintético de rotina','required':True,'expected_proof':{'kind':'check'},'review_policy':'standard'}]
}))
PY
  local status
  status=$(api POST "/v1/goals" "$(cat /tmp/fio-routine-goal-payload.json)" "$outfile")
  [[ "$status" == "201" ]]
}
create_client_goal() {
  local outfile="$1" idem="$2" title="$3" project="$4" client="$5" recipient="$6" wait_json="${7:-}"
  python3 - "$idem" "$title" "$project" "$client" "$recipient" "$wait_json" <<'PY' >/tmp/fio-routine-goal-payload.json
import json,sys
payload={
 'idempotency_key':sys.argv[1], 'title':sys.argv[2], 'action':'comunicar retorno sintético',
 'success_condition':'decisão de envio registrada sem envio externo', 'project_id':sys.argv[3],
 'priority':42, 'budget_amount':5, 'budget_currency':'USD',
 'request_text':'Cliente pediu retorno sobre a rotina sintética.','expected_outcome':'Resposta de teste preparada sem envio externo.','request_origin':'manual_paste',
 'clients':[{'client_id':sys.argv[4],'recipient_id':sys.argv[5],'role':'primary'}],
 'criteria':[{'key':'envio','description':'retorno de teste preparado','required':True,'expected_proof':{'kind':'message'},'review_policy':'standard'}]
}
if sys.argv[6]: payload['wait_condition']=json.loads(sys.argv[6])
print(json.dumps(payload))
PY
  local status
  status=$(api POST "/v1/goals" "$(cat /tmp/fio-routine-goal-payload.json)" "$outfile")
  [[ "$status" == "201" ]]
}
create_dependency_goal() {
  local outfile="$1" idem="$2" title="$3" project="$4" criterion="$5" wait_json="$6"
  python3 - "$idem" "$title" "$project" "$criterion" "$wait_json" <<'PY' >/tmp/fio-routine-goal-payload.json
import json,sys
payload={
 'idempotency_key':sys.argv[1], 'title':sys.argv[2], 'action':'acompanhar dependência sintética',
 'success_condition':'retomar somente quando a prova compatível chegar', 'project_id':sys.argv[3],
 'priority':43, 'budget_amount':5, 'budget_currency':'USD',
 'criteria':[{'key':sys.argv[4],'description':'critério sintético de dependência','required':True,'expected_proof':{'kind':'check'},'review_policy':'standard'}]
}
wait=json.loads(sys.argv[5])
if wait: payload['wait_condition']=wait
print(json.dumps(payload))
PY
  local status
  status=$(api POST "/v1/goals" "$(cat /tmp/fio-routine-goal-payload.json)" "$outfile")
  [[ "$status" == "201" ]]
}
create_goal /tmp/fio-routine-goal-a1.json rotina-a1 'Alpha primeiro' "$project_a" 50
create_goal /tmp/fio-routine-goal-a2.json rotina-a2 'Alpha segundo' "$project_a" 50
create_goal /tmp/fio-routine-goal-b1.json rotina-b1 'Beta independente' "$project_b" 50
create_goal /tmp/fio-routine-goal-wait.json rotina-wait 'Beta bloqueado por dependência' "$project_b" 100
goal_a1=$(json_field /tmp/fio-routine-goal-a1.json id)
goal_a2=$(json_field /tmp/fio-routine-goal-a2.json id)
goal_b1=$(json_field /tmp/fio-routine-goal-b1.json id)
goal_wait=$(json_field /tmp/fio-routine-goal-wait.json id)
db_at_workspace "UPDATE goals SET due_at=now()+interval '2 hours' WHERE id='$goal_a2'; UPDATE goals SET due_at=now()+interval '8 hours', created_at=now()-interval '2 days' WHERE id='$goal_a1'; INSERT INTO dependencies (workspace_id, predecessor_goal_id, dependent_goal_id, criterion_key, expected_revision, fact_scope, created_by_user_id) VALUES ('$workspace','$goal_b1','$goal_wait','correcao',1,'{\"signal_types\":[\"github.check_run\"]}','$user');" >/dev/null

status=$(api_get /v1/goals/prioritized /tmp/fio-routine-prioritized.json)
[[ "$status" == "200" ]]
python3 - "$goal_a2" "$goal_b1" "$goal_a1" "$goal_wait" <<'PY'
import json,sys
body=json.load(open('/tmp/fio-routine-prioritized.json'))
ids=[row['goal_id'] for row in body['goals']]
expected=list(sys.argv[1:5])
assert ids[:4] == expected, (ids, expected, body)
blocked=[row for row in body['goals'] if row['goal_id']==sys.argv[4]][0]
assert blocked['dependency_blocked'] is True and blocked['eligible'] is False
assert all('project_fairness' in row['reasons'] for row in body['goals'])
assert body['simultaneous_limit'] == 2
PY

pref_payload='{"timezone":"UTC","quiet_start_local":null,"quiet_end_local":null,"summary_local_time":"09:00","simultaneous_limit":2,"pause_all":false}'
status=$(api PUT /v1/notification-preferences "$pref_payload" /tmp/fio-routine-pref.json)
[[ "$status" == "200" ]]

python3 - "$workspace" "$user" "$goal_a1" "$goal_b1" "$goal_a2" <<'PY' >/tmp/fio-routine-plan-fixture.sql
import sys,uuid
workspace,user,goal_a1,goal_b1,goal_a2=sys.argv[1:6]
print('BEGIN;')
print(f"SELECT set_config('app.workspace_id', '{workspace}', true), set_config('app.user_id', '{user}', true);")
print(f"INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency) VALUES ('{workspace}', '2026-01-01', '2026-02-01', 1000, 'USD');")

def fixture(goal,label,status):
    base=uuid.uuid5(uuid.NAMESPACE_URL, 'fio-routine-plan-'+label)
    def uid(part): return str(uuid.uuid5(base, part))
    job,reservation,model,plan,step=map(uid,['job','reservation','model','plan','step'])
    activated=', now()' if status=='active' else ', NULL'
    print(f"INSERT INTO jobs (workspace_id, id, kind, dedupe_key, payload) VALUES ('{workspace}', '{job}', 'agent.model_inference', '{label}', '{{}}');")
    print(f"INSERT INTO job_queue_index (workspace_id, id, kind, state, priority, run_at_unix, max_attempts) VALUES ('{workspace}', '{job}', 'agent.model_inference', 'done', 100, 1, 1);")
    print(f"INSERT INTO cost_reservations (workspace_id, id, goal_id, period_start, operation_kind, operation_key, worst_case_amount, currency, state, reason, created_by_user_id) VALUES ('{workspace}', '{reservation}', '{goal}', '2026-01-01', 'model', '{label}', 1, 'USD', 'settled', 'plano sintético de simultaneidade', '{user}');")
    print(f"INSERT INTO model_invocations (workspace_id, id, goal_id, job_id, reservation_id, operation_key, selected_model, provider, price_version, status, currency, created_by_user_id, finished_at, goal_version, goal_revision) VALUES ('{workspace}', '{model}', '{goal}', '{job}', '{reservation}', '{label}', 'modelo-teste-v1', 'deterministic-test', 'teste-v1', 'failed', 'USD', '{user}', now(), 1, 1);")
    print(f"INSERT INTO goal_plans (workspace_id, id, goal_id, model_invocation_id, goal_version, goal_revision, idempotency_key, revision, status, schema_version, intent, extraction, questions, plan, cursor, activation_notes, max_duration_ms, max_repetitions, created_by_user_id, activated_at) VALUES ('{workspace}', '{plan}', '{goal}', '{model}', 1, 1, '{label}', 1, '{status}', 1, 'validar limite simultâneo', '{{}}', '[]', '{{}}', '{{}}', '{{}}', 3600000, 3, '{user}'{activated});")
    print(f"INSERT INTO goal_plan_steps (workspace_id, id, plan_id, seq, step_key, action, target, status) VALUES ('{workspace}', '{step}', '{plan}', 1, 'observar', 'observe', 'projeto', 'pending');")

fixture(goal_a1,'limite-ativo-a','active')
fixture(goal_b1,'limite-ativo-b','active')
fixture(goal_a2,'limite-rascunho','draft')
print('COMMIT;')
PY
draft_plan=$(python3 - <<'PY'
import uuid
base=uuid.uuid5(uuid.NAMESPACE_URL, 'fio-routine-plan-limite-rascunho')
print(uuid.uuid5(base, 'plan'))
PY
)
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_agent_routine_test -v ON_ERROR_STOP=1 -f /tmp/fio-routine-plan-fixture.sql >/dev/null
status=$(api POST "/v1/goal-plans/$draft_plan/activate" '{"expected_revision":1}' /tmp/fio-routine-limit-activation.json)
[[ "$status" == "409" ]]
grep -q simultaneous_limit_reached /tmp/fio-routine-limit-activation.json
status=$(api_get /v1/goals/prioritized /tmp/fio-routine-prioritized-full.json)
[[ "$status" == "200" ]]
python3 - <<'PY'
import json
body=json.load(open('/tmp/fio-routine-prioritized-full.json'))
assert body['active_plans'] == 2, body
assert body['available_slots'] == 0, body
assert all(not row['within_simultaneous_limit'] for row in body['goals'] if row['eligible']), body
PY

status=$(api POST /v1/agent-routines '{"routine_key":"resumo-projetos","kind":"project_summary","schedule_kind":"local_time","local_time":"09:00","timezone":"UTC"}' /tmp/fio-routine-created.json)
[[ "$status" == "201" ]]
routine_id=$(json_field /tmp/fio-routine-created.json id)
[[ "$(json_field /tmp/fio-routine-created.json current_job_id)" != "" ]]
[[ "$(json_field /tmp/fio-routine-created.json event_key)" == "" ]]
status=$(api POST /v1/agent-routines '{"routine_key":"resumo-projetos","kind":"project_summary","schedule_kind":"local_time","local_time":"09:00","timezone":"UTC"}' /tmp/fio-routine-repeat.json)
[[ "$status" == "200" ]]
status=$(api POST /v1/agent-routines '{"routine_key":"resumo-projetos","kind":"client_followup","schedule_kind":"local_time","local_time":"09:00","timezone":"UTC"}' /tmp/fio-routine-conflict.json)
[[ "$status" == "409" ]]
concurrent_payload='{"routine_key":"rotina-concorrencia","kind":"project_summary","schedule_kind":"local_time","local_time":"09:00","timezone":"UTC"}'
curl -sS -o /tmp/fio-routine-conc-a.json -w '%{http_code}' -X POST -H 'content-type: application/json' -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf" -d "$concurrent_payload" "$base/v1/agent-routines" >/tmp/fio-routine-conc-a.status &
conc_a_pid=$!
curl -sS -o /tmp/fio-routine-conc-b.json -w '%{http_code}' -X POST -H 'content-type: application/json' -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf" -d "$concurrent_payload" "$base/v1/agent-routines" >/tmp/fio-routine-conc-b.status &
conc_b_pid=$!
wait "$conc_a_pid" "$conc_b_pid"
python3 - <<'PY'
statuses=sorted([open('/tmp/fio-routine-conc-a.status').read(),open('/tmp/fio-routine-conc-b.status').read()])
assert statuses == ['200','201'], statuses
PY
[[ "$(db_at_workspace "SELECT count(*) FROM agent_routines WHERE routine_key='rotina-concorrencia'")" == "1" ]]
[[ "$(db_at_workspace "SELECT count(*) FROM jobs j JOIN agent_routines r ON r.workspace_id=j.workspace_id AND r.current_job_id=j.id WHERE r.routine_key='rotina-concorrencia'")" == "1" ]]

force_due() {
  local target_routine="${1:-$routine_id}"
  db_at_workspace "UPDATE job_queue_index SET run_at_unix=1 WHERE id=(SELECT current_job_id FROM agent_routines WHERE id='$target_routine') AND state='pending';" >/dev/null
}
notification_count() { db_at_workspace "SELECT count(*) FROM agent_notifications"; }
wait_notification_at_least() {
  local expected="$1" count=0
  for attempt in $(seq 1 60); do
    count=$(notification_count)
    [[ "$count" =~ ^[0-9]+$ ]] || count=0
    (( count >= expected )) && return 0
    sleep 0.2
  done
  echo "notificações insuficientes: $count < $expected" >&2
  cat /tmp/fio-routine-server.log >&2
  return 1
}

# Rotinas locais específicas para pendência de terceiros e retorno devido.
create_waiting_goal /tmp/fio-routine-third-party-goal.json rotina-terceiros-local 'Aguardando parecer externo' "$project_b"
third_party_goal=$(json_field /tmp/fio-routine-third-party-goal.json id)
[[ "$(db_at_workspace "SELECT state FROM goals WHERE id='$third_party_goal'")" == "waiting_event" ]]
db_at_workspace "UPDATE goals SET created_at=now()-interval '13 hours' WHERE id='$third_party_goal';" >/dev/null
follow_client_payload=$(python3 - <<'PY'
import json
print(json.dumps({'idempotency_key':'cliente-followup-local','external_ref':'cliente-followup-local','display_name':'Cliente Retorno Local','contact_name':'Contato Retorno','contact_email':'contato.retorno@example.test'}))
PY
)
status=$(api POST /v1/clients "$follow_client_payload" /tmp/fio-routine-follow-client.json)
[[ "$status" == "201" ]]
follow_client=$(json_field /tmp/fio-routine-follow-client.json id)
follow_recipient=$(json_field /tmp/fio-routine-follow-client.json contact.id)
create_client_goal /tmp/fio-routine-follow-goal.json rotina-follow-local 'Retorno devido ao cliente' "$project_a" "$follow_client" "$follow_recipient" '{"type":"event","event":"client-external-review"}'
follow_goal=$(json_field /tmp/fio-routine-follow-goal.json id)
[[ "$(db_at_workspace "SELECT state FROM goals WHERE id='$follow_goal'")" == "waiting_event" ]]
status=$(api POST /v1/agent-routines '{"routine_key":"terceiros-locais","kind":"pending_third_party","schedule_kind":"local_time","local_time":"09:00","timezone":"UTC"}' /tmp/fio-routine-third-party-created.json)
[[ "$status" == "201" ]]
third_party_routine_id=$(json_field /tmp/fio-routine-third-party-created.json id)
status=$(api POST /v1/agent-routines '{"routine_key":"retornos-locais","kind":"client_followup","schedule_kind":"local_time","local_time":"09:00","timezone":"UTC"}' /tmp/fio-routine-followup-created.json)
[[ "$status" == "201" ]]
followup_routine_id=$(json_field /tmp/fio-routine-followup-created.json id)

model_baseline=$(db_at_workspace "SELECT count(*) FROM model_invocations")
force_due
force_due "$third_party_routine_id"
force_due "$followup_routine_id"
wait_notification_at_least 1
for attempt in $(seq 1 60); do
  stale_count=$(db_at_workspace "SELECT count(*) FROM agent_notifications WHERE kind='stale_source' AND payload->>'goal_id'='$third_party_goal'")
  follow_count=$(db_at_workspace "SELECT count(*) FROM agent_notifications WHERE kind='client_followup' AND payload->>'goal_id'='$follow_goal' AND payload->>'client_id'='$follow_client'")
  [[ "$stale_count" == "1" && "$follow_count" == "1" ]] && break
  sleep 0.2
done
[[ "$stale_count" == "1" ]]
[[ "$follow_count" == "1" ]]
first_count=$(notification_count)
status=$(api_get /v1/agent-notifications /tmp/fio-routine-notifications.json)
[[ "$status" == "200" ]]
python3 - <<'PY'
import json
body=json.load(open('/tmp/fio-routine-notifications.json'))
assert body['notifications'], body
assert all(row['payload'].get('model_invocations') == 0 for row in body['notifications'])
summary=next(row for row in body['notifications'] if row['kind']=='project_summary')
assert summary['payload']['projects'] == 2, summary
assert summary['payload']['active_goals'] >= 4, summary
assert any(row['kind'] == 'deadline_risk' for row in body['notifications'])
assert any(row['kind'] == 'stale_source' for row in body['notifications'])
assert any(row['kind'] == 'client_followup' for row in body['notifications'])
PY
[[ "$(db_at_workspace "SELECT count(*) FROM model_invocations")" == "$model_baseline" ]]

force_due
force_due "$third_party_routine_id"
force_due "$followup_routine_id"
sleep 2
second_count=$(notification_count)
[[ "$second_count" == "$first_count" ]]
[[ "$(db_at_workspace "SELECT count(*) FROM agent_notifications WHERE kind='stale_source' AND payload->>'goal_id'='$third_party_goal'")" == "1" ]]
[[ "$(db_at_workspace "SELECT count(*) FROM agent_notifications WHERE kind='client_followup' AND payload->>'goal_id'='$follow_goal' AND payload->>'client_id'='$follow_client'")" == "1" ]]

quiet_payload=$(python3 - <<'PY'
import json
from datetime import datetime, timedelta, timezone
now=datetime.now(timezone.utc)
print(json.dumps({
 'timezone':'UTC',
 'quiet_start_local':(now-timedelta(hours=1)).strftime('%H:%M'),
 'quiet_end_local':(now+timedelta(hours=1)).strftime('%H:%M'),
 'summary_local_time':'09:00','simultaneous_limit':2,'pause_all':False
}))
PY
)
status=$(api PUT /v1/notification-preferences "$quiet_payload" /tmp/fio-routine-quiet.json)
[[ "$status" == "200" ]]
force_due
sleep 2
[[ "$(notification_count)" == "$first_count" ]]
quiet_next=$(db_at_workspace "SELECT extract(epoch from next_run_at)::bigint FROM agent_routines WHERE id='$routine_id'")
now_unix=$(date +%s)
(( quiet_next > now_unix + 30 ))

status=$(api PUT /v1/notification-preferences "$pref_payload" /tmp/fio-routine-pref-restore.json)
[[ "$status" == "200" ]]
status=$(api_get /v1/agent-routines /tmp/fio-routine-list.json)
[[ "$status" == "200" ]]
version=$(python3 - "$routine_id" <<'PY'
import json,sys
body=json.load(open('/tmp/fio-routine-list.json'))
print(next(row['version'] for row in body['routines'] if row['id']==sys.argv[1]))
PY
)
silence=$(python3 - <<'PY'
from datetime import datetime,timedelta,timezone
print((datetime.now(timezone.utc)+timedelta(minutes=10)).isoformat().replace('+00:00','Z'))
PY
)
patch_payload=$(python3 - "$version" "$silence" <<'PY'
import json,sys
print(json.dumps({'expected_version':int(sys.argv[1]),'action':'silence','silent_until':sys.argv[2]}))
PY
)
status=$(api PATCH "/v1/agent-routines/$routine_id" "$patch_payload" /tmp/fio-routine-silence.json)
[[ "$status" == "200" ]]
python3 - "$silence" <<'PY'
import json,sys
from datetime import datetime,timezone
body=json.load(open('/tmp/fio-routine-silence.json'))
assert body['silent_until'] is not None
next_run=datetime.fromisoformat(body['next_run_at'].replace('Z','+00:00'))
silence=datetime.fromisoformat(sys.argv[1].replace('Z','+00:00'))
assert next_run >= silence
PY
version=$(json_field /tmp/fio-routine-silence.json version)
status=$(api PATCH "/v1/agent-routines/$routine_id" "{\"expected_version\":$version,\"action\":\"resume\"}" /tmp/fio-routine-resume.json)
[[ "$status" == "200" ]]
version=$(json_field /tmp/fio-routine-resume.json version)
status=$(api PATCH "/v1/agent-routines/$routine_id" "{\"expected_version\":$version,\"action\":\"pause\"}" /tmp/fio-routine-pause.json)
[[ "$status" == "200" ]]
[[ "$(json_field /tmp/fio-routine-pause.json paused)" == "True" ]]
sleep 1
[[ "$(notification_count)" == "$first_count" ]]
version=$(json_field /tmp/fio-routine-pause.json version)
status=$(api PATCH "/v1/agent-routines/$routine_id" "{\"expected_version\":$version,\"action\":\"resume\",\"timezone\":\"America/Sao_Paulo\",\"local_time\":\"08:30\"}" /tmp/fio-routine-timezone.json)
[[ "$status" == "200" ]]
[[ "$(json_field /tmp/fio-routine-timezone.json timezone)" == "America/Sao_Paulo" ]]

summary_active_before=$(db_at_workspace "SELECT (payload->>'active_goals')::int FROM agent_notifications WHERE kind='project_summary' ORDER BY created_at DESC LIMIT 1")
create_goal /tmp/fio-routine-goal-change.json rotina-change 'Mudança relevante' "$project_b" 80
before_change=$(notification_count)
force_due
for attempt in $(seq 1 60); do
  count=$(notification_count)
  (( count > before_change )) && break
  sleep 0.2
done
count=$(notification_count)
(( count > before_change ))
summary_active_after=$(db_at_workspace "SELECT (payload->>'active_goals')::int FROM agent_notifications WHERE kind='project_summary' ORDER BY created_at DESC LIMIT 1")
[[ "$summary_active_after" == "$((summary_active_before + 1))" ]]

stop_server
db_at_workspace "UPDATE job_queue_index SET run_at_unix=1 WHERE id=(SELECT current_job_id FROM agent_routines WHERE id='$routine_id') AND state='pending';" >/dev/null
start_server
sleep 2
after_restart=$(notification_count)
[[ "$after_restart" == "$count" ]]

pause_all_payload=$(python3 - <<'PY'
import json
print(json.dumps({'timezone':'UTC','quiet_start_local':None,'quiet_end_local':None,'summary_local_time':'09:00','simultaneous_limit':2,'pause_all':True}))
PY
)
status=$(api PUT /v1/notification-preferences "$pause_all_payload" /tmp/fio-routine-pause-all.json)
[[ "$status" == "200" ]]
[[ "$(db_at_workspace "SELECT count(*) FROM agent_routines WHERE id='$routine_id' AND current_job_id IS NULL")" == "1" ]]
status=$(api PUT /v1/notification-preferences "$pref_payload" /tmp/fio-routine-unpause-all.json)
[[ "$status" == "200" ]]
[[ "$(db_at_workspace "SELECT count(*) FROM agent_routines WHERE id='$routine_id' AND current_job_id IS NOT NULL")" == "1" ]]

status=$(api POST /v1/agent-routines '{"routine_key":"evento-invalido","kind":"project_summary","schedule_kind":"event","event_key":"evento_inventado","timezone":"UTC"}' /tmp/fio-routine-event-invalid.json)
[[ "$status" == "400" ]]
status=$(api POST /v1/agent-routines '{"routine_key":"evento-objetivo","kind":"project_summary","schedule_kind":"event","event_key":"goal_changed","timezone":"UTC"}' /tmp/fio-routine-event-created.json)
[[ "$status" == "201" ]]
event_routine_id=$(json_field /tmp/fio-routine-event-created.json id)
[[ "$(json_field /tmp/fio-routine-event-created.json current_job_id)" == "" ]]
[[ "$(json_field /tmp/fio-routine-event-created.json next_run_at)" == "" ]]
[[ "$(json_field /tmp/fio-routine-event-created.json local_time)" == "" ]]
status=$(api POST /v1/agent-routines '{"routine_key":"evento-objetivo","kind":"project_summary","schedule_kind":"event","event_key":"goal_changed","timezone":"UTC"}' /tmp/fio-routine-event-repeat.json)
[[ "$status" == "200" ]]
[[ "$(db_at_workspace "SELECT count(*) FROM agent_routines WHERE routine_key='evento-objetivo'")" == "1" ]]

before_event=$(notification_count)
create_goal /tmp/fio-routine-goal-event.json rotina-evento 'Objetivo que dispara rotina' "$project_b" 70
event_goal_payload=$(cat /tmp/fio-routine-goal-payload.json)
for attempt in $(seq 1 60); do
  count=$(notification_count)
  (( count > before_event )) && break
  sleep 0.2
done
count=$(notification_count)
(( count > before_event ))
[[ "$(db_at_workspace "SELECT count(*) FROM jobs WHERE kind='agent_routine' AND payload->>'routine_id'='$event_routine_id' AND payload->>'event_key'='goal_changed'")" == "1" ]]
[[ "$(db_at_workspace "SELECT count(*) FROM agent_routines WHERE id='$event_routine_id' AND current_job_id IS NULL AND next_run_at IS NULL")" == "1" ]]
status=$(api POST "/v1/goals" "$event_goal_payload" /tmp/fio-routine-goal-event-repeat.json)
[[ "$status" == "200" || "$status" == "201" ]]
sleep 1
[[ "$(notification_count)" == "$count" ]]

status=$(api POST /v1/agent-routines '{"routine_key":"evento-espera","kind":"project_summary","schedule_kind":"event","event_key":"goal_waiting","timezone":"UTC"}' /tmp/fio-routine-wait-event-created.json)
[[ "$status" == "201" ]]
wait_event_routine_id=$(json_field /tmp/fio-routine-wait-event-created.json id)
status=$(api POST /v1/agent-routines '{"routine_key":"evento-terceiros","kind":"pending_third_party","schedule_kind":"event","event_key":"goal_waiting","timezone":"UTC"}' /tmp/fio-routine-third-event-created.json)
[[ "$status" == "201" ]]
third_event_routine_id=$(json_field /tmp/fio-routine-third-event-created.json id)
[[ "$(json_field /tmp/fio-routine-third-event-created.json current_job_id)" == "" ]]
create_waiting_goal /tmp/fio-routine-goal-waiting-event.json rotina-espera-evento 'Objetivo que entra em espera' "$project_b"
for attempt in $(seq 1 60); do
  waiting_jobs=$(db_at_workspace "SELECT count(*) FROM jobs WHERE kind='agent_routine' AND payload->>'routine_id'='$wait_event_routine_id' AND payload->>'event_key'='goal_waiting'")
  [[ "$waiting_jobs" == "1" ]] && break
  sleep 0.2
done
[[ "$waiting_jobs" == "1" ]]
for attempt in $(seq 1 60); do
  waiting_rest=$(db_at_workspace "SELECT count(*) FROM agent_routines WHERE id='$wait_event_routine_id' AND current_job_id IS NULL AND next_run_at IS NULL")
  [[ "$waiting_rest" == "1" ]] && break
  sleep 0.2
done
[[ "$waiting_rest" == "1" ]]
for attempt in $(seq 1 60); do
  third_event_jobs=$(db_at_workspace "SELECT count(*) FROM jobs WHERE kind='agent_routine' AND payload->>'routine_id'='$third_event_routine_id' AND payload->>'event_key'='goal_waiting'")
  [[ "$third_event_jobs" == "1" ]] && break
  sleep 0.2
done
[[ "$third_event_jobs" == "1" ]]
for attempt in $(seq 1 60); do
  third_event_rest=$(db_at_workspace "SELECT count(*) FROM agent_routines WHERE id='$third_event_routine_id' AND current_job_id IS NULL AND next_run_at IS NULL")
  [[ "$third_event_rest" == "1" ]] && break
  sleep 0.2
done
[[ "$third_event_rest" == "1" ]]

status=$(api POST /v1/agent-routines '{"routine_key":"evento-decisao","kind":"project_summary","schedule_kind":"event","event_key":"decision_requested","timezone":"UTC"}' /tmp/fio-routine-decision-event-created.json)
[[ "$status" == "201" ]]
decision_event_routine_id=$(json_field /tmp/fio-routine-decision-event-created.json id)
status=$(api POST /v1/agent-routines '{"routine_key":"evento-retorno-cliente","kind":"client_followup","schedule_kind":"event","event_key":"decision_requested","timezone":"UTC"}' /tmp/fio-routine-followup-event-created.json)
[[ "$status" == "201" ]]
followup_event_routine_id=$(json_field /tmp/fio-routine-followup-event-created.json id)
[[ "$(json_field /tmp/fio-routine-followup-event-created.json current_job_id)" == "" ]]
[[ "$(db_at_workspace "SELECT count(*) FROM jobs WHERE kind='agent_routine' AND payload->>'routine_id'='$decision_event_routine_id'")" == "0" ]]
[[ "$(db_at_workspace "SELECT count(*) FROM jobs WHERE kind='agent_routine' AND payload->>'routine_id'='$followup_event_routine_id'")" == "0" ]]
client_payload=$(python3 - <<'PY'
import json
print(json.dumps({'idempotency_key':'cliente-evento-decisao','external_ref':'cliente-evento-decisao','display_name':'Cliente Evento Decisão','contact_name':'Contato Evento','contact_email':'contato.evento@example.test'}))
PY
)
status=$(api POST /v1/clients "$client_payload" /tmp/fio-routine-client.json)
[[ "$status" == "201" ]]
send_client=$(json_field /tmp/fio-routine-client.json id)
send_recipient=$(json_field /tmp/fio-routine-client.json contact.id)
create_client_goal /tmp/fio-routine-send-goal.json rotina-envio-evento 'Avisar cliente sobre rotina' "$project_a" "$send_client" "$send_recipient"
send_goal=$(json_field /tmp/fio-routine-send-goal.json id)
send_payload=$(python3 - "$project_a" "$send_client" "$send_recipient" <<'PY'
import json,sys
print(json.dumps({
 'idempotency_key':'envio-evento-decisao','project_id':sys.argv[1],'client_id':sys.argv[2],'recipient_id':sys.argv[3],
 'purpose':'delivery_update','exact_text':'Rotina de teste preparada. Nenhuma ação externa será enviada.',
 'media':[{'kind':'file','label':'captura sintética','digest':'c'*64,'source_key':'arquivo-evento'}]
}))
PY
)
status=$(api POST "/v1/goals/$send_goal/send-decisions" "$send_payload" /tmp/fio-routine-send-decision.json)
[[ "$status" == "201" ]]
send_decision_id=$(json_field /tmp/fio-routine-send-decision.json decision_id)
for attempt in $(seq 1 60); do
  decision_jobs=$(db_at_workspace "SELECT count(*) FROM jobs WHERE kind='agent_routine' AND payload->>'routine_id'='$decision_event_routine_id' AND payload->>'event_key'='decision_requested'")
  [[ "$decision_jobs" == "1" ]] && break
  sleep 0.2
done
[[ "$decision_jobs" == "1" ]]
for attempt in $(seq 1 60); do
  decision_rest=$(db_at_workspace "SELECT count(*) FROM agent_routines WHERE id='$decision_event_routine_id' AND current_job_id IS NULL AND next_run_at IS NULL AND cursor->'last_run'->>'event_key'='decision_requested'")
  [[ "$decision_rest" == "1" ]] && break
  sleep 0.2
done
[[ "$decision_rest" == "1" ]]
for attempt in $(seq 1 60); do
  followup_event_jobs=$(db_at_workspace "SELECT count(*) FROM jobs WHERE kind='agent_routine' AND payload->>'routine_id'='$followup_event_routine_id' AND payload->>'event_key'='decision_requested'")
  [[ "$followup_event_jobs" == "1" ]] && break
  sleep 0.2
done
[[ "$followup_event_jobs" == "1" ]]
for attempt in $(seq 1 60); do
  followup_event_rest=$(db_at_workspace "SELECT count(*) FROM agent_routines WHERE id='$followup_event_routine_id' AND current_job_id IS NULL AND next_run_at IS NULL")
  [[ "$followup_event_rest" == "1" ]] && break
  sleep 0.2
done
[[ "$followup_event_rest" == "1" ]]
status=$(api_get /v1/agent-notifications /tmp/fio-routine-notifications-decision.json)
[[ "$status" == "200" ]]
python3 - "$send_decision_id" <<'PY'
import json,sys
body=json.load(open('/tmp/fio-routine-notifications-decision.json'))
assert any(row['kind']=='decision_request' and row['payload'].get('decision_id')==sys.argv[1] for row in body['notifications']), body['notifications'][:3]
PY
status=$(api POST "/v1/goals/$send_goal/send-decisions" "$send_payload" /tmp/fio-routine-send-decision-repeat.json)
[[ "$status" == "200" ]]
sleep 0.5
[[ "$(db_at_workspace "SELECT count(*) FROM jobs WHERE kind='agent_routine' AND payload->>'routine_id'='$decision_event_routine_id' AND payload->>'event_key'='decision_requested'")" == "1" ]]

status=$(api POST /v1/agent-routines '{"routine_key":"evento-dependencia","kind":"project_summary","schedule_kind":"event","event_key":"dependency_released","timezone":"UTC"}' /tmp/fio-routine-dependency-event-created.json)
[[ "$status" == "201" ]]
dependency_event_routine_id=$(json_field /tmp/fio-routine-dependency-event-created.json id)
[[ "$(db_at_workspace "SELECT count(*) FROM jobs WHERE kind='agent_routine' AND payload->>'routine_id'='$dependency_event_routine_id'")" == "0" ]]
predecessor_wait=$(python3 - "$project_a" <<'PY'
import json,sys
print(json.dumps({'type':'event','event':'github.check_run','project_id':sys.argv[1],'check_name':'routine-dep-tests','sha':'dep-sha-1','criterion_key':'correcao'}))
PY
)
create_dependency_goal /tmp/fio-routine-dep-predecessor.json rotina-dep-origem 'Origem com correção comprovada' "$project_a" correcao "$predecessor_wait"
dep_predecessor=$(json_field /tmp/fio-routine-dep-predecessor.json id)
dependent_wait=$(python3 - "$dep_predecessor" <<'PY'
import json,sys
print(json.dumps({'type':'event','event':'goal_dependency','predecessor_goal_id':sys.argv[1],'criterion_key':'correcao'}))
PY
)
create_dependency_goal /tmp/fio-routine-dep-dependent.json rotina-dep-dependente 'Entrega aguardando correção' "$project_b" entrega "$dependent_wait"
dep_dependent=$(json_field /tmp/fio-routine-dep-dependent.json id)
db_at_workspace "INSERT INTO dependencies (workspace_id, predecessor_goal_id, dependent_goal_id, criterion_key, expected_revision, fact_scope, created_by_user_id) VALUES ('$workspace','$dep_predecessor','$dep_dependent','correcao',1,'{\"signal_types\":[\"github.check_run\"],\"project_ids\":[\"$project_a\"]}','$user');" >/dev/null
dependency_payload='{"action":"completed","installation":{"id":992001},"repository":{"id":9201,"name":"alpha","full_name":"octo-org/alpha","default_branch":"main"},"check_run":{"name":"routine-dep-tests","status":"completed","conclusion":"success","head_sha":"dep-sha-1","updated_at":"2026-01-03T00:10:00Z","details_url":"https://example.test/checks/rotina"}}'
post_webhook routine-dependency-release check_run "$dependency_payload"
for attempt in $(seq 1 60); do
  dep_state=$(db_at_workspace "SELECT state || ':' || version FROM goals WHERE id='$dep_dependent'")
  [[ "$dep_state" == "ready:2" ]] && break
  sleep 0.2
done
[[ "$dep_state" == "ready:2" ]]
for attempt in $(seq 1 60); do
  dependency_jobs=$(db_at_workspace "SELECT count(*) FROM jobs WHERE kind='agent_routine' AND payload->>'routine_id'='$dependency_event_routine_id' AND payload->>'event_key'='dependency_released'")
  [[ "$dependency_jobs" == "1" ]] && break
  sleep 0.2
done
[[ "$dependency_jobs" == "1" ]]
for attempt in $(seq 1 60); do
  dependency_rest=$(db_at_workspace "SELECT count(*) FROM agent_routines WHERE id='$dependency_event_routine_id' AND current_job_id IS NULL AND next_run_at IS NULL AND cursor->'last_run'->>'event_key'='dependency_released'")
  [[ "$dependency_rest" == "1" ]] && break
  sleep 0.2
done
[[ "$dependency_rest" == "1" ]]
post_webhook routine-dependency-release-redelivery check_run "$dependency_payload"
sleep 0.5
[[ "$(db_at_workspace "SELECT count(*) FROM jobs WHERE kind='agent_routine' AND payload->>'routine_id'='$dependency_event_routine_id' AND payload->>'event_key'='dependency_released'")" == "1" ]]

event_version=$(json_field /tmp/fio-routine-event-created.json version)
# A versão avançou no processamento do primeiro evento; leia a versão atual antes de pausar.
status=$(api_get /v1/agent-routines /tmp/fio-routine-event-list.json)
[[ "$status" == "200" ]]
event_version=$(python3 - "$event_routine_id" <<'PY'
import json,sys
body=json.load(open('/tmp/fio-routine-event-list.json'))
print(next(row['version'] for row in body['routines'] if row['id']==sys.argv[1]))
PY
)
status=$(api PATCH "/v1/agent-routines/$event_routine_id" "{\"expected_version\":$event_version,\"action\":\"pause\"}" /tmp/fio-routine-event-pause.json)
[[ "$status" == "200" ]]
before_paused_event=$(notification_count)
create_goal /tmp/fio-routine-goal-event-paused.json rotina-evento-pausado 'Objetivo durante rotina pausada' "$project_b" 60
sleep 1
[[ "$(notification_count)" == "$before_paused_event" ]]
event_version=$(json_field /tmp/fio-routine-event-pause.json version)
status=$(api PATCH "/v1/agent-routines/$event_routine_id" "{\"expected_version\":$event_version,\"action\":\"resume\"}" /tmp/fio-routine-event-resume.json)
[[ "$status" == "200" ]]
create_goal /tmp/fio-routine-goal-event-resumed.json rotina-evento-retomado 'Objetivo após retomada da rotina' "$project_b" 60
for attempt in $(seq 1 60); do
  new_count=$(notification_count)
  (( new_count > before_paused_event )) && break
  sleep 0.2
done
[[ "$(notification_count)" -gt "$before_paused_event" ]]

status=$(api_other_get /v1/agent-notifications /tmp/fio-routine-other-notifications.json)
[[ "$status" == "200" ]]
python3 - <<'PY'
import json
assert json.load(open('/tmp/fio-routine-other-notifications.json'))['notifications'] == []
PY
status=$(api_other_get /v1/agent-routines /tmp/fio-routine-other-routines.json)
[[ "$status" == "200" ]]
python3 - <<'PY'
import json
assert json.load(open('/tmp/fio-routine-other-routines.json'))['routines'] == []
PY

printf 'rotinas F21 validadas: ordenação por dependência/prioridade/prazo/idade com alternância entre projetos, enforcement do limite simultâneo na ativação, resumo multi-projeto determinístico, criação idempotente sob concorrência, risco de prazo, decisão solicitada, pendência externa sem progresso e retorno devido por cliente, deduplicação por causa/revisão, zero inferências, quietude, silêncio, pausa individual/total, reagendamento de fuso, mudança relevante com contagem revisada, retomada após queda, rotinas locais/por evento para resumo, pendência de terceiros e retorno devido, alteração/espera de objetivo, decisão solicitada e dependência liberada com deduplicação/pausa/retomada e isolamento por espaço\n'
