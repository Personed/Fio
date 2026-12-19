#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server -p fio-orchestrator
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_policy_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_policy_test;
CREATE DATABASE fio_policy_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4106
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_policy_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_policy_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
target/debug/fio-server >/tmp/fio-policy-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-policy-flow.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-policy-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-policy-headers -o /dev/null "$base/v1/auth/github/start"
  local location cookie
  location=$(extract_header location)
  cookie=$(extract_header set-cookie)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  cookie_state=$(printf '%s' "$cookie" | sed -n 's/fio_auth_state=\([^;]*\).*/\1/p')
  curl -sS -D /tmp/fio-policy-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$cookie_state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-policy-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-policy-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}
json_field() { python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1" < /tmp/fio-policy-body; }

login test-github-user
owner_session="$session_cookie"
owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-policy-body -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field workspace_id)
user=$(json_field user_id)
project_a=dddddddd-dddd-dddd-dddd-dddddddddddd
project_b=eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee
installation=ffffffff-ffff-ffff-ffff-ffffffffffff
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_policy_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-politica', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES
 ('$workspace', '$project_a', '$installation', 'repo-policy-a', 'octo-org/policy-a', 'ready', 'active'),
 ('$workspace', '$project_b', '$installation', 'repo-policy-b', 'octo-org/policy-b', 'ready', 'active');
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('$workspace', CURRENT_DATE, (CURRENT_DATE + 7)::date, 100, 'USD');
COMMIT;
SQL

POLICY_BASE="$base" POLICY_SESSION="$owner_session" POLICY_CSRF="$owner_csrf" POLICY_PROJECT_A="$project_a" POLICY_PROJECT_B="$project_b" POLICY_WORKSPACE="$workspace" python3 - <<'PY'
import base64, http.client, io, json, os, subprocess, tarfile, time

hostport=os.environ['POLICY_BASE'].removeprefix('http://')
session=os.environ['POLICY_SESSION']; csrf=os.environ['POLICY_CSRF']
project_a=os.environ['POLICY_PROJECT_A']; project_b=os.environ['POLICY_PROJECT_B']
workspace=os.environ['POLICY_WORKSPACE']
cookies=f'fio_session={session}; fio_csrf={csrf}'
denied_execution_ids=[]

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

def synthetic_node_package():
    stream=io.BytesIO()
    with tarfile.open(fileobj=stream,mode='w',format=tarfile.USTAR_FORMAT) as tar:
        content=b"console.log('teste sintetico de politica');\\n"
        info=tarfile.TarInfo('test.js')
        info.size=len(content)
        info.mode=0o644
        tar.addfile(info,io.BytesIO(content))
    return base64.b64encode(stream.getvalue()).decode()
PROJECT_PACKAGE={
    'format':'node22_script',
    'entry_name':'test.js',
    'command_args':['policy-test'],
    'content_base64':synthetic_node_package(),
}

def execute(key,idem,project=project_a,goal=None,client=None,reservation='',delay=0,arguments=None,reason='teste de política token=segredo-sintetico'):
    payload={'idempotency_key':idem,'tool_key':key,'project_id':project,'goal_id':goal,'client_key':client,
             'reservation_key':reservation,'reason':reason,'delay_seconds':delay,'arguments':arguments or {}}
    if key=='project.test_run':
        payload['package']=PROJECT_PACKAGE
    return req('POST','/v1/tool-executions',payload)

def audit(execution_id):
    status,rows=req('GET',f'/v1/tool-policy-audit?execution_id={execution_id}',csrf_token=False)
    expect(status,200,'auditoria da execução')
    return rows

def wait_execution(execution_id,wanted,timeout=10):
    deadline=time.time()+timeout
    while time.time()<deadline:
        status,body=req('GET',f'/v1/tool-executions/{execution_id}',csrf_token=False)
        expect(status,200,'consultar execução')
        if body['status']==wanted: return body
        time.sleep(0.25)
    raise SystemExit(f'execução {execution_id} não chegou a {wanted}: {body}')

create_goal={
 'idempotency_key':'policy-goal','title':'Testar política','action':'avaliar ferramenta','success_condition':'matriz sem efeito negado',
 'project_id':project_a,'priority':10,'budget_amount':100,'budget_currency':'USD',
 'wait_condition':{'type':'deadline','deadline_unix':4102444800},
 'criteria':[{'key':'c1','description':'política aplicada','expected_proof':{'kind':'test'},'review_policy':'required','source_versions':{}}]
}
status,goal=req('POST','/v1/goals',create_goal); expect(status,201,'criar objetivo')
goal_id=goal['id']

