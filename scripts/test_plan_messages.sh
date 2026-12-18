#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_plan_message_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_plan_message_test;
CREATE DATABASE fio_plan_message_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4128
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_plan_message_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_plan_message_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
FIO_GITHUB_TEST_MODE=true \
target/debug/fio-server >/tmp/fio-plan-message-server.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-plan-message-server.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-plan-message-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-plan-message-headers -o /dev/null "$base/v1/auth/github/start"
  local location
  location=$(extract_header location)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  curl -sS -D /tmp/fio-plan-message-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-plan-message-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-plan-message-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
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
db_at_workspace() { PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_plan_message_test -Atqc "BEGIN; SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true); $1"; }
db_at_trial_workspace() { PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_plan_message_test -Atqc "BEGIN; SELECT set_config('app.workspace_id', '$trial_workspace', true), set_config('app.user_id', '$trial_user', true); $1"; }

# Catálogo sintético de teste com franquia pequena: duas mensagens no período.
sudo -n -u postgres "$psql_bin" -d fio_plan_message_test -v ON_ERROR_STOP=1 >/dev/null <<'SQL'
INSERT INTO plan_catalog_versions (
  plan_key, version, display_name, lifecycle_status, currency, periodicity, provider_price_id,
  active_projects, concurrent_operations, included_units, execution_minutes, media_retention_days,
  message_units, integration_units, included_tools, conversion
) VALUES (
  'quota-test', 1, 'Cota de mensagens sintética', 'active', 'USD', 'monthly', 'test_quota_messages_v1',
  2, 1, 100, 100, 7, 2, 2,
  '["model.inference", "project.read", "message.send.test"]'::jsonb,
  '{"schema":"fio-plan-conversion-v1","credits_per_execution_minute":1,"rounding":"per_operation_ceiling","external_costs":"visible_never_double_debited"}'::jsonb
);
SQL

login test-github-user
owner_session="$session_cookie"; owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-plan-message-session.json -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-message-session.json"))["workspace_id"])')
user=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-message-session.json"))["user_id"])')
project=12121212-1212-1212-1212-121212121212
installation=34343434-3434-3434-3434-343434343434
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_plan_message_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status, plan_state)
VALUES ('$workspace', '$installation', 'github', '988001', 'active', 'included');
INSERT INTO installation_provider_index (provider, external_id, workspace_id, installation_id)
VALUES ('github', '988001', '$workspace', '$installation');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status, plan_state)
VALUES ('$workspace', '$project', '$installation', '21001', 'octo-org/mensagens', 'ready', 'active', 'included');
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency, plan_key, catalog_version)
VALUES ('$workspace', CURRENT_DATE, (CURRENT_DATE + 30)::date, 100, 'USD', 'quota-test', 1);
COMMIT;
SQL

client_payload=$(python3 - <<'PY'
import json
print(json.dumps({'idempotency_key':'cliente-cota-mensagens','external_ref':'cliente-cota-mensagens','display_name':'Cliente Cota','contact_name':'Contato Cota','contact_email':'contato.cota@example.test'}))
PY
)
status=$(api_post "/v1/clients" "$client_payload" /tmp/fio-plan-message-client.json)
[[ "$status" == "201" ]]
client=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-message-client.json"))["id"])')
recipient=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-message-client.json"))["contact"]["id"])')
goal_payload=$(python3 - "$project" "$client" "$recipient" <<'PY'
import json,sys
print(json.dumps({
 'idempotency_key':'objetivo-cota-mensagens','title':'Avisar cliente com cota limitada','action':'preparar avisos de teste',
 'success_condition':'mensagens autorizadas dentro da franquia','project_id':sys.argv[1],'priority':40,'budget_amount':10,'budget_currency':'USD',
 'request_text':'Cliente pediu retorno em modo teste.','expected_outcome':'Avisos de teste preparados.','request_origin':'manual_paste',
 'clients':[{'client_id':sys.argv[2],'recipient_id':sys.argv[3],'role':'primary'}],
 'criteria':[{'key':'envio','description':'retorno de teste preparado','required':True,'expected_proof':{'kind':'message'},'review_policy':'standard'}]
}))
PY
)
status=$(api_post "/v1/goals" "$goal_payload" /tmp/fio-plan-message-goal.json)
[[ "$status" == "201" ]]
goal=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-message-goal.json"))["id"])')

