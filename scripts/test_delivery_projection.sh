#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_projection_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_projection_test;
CREATE DATABASE fio_projection_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4111
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_projection_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_projection_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
target/debug/fio-server >/tmp/fio-projection-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-projection-flow.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-projection-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-projection-headers -o /dev/null "$base/v1/auth/github/start"
  local location
  location=$(extract_header location)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  curl -sS -D /tmp/fio-projection-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-projection-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-projection-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}
json_field() { python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1" < /tmp/fio-projection-body; }

login test-github-user
owner_session="$session_cookie"; owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-projection-body -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field workspace_id)
user=$(json_field user_id)
project=abababab-abab-abab-abab-abababababab
installation=cdcdcdcd-cdcd-cdcd-cdcd-cdcdcdcdcdcd
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_projection_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-projecao', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$workspace', '$project', '$installation', 'repo-projecao', 'octo-org/projecao', 'ready', 'active');
COMMIT;
SQL

OWNER_SESSION="$owner_session" OWNER_CSRF="$owner_csrf" PROJECT="$project" python3 - <<'PY' >/tmp/fio-projection-goal.json
import http.client,json,os
conn=http.client.HTTPConnection('127.0.0.1:4111')
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
payload={
 'idempotency_key':'projection-goal','title':'Validar correção offline','action':'acompanhar correção autorizada',
 'success_condition':'edição preservada com prova completa','project_id':os.environ['PROJECT'],'priority':10,'budget_amount':2000,
 'budget_currency':'USD','request_text':'Pedido sintético colado pelo responsável.','expected_outcome':'Edição preservada sem perda.',
 'request_origin':'manual_paste','sources':[{'key':'pedido','kind':'conversation','version':'v1','origin':'manual_paste','digest':'b'*64,'metadata':{}}],
 'criteria':[{'key':'c1','description':'edição preservada <script>alert(1)</script>','required':True,'expected_proof':{'kind':'check'},'review_policy':'required','source_versions':{'pedido':'v1'}}],
 'criterion_links':[{'criterion_key':'c1','project_id':os.environ['PROJECT'],'fact_key':'pull_request:21','role':'coverage','sha':'abcdef1'}],
 'wait_condition':{'type':'event','event':'github.check_run','check_name':'validacao-tecnica','sha':'abcdef1','criterion_key':'c1'},
}
conn.request('POST','/v1/goals',body=json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['OWNER_CSRF']})
r=conn.getresponse(); data=r.read().decode()
if r.status != 201: raise SystemExit(f'criar objetivo: {r.status} {data}')
body=json.loads(data)
print(json.dumps({'goal_id':body['id'],'version':body['version']}))
PY

goal_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-projection-goal.json"))["goal_id"])')
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_projection_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('$workspace', date_trunc('month', now())::date, (date_trunc('month', now()) + interval '1 month')::date, 10000, 'USD');
INSERT INTO cost_reservations
(workspace_id, id, goal_id, period_start, operation_kind, operation_key, worst_case_amount, currency, state, covered_externally, reason, created_by_user_id)
VALUES ('$workspace', '11111111-1111-1111-1111-111111111111', '$goal_id', date_trunc('month', now())::date, 'microvm', 'projecao-microvm', 300, 'USD', 'reserved', false, 'teste sintético', '$user');
INSERT INTO usage_entries
(workspace_id, id, reservation_id, goal_id, period_start, receipt_key, entry_kind, amount, external_amount, currency, reason)
VALUES ('$workspace', '22222222-2222-2222-2222-222222222222', '11111111-1111-1111-1111-111111111111', '$goal_id', date_trunc('month', now())::date, 'recibo-projecao', 'debit', 100, 0, 'USD', 'teste sintético');
INSERT INTO goal_signal_results
(workspace_id, id, goal_id, revision, criterion_key, signal_type, signal_key, sha, result, evidence_kind, proof, created_at)
VALUES
('$workspace', '33333333-3333-3333-3333-333333333333', '$goal_id', 1, 'c1', 'github.check_run', 'check:validacao-tecnica:abcdef1:falha', 'abcdef1', 'blocked', 'check', '{"missing_proof":["check_especifico"],"conclusion":"failure"}', now() - interval '3 minutes'),
('$workspace', '44444444-4444-4444-4444-444444444444', '$goal_id', 1, 'c1', 'github.check_run', 'check:validacao-tecnica:abcdef1:sucesso', 'abcdef1', 'proven', 'check', '{"missing_proof":["teste_funcional","revisao_independente","publicacao"],"conclusion":"success"}', now() - interval '2 minutes');
UPDATE goals SET state='verifying', version=2 WHERE workspace_id='$workspace' AND id='$goal_id';
COMMIT;
SQL