status,tools=req('GET','/v1/tools',csrf_token=False); expect(status,200,'registro de ferramentas')
keys={tool['key']:tool for tool in tools}
for key,capability in [('project.read','read'),('media.transcribe','transcribe'),('project.test_run','test'),('pr.propose','propose_pr'),('review.request','request_review'),('preview.create','create_preview'),('message.send','send_message')]:
    assert key in keys and keys[key]['capability']==capability, (key,capability)
assert keys['repo.merge']['pilot_allowed'] is False and keys['deployment.publish']['pilot_allowed'] is False
assert all('destination' in tool and 'effect' in tool and 'operation_kind' in tool for tool in tools)

# Leitura é padrão dentro da autorização atual e executa sem concessão adicional.
status,read_execution=execute('project.read','read-default',goal=goal_id)
expect(status,201,'leitura padrão autorizada')
read_execution=wait_execution(read_execution['id'],'completed')
assert read_execution['result']['project']['name']=='octo-org/policy-a'
read_audit=audit(read_execution['id'])
assert [row['decision'] for row in read_audit]==['allowed','allowed'],read_audit
assert not any('segredo-sintetico' in json.dumps(row) for row in read_audit),read_audit
assert not any('segredo-sintetico' in row['reason'] for row in read_audit),read_audit

# Escopo divergente é negado na admissão e não cria trabalho.
status,denied_scope=execute('project.read','read-wrong-project',project=project_b,goal=goal_id)
expect(status,403,'escopo divergente')
expect(denied_scope['status'],'denied','estado de escopo divergente')
denied_execution_ids.append(denied_scope['id'])
rows=audit(denied_scope['id'])
expect(len(rows),1,'somente auditoria de admissão para negado')
expect(rows[0]['deny_reason'],'goal_project_mismatch','motivo de escopo divergente')

# Comando vindo de README/argumento não concede execução; sem concessão explícita não há efeito.
reserve={'operation_kind':'microvm','operation_key':'policy-test-run','worst_case_amount':1,'currency':'USD','reason':'teste autorizado'}
status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',reserve); expect(status,201,'reserva para teste')
status,readme_denied=execute('project.test_run','readme-command',goal=goal_id,reservation='policy-test-run',arguments={'readme_command':'merge --admin','secret':'valor-secreto'})
expect(status,403,'comando de README sem concessão')
expect(readme_denied['status'],'denied','README não concede direito')
denied_execution_ids.append(readme_denied['id'])
rows=audit(readme_denied['id'])
expect(rows[0]['deny_reason'],'grant_missing_or_exhausted','motivo sem concessão')
assert 'merge --admin' not in json.dumps(rows),rows
assert 'valor-secreto' not in json.dumps(rows),rows

# Saldo insuficiente impede a reserva e a operação custosa não passa da política.
too_much={'operation_kind':'microvm','operation_key':'policy-too-expensive','worst_case_amount':200,'currency':'USD'}
status,body=req('POST',f'/v1/goals/{goal_id}/cost-reservations',too_much); expect(status,409,'reserva acima do saldo')
status,no_balance=execute('project.test_run','insufficient-balance',goal=goal_id,reservation='policy-too-expensive')
expect(status,403,'execução sem saldo')
expect(no_balance['status'],'denied','sem saldo não cria efeito')
denied_execution_ids.append(no_balance['id'])
rows=audit(no_balance['id'])
assert rows[0]['deny_reason'] in ('cost_reservation_not_found','missing_cost_reservation'),rows

# Concessão delimitada autoriza teste; o trabalho fica em fila durável para o orquestrador Firecracker separado.
grant_payload={'capability':'test','project_id':project_a,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800}
status,grant=req('POST','/v1/tool-grants',grant_payload); expect(status,201,'concessão de teste')
status,test_execution=execute('project.test_run','authorized-test',goal=goal_id,reservation='policy-test-run')
expect(status,201,'teste autorizado')
status,test_execution=req('GET',f"/v1/tool-executions/{test_execution['id']}",csrf_token=False)
expect(status,200,'consultar execução autorizada')
expect(test_execution['status'],'queued','execução de projeto aguardando orquestrador')
rows=audit(test_execution['id'])
assert [row['decision'] for row in rows]==['allowed'],rows
assert rows[0]['phase']=='admission',rows

