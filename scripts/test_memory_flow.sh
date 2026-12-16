#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_memory_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_memory_test;
CREATE DATABASE fio_memory_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4105
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_memory_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_memory_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
target/debug/fio-server >/tmp/fio-memory-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-memory-flow.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-memory-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-memory-headers -o /dev/null "$base/v1/auth/github/start"
  local location cookie
  location=$(extract_header location)
  cookie=$(extract_header set-cookie)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  cookie_state=$(printf '%s' "$cookie" | sed -n 's/fio_auth_state=\([^;]*\).*/\1/p')
  curl -sS -D /tmp/fio-memory-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$cookie_state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-memory-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-memory-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}
json_field() { python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1" < /tmp/fio-memory-body; }

login test-github-user
owner_session="$session_cookie"
owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-memory-body -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field workspace_id)
user=$(json_field user_id)
project_a=bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb
project_b=cccccccc-cccc-cccc-cccc-cccccccccccc
installation=aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_memory_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-memoria', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES
 ('$workspace', '$project_a', '$installation', 'repo-a', 'octo-org/memo', 'ready', 'active'),
 ('$workspace', '$project_b', '$installation', 'repo-b', 'octo-org/memo', 'ready', 'active');
COMMIT;
SQL

MEM_BASE="$base" MEM_SESSION="$owner_session" MEM_CSRF="$owner_csrf" MEM_PROJECT_A="$project_a" MEM_PROJECT_B="$project_b" MEM_WORKSPACE="$workspace" python3 - <<'PY'
import http.client, json, os

hostport=os.environ['MEM_BASE'].removeprefix('http://')
session=os.environ['MEM_SESSION']; csrf=os.environ['MEM_CSRF']
project_a=os.environ['MEM_PROJECT_A']; project_b=os.environ['MEM_PROJECT_B']
cookies=f'fio_session={session}; fio_csrf={csrf}'

def req(method,path,payload=None,auth=True,csrf_token=True):
    conn=http.client.HTTPConnection(hostport, timeout=10)
    body=None if payload is None else json.dumps(payload)
    headers={'content-type':'application/json'}
    if auth: headers['cookie']=cookies
    if csrf_token: headers['x-fio-csrf']=csrf
    conn.request(method,path,body=body,headers=headers)
    response=conn.getresponse(); data=response.read().decode(); conn.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

def expect(actual,wanted,label):
    if actual != wanted: raise SystemExit(f'{label}: esperado {wanted}, observado {actual}')

def fact(project,key,content,revision='rev-1',scope='project',classification='project',client=None,source_type='document',ref='docs/README.md',reusable=False,valid_until=None):
    return {
      'fact_key':key,'content':content,'source_type':source_type,'source_ref':ref,'source_revision':revision,
      'classification':classification,'scope':scope,'client_key':client,'reusable_preference':reusable,
      'valid_until_unix':valid_until,'evidence':{'teste':'sintetico'}
    }

create_goal={
 'idempotency_key':'memory-goal','title':'Corrigir README','action':'alterar validação','success_condition':'prova atualizada',
 'project_id':project_a,'priority':10,'budget_amount':100,'budget_currency':'USD',
 'wait_condition':{'type':'deadline','deadline_unix':4102444800},
 'criteria':[{'key':'c1','description':'memória correta','expected_proof':{'kind':'test'},'review_policy':'required','source_versions':{}}]
}
status,goal=req('POST','/v1/goals',create_goal); expect(status,201,'criar objetivo')
goal_id=goal['id']

payload_a=fact(project_a,'readme-rule','No projeto Alpha, executar just test antes do PR.')
status,fa=req('POST',f'/v1/projects/{project_a}/memory/facts',payload_a); expect(status,201,'fato projeto A')
fact_a_id=fa['id']
payload_derived=fact(project_a,'readme-derived','Resumo derivado da revisão antiga do README Alpha.')
status,derived=req('POST',f'/v1/projects/{project_a}/memory/facts',payload_derived); expect(status,201,'fato derivado A')
payload_b=fact(project_b,'readme-rule','No projeto Beta, executar apenas npm test antes do PR.')
status,fb=req('POST',f'/v1/projects/{project_b}/memory/facts',payload_b); expect(status,201,'mesmo nome em projeto B')

