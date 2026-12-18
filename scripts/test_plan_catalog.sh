#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_plan_catalog_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_plan_catalog_test;
CREATE DATABASE fio_plan_catalog_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4116
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_plan_catalog_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_plan_catalog_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
target/debug/fio-server >/tmp/fio-plan-catalog-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-plan-catalog-flow.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-plan-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-plan-headers -o /dev/null "$base/v1/auth/github/start"
  local location
  location=$(extract_header location)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  curl -sS -D /tmp/fio-plan-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-plan-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-plan-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}
json_field() { python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1" < /tmp/fio-plan-body; }

login test-github-user
owner_session="$session_cookie"; owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-plan-body -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field workspace_id)
user=$(json_field user_id)
project=abababab-abab-abab-abab-abababababab
installation=cdcdcdcd-cdcd-cdcd-cdcd-cdcdcdcdcdcd
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_plan_catalog_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-planos', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$workspace', '$project', '$installation', 'repo-planos', 'octo-org/planos', 'ready', 'active');
COMMIT;
SQL

login test-github-user-other
expired_session="$session_cookie"; expired_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-plan-body -H "Cookie: fio_session=$expired_session" "$base/v1/auth/session"
expired_workspace=$(json_field workspace_id)
expired_user=$(json_field user_id)
expired_project=efefefef-efef-efef-efef-efefefefefef
expired_installation=dededede-dede-dede-dede-dededededede
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_plan_catalog_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$expired_workspace', true), set_config('app.user_id', '$expired_user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$expired_workspace', '$expired_installation', 'github', 'instalacao-expirada', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$expired_workspace', '$expired_project', '$expired_installation', 'repo-expirado', 'octo-org/expirado', 'ready', 'active');
COMMIT;
SQL

export PLAN_BASE="$base" OWNER_SESSION="$owner_session" OWNER_CSRF="$owner_csrf" PROJECT="$project" WORKSPACE="$workspace" USER_ID="$user"
export EXPIRED_SESSION="$expired_session" EXPIRED_CSRF="$expired_csrf" EXPIRED_PROJECT="$expired_project" EXPIRED_WORKSPACE="$expired_workspace" EXPIRED_USER="$expired_user"
python3 - <<'PY' >/tmp/fio-plan-catalog-result.json
import http.client, json, os, re, subprocess

conn=http.client.HTTPConnection('127.0.0.1:4116')
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
csrf=os.environ['OWNER_CSRF']; project=os.environ['PROJECT']; workspace=os.environ['WORKSPACE']; user=os.environ['USER_ID']

def req(method,path,payload=None,csrf_token=True):
    body=None if payload is None else json.dumps(payload)
    headers={'content-type':'application/json','cookie':cookies}
    if csrf_token: headers['x-fio-csrf']=csrf
    conn.request(method,path,body=body,headers=headers)
    response=conn.getresponse(); data=response.read().decode()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

def need(status,expected,label):
    if status!=expected: raise SystemExit(f'{label}: esperado {expected}, observado {status}')

def sql(command,user_name='fio_app',password='fio_app',check=True):
    return subprocess.run(['psql','-At','-h','127.0.0.1','-U',user_name,'-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',command],env={'PGPASSWORD':password},stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,check=check)

def workspace_sql(command,**kwargs):
    return sql(f"BEGIN; SELECT set_config('app.workspace_id', '{workspace}', true), set_config('app.user_id', '{user}', true); {command}; COMMIT;",**kwargs)

# Catálogo é legível antes de qualquer cobrança; não há rota para o cliente conceder plano a si mesmo.
status,initial=req('GET','/v1/account/plan',csrf_token=False); need(status,200,'catálogo inicial')
assert initial['current'] is None
catalog={row['plan_key']:row for row in initial['catalog']}
assert sorted(catalog)==['pro','solo','trial']
assert catalog['trial']['limits']['active_projects']==1
assert catalog['trial']['limits']['concurrent_operations']==1
assert catalog['trial']['limits']['included_units']==30
assert catalog['solo']['limits']['active_projects']==3
assert catalog['pro']['limits']['active_projects']==10
assert catalog['pro']['limits']['concurrent_operations']==2
assert 'model.inference' in catalog['trial']['included_tools']
status,body=req('POST','/v1/account/plan',{'plan_key':'pro','included_units':999999})
assert status in (404,405), status