# A mesma reserva não pode alimentar duas execuções independentes.
status,duplicate_cost=execute('project.test_run','duplicate-cost-allocation',goal=goal_id,reservation='policy-test-run')
expect(status,403,'reserva reutilizada em outra execução')
expect(duplicate_cost['status'],'denied','reserva duplicada negada')
denied_execution_ids.append(duplicate_cost['id'])
rows=audit(duplicate_cost['id'])
expect(rows[0]['deny_reason'],'cost_reservation_already_allocated','motivo de reserva já alocada')

# Uso único da concessão é imposto atomicamente.
reserve_exhausted={'operation_kind':'microvm','operation_key':'policy-exhausted-test','worst_case_amount':1,'currency':'USD'}
status,body=req('POST',f'/v1/goals/{goal_id}/cost-reservations',reserve_exhausted); expect(status,201,'reserva para concessão esgotada')
status,exhausted=execute('project.test_run','exhausted-test',goal=goal_id,reservation='policy-exhausted-test')
expect(status,403,'uso além da concessão')
expect(exhausted['status'],'denied','concessão esgotada negada')
denied_execution_ids.append(exhausted['id'])
rows=audit(exhausted['id'])
expect(rows[0]['deny_reason'],'grant_missing_or_exhausted','motivo de concessão esgotada')

# Merge e publicação continuam indisponíveis no piloto mesmo se solicitados.
for key in ('repo.merge','deployment.publish'):
    status,blocked=execute(key,f'blocked-{key}',goal=goal_id)
    expect(status,403,f'{key} indisponível')
    expect(blocked['status'],'denied',f'{key} negado')
    denied_execution_ids.append(blocked['id'])
    rows=audit(blocked['id'])
    expect(rows[0]['deny_reason'],'unavailable_in_pilot',f'motivo de {key}')

# Disputa simultânea pela mesma reserva converge para uma única admissão.
reserve_concurrent={'operation_kind':'microvm','operation_key':'policy-concurrent-test','worst_case_amount':1,'currency':'USD'}
status,body=req('POST',f'/v1/goals/{goal_id}/cost-reservations',reserve_concurrent); expect(status,201,'reserva para disputa de execução')
grant_concurrent=dict(grant_payload); grant_concurrent['uses_allowed']=5
status,grantc=req('POST','/v1/tool-grants',grant_concurrent); expect(status,201,'concessão para disputa de execução')
from concurrent.futures import ThreadPoolExecutor
def concurrent_execution(i):
    return execute('project.test_run',f'concurrent-cost-{i}',goal=goal_id,reservation='policy-concurrent-test')
with ThreadPoolExecutor(max_workers=5) as pool:
    concurrent_results=list(pool.map(concurrent_execution,range(5)))
created=[body for status,body in concurrent_results if status==201]
conflicted=[body for status,body in concurrent_results if status==403]
expect(len(created),1,'uma execução autorizada na disputa de reserva')
expect(len(conflicted),4,'quatro execuções negadas na disputa de reserva')
for body in conflicted:
    denied_execution_ids.append(body['id'])
    rows=audit(body['id'])
    expect(rows[0]['deny_reason'],'cost_reservation_already_allocated','motivo de disputa de reserva')