status,ctx=req('GET',f'/v1/projects/{project_a}/memory/context?query=executar',csrf_token=False); expect(status,200,'contexto A')
contents='\n'.join(item.get('content','') for item in ctx['items'])
assert 'Alpha' in contents and 'Beta' not in contents, contents
assert any('docs/README.md@rev-1' in source for source in ctx['included_sources'])
status,ctxb=req('GET',f'/v1/projects/{project_b}/memory/context?query=executar',csrf_token=False); expect(status,200,'contexto B')
contentsb='\n'.join(item.get('content','') for item in ctxb['items'])
assert 'Beta' in contentsb and 'Alpha' not in contentsb, contentsb

# Mudança de origem invalida derivados no mesmo projeto sem tocar arquivo de mesmo nome no outro projeto.
payload_a2=fact(project_a,'readme-rule','No projeto Alpha, executar just check e just test antes do PR.',revision='rev-2')
status,fa2=req('POST',f'/v1/projects/{project_a}/memory/facts',payload_a2); expect(status,201,'origem substituída A')
expect(fa2['source_revision'],'rev-2','revisão nova A')
status,ctx=req('GET',f'/v1/projects/{project_a}/memory/context',csrf_token=False); expect(status,200,'contexto após substituição')
contents='\n'.join(item.get('content','') for item in ctx['items'])
assert 'Resumo derivado' not in contents, contents
status,ctxb=req('GET',f'/v1/projects/{project_b}/memory/context',csrf_token=False); expect(status,200,'contexto B após substituição em A')
contentsb='\n'.join(item.get('content','') for item in ctxb['items'])
assert 'Beta' in contentsb, contentsb

# Correção preserva rastreabilidade e incrementa revisão interna.
status,corrected=req('POST',f'/v1/memory/facts/{fact_a_id}/correct',{'content':'No projeto Alpha, executar just check, just test e just e2e antes do PR.','source_revision':'rev-2','reason':'comando incompleto'}); expect(status,200,'correção')
expect(corrected['revision'],3,'revisão interna da correção')
status,ctx=req('GET',f'/v1/projects/{project_a}/memory/context?query=e2e',csrf_token=False); expect(status,200,'contexto corrigido')
assert any('just e2e' in item.get('content','') for item in ctx['items'])

# Limite explícito registra fontes que entraram e omissão determinística.
small=fact(project_a,'small-note','nota curta ' + 'x' * 230,ref='docs/nota.md')
status,small_created=req('POST',f'/v1/projects/{project_a}/memory/facts',small); expect(status,201,'nota pequena')
status,limited=req('GET',f'/v1/projects/{project_a}/memory/context?limit_bytes=256',csrf_token=False); expect(status,200,'contexto limitado')
expect(limited['limit_bytes'],256,'limite usado')
assert limited['omitted_by_limit'] >= 1, limited
assert len(limited['included_sources']) == len([item for item in limited['items'] if item['type']=='fact']) + len([item for item in limited['items'] if item['type']=='decision'])

# Preferência reutilizável atravessa projetos somente porque o dono a tornou explícita; revogação a remove.
pref=fact(project_a,'estilo-resposta','Prefiro respostas curtas com o próximo passo primeiro.',scope='workspace',classification='workspace',source_type='preference',ref='preferencia/dono',reusable=True)
status,preference=req('POST',f'/v1/projects/{project_a}/memory/facts',pref); expect(status,201,'preferência reutilizável')
status,ctxb=req('GET',f'/v1/projects/{project_b}/memory/context',csrf_token=False); expect(status,200,'preferência em outro projeto')
assert any('respostas curtas' in item.get('content','') for item in ctxb['items'])
status,revoked=req('POST',f"/v1/memory/facts/{preference['id']}/revoke-preference",{'reason':'não reutilizar'}); expect(status,200,'revogar preferência')
expect(revoked['revoked'],True,'marca de revogação')
status,ctxb=req('GET',f'/v1/projects/{project_b}/memory/context',csrf_token=False); expect(status,200,'contexto após revogação')
assert not any('respostas curtas' in item.get('content','') for item in ctxb['items'])

# Relato de cliente não atravessa para outro cliente no mesmo projeto compartilhado.
report=fact(project_a,'relato-cliente','Cliente A relatou falha intermitente na validação.',scope='client',classification='client',client='Cliente-A',source_type='client_report',ref='whatsapp/msg-sintetica')
status,client_fact=req('POST',f'/v1/projects/{project_a}/memory/facts',report); expect(status,201,'relato cliente A')
status,ctxa=req('GET',f'/v1/projects/{project_a}/memory/context?client_key=cliente-a',csrf_token=False); expect(status,200,'contexto cliente A')
assert any('Cliente A relatou' in item.get('content','') for item in ctxa['items'])
status,ctxc=req('GET',f'/v1/projects/{project_a}/memory/context?client_key=cliente-b',csrf_token=False); expect(status,200,'contexto cliente B')
assert not any('Cliente A relatou' in item.get('content','') for item in ctxc['items'])
status,ctxnone=req('GET',f'/v1/projects/{project_a}/memory/context',csrf_token=False); expect(status,200,'contexto sem cliente')
assert not any('Cliente A relatou' in item.get('content','') for item in ctxnone['items'])

