#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_delivery_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_delivery_test;
CREATE DATABASE fio_delivery_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4110
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_delivery_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_delivery_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
target/debug/fio-server >/tmp/fio-delivery-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-delivery-flow.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-delivery-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-delivery-headers -o /dev/null "$base/v1/auth/github/start"
  local location cookie
  location=$(extract_header location)
  cookie=$(extract_header set-cookie)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  curl -sS -D /tmp/fio-delivery-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-delivery-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-delivery-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}
json_field() { python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1" < /tmp/fio-delivery-body; }

login test-github-user
owner_session="$session_cookie"; owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-delivery-body -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field workspace_id)
user=$(json_field user_id)
project=bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb
installation=aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_delivery_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-entrega', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$workspace', '$project', '$installation', 'repo-entrega', 'octo-org/entrega', 'ready', 'active');
COMMIT;
SQL

export DELIVERY_BASE="$base" OWNER_SESSION="$owner_session" OWNER_CSRF="$owner_csrf" PROJECT="$project"
python3 - <<'PY' >/tmp/fio-delivery-result.json
import http.client, json, os

conn=http.client.HTTPConnection('127.0.0.1:4110')
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
csrf=os.environ['OWNER_CSRF']; project=os.environ['PROJECT']

def req(method,path,payload=None,auth=True,csrf_token=True):
    body=None if payload is None else json.dumps(payload)
    headers={'content-type':'application/json'}
    if auth: headers['cookie']=cookies
    if csrf_token: headers['x-fio-csrf']=csrf
    conn.request(method,path,body=body,headers=headers)
    response=conn.getresponse(); data=response.read().decode()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

def need(status, expected, label):
    if status != expected: raise SystemExit(f'{label}: esperado {expected}, observado {status}')

client_a={'idempotency_key':'client-a','external_ref':'cliente-a-sintetico','display_name':'Cliente A','contact_name':'Contato A','contact_email':'contato.a@example.test'}
client_b={'idempotency_key':'client-b','external_ref':'cliente-b-sintetico','display_name':'Cliente B'}
status,body=req('POST','/v1/clients',client_a,auth=False); need(status,401,'cliente sem sessão')
status,body=req('POST','/v1/clients',client_a,csrf_token=False); need(status,403,'cliente sem csrf')
status,body=req('POST','/v1/clients',client_a); need(status,201,'criar cliente A')
a_id=body['id']; a_contact=body['contact']['id']
status,replay=req('POST','/v1/clients',client_a); need(status,200,'replay cliente A'); assert replay['id']==a_id
status,body=req('POST','/v1/clients',client_b); need(status,201,'criar cliente B interno')
b_id=body['id']; assert body['contact'] is None
status,clients=req('GET','/v1/clients',csrf_token=False); need(status,200,'listar clientes'); assert len(clients)==2

criteria=[
 {'key':'c1','description':'edição offline preservada','expected_proof':{'kind':'test'},'review_policy':'required','source_versions':{'pedido':'v1'}},
 {'key':'c2','description':'conflito apresentado','required':True,'expected_proof':{'kind':'review'},'review_policy':'required','source_versions':{'pedido':'v1'}},
]
links=[
 {'criterion_key':'c1','project_id':project,'fact_key':'pull_request:11','role':'coverage','sha':'abcdef1'},
 {'criterion_key':'c1','project_id':project,'fact_key':'pull_request:12','role':'coverage','sha':'abcdef2'},
 {'criterion_key':'c2','project_id':project,'fact_key':'issue:7','role':'reference'},
]
create={
 'idempotency_key':'delivery-goal-1','title':'Corrigir edição offline','action':'acompanhar correção autorizada',
 'success_condition':'edição preservada e revisada','project_id':project,'priority':10,'budget_amount':2000,
 'budget_currency':'USD','request_text':'Cliente relatou perda de edição ao ficar offline.',
 'expected_outcome':'Texto editado offline permanece após reconectar.','request_origin':'manual_paste',
 'clients':[{'client_id':a_id,'recipient_id':a_contact,'role':'primary'}, {'client_id':b_id,'role':'beneficiary'}],
 'sources':[{'key':'pedido-colado','kind':'conversation','version':'v1','origin':'manual_paste','digest':'a'*64,'metadata':{}},
            {'key':'issue-7','kind':'issue','version':'2026-12-17','origin':'github','digest':None,'metadata':{}}],
 'criteria':criteria,'criterion_links':links,
}
empty_delivery=dict(create); empty_delivery['idempotency_key']='empty-delivery'; empty_delivery['request_text']=''; empty_delivery['expected_outcome']=''
status,body=req('POST','/v1/goals',empty_delivery); need(status,400,'entrega manual sem pedido/resultado')
status,body=req('POST','/v1/goals',create); need(status,201,'criar entrega vinculada')
goal_id=body['id']; created_version=body['version']; assert len(body['clients'])==2; assert len(body['sources'])==2; assert len(body['criterion_links'])==3
assert body['request_text']==create['request_text']; assert body['expected_outcome']==create['expected_outcome']
status,replay=req('POST','/v1/goals',create); need(status,200,'replay entrega'); assert replay['id']==goal_id