goal={
 'idempotency_key':'goal-plan-catalog','title':'Planejar com plano trial','action':'analisar antes de agir',
 'success_condition':'acesso ao plano aplicado','project_id':project,'priority':10,'budget_amount':100,
 'budget_currency':'USD','request_text':'Pedido sintético de assinatura.','expected_outcome':'Inferência admitida conforme contrato.',
 'request_origin':'internal','criteria':[],'clients':[],'sources':[],'criterion_links':[],
}
status,body=req('POST','/v1/goals',goal); need(status,201,'criar objetivo')
goal_id=body['id']
path=f'/v1/goals/{goal_id}/model-invocations'

# Parâmetros do cliente tentando escolher Pro são ignorados; o contrato trial aplicado permanece.
first_payload={'idempotency_key':'plano-inferencia-1','selected_model':'modelo-teste-v1','plan_key':'pro','included_units':999999,'concurrent_operations':99}
status,first=req('POST',path,first_payload); need(status,201,'primeira inferência trial')
assert first['status']=='pending'
status,account=req('GET','/v1/account/plan',csrf_token=False); need(status,200,'conta após inferência')
current=account['current']
assert current['plan_key']=='trial' and current['catalog_version']==1
assert current['access_state']=='trialing'
assert len(current['contract_digest'])==64
assert current['contract']['schema']=='fio-plan-contract-v1'
assert current['contract']['limits']['concurrent_operations']==1
assert current['contract']['limits']['included_units']==30
assert 'model.inference' in current['contract']['included_tools']
assert current['usage']['reserved']>0
assert current['contract']['limits']['concurrent_operations']!=99
assert current['contract']['conversion']['schema']=='fio-plan-conversion-v1'
assert current['contract']['conversion']['external_costs']=='visible_never_double_debited'
assert current['contract']['external_cost_policy']['never_double_debited'] is True
trial_duration=sql(f"SELECT set_config('app.workspace_id', '{workspace}', false), set_config('app.user_id', '{user}', false); SELECT (period_start=created_at::date)::text || ':' || (period_end-period_start)::text FROM usage_periods WHERE workspace_id='{workspace}'")
assert trial_duration.stdout.strip().splitlines()[-1]=='true:7',trial_duration.stdout

# Uma segunda operação distinta é bloqueada antes de enfileirar quando já há execução ativa no limite do plano.
workspace_sql("UPDATE model_invocations SET status='running', started_at=now() WHERE workspace_id='%s' AND id='%s'" % (workspace,first['id']))
second_payload={'idempotency_key':'plano-inferencia-2','selected_model':'modelo-teste-v1'}
status,denied=req('POST',path,second_payload); need(status,403,'segunda simultânea')
assert denied['error']=='plan_not_entitled'

# Termos do catálogo e contrato aplicado não podem ser reescritos; só nova versão/período ou ajuste auditado.
catalog_update=sql("UPDATE plan_catalog_versions SET included_units=31 WHERE plan_key='trial' AND version=1",user_name='fio_migrator',password='fio_migrator',check=False)
assert catalog_update.returncode!=0 and 'imutáveis' in catalog_update.stderr, catalog_update.stderr
contract_update=workspace_sql("UPDATE usage_periods SET contract=contract || '{\"included_units\":999999}'::jsonb WHERE workspace_id='%s'" % workspace,check=False)
assert contract_update.returncode!=0 and 'imutável' in contract_update.stderr, contract_update.stderr