# Decisão vinculada ao trecho, cliente e objetivo entra no contexto; revogação a retira.
decision_payload={'goal_id':goal_id,'client_key':'cliente-a','approved_excerpt':'Pode corrigir somente a validação sem ampliar escopo.','decision':'Escopo aprovado limitado à validação.','source_revision':'head-inicial','valid_until_unix':4102444800}
status,decision=req('POST',f'/v1/projects/{project_a}/memory/decisions',decision_payload); expect(status,201,'criar decisão')
status,ctxa=req('GET',f'/v1/projects/{project_a}/memory/context?client_key=cliente-a&goal_id={goal_id}',csrf_token=False); expect(status,200,'contexto com decisão')
assert any(item['type']=='decision' and 'validação' in item['decision'] for item in ctxa['items'])
# Um novo head/PR não apaga a escolha vigente; o contexto informa a revisão a que ela se vincula.
import subprocess
subprocess.run(['psql','-h','127.0.0.1','-U','fio_app','-d','fio_memory_test','-v','ON_ERROR_STOP=1','-c',f"SELECT set_config('app.workspace_id', '{os.environ['MEM_WORKSPACE']}', false); UPDATE projects SET head_sha='head-novo-pr' WHERE id='{project_a}'"],env={'PGPASSWORD':'fio_app'},check=True,stdout=subprocess.DEVNULL)
status,ctxa=req('GET',f'/v1/projects/{project_a}/memory/context?client_key=cliente-a&goal_id={goal_id}',csrf_token=False); expect(status,200,'contexto após novo PR')
assert any(item['type']=='decision' and item.get('source_revision')=='head-inicial' for item in ctxa['items'])
status,revoked_decision=req('POST',f"/v1/memory/decisions/{decision['id']}/revoke",{'reason':'escopo alterado'}); expect(status,200,'revogar decisão')
status,ctxa=req('GET',f'/v1/projects/{project_a}/memory/context?client_key=cliente-a&goal_id={goal_id}',csrf_token=False); expect(status,200,'contexto sem decisão revogada')
assert not any(item['type']=='decision' for item in ctxa['items'])

# Esquecimento apaga conteúdo e remove da recuperação, mantendo apenas metadados/tombstone.
status,forgotten=req('POST',f'/v1/memory/facts/{fact_a_id}/forget',{'reason':'pedido de exclusão'}); expect(status,200,'esquecer fato')
expect(forgotten['forgotten'],True,'marca de esquecimento')
status,ctx=req('GET',f'/v1/projects/{project_a}/memory/context?query=e2e',csrf_token=False); expect(status,200,'contexto após esquecimento')
assert not any('just e2e' in item.get('content','') for item in ctx['items'])
open('/tmp/fio-memory-fact-id','w').write(fact_a_id)
print(json.dumps({'fact_a_id':fact_a_id,'goal_id':goal_id}))
PY

# O esquecimento também remove conteúdo dos históricos; sobram ações e metadados.
original_refs=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_memory_test -tA \
  -c "SELECT set_config('app.workspace_id', '$workspace', false); SELECT count(*) FROM memory_fact_history WHERE content_before LIKE '%just check%' OR content_after LIKE '%just check%'" | tail -1 | tr -d '[:space:]')
[[ "$original_refs" == "0" ]]
history_count=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_memory_test -tA \
  -c "SELECT set_config('app.workspace_id', '$workspace', false); SELECT count(*) FROM memory_fact_history" | tail -1 | tr -d '[:space:]')
[[ "$history_count" -ge 5 ]]

login test-github-user-other
other_status=$(curl -sS -o /tmp/fio-memory-body -w '%{http_code}' \
  -H "Cookie: fio_session=$session_cookie" \
  "$base/v1/projects/$project_a/memory/context")
[[ "$other_status" == "404" ]]
other_list=$(curl -sS -o /tmp/fio-memory-body -w '%{http_code}' \
  -H "Cookie: fio_session=$session_cookie" \
  "$base/v1/projects/$project_a/memory/facts")
[[ "$other_list" == "404" ]]

echo 'memória validada: projetos homônimos, substituição de origem, correção, limite de contexto, preferência revogável, decisão vigente, isolamento por cliente/espaço e esquecimento'