make_send_payload() {
python3 - "$project" "$client" "$recipient" "$1" <<'PY'
import json,sys
print(json.dumps({'idempotency_key':sys.argv[4],'project_id':sys.argv[1],'client_id':sys.argv[2],'recipient_id':sys.argv[3],'purpose':'delivery_update','exact_text':'Aviso de homologação em modo teste.','media':[]}))
PY
}
create_decision() {
  local key="$1" out="$2"
  local payload
  payload=$(make_send_payload "$key")
  api_post "/v1/goals/$goal/send-decisions" "$payload" "$out"
}
decision_version() {
  api_get "/v1/decisions" /tmp/fio-plan-message-decisions.json >/dev/null
  python3 - "$1" <<'PY'
import json,sys
row=next(item for item in json.load(open('/tmp/fio-plan-message-decisions.json'))['decisions'] if item['id']==sys.argv[1])
print(row['version'])
PY
}
approve_payload() {
python3 - "$1" <<'PY'
import json,sys
print(json.dumps({'expected_version':int(sys.argv[1]),'action':'approve','alternative_key':'authorize_send','reason':'destinatário, texto, ambiente e custo conferidos'}))
PY
}

status=$(create_decision mensagem-cota-um /tmp/fio-plan-message-one.json)
[[ "$status" == "201" ]]
decision_one=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-message-one.json"))["decision_id"])')
version_one=$(decision_version "$decision_one")
status=$(api_post "/v1/decisions/$decision_one/resolve" "$(approve_payload "$version_one")" /tmp/fio-plan-message-one-approve.json)
[[ "$status" == "200" ]]

status=$(create_decision mensagem-cota-dois /tmp/fio-plan-message-two.json)
[[ "$status" == "201" ]]
status=$(create_decision mensagem-cota-tres /tmp/fio-plan-message-three.json)
[[ "$status" == "201" ]]
decision_two=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-message-two.json"))["decision_id"])')
decision_three=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-message-three.json"))["decision_id"])')
version_two=$(decision_version "$decision_two")
version_three=$(decision_version "$decision_three")
payload_two=$(approve_payload "$version_two")
payload_three=$(approve_payload "$version_three")
curl -sS -o /tmp/fio-plan-message-two-approve.json -w '%{http_code}' -X POST -H 'content-type: application/json' -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf" -d "$payload_two" "$base/v1/decisions/$decision_two/resolve" >/tmp/fio-plan-message-two.status &
pid_two=$!
curl -sS -o /tmp/fio-plan-message-three-approve.json -w '%{http_code}' -X POST -H 'content-type: application/json' -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf" -d "$payload_three" "$base/v1/decisions/$decision_three/resolve" >/tmp/fio-plan-message-three.status &
pid_three=$!
wait "$pid_two" "$pid_three"
python3 - <<'PY'
import json,os
statuses=sorted([open('/tmp/fio-plan-message-two.status').read(),open('/tmp/fio-plan-message-three.status').read()])
assert statuses==['200','409'], statuses
loser=json.load(open('/tmp/fio-plan-message-three-approve.json')) if open('/tmp/fio-plan-message-three.status').read()=='409' else json.load(open('/tmp/fio-plan-message-two-approve.json'))
assert loser.get('error')=='plan_message_quota_exceeded', loser
PY
outbox_count=$(db_at_workspace "SELECT count(*) FROM outbox_messages WHERE business_effect_key LIKE 'send-decision:%'")
[[ "$outbox_count" == "2" ]]
message_unit_count=$(db_at_workspace "SELECT count(*) FROM outbox_messages WHERE message_unit_key IS NOT NULL")
[[ "$message_unit_count" == "2" ]]