# O papel da aplicação lê, mas não escreve o catálogo comercial.
catalog_insert=sql("INSERT INTO plan_catalog_versions (plan_key, version, display_name, lifecycle_status, currency, periodicity, provider_price_id, active_projects, concurrent_operations, included_units, execution_minutes, media_retention_days, message_units, integration_units, included_tools, conversion) VALUES ('trial', 99, 'Bypass', 'active', 'USD', 'once', 'bypass', 99, 99, 999999, 999999, 365, 999, 99, '[]'::jsonb, '{}'::jsonb)",check=False)
assert catalog_insert.returncode!=0 and 'permission denied' in catalog_insert.stderr, catalog_insert.stderr

# Versão antiga permanece no contrato já copiado; versão nova vale somente para períodos iniciados depois.
version_change=sql("""BEGIN;
UPDATE plan_catalog_versions SET lifecycle_status='retired' WHERE plan_key='trial' AND version=1;
INSERT INTO plan_catalog_versions (plan_key, version, display_name, lifecycle_status, currency, periodicity, provider_price_id, active_projects, concurrent_operations, included_units, execution_minutes, media_retention_days, message_units, integration_units, included_tools, conversion) VALUES ('trial', 2, 'Avaliação controlada v2', 'active', 'USD', 'once', 'test_trial_v2', 2, 1, 45, 45, 7, 5, 2, '[\"model.inference\", \"project.read\", \"evidence.read\"]'::jsonb, '{\"schema\":\"fio-plan-conversion-v2\",\"credits_per_execution_minute\":1,\"rounding\":\"per_operation_ceiling\",\"external_costs\":\"visible_never_double_debited\"}'::jsonb);
COMMIT;""",user_name='fio_migrator',password='fio_migrator')
assert version_change.returncode==0, version_change.stderr
status,after_retire=req('GET','/v1/account/plan',csrf_token=False); need(status,200,'contrato antigo após nova versão')
assert after_retire['current']['catalog_version']==1
assert after_retire['current']['contract']['limits']['included_units']==30
assert after_retire['current']['contract']['conversion']['schema']=='fio-plan-conversion-v1'
reverse_transition=sql("UPDATE plan_catalog_versions SET lifecycle_status='active' WHERE plan_key='trial' AND version=1",user_name='fio_migrator',password='fio_migrator',check=False)
assert reverse_transition.returncode!=0 and 'transição' in reverse_transition.stderr, reverse_transition.stderr
versioning_workspace='fafafafa-fafa-fafa-fafa-fafafafafafa'
inserted_period=sql(f"""BEGIN;
SELECT set_config('app.workspace_id', '{versioning_workspace}', true), set_config('app.user_id', '{user}', true);
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('{versioning_workspace}', CURRENT_DATE, CURRENT_DATE + 30, 45, 'USD');
COMMIT;""")
assert inserted_period.returncode==0, inserted_period.stderr
provisioned=sql(f"""SELECT set_config('app.workspace_id', '{versioning_workspace}', false), set_config('app.user_id', '{user}', false);
SELECT catalog_version::text || ':' || (contract->'limits'->>'included_units') || ':' || (contract->'conversion'->>'schema') FROM usage_periods WHERE workspace_id='{versioning_workspace}';""")
match=re.search(r'(?m)^(\d+):(\d+):(fio-plan-conversion-v\d+)$',provisioned.stdout)
assert match and match.groups()==('2','45','fio-plan-conversion-v2'), (provisioned.stdout,provisioned.stderr)

# Quando a operação anterior sai do estado ativo, outra inferência pode ser admitida sem trocar de plano.
workspace_sql("UPDATE model_invocations SET status='failed', finished_at=now() WHERE workspace_id='%s' AND id='%s'" % (workspace,first['id']))
status,second=req('POST',path,second_payload); need(status,201,'segunda após liberação')
assert second['id']!=first['id']

