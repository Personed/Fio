#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_goal_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_goal_test;
CREATE DATABASE fio_goal_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4103
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_goal_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_goal_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
target/debug/fio-server >/tmp/fio-goal-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-goal-flow.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-goal-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-goal-headers -o /dev/null "$base/v1/auth/github/start"
  local location cookie
  location=$(extract_header location)
  cookie=$(extract_header set-cookie)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  state_cookie=$(printf '%s' "$cookie" | sed -n 's/fio_auth_state=\([^;]*\).*/\1/p')
  curl -sS -D /tmp/fio-goal-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-goal-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-goal-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}
json_field() { python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1" < /tmp/fio-goal-body; }

login test-github-user
owner_session="$session_cookie"
owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-goal-body -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field workspace_id)
user=$(json_field user_id)
project=bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb
installation=aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_goal_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-objetivos', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$workspace', '$project', '$installation', 'repo-objetivos', 'octo-org/objetivos', 'ready', 'active');
COMMIT;
SQL

goal_result=$(GOAL_BASE="$base" GOAL_SESSION="$owner_session" GOAL_CSRF="$owner_csrf" GOAL_PROJECT="$project" python3 - <<'PY'
import http.client, json, os, uuid

base=os.environ['GOAL_BASE'].split(':',1)[1]
hostport=base.strip('/') or '127.0.0.1:4103'
conn=http.client.HTTPConnection(hostport)
session=os.environ['GOAL_SESSION']; csrf=os.environ['GOAL_CSRF']; project=os.environ['GOAL_PROJECT']
cookies=f'fio_session={session}; fio_csrf={csrf}'

def req(method,path,payload=None,auth=True,csrf_token=True):
    body=None if payload is None else json.dumps(payload)
    headers={'content-type':'application/json'}
    if auth: headers['cookie']=cookies
    if csrf_token: headers['x-fio-csrf']=csrf
    conn.request(method,path,body=body,headers=headers)
    response=conn.getresponse()
    data=response.read().decode()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

def assert_eq(actual,expected,label):
    if actual != expected: raise SystemExit(f'{label}: esperado {expected}, observado {actual}')

create={
 'idempotency_key':'create-goal-1','title':'Corrigir sincronização offline','action':'investigar e preparar correção',
 'success_condition':'edição offline preservada sem conflito','project_id':project,'priority':20,'budget_amount':1500,
 'budget_currency':'USD','wait_condition':{'type':'event','event':'github.pull_request.synchronize'},
 'criteria':[{'key':'c1','description':'valor preservado','expected_proof':{'kind':'test'},'review_policy':'required','source_versions':{'prd':'1'}},
             {'key':'c2','description':'conflito legível','required':False}]
}
status,body=req('POST','/v1/goals',create,auth=False); assert_eq(status,401,'criação sem sessão')
status,body=req('POST','/v1/goals',create,csrf_token=False); assert_eq(status,403,'criação sem CSRF')
missing=dict(create); missing.pop('idempotency_key')
status,body=req('POST','/v1/goals',missing); assert_eq(status,400,'criação sem chave')
status,body=req('POST','/v1/goals',create); assert_eq(status,201,'criação')
goal_id=body['id']; assert_eq(body['version'],1,'versão inicial'); assert_eq(body['revision'],1,'revisão inicial')
assert_eq(body['state'],'waiting_event','estado inicial'); assert 'evento' in body['next_step']
status,replay=req('POST','/v1/goals',create); assert_eq(status,200,'replay da criação'); assert_eq(replay['id'],goal_id,'id do replay')
conflict=dict(create); conflict['title']='payload diferente'
status,body=req('POST','/v1/goals',conflict); assert_eq(status,409,'mesma chave com payload diferente')
status,read=req('GET',f'/v1/goals/{goal_id}',csrf_token=False); assert_eq(status,200,'leitura'); assert_eq(len(read['criteria']),2,'critérios lidos')
assert read['criteria'][0]['expected_proof']['kind']=='test'
status,rows=req('GET','/v1/goals',csrf_token=False); assert_eq(status,200,'listagem'); assert any(row['id']==goal_id for row in rows)

patch={'idempotency_key':'patch-goal-1','expected_version':1,'title':'Corrigir sincronização offline com replay','priority':10,
       'criteria':[{'key':'c1','description':'valor preservado com replay','expected_proof':{'kind':'e2e'},'review_policy':'required','source_versions':{'prd':'2'}}]}
status,body=req('PATCH',f'/v1/goals/{goal_id}',patch); assert_eq(status,200,'edição válida'); assert_eq(body['version'],2,'versão editada'); assert_eq(body['revision'],2,'revisão editada')
assert_eq(len(body['criteria']),1,'critérios substituídos')
wrong=dict(patch); wrong['idempotency_key']='patch-wrong'; wrong['expected_version']=1
status,body=req('PATCH',f'/v1/goals/{goal_id}',wrong); assert_eq(status,409,'versão antiga rejeitada')
first=dict(patch); first['idempotency_key']='tab-first'; first['expected_version']=2; first['priority']=5
second=dict(first); second['idempotency_key']='tab-second'
status,body=req('PATCH',f'/v1/goals/{goal_id}',first); assert_eq(status,200,'primeira aba')
status,body=req('PATCH',f'/v1/goals/{goal_id}',second); assert_eq(status,409,'segunda aba em conflito')
status,replay=req('PATCH',f'/v1/goals/{goal_id}',first); assert_eq(status,200,'replay de edição'); assert_eq(replay['version'],3,'replay não incrementa versão')

pause={'idempotency_key':'pause-1','expected_version':3,'reason':'pausa antes do gatilho'}
status,body=req('POST',f'/v1/goals/{goal_id}/pause',pause); assert_eq(status,200,'pausa'); assert_eq(body['state'],'paused','estado pausado'); assert_eq(body['version'],4,'versão pausada')
status,replay=req('POST',f'/v1/goals/{goal_id}/pause',pause); assert_eq(status,200,'replay da pausa'); assert_eq(replay['version'],4,'pausa idempotente')
resume={'idempotency_key':'resume-1','expected_version':4}
status,body=req('POST',f'/v1/goals/{goal_id}/resume',resume); assert_eq(status,200,'retomada'); assert_eq(body['state'],'waiting_event','retomada aguardando evento')
cancel={'idempotency_key':'cancel-1','expected_version':5,'reason':'cancelado pelo responsável'}
status,body=req('POST',f'/v1/goals/{goal_id}/cancel',cancel); assert_eq(status,200,'cancelamento'); assert_eq(body['state'],'cancelled','estado cancelado')
late={'idempotency_key':'late-patch','expected_version':6,'title':'evento tardio'}
status,body=req('PATCH',f'/v1/goals/{goal_id}',late); assert_eq(status,409,'edição tardia após cancelamento')
status,history=req('GET',f'/v1/goals/{goal_id}/history',csrf_token=False); assert_eq(status,200,'histórico exposto')
assert len(history) >= 5
assert any(item['reason']=='pausa antes do gatilho' for item in history)
print(json.dumps({'goal_id':goal_id,'version':body.get('version','conflict')}))
PY
)
goal_id=$(printf '%s' "$goal_result" | python3 -c 'import json,sys; print(json.load(sys.stdin)["goal_id"])')

