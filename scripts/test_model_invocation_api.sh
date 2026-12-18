#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_model_api_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_model_api_test;
CREATE DATABASE fio_model_api_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4112
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_model_api_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_model_api_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
target/debug/fio-server >/tmp/fio-model-api-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-model-api-flow.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-model-api-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-model-api-headers -o /dev/null "$base/v1/auth/github/start"
  local location
  location=$(extract_header location)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  curl -sS -D /tmp/fio-model-api-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-model-api-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-model-api-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}
json_field() { python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1" < /tmp/fio-model-api-body; }

login test-github-user
owner_session="$session_cookie"; owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-model-api-body -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field workspace_id)
user=$(json_field user_id)
project=eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee
installation=ffffffff-ffff-ffff-ffff-ffffffffffff
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_model_api_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-modelo', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$workspace', '$project', '$installation', 'repo-modelo', 'octo-org/modelo', 'ready', 'active');
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('$workspace', CURRENT_DATE, (CURRENT_DATE + 7)::date, 100, 'USD');
COMMIT;
SQL

OWNER_SESSION="$owner_session" OWNER_CSRF="$owner_csrf" PROJECT="$project" python3 - <<'PY' >/tmp/fio-model-api-goal.json
import http.client,json,os
conn=http.client.HTTPConnection('127.0.0.1:4112')
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
payload={
 'idempotency_key':'model-api-goal','title':'Planejar correção autorizada','action':'analisar antes de agir',
 'success_condition':'plano válido sem execução automática','project_id':os.environ['PROJECT'],'priority':10,'budget_amount':20,
 'budget_currency':'USD','request_text':'Pedido sintético com dados que não devem virar log público.','expected_outcome':'Plano tipado e custo reconciliado.',
 'request_origin':'manual_paste','sources':[{'key':'pedido','kind':'conversation','version':'v1','origin':'manual_paste','digest':'c'*64,'metadata':{}}],
 'criteria':[{'key':'c1','description':'plano válido','required':True,'expected_proof':{'kind':'check'},'review_policy':'required','source_versions':{'pedido':'v1'}}],
}
conn.request('POST','/v1/goals',body=json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['OWNER_CSRF']})
r=conn.getresponse(); data=r.read().decode()
if r.status != 201: raise SystemExit(f'criar objetivo: {r.status} {data}')
print(json.dumps({'goal_id':json.loads(data)['id']}))
PY

goal_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-api-goal.json"))["goal_id"])')
export OWNER_SESSION="$owner_session" OWNER_CSRF="$owner_csrf" GOAL_ID="$goal_id"
python3 - <<'PY' >/tmp/fio-model-api-first.json
import http.client,json,os
conn=http.client.HTTPConnection('127.0.0.1:4112')
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
payload={'idempotency_key':'inferencia-1','selected_model':'modelo-teste-v1'}
path=f"/v1/goals/{os.environ['GOAL_ID']}/model-invocations"
headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['OWNER_CSRF']}
conn.request('POST',path,body=json.dumps(payload),headers=headers)
r=conn.getresponse(); data=r.read().decode()
if r.status != 201: raise SystemExit(f'criar inferência: {r.status} {data}')
first=json.loads(data)
assert first['status']=='pending' and first['selected_model']=='modelo-teste-v1'
assert first['provider']=='deterministic-test' and first['price_version']=='precos-teste-2026-12-16'
assert 'Pedido sintético' not in data
conn.request('POST',path,body=json.dumps(payload),headers=headers)
r=conn.getresponse(); repeat=json.loads(r.read().decode())
assert r.status==200 and repeat['id']==first['id']
payload['selected_model']='outro-modelo'
conn.request('POST',path,body=json.dumps(payload),headers=headers)
r=conn.getresponse(); conflict=json.loads(r.read().decode())
assert r.status==409 and conflict['error']=='idempotency_conflict'
conn.request('POST',path,body=json.dumps({'idempotency_key':'modelo-nao-configurado','selected_model':'modelo-nao-configurado'}),headers=headers)
r=conn.getresponse(); disallowed=json.loads(r.read().decode())
assert r.status==409 and disallowed['error']=='model_not_allowed'
conn.request('GET',path,headers={'cookie':cookies})
r=conn.getresponse(); listing=json.loads(r.read().decode())
assert r.status==200 and len(listing)==1
print(json.dumps({'id':first['id'],'reservation_id':first['reservation_id'],'job_id':first['job_id']}))
PY