# O trial não inclui a ferramenta de envio; a API não pode contornar a restrição.
login test-github-user-other
owner_session="$session_cookie"; owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-plan-message-trial-session.json -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
trial_workspace=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-message-trial-session.json"))["workspace_id"])')
trial_user=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-message-trial-session.json"))["user_id"])')
trial_project=56565656-5656-5656-5656-565656565656
trial_installation=78787878-7878-7878-7878-787878787878
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_plan_message_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$trial_workspace', true), set_config('app.user_id', '$trial_user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status, plan_state)
VALUES ('$trial_workspace', '$trial_installation', 'github', '988002', 'active', 'included');
INSERT INTO installation_provider_index (provider, external_id, workspace_id, installation_id)
VALUES ('github', '988002', '$trial_workspace', '$trial_installation');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status, plan_state)
VALUES ('$trial_workspace', '$trial_project', '$trial_installation', '21002', 'octo-org/trialmensagens', 'ready', 'active', 'included');
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency, plan_key, catalog_version)
VALUES ('$trial_workspace', CURRENT_DATE, (CURRENT_DATE + 7)::date, 30, 'USD', 'trial', 1);
COMMIT;
SQL
status=$(api_post "/v1/clients" "$client_payload" /tmp/fio-plan-message-trial-client.json)
[[ "$status" == "201" ]]
trial_client=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-message-trial-client.json"))["id"])')
trial_recipient=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-message-trial-client.json"))["contact"]["id"])')
trial_goal_payload=$(python3 - "$trial_project" "$trial_client" "$trial_recipient" <<'PY'
import json,sys
print(json.dumps({
 'idempotency_key':'objetivo-trial-mensagens','title':'Tentar aviso no trial','action':'preparar aviso',
 'success_condition':'sem envio porque trial não inclui mensagem','project_id':sys.argv[1],'priority':40,'budget_amount':10,'budget_currency':'USD',
 'request_text':'Pedido sintético.','expected_outcome':'Restrição visível.','request_origin':'manual_paste',
 'clients':[{'client_id':sys.argv[2],'recipient_id':sys.argv[3],'role':'primary'}],
 'criteria':[{'key':'envio','description':'restrição visível','required':True,'expected_proof':{'kind':'message'},'review_policy':'standard'}]
}))
PY
)
status=$(api_post "/v1/goals" "$trial_goal_payload" /tmp/fio-plan-message-trial-goal.json)
[[ "$status" == "201" ]]
trial_goal=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-message-trial-goal.json"))["id"])')
trial_send_payload=$(python3 - "$trial_project" "$trial_client" "$trial_recipient" <<'PY'
import json,sys
print(json.dumps({'idempotency_key':'mensagem-trial-negada','project_id':sys.argv[1],'client_id':sys.argv[2],'recipient_id':sys.argv[3],'purpose':'delivery_update','exact_text':'Tentativa fora do plano.','media':[]}))
PY
)
status=$(api_post "/v1/goals/$trial_goal/send-decisions" "$trial_send_payload" /tmp/fio-plan-message-trial-denied.json)
[[ "$status" == "403" ]]
python3 - <<'PY'
import json
body=json.load(open('/tmp/fio-plan-message-trial-denied.json'))
assert body.get('error')=='plan_tool_not_included', body
PY
trial_send_count=$(db_at_trial_workspace "SELECT count(*) FROM send_requests")
[[ "$trial_send_count" == "0" ]]

cat > /tmp/fio-plan-message-result.json <<'JSON'
{"quota_race_statuses":[200,409],"quota_error":"plan_message_quota_exceeded","outbox_messages":2,"message_unit_keys":2,"trial_tool_error":"plan_tool_not_included","trial_send_requests":0}
JSON
echo "franquia de mensagens validada"