history_count=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_goal_test -tA \
  -c "SELECT set_config('app.workspace_id', '$workspace', false); SELECT count(*) FROM goal_history" | tail -1 | tr -d '[:space:]')
[[ "$history_count" -ge 5 ]]
revision_count=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_goal_test -tA \
  -c "SELECT set_config('app.workspace_id', '$workspace', false); SELECT count(*) FROM goal_revisions" | tail -1 | tr -d '[:space:]')
[[ "$revision_count" == "3" ]]

# Conversa persistida: repetição não duplica mensagem e leitura incremental retorna apenas itens novos.
message_body='Preciso acompanhar a entrega sem reabrir a conversa.'
message_payload=$(python3 -c 'import json; print(json.dumps({"idempotency_key":"msg-1","body":"Preciso acompanhar a entrega sem reabrir a conversa."}))')
message_status=$(curl -sS -o /tmp/fio-goal-body -w '%{http_code}' -X POST \
  -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" \
  -H "x-fio-csrf: $owner_csrf" -H 'content-type: application/json' \
  --data "$message_payload" \
  "$base/v1/conversation/messages")
[[ "$message_status" == "201" ]]
message_status=$(curl -sS -o /tmp/fio-goal-body -w '%{http_code}' -X POST \
  -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" \
  -H "x-fio-csrf: $owner_csrf" -H 'content-type: application/json' \
  --data "$message_payload" \
  "$base/v1/conversation/messages")
[[ "$message_status" == "201" ]]
curl -sS -o /tmp/fio-goal-body -H "Cookie: fio_session=$owner_session" "$base/v1/conversation/messages"
[[ "$(python3 -c 'import json,sys; rows=json.load(sys.stdin); print(len(rows))' < /tmp/fio-goal-body)" == "1" ]]
message_seq=$(python3 -c 'import json,sys; print(json.load(sys.stdin)[0]["seq"])' < /tmp/fio-goal-body)
second_payload=$(python3 -c 'import json; print(json.dumps({"idempotency_key":"msg-2","body":"Nova atualização incremental."}))')
curl -sS -o /dev/null -X POST \
  -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" \
  -H "x-fio-csrf: $owner_csrf" -H 'content-type: application/json' \
  --data "$second_payload" \
  "$base/v1/conversation/messages"
curl -sS -o /tmp/fio-goal-body -H "Cookie: fio_session=$owner_session" "$base/v1/conversation/messages?since_seq=$message_seq"
python3 - <<'PYM'
import json
rows=json.load(open('/tmp/fio-goal-body'))
assert len(rows) == 1, rows
assert rows[0]['body'] == 'Nova atualização incremental.'
assert rows[0]['role'] == 'user'
PYM

login test-github-user-other
other_status=$(curl -sS -o /tmp/fio-goal-body -w '%{http_code}' \
  -H "Cookie: fio_session=$session_cookie" \
  "$base/v1/goals/$goal_id")
[[ "$other_status" == "404" ]]
other_list_status=$(curl -sS -o /tmp/fio-goal-body -w '%{http_code}' \
  -H "Cookie: fio_session=$session_cookie" \
  "$base/v1/goals")
[[ "$other_list_status" == "200" ]]
[[ "$(python3 -c 'import json,sys; print(len(json.load(sys.stdin)))' < /tmp/fio-goal-body)" == "0" ]]
curl -sS -o /tmp/fio-goal-body -H "Cookie: fio_session=$session_cookie" "$base/v1/conversation/messages"
[[ "$(python3 -c 'import json,sys; print(len(json.load(sys.stdin)))' < /tmp/fio-goal-body)" == "0" ]]

echo "fluxo de objetivos validado: criação idempotente, versões, critérios, conflito entre abas, pausa, retomada, cancelamento, histórico e evento tardio"