invocation_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-api-first.json"))["id"])')
export INVOCATION_GOAL="$goal_id"
python3 - <<'PY'
import concurrent.futures,http.client,json,os
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['OWNER_CSRF']}
path=f"/v1/goals/{os.environ['INVOCATION_GOAL']}/model-invocations"
payload=json.dumps({'idempotency_key':'concorrencia-1','selected_model':'modelo-teste-v1'})
def post(_):
 conn=http.client.HTTPConnection('127.0.0.1:4112')
 conn.request('POST',path,body=payload,headers=headers)
 r=conn.getresponse(); body=json.loads(r.read().decode())
 return r.status,body
with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
 results=list(pool.map(post,range(8)))
ids={body.get('id') for status,body in results}
assert all(status in (200,201) for status,_ in results), results
assert len(ids)==1, results
PY
db_at_workspace() {
  PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_model_api_test -Atc \
    "SELECT set_config('app.workspace_id', '$workspace', false); $1" | tail -1
}
job_state=$(db_at_workspace "SELECT state FROM job_queue_index WHERE workspace_id='$workspace' AND id=(SELECT job_id FROM model_invocations WHERE workspace_id='$workspace' AND id='$invocation_id')")
reservation_state=$(db_at_workspace "SELECT state || ':' || worst_case_amount FROM cost_reservations WHERE workspace_id='$workspace' AND goal_id='$goal_id'")
payload_text=$(db_at_workspace "SELECT payload::text FROM jobs WHERE workspace_id='$workspace' AND id=(SELECT job_id FROM model_invocations WHERE workspace_id='$workspace' AND id='$invocation_id')")
[[ "$job_state" == "pending" ]]
[[ "$reservation_state" == "reserved:5" ]]
[[ "$payload_text" != *"Pedido sintético"* ]]
[[ "$payload_text" == *'"selected_model": "modelo-teste-v1"'* || "$payload_text" == *'"selected_model":"modelo-teste-v1"'* ]]
[[ "$payload_text" == *'"schema": "fio-execution-metering-v1"'* || "$payload_text" == *'"schema":"fio-execution-metering-v1"'* ]]
[[ "$payload_text" == *'"max_runtime_ms": 30000'* || "$payload_text" == *'"max_runtime_ms":30000'* ]]
[[ "$payload_text" == *'"worst_case_execution_credits": 1'* || "$payload_text" == *'"worst_case_execution_credits":1'* ]]
conversion_state=$(db_at_workspace "SELECT (execution_conversion->>'schema') || ':' || (execution_conversion->>'rounding') || ':' || (execution_conversion->>'credits_per_execution_minute') FROM model_invocations WHERE workspace_id='$workspace' AND id='$invocation_id'")
[[ "$conversion_state" == "fio-execution-metering-v1:per_operation_ceiling:1" ]]
mutation_output=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_model_api_test -v ON_ERROR_STOP=0 -c "SELECT set_config('app.workspace_id', '$workspace', false); UPDATE model_invocations SET execution_conversion='{}'::jsonb WHERE id='$invocation_id'" 2>&1 || true)
[[ "$mutation_output" == *"conversão de execução da operação é imutável"* ]]
reservation_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-api-first.json"))["reservation_id"])')
release_status=$(curl -sS -o /tmp/fio-model-api-release-body -w '%{http_code}' \
  -X POST -H 'content-type: application/json' -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf" \
  -d '{"reason":"tentativa manual"}' "$base/v1/cost-reservations/$reservation_id/release")
[[ "$release_status" == "409" ]]
grep -q system_managed_reservation /tmp/fio-model-api-release-body

login test-github-user-other
other_status=$(curl -sS -o /dev/null -w '%{http_code}' -H "Cookie: fio_session=$session_cookie" "$base/v1/goals/$goal_id/model-invocations")
[[ "$other_status" == "200" ]]
other_count=$(curl -sS -H "Cookie: fio_session=$session_cookie" "$base/v1/goals/$goal_id/model-invocations" | python3 -c 'import json,sys; print(len(json.load(sys.stdin)))')
[[ "$other_count" == "0" ]]

login test-github-user-checkout
invalid_session="$session_cookie"; invalid_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-model-api-invalid-session -H "Cookie: fio_session=$invalid_session" "$base/v1/auth/session"
invalid_workspace=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-api-invalid-session"))["workspace_id"])')
invalid_user=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-api-invalid-session"))["user_id"])')
invalid_project=abababab-abab-abab-abab-abababababab
invalid_installation=cdcdcdcd-cdcd-cdcd-cdcd-cdcdcdcdcdcd
sudo -n -u postgres "$psql_bin" -d fio_model_api_test -v ON_ERROR_STOP=1 >/dev/null <<'SQL'
UPDATE plan_catalog_versions SET lifecycle_status='retired' WHERE plan_key='trial' AND version=1;
INSERT INTO plan_catalog_versions (
  plan_key, version, display_name, lifecycle_status, currency, periodicity, provider_price_id,
  active_projects, concurrent_operations, included_units, execution_minutes, media_retention_days,
  message_units, integration_units, included_tools, conversion
) VALUES (
  'trial', 999, 'Avaliação com conversão inválida', 'active', 'USD', 'once', 'test_trial_invalid_conversion',
  1, 1, 30, 30, 3, 0, 1,
  '["model.inference", "project.read", "evidence.read"]'::jsonb,
  '{"schema":"fio-plan-conversion-experimental","credits_per_execution_minute":1,"rounding":"per_operation_ceiling"}'::jsonb
);
SQL
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_model_api_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$invalid_workspace', true), set_config('app.user_id', '$invalid_user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$invalid_workspace', '$invalid_installation', 'github', 'instalacao-conversao-invalida', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$invalid_workspace', '$invalid_project', '$invalid_installation', 'repo-conversao-invalida', 'octo-org/conversao-invalida', 'ready', 'active');
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('$invalid_workspace', CURRENT_DATE, (CURRENT_DATE + 7)::date, 100, 'USD');
COMMIT;
SQL
project="$invalid_project"
create_goal() {
  local key="$1" title="$2"
  OWNER_SESSION="$invalid_session" OWNER_CSRF="$invalid_csrf" PROJECT="$project" KEY="$key" TITLE="$title" python3 - <<'PYGOAL'
import http.client,json,os
conn=http.client.HTTPConnection('127.0.0.1:4112')
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
payload={
 'idempotency_key':os.environ['KEY'],'title':os.environ['TITLE'],'action':'analisar antes de agir',
 'success_condition':'plano válido sem execução automática','project_id':os.environ['PROJECT'],'priority':10,'budget_amount':20,
 'budget_currency':'USD','request_text':'Pedido sintético autorizado para planejamento.','expected_outcome':'Plano tipado e custo reconciliado.',
 'request_origin':'manual_paste','sources':[{'key':'pedido','kind':'conversation','version':'v1','origin':'manual_paste','digest':'d'*64,'metadata':{}}],
 'criteria':[{'key':'c1','description':'plano válido','required':True,'expected_proof':{'kind':'check'},'review_policy':'required','source_versions':{'pedido':'v1'}}],
}
conn.request('POST','/v1/goals',body=json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['OWNER_CSRF']})
r=conn.getresponse(); data=r.read().decode()
if r.status != 201: raise SystemExit(f'criar objetivo: {r.status} {data}')
print(json.loads(data)['id'])
PYGOAL
}
invalid_goal=$(create_goal invalid-conversion-goal 'Objetivo sem conversão válida')
INVALID_SESSION="$invalid_session" INVALID_CSRF="$invalid_csrf" GOAL_ID="$invalid_goal" python3 - <<'PYTEST'
import http.client,json,os
conn=http.client.HTTPConnection('127.0.0.1:4112')
cookies=f"fio_session={os.environ['INVALID_SESSION']}; fio_csrf={os.environ['INVALID_CSRF']}"
payload={'idempotency_key':'invalid-conversion','selected_model':'modelo-teste-v1'}
conn.request('POST',f"/v1/goals/{os.environ['GOAL_ID']}/model-invocations",body=json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['INVALID_CSRF']})
r=conn.getresponse(); body=json.loads(r.read().decode())
assert r.status==409 and body['error']=='execution_conversion_invalid', (r.status,body)
PYTEST
invalid_effects=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_model_api_test -Atc "SELECT set_config('app.workspace_id', '$invalid_workspace', false); SELECT (SELECT count(*) FROM model_invocations) || ':' || (SELECT count(*) FROM cost_reservations) || ':' || (SELECT count(*) FROM jobs)" | tail -1)
[[ "$invalid_effects" == "0:0:0" ]]

echo "invocação criada: $invocation_id · fila $job_state · reserva $reservation_state"
echo "api de inferência validada: reserva atômica, fila durável, idempotência concorrente, payload sem prompt duplicado, proteção da reserva operacional, recusa sem conversão válida e isolamento"