wrong_contact=dict(create); wrong_contact['idempotency_key']='wrong-contact'; wrong_contact['clients']=[{'client_id':b_id,'recipient_id':a_contact,'role':'primary'}]
status,body=req('POST','/v1/goals',wrong_contact); need(status,400,'contato de outro cliente')

# Caso interno sem contato e mesmo título para outro cliente do espaço.
internal=dict(create); internal['idempotency_key']='delivery-internal'; internal['clients']=[]; internal['criterion_links']=[]
internal['request_text']='Investigação interna sem cliente.'; internal['title']='Corrigir edição offline'
status,internal_goal=req('POST','/v1/goals',internal); need(status,201,'entrega interna'); assert internal_goal['clients']==[]
same_title=dict(create); same_title['idempotency_key']='delivery-client-b'; same_title['clients']=[{'client_id':b_id,'role':'primary'}]
same_title['request_text']='Relato independente do cliente B com título idêntico.'
status,other_client_goal=req('POST','/v1/goals',same_title); need(status,201,'mesmo título em outro cliente')
assert other_client_goal['id'] != goal_id

print(json.dumps({'goal_id':goal_id,'client_a':a_id,'client_b':b_id,'contact_a':a_contact,'version':created_version}))
PY

goal_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-delivery-result.json"))["goal_id"])')
echo "clientes, contatos, caso interno, títulos homônimos, fontes e dois PRs validados"

# Insere prova ligada ao critério antes da correção de vínculo.
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_delivery_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO goal_signal_results
(workspace_id, id, goal_id, revision, criterion_key, signal_type, signal_key, sha, result, evidence_kind, proof)
VALUES ('$workspace', 'eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee', '$goal_id', 1, 'c1', 'check', 'teste-funcional', 'abcdef1', 'proven', 'functional_test', '{"assertion":"sintética"}');
COMMIT;
SQL

python3 - <<'PY' >/tmp/fio-delivery-patch.json
import http.client, json, os
conn=http.client.HTTPConnection('127.0.0.1:4110')
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
csrf=os.environ['OWNER_CSRF']; project=os.environ['PROJECT']
def req(method,path,payload):
    conn.request(method,path,body=json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':csrf})
    r=conn.getresponse(); data=r.read().decode()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return r.status,parsed
goal_id=json.load(open('/tmp/fio-delivery-result.json'))['goal_id']
conn=http.client.HTTPConnection('127.0.0.1:4110')
conn.request('GET',f'/v1/goals/{goal_id}',headers={'cookie':cookies})
r=conn.getresponse(); raw=r.read().decode();
if r.status != 200: raise SystemExit(f'leitura da entrega: {r.status} {raw}')
current=json.loads(raw)
links=[link for link in current['criterion_links'] if link['fact_key']!='pull_request:12']
edited_criteria=[dict(item) for item in current['criteria']]
edited_criteria[0]['description']='edição offline preservada com revisão atualizada'
patch={
 'idempotency_key':'corrige-vinculo-1','expected_version':current['version'],
 'criteria':edited_criteria,
 'criterion_links':[{k:link[k] for k in ['criterion_key','project_id','fact_key','role','sha']} for link in links],
}
status,body=req('PATCH',f'/v1/goals/{goal_id}',patch)
if status != 200: raise SystemExit(f'correção de vínculo: {status} {body}')
assert body['revision']==current['revision']+1
assert len(body['criterion_links'])==2
assert body['criteria'][0]['description']=='edição offline preservada com revisão atualizada'
assert all(link['fact_key']!='pull_request:12' for link in body['criterion_links'])
print(json.dumps({'goal_id':goal_id,'revision':body['revision'],'links':len(body['criterion_links']),'before_links':[link['fact_key'] for link in current['criterion_links']],'after_links':[link['fact_key'] for link in body['criterion_links']]}))
PY

# A revisão anterior preserva os dois PRs; a prova do critério afetado foi invalidada sem apagar o histórico.
proof_row=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_delivery_test -tA -F' ' <<SQL | tail -1
SELECT set_config('app.workspace_id', '$workspace', false);
SELECT (SELECT count(*) FROM goal_criterion_links WHERE goal_id='$goal_id' AND revision=1 AND fact_key IN ('pull_request:11','pull_request:12')),
       (SELECT result FROM goal_signal_results WHERE goal_id='$goal_id' AND criterion_key='c1');
SQL
)
old_links=$(printf '%s' "$proof_row" | awk '{print $1}')
proof_state=$(printf '%s' "$proof_row" | awk '{print $2}')
[[ "$old_links" == "2" ]]
[[ "$proof_state" == "outdated" ]]
python3 - <<'PYLINKS'
import json
result=json.load(open('/tmp/fio-delivery-patch.json'))
print('vínculos antes da edição: ' + ','.join(result['before_links']))
print('vínculos depois da edição: ' + ','.join(result['after_links']))
PYLINKS
echo "correção de critério/vínculo preservou revisão anterior e invalidou prova afetada"