OWNER_SESSION="$owner_session" GOAL_ID="$goal_id" python3 - <<'PY' >/tmp/fio-projection-first.json
import http.client,json,os
conn=http.client.HTTPConnection('127.0.0.1:4111')
cookies=f"fio_session={os.environ['OWNER_SESSION']}"
path=f"/v1/goals/{os.environ['GOAL_ID']}/delivery-projection"
conn.request('GET',path,headers={'cookie':cookies})
r=conn.getresponse(); data=r.read().decode()
if r.status != 200: raise SystemExit(f'projeção inicial: {r.status} {data}')
p=json.loads(data)
assert p['changed'] is True and p['schema_version']==1
assert p['criteria'][0]['proof_state']=='proven'
assert 'teste funcional' in p['criteria'][0]['proof_summary']
assert p['cost']['used']==100 and p['cost']['reserved']==300 and p['cost']['available']==1600
assert p['private_preview']['send_allowed'] is False
assert 'octo-org/projecao' not in p['private_preview']['text']
assert '2000' not in p['private_preview']['text'] and '300' not in p['private_preview']['text']
assert all(cmd['kind']=='goal_transition' and cmd['transition'] in ['pause','resume','cancel'] for cmd in p['commands'])
assert p['sources'][0]['key']=='pedido' and p['sources'][0]['version']=='v1'
assert p['client_outdated'] is False
conn=http.client.HTTPConnection('127.0.0.1:4111')
conn.request('GET',path+'?client_schema_version=0',headers={'cookie':cookies})
r=conn.getresponse(); legacy=json.loads(r.read().decode())
assert r.status==200 and legacy['client_outdated'] is True and legacy['text_fallback']
cursor=p['cursor']
conn=http.client.HTTPConnection('127.0.0.1:4111')
conn.request('GET',path+'?since_cursor='+cursor,headers={'cookie':cookies})
r=conn.getresponse(); repeated=json.loads(r.read().decode())
assert repeated['changed'] is False and repeated['cursor']==cursor
print(json.dumps({'cursor':cursor,'proof_state':p['criteria'][0]['proof_state'],'summary':p['criteria'][0]['proof_summary']}))
PY

# Novo commit substitui a revisão observada: o cursor muda e a prova anterior passa a desatualizada.
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_projection_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO goal_signal_results
(workspace_id, id, goal_id, revision, criterion_key, signal_type, signal_key, sha, result, evidence_kind, proof, created_at)
VALUES ('$workspace', '55555555-5555-5555-5555-555555555555', '$goal_id', 1, 'c1', 'github.push', 'revision:abcdef1:substituida-por:abcdef2', 'abcdef2', 'outdated', 'check', '{"missing_proof":["check_especifico","teste_funcional","revisao_independente","publicacao"],"replacement_sha":"abcdef2"}', now());
UPDATE goals SET state='waiting_decision', version=3 WHERE workspace_id='$workspace' AND id='$goal_id';
COMMIT;
SQL

OWNER_SESSION="$owner_session" GOAL_ID="$goal_id" python3 - <<'PY' >/tmp/fio-projection-second.json
import http.client,json,os
first=json.load(open('/tmp/fio-projection-first.json'))
conn=http.client.HTTPConnection('127.0.0.1:4111')
cookies=f"fio_session={os.environ['OWNER_SESSION']}"
path=f"/v1/goals/{os.environ['GOAL_ID']}/delivery-projection?since_cursor={first['cursor']}"
conn.request('GET',path,headers={'cookie':cookies})
r=conn.getresponse(); p=json.loads(r.read().decode())
assert r.status==200 and p['changed'] is True
assert p['cursor'] != first['cursor'] and p['version']==3
assert p['criteria'][0]['proof_state']=='outdated'
assert 'revisão ou vínculo anterior' in p['criteria'][0]['proof_summary']
assert 'abcdef2' not in p['private_preview']['text']
print(json.dumps({'cursor':p['cursor'],'proof_state':p['criteria'][0]['proof_state'],'summary':p['criteria'][0]['proof_summary']}))
PY

# Outro espaço não enxerga a projeção/fontes.
login test-github-user-other
other_status=$(curl -sS -o /dev/null -w '%{http_code}' -H "Cookie: fio_session=$session_cookie" "$base/v1/goals/$goal_id/delivery-projection")
[[ "$other_status" == "404" ]]

echo "projeção inicial: $(python3 -c 'import json; x=json.load(open("/tmp/fio-projection-first.json")); print(x["proof_state"]+" · "+x["summary"])')"
echo "após novo commit: $(python3 -c 'import json; x=json.load(open("/tmp/fio-projection-second.json")); print(x["proof_state"]+" · "+x["summary"])')"
echo "projeção de entrega validada: esquema, negociação de cliente desatualizado, cursor, custo, fontes, comandos tipados, prévia privada e isolamento"