# Revogação durante a fila: agenda com atraso, revoga antes do worker e observa cancelamento sem efeito.
reserve2={'operation_kind':'microvm','operation_key':'policy-revoke-test','worst_case_amount':1,'currency':'USD'}
status,reservation2=req('POST',f'/v1/goals/{goal_id}/cost-reservations',reserve2); expect(status,201,'reserva para revogação')
grant_revoke_payload=dict(grant_payload); grant_revoke_payload['uses_allowed']=1; grant_revoke_payload['client_key']='cliente-politica'
status,grant2=req('POST','/v1/tool-grants',grant_revoke_payload); expect(status,201,'concessão revogável')
status,revoked_execution=execute('project.test_run','revoked-in-queue',goal=goal_id,client='cliente-politica',reservation='policy-revoke-test',delay=6)
expect(status,201,'execução enfileirada antes da revogação')
execution_id=revoked_execution['id']
status,revoked=req('POST',f"/v1/tool-grants/{grant2['id']}/revoke",{'reason':'dono revogou durante a fila'}); expect(status,200,'revogar concessão')
expect(revoked['revoked'],True,'marcação de revogação')
time.sleep(6.4)
worker_env=dict(os.environ)
worker_env['DATABASE_URL']='postgres://fio_app:fio_app@127.0.0.1:5432/fio_policy_test'
worker_env['FIO_CONTROL_SECRET']='segredo-de-controle-sintetico-com-32bytes'
worker_env['RUST_LOG']='warn'
for _ in range(6):
    worker=subprocess.run(['sudo','-n','env',*(f'{key}={value}' for key,value in worker_env.items() if key in ('DATABASE_URL','FIO_CONTROL_SECRET','RUST_LOG')),'target/debug/fio-orchestrator','--once'],capture_output=True,text=True,timeout=30)
    if worker.returncode!=0:
        raise SystemExit(f'orquestrador falhou: {worker.stdout}\\n{worker.stderr}')
    try:
        outcome=json.loads(worker.stdout)
    except json.JSONDecodeError:
        raise SystemExit(f'saída inválida do orquestrador: {worker.stdout}\\n{worker.stderr}')
    status,current=req('GET',f'/v1/tool-executions/{execution_id}',csrf_token=False)
    if current['status'] in ('failed','cancelled','uncertain','completed'):
        break
final=wait_execution(execution_id,'failed',timeout=8)
assert 'concessão' in final['terminal_reason'],final
rows=audit(execution_id)
assert [row['decision'] for row in rows]==['allowed','denied'],rows
assert rows[1]['phase']=='execution' and 'nenhum código executado' in rows[1]['result'],rows
denied_execution_ids.append(execution_id)

# Repetição idempotente devolve a mesma execução; payload divergente na mesma chave é recusado.
status,repeat=execute('project.test_run','authorized-test',goal=goal_id,reservation='policy-test-run')
expect(status,200,'repetição idempotente da execução')
expect(repeat['id'],test_execution['id'],'mesma execução idempotente')
status,conflict=execute('project.test_run','authorized-test',goal=goal_id,reservation='policy-test-run',arguments={'different':True})
expect(status,409,'mesma chave com payload divergente')
open('/tmp/policy-denied-ids','w').write('\n'.join(item for item in denied_execution_ids if item != execution_id))
open('/tmp/policy-revoked-id','w').write(execution_id)
print(json.dumps({'denied':len(denied_execution_ids),'revoked_execution':execution_id,'read_execution':read_execution['id']}))
PY

# Todo execution_id negado/cancelado não possui job; o único trabalho autorizado não simula efeito externo.
export POLICY_VALIDATION_WORKSPACE="$workspace"
python3 - <<'PY'
import os, subprocess
workspace=os.environ['POLICY_VALIDATION_WORKSPACE']
ids=[line.strip() for line in open('/tmp/policy-denied-ids') if line.strip()]
assert ids
for execution_id in ids:
    sql=("SELECT set_config('app.workspace_id', '%s', false);"
         "SELECT count(*) FROM jobs WHERE payload->>'execution_id'='%s'") % (workspace,execution_id)
    output=subprocess.check_output(['psql','-h','127.0.0.1','-U','fio_app','-d','fio_policy_test','-tA','-c',sql],env={'PGPASSWORD':'fio_app'},text=True)
    count=output.strip().splitlines()[-1].strip()
    assert count=='0', (execution_id,count)
PY

login test-github-user-other
other_status=$(curl -sS -o /tmp/fio-policy-body -w '%{http_code}' \
  -H "Cookie: fio_session=$session_cookie" \
  "$base/v1/tools")
[[ "$other_status" == "200" ]]
other_execution=$(curl -sS -o /tmp/fio-policy-body -w '%{http_code}' \
  -H "Cookie: fio_session=$session_cookie" \
  "$base/v1/tool-executions/aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa")
[[ "$other_execution" == "404" ]]

echo 'políticas validadas: registro tipado, leitura padrão, concessões delimitadas, custo, escopo, comando externo sem autoridade, merge/publicação bloqueados, fila separada para orquestrador Firecracker, revogação antes do efeito, auditoria saneada e zero jobs em decisões negadas'