# Segundo espaço: mesmo título permitido, mas vínculo cruzado é recusado pela API e pelo RLS.
login test-github-user-other
other_session="$session_cookie"; other_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-delivery-body -H "Cookie: fio_session=$other_session" "$base/v1/auth/session"
other_workspace=$(json_field workspace_id)
other_user=$(json_field user_id)
other_project=dddddddd-dddd-dddd-dddd-dddddddddddd
other_install=cccccccc-cccc-cccc-cccc-cccccccccccc
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_delivery_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$other_workspace', true), set_config('app.user_id', '$other_user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$other_workspace', '$other_install', 'github', 'instalacao-outra', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$other_workspace', '$other_project', '$other_install', 'repo-outro', 'octo-org/outro', 'ready', 'active');
COMMIT;
SQL

OTHER_SESSION="$other_session" OTHER_CSRF="$other_csrf" python3 - <<'PYOTHER'
import http.client,json,os
conn=http.client.HTTPConnection('127.0.0.1:4110')
cookies=f"fio_session={os.environ['OTHER_SESSION']}; fio_csrf={os.environ['OTHER_CSRF']}"
payload={'idempotency_key':'other-space-same-title','title':'Corrigir edição offline','action':'acompanhar','success_condition':'sem vazamento','project_id':'dddddddd-dddd-dddd-dddd-dddddddddddd','request_text':'relato independente em outro espaço','expected_outcome':'mesmo título permitido','criteria':[{'key':'c1','description':'critério'}]}
conn.request('POST','/v1/goals',body=json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['OTHER_CSRF']})
r=conn.getresponse(); data=r.read().decode()
if r.status != 201: raise SystemExit(f'mesmo título em outro espaço: {r.status} {data}')
PYOTHER

cross_status=$(python3 - <<'PYPAYLOAD'
import http.client,json,os
conn=http.client.HTTPConnection('127.0.0.1:4110')
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
payload={'idempotency_key':'cross-ref','title':'Corrigir edição offline','action':'acompanhar','success_condition':'sem vazamento','project_id':'bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb','request_text':'tentativa cruzada','expected_outcome':'recusar','criteria':[{'key':'c1','description':'critério'}],'criterion_links':[{'criterion_key':'c1','project_id':'dddddddd-dddd-dddd-dddd-dddddddddddd','fact_key':'pull_request:99'}]}
conn.request('POST','/v1/goals',body=json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['OWNER_CSRF']})
r=conn.getresponse(); r.read(); print(r.status)
PYPAYLOAD
)
# O projeto alvo precisa pertencer ao próprio espaço antes mesmo de avaliar o vínculo.
[[ "$cross_status" == "400" ]]

# O banco também recusa o vínculo cruzado pela chave composta/RLS, sem depender apenas da validação da API.
if PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_delivery_test -v ON_ERROR_STOP=1 >/dev/null 2>/tmp/fio-cross-db-error <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO goal_criterion_links
(workspace_id, id, goal_id, revision, criterion_key, project_id, fact_type, fact_key, link_role, created_by_user_id)
VALUES ('$workspace', 'ffffffff-ffff-ffff-ffff-ffffffffffff', '$goal_id', 2, 'c1', '$other_project', 'pull_request', 'pull_request:99', 'coverage', '$user');
COMMIT;
SQL
then
  echo "banco aceitou vínculo cruzado indevidamente" >&2
  exit 1
fi
grep -E 'foreign key|row-level security|violates' /tmp/fio-cross-db-error >/dev/null
echo "referência cruzada recusada na API e no banco"

other_read=$(curl -sS -o /dev/null -w '%{http_code}' -H "Cookie: fio_session=$other_session" "$base/v1/goals/$goal_id")
[[ "$other_read" == "404" ]]
curl -sS -o /tmp/fio-delivery-body -H "Cookie: fio_session=$other_session" "$base/v1/clients"
[[ "$(python3 -c 'import json,sys; print(len(json.load(sys.stdin)))' < /tmp/fio-delivery-body)" == "0" ]]

echo "vínculos de entrega validados: clientes, contatos, pedido, fontes, critérios, múltiplos PRs, remoção com invalidação e isolamento"