# Leitura, histórico e exportação continuam acessíveis quando a conta entra em leitura; nova execução é bloqueada.
workspace_sql("UPDATE usage_periods SET access_state='read_only' WHERE workspace_id='%s'" % workspace)
status,denied_readonly=req('POST',path,{'idempotency_key':'plano-inferencia-3','selected_model':'modelo-teste-v1'}); need(status,403,'execução em leitura')
assert denied_readonly['error']=='plan_not_entitled'
status,denied_cost=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'media','operation_key':'media-readonly-bypass','worst_case_amount':1,'currency':'USD'})
assert status==403 and denied_cost.get('error')=='plan_not_entitled', (status,denied_cost)
status,readonly=req('GET','/v1/account/plan',csrf_token=False); need(status,200,'leitura após read_only')
assert readonly['current']['access_state']=='read_only'
assert readonly['support']['read_access_after_cancel'] is True
assert readonly['export']['contract_copies_immutable'] is True
assert readonly['export']['client_plan_parameters_accepted'] is False
assert len(readonly['history'])==1

# Um período vencido não é renovado silenciosamente: a conta mantém histórico/exportação, mas não enfileira novo custo.
expired_conn=http.client.HTTPConnection('127.0.0.1:4116')
expired_cookies=f"fio_session={os.environ['EXPIRED_SESSION']}; fio_csrf={os.environ['EXPIRED_CSRF']}"
expired_csrf=os.environ['EXPIRED_CSRF']; expired_project=os.environ['EXPIRED_PROJECT']; expired_workspace=os.environ['EXPIRED_WORKSPACE']; expired_user=os.environ['EXPIRED_USER']
def expired_req(method,path,payload=None,csrf_token=True):
    body=None if payload is None else json.dumps(payload)
    headers={'content-type':'application/json','cookie':expired_cookies}
    if csrf_token: headers['x-fio-csrf']=expired_csrf
    expired_conn.request(method,path,body=body,headers=headers)
    response=expired_conn.getresponse(); data=response.read().decode()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

def expired_sql(command,**kwargs):
    return sql(f"BEGIN; SELECT set_config('app.workspace_id', '{expired_workspace}', true), set_config('app.user_id', '{expired_user}', true); {command}; COMMIT;",**kwargs)

expired_goal=dict(goal)
expired_goal['idempotency_key']='goal-plan-expired'
expired_goal['project_id']=expired_project
status,body=expired_req('POST','/v1/goals',expired_goal); need(status,201,'objetivo de período vencido')
expired_goal_id=body['id']
expired_sql("INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency) VALUES ('%s', CURRENT_DATE - 10, CURRENT_DATE - 3, 30, 'USD')" % expired_workspace)
status,expired_denied=expired_req('POST',f'/v1/goals/{expired_goal_id}/model-invocations',{'idempotency_key':'expired-inference','selected_model':'modelo-teste-v1'})
assert status==403, (status,expired_denied)
status,expired_account=expired_req('GET','/v1/account/plan',csrf_token=False); need(status,200,'histórico de período vencido')
assert expired_account['current'] is None
assert len(expired_account['history'])==1
assert expired_account['history'][0]['access_state']=='trialing'

print(json.dumps({
 'stage':'plan_catalog_ok',
 'goal_id':goal_id,
 'first_invocation':first['id'],
 'second_invocation':second['id'],
 'plan_key':current['plan_key'],
 'contract_digest':current['contract_digest'],
 'denied_error':denied['error'],
 'read_only_error':denied_readonly['error'],
 'read_only_cost_error':denied_cost['error'],
 'catalog_plans':sorted(catalog),
 'expired_goal_id':expired_goal_id,
 'old_contract_version':after_retire['current']['catalog_version'],
 'new_period_catalog_version':int(match.group(1)),
 'new_period_included_units':int(match.group(2)),
 'trial_period_days':int(trial_duration.stdout.strip().splitlines()[-1].split(':')[1]),
},indent=2,ensure_ascii=False))
PY

echo "catálogo e contrato de planos validados"
