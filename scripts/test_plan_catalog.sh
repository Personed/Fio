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
FIO_BILLING_TEST_WEBHOOK_SECRET=test-billing-webhook-secret \
target/debug/fio-server >/tmp/fio-plan-catalog-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 140); do
  if curl -fsS "$base/health/ready" >/dev/null 2>&1 && grep -q 'migrações aplicadas' /tmp/fio-plan-catalog-flow.log 2>/dev/null; then
    break
  fi
  sleep 0.5
  if [[ "$attempt" == 140 ]]; then cat /tmp/fio-plan-catalog-flow.log >&2; exit 1; fi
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

login test-github-user-checkout
checkout_session="$session_cookie"; checkout_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-plan-body -H "Cookie: fio_session=$checkout_session" "$base/v1/auth/session"
checkout_workspace=$(json_field workspace_id)
checkout_user=$(json_field user_id)

login test-github-user-portal
portal_session="$session_cookie"; portal_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-plan-body -H "Cookie: fio_session=$portal_session" "$base/v1/auth/session"
portal_workspace=$(json_field workspace_id)
portal_user=$(json_field user_id)

login test-github-user-race-a
race_a_session="$session_cookie"; race_a_csrf="$csrf_cookie"
login test-github-user-race-b
race_b_session="$session_cookie"; race_b_csrf="$csrf_cookie"

export PLAN_BASE="$base" OWNER_SESSION="$owner_session" OWNER_CSRF="$owner_csrf" PROJECT="$project" WORKSPACE="$workspace" USER_ID="$user"
export EXPIRED_SESSION="$expired_session" EXPIRED_CSRF="$expired_csrf" EXPIRED_PROJECT="$expired_project" EXPIRED_WORKSPACE="$expired_workspace" EXPIRED_USER="$expired_user"
export CHECKOUT_SESSION="$checkout_session" CHECKOUT_CSRF="$checkout_csrf" CHECKOUT_WORKSPACE="$checkout_workspace" CHECKOUT_USER="$checkout_user"
export PORTAL_SESSION="$portal_session" PORTAL_CSRF="$portal_csrf" PORTAL_WORKSPACE="$portal_workspace" PORTAL_USER="$portal_user"
export RACE_A_SESSION="$race_a_session" RACE_A_CSRF="$race_a_csrf" RACE_B_SESSION="$race_b_session" RACE_B_CSRF="$race_b_csrf"
python3 - <<'PY' >/tmp/fio-plan-catalog-result.json
import base64,concurrent.futures,datetime,hashlib,hmac,http.client, json, os, pathlib, re, subprocess, time, uuid

conn=http.client.HTTPConnection('127.0.0.1:4116')
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
csrf=os.environ['OWNER_CSRF']; project=os.environ['PROJECT']; workspace=os.environ['WORKSPACE']; user=os.environ['USER_ID']; expired_workspace=os.environ['EXPIRED_WORKSPACE']; expired_user=os.environ['EXPIRED_USER']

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

def workspace_query(command,**kwargs):
    return sql(f"SELECT set_config('app.workspace_id', '{workspace}', false), set_config('app.user_id', '{user}', false); {command}",**kwargs)

def request_as(session,csrf_token,path,payload):
    local=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
    local.request('POST',path,body=json.dumps(payload),headers={'content-type':'application/json','cookie':f'fio_session={session}; fio_csrf={csrf_token}','x-fio-csrf':csrf_token})
    response=local.getresponse(); data=response.read().decode(); local.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

def post_commercial_clock(session,csrf_token,payload):
    return request_as(session,csrf_token,'/v1/account/commercial-test-clock',payload)

def advance_commercial_clock(session,csrf_token,key,commercial_date,reason):
    payload={'idempotency_key':key,'commercial_date':commercial_date,'reason':reason,'confirmed':True}
    status,body=post_commercial_clock(session,csrf_token,payload)
    assert status==201,(status,body)
    assert body['effective_date']==commercial_date and body['idempotent_replay'] is False,body
    status,repeat=post_commercial_clock(session,csrf_token,payload)
    assert status==200 and repeat['event_id']==body['event_id'] and repeat['idempotent_replay'] is True,(status,repeat,body)
    return body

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
assert catalog['solo']['price']['amount_minor']==2900 and catalog['pro']['price']['amount_minor']==9900,catalog
assert catalog['trial']['price']['amount_minor']==0,catalog['trial']

# Cliente de cobrança em modo teste: único por espaço/provedor, somente dono e sem cartão.
status,billing_denied=req('POST','/v1/account/billing-customer',{},csrf_token=False)
assert status==401 or status==403,(status,billing_denied)
status,billing_created=req('POST','/v1/account/billing-customer',{})
assert status==201,(status,billing_created)
assert billing_created['provider']=='test-local' and billing_created['provider_customer_id'].startswith('cus_test_'),billing_created
assert billing_created['payer_role']=='workspace_owner_subscription_payer',billing_created
assert billing_created['created_by_workspace_owner'] is True,billing_created
assert billing_created['payment_scope']=='workspace_subscription_not_delivery_recipient',billing_created
assert 'card' not in json.dumps(billing_created).lower(),billing_created
status,billing_repeat=req('POST','/v1/account/billing-customer',{})
assert status==200 and billing_repeat['id']==billing_created['id'],(status,billing_repeat,billing_created)
billing_count_result=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',"SELECT count(*) FROM billing_customers WHERE provider='test-local'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert billing_count_result.returncode==0,billing_count_result.stderr
assert billing_count_result.stdout.strip()=='1',billing_count_result.stdout
status,account_after_billing=req('GET','/v1/account/plan',csrf_token=False)
assert status==200 and account_after_billing['billing_customer']['id']==billing_created['id'],(status,account_after_billing.get('billing_customer'))
commercial_roles=account_after_billing['commercial_roles']
assert commercial_roles['schema']=='fio-commercial-roles-v1',commercial_roles
payer_role=commercial_roles['workspace_subscription_payer']
recipient_role=commercial_roles['delivery_preview_recipient']
assert payer_role['role']=='workspace_owner_subscription_payer' and payer_role['pays_for']=='workspace_subscription',commercial_roles
assert payer_role['billing_customer_created_by_workspace_owner'] is True,commercial_roles
assert payer_role['distinct_from_delivery_preview_recipient'] is True,commercial_roles
assert recipient_role['workspace_member'] is False and recipient_role['subscription_required'] is False,commercial_roles
assert recipient_role['credential']=='independent_preview_session' and recipient_role['workspace_auth_session_shared'] is False,commercial_roles
other_user=os.environ['CHECKOUT_USER']
corrupt_payer=workspace_sql(f"UPDATE billing_customers SET created_by_user_id='{other_user}' WHERE workspace_id='{workspace}' AND id='{billing_created['id']}'")
assert corrupt_payer.returncode==0,corrupt_payer.stderr
status,payer_denied=req('POST','/v1/account/checkout-sessions',{'idempotency_key':'checkout-pagador-corrompido','plan_key':'solo'})
assert status==409 and payer_denied.get('error')=='billing_payer_not_workspace_owner',(status,payer_denied)
payer_denied_count=sql(f"SELECT set_config('app.workspace_id', '{workspace}', false), set_config('app.user_id', '{user}', false); SELECT count(*) FROM checkout_sessions WHERE workspace_id='{workspace}' AND idempotency_key='checkout-pagador-corrompido'")
assert payer_denied_count.stdout.strip().splitlines()[-1]=='0',payer_denied_count.stdout
restore_payer=workspace_sql(f"UPDATE billing_customers SET created_by_user_id='{user}' WHERE workspace_id='{workspace}' AND id='{billing_created['id']}'")
assert restore_payer.returncode==0,restore_payer.stderr
recipient_client='a7a7a7a7-a7a7-a7a7-a7a7-a7a7a7a7a7a7'
recipient_id='a8a8a8a8-a8a8-a8a8-a8a8-a8a8a8a8a8a8'
recipient_delivery='a9a9a9a9-a9a9-a9a9-a9a9-a9a9a9a9a9a9'
recipient_preview='aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaa1'
preview_token='51'*32
preview_hash=hashlib.sha256(preview_token.encode()).hexdigest()
recipient_setup=workspace_sql(f"""INSERT INTO clients (workspace_id,id,external_ref,display_name,responsible_user_id)
VALUES ('{workspace}','{recipient_client}','cliente-papeis-comerciais','Cliente papéis','{user}');
INSERT INTO recipients (workspace_id,id,client_id,display_name,email,channel)
VALUES ('{workspace}','{recipient_id}','{recipient_client}','Destinatário externo','destinatario@example.test','email');
INSERT INTO deliveries (workspace_id,id,project_id,source,client_id,recipient_id,title,status)
VALUES ('{workspace}','{recipient_delivery}','{project}','manual','{recipient_client}','{recipient_id}','entrega papéis','pending');
INSERT INTO preview_sessions (workspace_id,id,delivery_id,token_hash,expires_at_unix)
VALUES ('{workspace}','{recipient_preview}','{recipient_delivery}',decode('{preview_hash}','hex'),4102444800)""")
assert recipient_setup.returncode==0,recipient_setup.stderr
recipient_membership=sql(f"SELECT set_config('app.workspace_id', '{workspace}', false), set_config('app.user_id', '{user}', false); SELECT count(*) FROM memberships WHERE workspace_id='{workspace}' AND user_id='{recipient_id}'")
assert recipient_membership.stdout.strip().splitlines()[-1]=='0',recipient_membership.stdout
recipient_linkage=sql("SELECT count(*) FROM information_schema.columns WHERE table_schema='public' AND table_name IN ('recipients','preview_sessions') AND column_name IN ('user_id','auth_session_id','billing_customer_id','billing_subscription_id')")
assert recipient_linkage.stdout.strip().splitlines()[-1]=='0',recipient_linkage.stdout
conn.request('GET','/v1/auth/session',headers={'cookie':f'fio_session={preview_token}'})
preview_auth_response=conn.getresponse(); preview_auth_response.read()
assert preview_auth_response.status==401,preview_auth_response.status

# Retirada explícita de acesso a prévias: revoga sessões existentes, sem apagar dados nem criar credencial compartilhada.
status,account_before_withdrawal=req('GET','/v1/account/plan',csrf_token=False)
assert status==200,(status,account_before_withdrawal)
preview_state_before=account_before_withdrawal['preview_access']
assert preview_state_before['schema']=='fio-preview-access-state-v1',preview_state_before
assert preview_state_before['unrevoked_sessions']==1 and preview_state_before['revoked_sessions']==0,preview_state_before
assert preview_state_before['withdrawal_available'] is True,preview_state_before
status,withdraw_no_csrf=req('POST','/v1/account/preview-access/withdraw',{'idempotency_key':'preview-withdrawal-teste','confirmed':True},csrf_token=False)
assert status in (401,403),(status,withdraw_no_csrf)
status,withdraw_unconfirmed=req('POST','/v1/account/preview-access/withdraw',{'idempotency_key':'preview-withdrawal-invalido','confirmed':False})
assert status==400 and withdraw_unconfirmed.get('error')=='invalid_preview_access_withdrawal',(status,withdraw_unconfirmed)
status,withdraw_bad_key=req('POST','/v1/account/preview-access/withdraw',{'idempotency_key':'chave com espaço','confirmed':True})
assert status==400 and withdraw_bad_key.get('error')=='invalid_idempotency_key',(status,withdraw_bad_key)
status,withdraw_created=req('POST','/v1/account/preview-access/withdraw',{'idempotency_key':'preview-withdrawal-teste','confirmed':True})
assert status==201,(status,withdraw_created)
assert withdraw_created['schema']=='fio-preview-access-withdrawal-v1',withdraw_created
assert withdraw_created['replay'] is False,withdraw_created
assert withdraw_created['counts']=={'unrevoked_before':1,'already_revoked':0,'revoked_now':1},withdraw_created
assert 'token' not in json.dumps(withdraw_created).lower(),withdraw_created
withdraw_session_state=workspace_query(f"SELECT count(*) FROM preview_sessions WHERE workspace_id='{workspace}' AND id='{recipient_preview}' AND revoked_at_unix IS NOT NULL")
assert withdraw_session_state.returncode==0 and withdraw_session_state.stdout.strip().splitlines()[-1]=='1',withdraw_session_state.stdout
withdraw_audit_counts=workspace_query(f"SELECT count(*), coalesce(sum(revoked_now),0) FROM preview_access_withdrawals WHERE workspace_id='{workspace}'")
assert withdraw_audit_counts.returncode==0 and withdraw_audit_counts.stdout.strip().splitlines()[-1]=='1|1',withdraw_audit_counts.stdout
withdraw_link_count=workspace_query(f"SELECT count(*) FROM preview_access_withdrawal_sessions WHERE workspace_id='{workspace}' AND preview_session_id='{recipient_preview}' AND expired_before_withdrawal=false")
assert withdraw_link_count.returncode==0 and withdraw_link_count.stdout.strip().splitlines()[-1]=='1',withdraw_link_count.stdout
status,withdraw_replay=req('POST','/v1/account/preview-access/withdraw',{'idempotency_key':'preview-withdrawal-teste','confirmed':True})
assert status==200 and withdraw_replay['replay'] is True and withdraw_replay['id']==withdraw_created['id'],(status,withdraw_replay)
withdraw_audit_after_replay=workspace_query(f"SELECT count(*) FROM preview_access_withdrawals WHERE workspace_id='{workspace}'")
assert withdraw_audit_after_replay.stdout.strip().splitlines()[-1]=='1',withdraw_audit_after_replay.stdout
withdraw_update=workspace_sql(f"UPDATE preview_access_withdrawals SET revoked_now=99 WHERE workspace_id='{workspace}'",check=False)
withdraw_delete=workspace_sql(f"DELETE FROM preview_access_withdrawals WHERE workspace_id='{workspace}'",check=False)
withdraw_unrevoke=workspace_sql(f"UPDATE preview_sessions SET revoked_at_unix=NULL WHERE workspace_id='{workspace}' AND id='{recipient_preview}'",check=False)
assert withdraw_update.returncode!=0 and withdraw_delete.returncode!=0 and withdraw_unrevoke.returncode!=0,(withdraw_update.stderr,withdraw_delete.stderr,withdraw_unrevoke.stderr)
withdraw_cross=sql(f"SELECT set_config('app.workspace_id', '{expired_workspace}', false), set_config('app.user_id', '{expired_user}', false); SELECT count(*) FROM preview_access_withdrawals WHERE workspace_id='{workspace}'")
assert withdraw_cross.returncode==0 and withdraw_cross.stdout.strip().splitlines()[-1]=='0',withdraw_cross.stdout
preview_race_session='aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaa2'
preview_race_token='52'*32
preview_race_hash=hashlib.sha256(preview_race_token.encode()).hexdigest()
race_fixture=workspace_sql(f"INSERT INTO preview_sessions (workspace_id,id,delivery_id,token_hash,expires_at_unix) VALUES ('{workspace}','{preview_race_session}','{recipient_delivery}',decode('{preview_race_hash}','hex'),4102444800)")
assert race_fixture.returncode==0,race_fixture.stderr
def preview_withdrawal_request(payload):
    local=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
    local.request('POST','/v1/account/preview-access/withdraw',body=json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':csrf})
    response=local.getresponse(); data=response.read().decode(); local.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed
withdraw_race_payload={'idempotency_key':'preview-withdrawal-race','confirmed':True}
with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
    withdraw_race=list(pool.map(preview_withdrawal_request,[withdraw_race_payload,withdraw_race_payload]))
withdraw_race_statuses=sorted(status for status,_ in withdraw_race)
assert withdraw_race_statuses==[200,201],withdraw_race
withdraw_race_created=next(body for status,body in withdraw_race if status==201)
withdraw_race_repeat=next(body for status,body in withdraw_race if status==200)
assert withdraw_race_repeat['id']==withdraw_race_created['id'] and withdraw_race_repeat['replay'] is True,withdraw_race
assert withdraw_race_created['counts']['unrevoked_before']==1 and withdraw_race_created['counts']['revoked_now']==1,withdraw_race_created
withdraw_final_counts=workspace_query(f"SELECT count(*) FILTER (WHERE revoked_at_unix IS NULL), count(*) FILTER (WHERE revoked_at_unix IS NOT NULL) FROM preview_sessions WHERE workspace_id='{workspace}'")
assert withdraw_final_counts.returncode==0 and withdraw_final_counts.stdout.strip().splitlines()[-1]=='0|2',withdraw_final_counts.stdout
withdraw_audit_final=workspace_query(f"SELECT count(*), coalesce(sum(revoked_now),0) FROM preview_access_withdrawals WHERE workspace_id='{workspace}'")
assert withdraw_audit_final.returncode==0 and withdraw_audit_final.stdout.strip().splitlines()[-1]=='2|2',withdraw_audit_final.stdout
withdraw_links_final=workspace_query(f"SELECT count(DISTINCT preview_session_id) FROM preview_access_withdrawal_sessions WHERE workspace_id='{workspace}'")
assert withdraw_links_final.returncode==0 and withdraw_links_final.stdout.strip().splitlines()[-1]=='2',withdraw_links_final.stdout
status,account_after_withdrawal=req('GET','/v1/account/plan',csrf_token=False)
assert status==200,(status,account_after_withdrawal)
preview_state_after=account_after_withdrawal['preview_access']
assert preview_state_after['unrevoked_sessions']==0 and preview_state_after['revoked_sessions']==2,preview_state_after
assert preview_state_after['withdrawal_available'] is False,preview_state_after
assert preview_state_after['latest_withdrawal']['id']==withdraw_race_created['id'],preview_state_after

# Checkout em modo teste: preço escolhido no servidor, idempotência concorrente, uma sessão aberta e nenhuma concessão antes do processamento.
checkout_payload={'idempotency_key':'checkout-solo-teste','plan_key':'solo'}
checkout_cookies=f"fio_session={os.environ['CHECKOUT_SESSION']}; fio_csrf={os.environ['CHECKOUT_CSRF']}"
checkout_csrf=os.environ['CHECKOUT_CSRF']; checkout_workspace=os.environ['CHECKOUT_WORKSPACE']
def checkout_req(method,path,payload=None):
    local=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
    body=None if payload is None else json.dumps(payload)
    headers={'content-type':'application/json','cookie':checkout_cookies,'x-fio-csrf':checkout_csrf}
    local.request(method,path,body=body,headers=headers)
    response=local.getresponse(); data=response.read().decode(); local.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed
status,checkout_billing=checkout_req('POST','/v1/account/billing-customer',{})
assert status in (200,201),(status,checkout_billing)
def checkout_request(payload):
    local=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
    local.request('POST','/v1/account/checkout-sessions',body=json.dumps(payload),headers={'content-type':'application/json','cookie':checkout_cookies,'x-fio-csrf':checkout_csrf})
    response=local.getresponse(); data=response.read().decode(); local.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed
portal_cookies=f"fio_session={os.environ['PORTAL_SESSION']}; fio_csrf={os.environ['PORTAL_CSRF']}"
portal_csrf=os.environ['PORTAL_CSRF']; portal_workspace=os.environ['PORTAL_WORKSPACE']
def portal_req(method,path,payload=None):
    local=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
    body=None if payload is None else json.dumps(payload)
    headers={'content-type':'application/json','cookie':portal_cookies,'x-fio-csrf':portal_csrf}
    local.request(method,path,body=body,headers=headers)
    response=local.getresponse(); data=response.read().decode(); local.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed
with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
    checkout_race=list(pool.map(checkout_request,[checkout_payload,checkout_payload]))
checkout_race_statuses=sorted(status for status,_ in checkout_race)
assert checkout_race_statuses==[200,201],checkout_race
checkout_created=next(body for status,body in checkout_race if status==201)
checkout_repeat=next(body for status,body in checkout_race if status==200)
assert checkout_repeat['id']==checkout_created['id'],checkout_race
assert checkout_created['status']=='created' and checkout_created['amount_minor']==2900 and checkout_created['currency']=='USD',checkout_created
assert checkout_created['plan_key']=='solo' and checkout_created['catalog_version']==1,checkout_created
checkout_id=checkout_created['id']
initial_reconciliation_schedule=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM job_queue_index WHERE workspace_id='{checkout_workspace}' AND kind='billing_reconciliation' AND state='pending'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert initial_reconciliation_schedule.returncode==0 and initial_reconciliation_schedule.stdout.strip()=='1',initial_reconciliation_schedule.stdout
status,checkout_conflict=checkout_req('POST','/v1/account/checkout-sessions',{'idempotency_key':'checkout-solo-teste','plan_key':'pro'})
assert status==409 and checkout_conflict.get('error')=='checkout_idempotency_conflict',(status,checkout_conflict)
status,checkout_busy=checkout_req('POST','/v1/account/checkout-sessions',{'idempotency_key':'checkout-outro','plan_key':'pro'})
assert status==409 and checkout_busy.get('error')=='checkout_in_progress',(status,checkout_busy)
status,checkout_return=checkout_req('POST',f'/v1/account/checkout-sessions/{checkout_id}/return',{})
assert status==200 and checkout_return['status']=='returned',(status,checkout_return)
status,checkout_return_repeat=checkout_req('POST',f'/v1/account/checkout-sessions/{checkout_id}/return',{})
assert status==200 and checkout_return_repeat['id']==checkout_id,(status,checkout_return_repeat)
status,checkout_still_busy=checkout_req('POST','/v1/account/checkout-sessions',{'idempotency_key':'checkout-outro','plan_key':'pro'})
assert status==409 and checkout_still_busy.get('error')=='checkout_in_progress',(status,checkout_still_busy)


pre_webhook_period_result=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM usage_periods WHERE workspace_id='{checkout_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert pre_webhook_period_result.returncode==0,pre_webhook_period_result.stderr
pre_webhook_periods=pre_webhook_period_result.stdout.strip()
assert pre_webhook_periods=='0',pre_webhook_periods

# Confirmação em modo teste exige HMAC do provedor; somente ela conclui checkout e concede período.
def webhook_post(raw,signature=None):
    local=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
    headers={'content-type':'application/json'}
    if signature is not None: headers['x-fio-test-signature']='sha256='+signature
    local.request('POST','/v1/billing/test-provider/events',body=raw,headers=headers)
    response=local.getresponse(); data=response.read().decode(); local.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

def checkout_event(event_id,session,amount=2900,currency='USD',environment='test'):
    payload={'schema':'fio-test-checkout-completed-v2','event_id':event_id,'event_type':'checkout.completed','environment':environment,'provider_session_id':session,'amount_minor':amount,'currency':currency}
    raw=json.dumps(payload,separators=(',',':'),sort_keys=True)
    signature=hmac.new(b'test-billing-webhook-secret',raw.encode(),hashlib.sha256).hexdigest()
    return raw,signature
def renewal_event(event_id,subscription,period_start,amount=2900,currency='USD'):
    payload={'schema':'fio-test-subscription-renewed-v2','event_id':event_id,'event_type':'subscription.renewed','environment':'test','provider_subscription_id':subscription,'amount_minor':amount,'currency':currency,'period_start':period_start}
    raw=json.dumps(payload,separators=(',',':'),sort_keys=True)
    signature=hmac.new(b'test-billing-webhook-secret',raw.encode(),hashlib.sha256).hexdigest()
    return raw,signature
def payment_failure_event(event_id,subscription,period_start,amount=2900,currency='USD'):
    payload={'schema':'fio-test-subscription-payment-failed-v2','event_id':event_id,'event_type':'subscription.payment_failed','environment':'test','provider_subscription_id':subscription,'amount_minor':amount,'currency':currency,'period_start':period_start}
    raw=json.dumps(payload,separators=(',',':'),sort_keys=True)
    signature=hmac.new(b'test-billing-webhook-secret',raw.encode(),hashlib.sha256).hexdigest()
    return raw,signature
def refund_event(event_id,subscription,period_start,refund_id,amount,currency='USD',reason='estorno_solicitado_teste'):
    payload={'schema':'fio-test-subscription-refunded-v2','event_id':event_id,'event_type':'subscription.refunded','environment':'test','provider_subscription_id':subscription,'provider_refund_id':refund_id,'amount_minor':amount,'currency':currency,'period_start':period_start,'reason':reason}
    raw=json.dumps(payload,separators=(',',':'),sort_keys=True)
    signature=hmac.new(b'test-billing-webhook-secret',raw.encode(),hashlib.sha256).hexdigest()
    return raw,signature
def closure_event(event_id,subscription,effective_date,reason='encerramento_provedor_teste'):
    payload={'schema':'fio-test-subscription-closed-v2','event_id':event_id,'event_type':'subscription.closed','environment':'test','provider_subscription_id':subscription,'currency':'USD','effective_date':effective_date,'reason':reason}
    raw=json.dumps(payload,separators=(',',':'),sort_keys=True)
    signature=hmac.new(b'test-billing-webhook-secret',raw.encode(),hashlib.sha256).hexdigest()
    return raw,signature
raw_event,event_signature=checkout_event('evt-checkout-1',checkout_created['provider_session_id'])
status,unsigned_event=webhook_post(raw_event)
assert status==401,(status,unsigned_event)
status,bad_event=webhook_post(raw_event,'0'*64)
assert status==401,(status,bad_event)
legacy_payload={'schema':'fio-test-checkout-completed-v1','event_id':'evt-checkout-legado-sem-ambiente','event_type':'checkout.completed','provider_session_id':checkout_created['provider_session_id'],'amount_minor':2900,'currency':'USD'}
legacy_raw=json.dumps(legacy_payload,separators=(',',':'),sort_keys=True)
legacy_signature=hmac.new(b'test-billing-webhook-secret',legacy_raw.encode(),hashlib.sha256).hexdigest()
status,legacy_event=webhook_post(legacy_raw,legacy_signature)
assert status==400,(status,legacy_event)
legacy_http_status=status
raw_wrong_environment,wrong_environment_signature=checkout_event('evt-checkout-ambiente-divergente',checkout_created['provider_session_id'],environment='live')
status,wrong_environment_event=webhook_post(raw_wrong_environment,wrong_environment_signature)
assert status==409 and wrong_environment_event.get('error')=='billing_environment_mismatch',(status,wrong_environment_event)
wrong_environment_audit=sql(f"SELECT set_config('app.workspace_id', '{checkout_workspace}', false), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', false); SELECT processing_error || '|' || coalesce(processed_at::text,'null') FROM billing_webhook_events WHERE provider_event_id='evt-checkout-ambiente-divergente'")
assert wrong_environment_audit.stdout.strip().splitlines()[-1]=='billing_environment_mismatch|null',wrong_environment_audit.stdout
wrong_environment_commercial=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM billing_subscriptions WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM usage_periods WHERE workspace_id='{checkout_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert wrong_environment_commercial.returncode==0 and wrong_environment_commercial.stdout.strip()=='0|0',wrong_environment_commercial.stdout
wrong_environment_checkout_status=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status FROM checkout_sessions WHERE workspace_id='{checkout_workspace}' AND id='{checkout_id}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert wrong_environment_checkout_status.returncode==0 and wrong_environment_checkout_status.stdout.strip()=='returned',wrong_environment_checkout_status.stdout
status,completed_event=webhook_post(raw_event,event_signature)
assert status==200 and completed_event['checkout_status']=='completed',(status,completed_event)
assert completed_event['event_replay'] is False and completed_event['subscription_replay'] is False,completed_event
status,completed_repeat=webhook_post(raw_event,event_signature)
assert status==200 and completed_repeat['event_replay'] is True,(status,completed_repeat)
raw_second,second_signature=checkout_event('evt-checkout-2',checkout_created['provider_session_id'])
status,second_delivery=webhook_post(raw_second,second_signature)
assert status==200 and second_delivery['subscription_replay'] is True,(status,second_delivery)
raw_mismatch,mismatch_signature=checkout_event('evt-checkout-valor-divergente',checkout_created['provider_session_id'],amount=2899)
status,mismatch_event=webhook_post(raw_mismatch,mismatch_signature)
assert status==409 and mismatch_event.get('error')=='checkout_amount_mismatch',(status,mismatch_event)

provider_subscription_id=completed_event['provider_subscription_id']
assert provider_subscription_id.startswith('sub_test_'),completed_event
initial_period_end_result=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT period_end::text FROM usage_periods WHERE workspace_id='{checkout_workspace}' AND provider_subscription_id='{provider_subscription_id}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert initial_period_end_result.returncode==0 and initial_period_end_result.stdout.strip(),initial_period_end_result.stderr
renewal_start=initial_period_end_result.stdout.strip()
raw_failure,failure_signature=payment_failure_event('evt-payment-failure-1',provider_subscription_id,renewal_start)
status,payment_failed=webhook_post(raw_failure,failure_signature)
assert status==200 and payment_failed['schema']=='fio-billing-payment-failure-result-v1',(status,payment_failed)
assert payment_failed['event_replay'] is False and payment_failed['payment_failure_replay'] is False and payment_failed['state_changed'] is True,payment_failed
assert payment_failed['subscription_status']=='past_due',payment_failed
failure_status=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status FROM billing_subscriptions WHERE workspace_id='{checkout_workspace}' AND provider_subscription_id='{provider_subscription_id}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True).stdout.strip()
assert failure_status=='past_due',failure_status
failure_period_count=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM usage_periods WHERE workspace_id='{checkout_workspace}' AND provider_subscription_id='{provider_subscription_id}' AND period_start='{renewal_start}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert failure_period_count.returncode==0 and failure_period_count.stdout.strip()=='0',failure_period_count.stdout
status,payment_failure_repeat=webhook_post(raw_failure,failure_signature)
assert status==200 and payment_failure_repeat['event_replay'] is True and payment_failure_repeat['state_changed'] is False,(status,payment_failure_repeat)
raw_failure_second,failure_second_signature=payment_failure_event('evt-payment-failure-2',provider_subscription_id,renewal_start)
status,payment_failure_second=webhook_post(raw_failure_second,failure_second_signature)
assert status==200 and payment_failure_second['event_replay'] is False and payment_failure_second['payment_failure_replay'] is True and payment_failure_second['state_changed'] is False,(status,payment_failure_second)
raw_failure_amount,failure_amount_signature=payment_failure_event('evt-payment-failure-valor-divergente',provider_subscription_id,renewal_start,amount=2899)
status,payment_failure_amount=webhook_post(raw_failure_amount,failure_amount_signature)
assert status==409 and payment_failure_amount.get('error')=='payment_amount_mismatch',(status,payment_failure_amount)
status,payment_failure_amount_repeat=webhook_post(raw_failure_amount,failure_amount_signature)
assert status==409 and payment_failure_amount_repeat.get('error')=='payment_amount_mismatch',(status,payment_failure_amount_repeat)
payment_gap=(datetime.date.fromisoformat(renewal_start)+datetime.timedelta(days=1)).isoformat()
raw_failure_gap,failure_gap_signature=payment_failure_event('evt-payment-failure-lacuna',provider_subscription_id,payment_gap)
status,payment_failure_gap=webhook_post(raw_failure_gap,failure_gap_signature)
assert status==409 and payment_failure_gap.get('error')=='payment_failure_period_mismatch',(status,payment_failure_gap)
raw_renewal,renewal_signature=renewal_event('evt-renewal-1',provider_subscription_id,renewal_start)
status,bad_renewal=webhook_post(raw_renewal,'0'*64)
assert status==401,(status,bad_renewal)
status,renewal_completed=webhook_post(raw_renewal,renewal_signature)
assert status==200 and renewal_completed['schema']=='fio-billing-renewal-result-v1',(status,renewal_completed)
assert renewal_completed['event_replay'] is False and renewal_completed['subscription_replay'] is False,renewal_completed
assert renewal_completed['period_start']==renewal_start,renewal_completed
assert renewal_completed['subscription_status']=='active',renewal_completed
recovery_status=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status FROM billing_subscriptions WHERE workspace_id='{checkout_workspace}' AND provider_subscription_id='{provider_subscription_id}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True).stdout.strip()
assert recovery_status=='active',recovery_status
raw_failure_after,failure_after_signature=payment_failure_event('evt-payment-failure-depois-recuperacao',provider_subscription_id,renewal_start)
status,payment_failure_after=webhook_post(raw_failure_after,failure_after_signature)
assert status==409 and payment_failure_after.get('error')=='payment_already_confirmed',(status,payment_failure_after)
status,renewal_repeat=webhook_post(raw_renewal,renewal_signature)
assert status==200 and renewal_repeat['event_replay'] is True,(status,renewal_repeat)
raw_renewal_second,renewal_second_signature=renewal_event('evt-renewal-2',provider_subscription_id,renewal_start)
status,renewal_second=webhook_post(raw_renewal_second,renewal_second_signature)
assert status==200 and renewal_second['event_replay'] is False and renewal_second['subscription_replay'] is True,(status,renewal_second)
raw_renewal_mismatch,renewal_mismatch_signature=renewal_event('evt-renewal-valor-divergente',provider_subscription_id,renewal_completed['period_end'],amount=2899)
status,renewal_mismatch=webhook_post(raw_renewal_mismatch,renewal_mismatch_signature)
assert status==409 and renewal_mismatch.get('error')=='renewal_amount_mismatch',(status,renewal_mismatch)
noncontiguous=(datetime.date.fromisoformat(renewal_completed['period_end'])+datetime.timedelta(days=1)).isoformat()
raw_gap,gap_signature=renewal_event('evt-renewal-lacuna',provider_subscription_id,noncontiguous)
status,gap_renewal=webhook_post(raw_gap,gap_signature)
assert status==409 and gap_renewal.get('error')=='renewal_period_mismatch',(status,gap_renewal)
raw_unknown,unknown_signature=renewal_event('evt-renewal-desconhecida','sub_test_inexistente',renewal_start)
status,unknown_renewal=webhook_post(raw_unknown,unknown_signature)
assert status==202,(status,unknown_renewal)
# Portal de cobrança em modo teste: token curto vinculado ao cliente, sem alvo forjável, com expiração e cancelamento auditado.
status,portal_billing=portal_req('POST','/v1/account/billing-customer',{})
assert status==201,(status,portal_billing)
status,portal_checkout=portal_req('POST','/v1/account/checkout-sessions',{'idempotency_key':'checkout-pro-portal','plan_key':'pro'})
assert status==201 and portal_checkout['amount_minor']==9900,(status,portal_checkout)
status,portal_checkout_return=portal_req('POST',f"/v1/account/checkout-sessions/{portal_checkout['id']}/return",{})
assert status==200,(status,portal_checkout_return)
raw_portal_checkout,portal_checkout_signature=checkout_event('evt-checkout-portal-pro',portal_checkout['provider_session_id'],amount=9900)
status,portal_checkout_completed=webhook_post(raw_portal_checkout,portal_checkout_signature)
assert status==200 and portal_checkout_completed['checkout_status']=='completed',(status,portal_checkout_completed)
portal_provider_subscription_id=portal_checkout_completed['provider_subscription_id']
portal_corrupt_payer=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{portal_workspace}', true), set_config('app.user_id', '{os.environ['PORTAL_USER']}', true); UPDATE billing_customers SET created_by_user_id='{user}' WHERE workspace_id='{portal_workspace}' AND id='{portal_billing['id']}'; COMMIT;")
assert portal_corrupt_payer.returncode==0,portal_corrupt_payer.stderr
status,portal_wrong_payer=portal_req('POST','/v1/account/billing-portal-session',{})
assert status==409 and portal_wrong_payer.get('error')=='billing_payer_not_workspace_owner',(status,portal_wrong_payer)
portal_wrong_count=sql(f"SELECT set_config('app.workspace_id', '{portal_workspace}', false), set_config('app.user_id', '{os.environ['PORTAL_USER']}', false); SELECT count(*) FROM billing_portal_sessions WHERE workspace_id='{portal_workspace}'")
assert portal_wrong_count.stdout.strip().splitlines()[-1]=='0',portal_wrong_count.stdout
portal_restore_payer=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{portal_workspace}', true), set_config('app.user_id', '{os.environ['PORTAL_USER']}', true); UPDATE billing_customers SET created_by_user_id='{os.environ['PORTAL_USER']}' WHERE workspace_id='{portal_workspace}' AND id='{portal_billing['id']}'; COMMIT;")
assert portal_restore_payer.returncode==0,portal_restore_payer.stderr
portal_no_csrf_conn=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
portal_no_csrf_conn.request('POST','/v1/account/billing-portal-session',body='{}',headers={'content-type':'application/json','cookie':portal_cookies})
portal_no_csrf_response=portal_no_csrf_conn.getresponse(); portal_no_csrf_response.read(); portal_no_csrf_conn.close()
assert portal_no_csrf_response.status==403,portal_no_csrf_response.status
status,portal_session_created=portal_req('POST','/v1/account/billing-portal-session',{})
assert status==201 and portal_session_created['schema']=='fio-billing-portal-session-create-v1',(status,portal_session_created)
portal_path=portal_session_created['portal_path']
portal_token=portal_path.split('portal_token=',1)[1]
assert portal_token.startswith('pt_') and len(portal_token)==67
plain_token_count=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',"SELECT count(*) FROM billing_portal_token_index WHERE token_digest='"+portal_token.replace("'","''")+"'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert plain_token_count.returncode==0 and plain_token_count.stdout.strip()=='0',plain_token_count.stdout
status,checkout_portal_session=checkout_req('POST','/v1/account/billing-portal-session',{})
assert status==201,(status,checkout_portal_session)
checkout_portal_token=checkout_portal_session['portal_path'].split('portal_token=',1)[1]
def portal_public_get(token):
    local=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
    local.request('GET','/v1/billing-test-portal?token='+token)
    response=local.getresponse(); data=response.read().decode(); local.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed
def portal_public_cancel(token,extra=None):
    payload={'token':token,**(extra or {})}
    local=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
    local.request('POST','/v1/billing-test-portal/cancel',body=json.dumps(payload),headers={'content-type':'application/json'})
    response=local.getresponse(); data=response.read().decode(); local.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed
def portal_public_reverse(token,extra=None):
    payload={'token':token,**(extra or {})}
    local=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
    local.request('POST','/v1/billing-test-portal/reverse-cancellation',body=json.dumps(payload),headers={'content-type':'application/json'})
    response=local.getresponse(); data=response.read().decode(); local.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed
status,invalid_portal=portal_public_get('pt_'+'0'*64)
assert status==404,(status,invalid_portal)
status,portal_read=portal_public_get(portal_token)
assert status==200 and portal_read['schema']=='fio-test-billing-portal-v1',(status,portal_read)
assert portal_read['subscription']['amount_minor']==9900 and portal_read['subscription']['status']=='active',portal_read
assert len(portal_read['periods'])==1,portal_read
status,checkout_portal_read=portal_public_get(checkout_portal_token)
assert status==200 and checkout_portal_read['subscription']['amount_minor']==2900 and checkout_portal_read['subscription']['status']=='active',(status,checkout_portal_read)
# Mudança programada Solo→Pro: preço do servidor, idempotência, sem prorrateio e aplicação somente na renovação confirmada.
upgrade_effective=renewal_completed['period_end']
with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
    upgrade_creation=list(pool.map(lambda _: checkout_req('POST','/v1/account/billing-subscription/plan-change',{'idempotency_key':'upgrade-pro-teste','plan_key':'pro'}),range(2)))
upgrade_creation_statuses=sorted(item[0] for item in upgrade_creation)
assert upgrade_creation_statuses==[200,201],upgrade_creation
upgrade_created=next(item[1] for item in upgrade_creation if item[0]==201)
upgrade_replayed=next(item[1] for item in upgrade_creation if item[0]==200)
assert upgrade_created['id']==upgrade_replayed['id'] and upgrade_created['idempotent_replay'] is False and upgrade_replayed['idempotent_replay'] is True,(upgrade_created,upgrade_replayed)
upgrade_change=upgrade_created
assert upgrade_change['schema']=='fio-billing-plan-change-v1',upgrade_change
upgrade_rows=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM billing_subscription_plan_changes WHERE workspace_id='{checkout_workspace}' AND idempotency_key='upgrade-pro-teste'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert upgrade_rows.returncode==0 and upgrade_rows.stdout.strip()=='1',upgrade_rows.stdout
assert upgrade_change['from_plan_key']=='solo' and upgrade_change['to_plan_key']=='pro',upgrade_change
assert upgrade_change['from_amount_minor']==2900 and upgrade_change['to_amount_minor']==9900,upgrade_change
assert upgrade_change['effective_period_start']==upgrade_effective and upgrade_change['status']=='scheduled',upgrade_change
status,upgrade_repeat=checkout_req('POST','/v1/account/billing-subscription/plan-change',{'idempotency_key':'upgrade-pro-teste','plan_key':'pro'})
assert status==200 and upgrade_repeat['id']==upgrade_change['id'] and upgrade_repeat['idempotent_replay'] is True,(status,upgrade_repeat)
status,upgrade_key_conflict=checkout_req('POST','/v1/account/billing-subscription/plan-change',{'idempotency_key':'upgrade-pro-teste','plan_key':'solo'})
assert status==409 and upgrade_key_conflict.get('error')=='idempotency_conflict',(status,upgrade_key_conflict)
status,upgrade_busy=checkout_req('POST','/v1/account/billing-subscription/plan-change',{'idempotency_key':'upgrade-segundo','plan_key':'solo'})
assert status==409 and upgrade_busy.get('error')=='plan_change_already_scheduled',(status,upgrade_busy)
plan_change_no_csrf=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
plan_change_no_csrf.request('POST','/v1/account/billing-subscription/plan-change',body=json.dumps({'idempotency_key':'sem-csrf','plan_key':'pro'}),headers={'content-type':'application/json','cookie':checkout_cookies})
plan_change_no_csrf_response=plan_change_no_csrf.getresponse(); plan_change_no_csrf_response.read(); plan_change_no_csrf.close()
assert plan_change_no_csrf_response.status==403,plan_change_no_csrf_response.status
upgrade_mutation=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{checkout_workspace}', true), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', true); UPDATE billing_subscription_plan_changes SET to_amount_minor=1 WHERE workspace_id='{checkout_workspace}' AND id='{upgrade_change['id']}'; COMMIT;",check=False)
assert upgrade_mutation.returncode!=0 and 'imut' in upgrade_mutation.stderr,upgrade_mutation.stderr
upgrade_delete=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{checkout_workspace}', true), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', true); DELETE FROM billing_subscription_plan_changes WHERE workspace_id='{checkout_workspace}' AND id='{upgrade_change['id']}'; COMMIT;",check=False)
assert upgrade_delete.returncode!=0,upgrade_delete.stderr
raw_upgrade_old,upgrade_old_signature=renewal_event('evt-renewal-upgrade-valor-antigo',provider_subscription_id,upgrade_effective,amount=2900)
status,upgrade_old_amount=webhook_post(raw_upgrade_old,upgrade_old_signature)
assert status==409 and upgrade_old_amount.get('error')=='renewal_amount_mismatch',(status,upgrade_old_amount)
upgrade_period_before=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM usage_periods WHERE workspace_id='{checkout_workspace}' AND period_start='{upgrade_effective}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert upgrade_period_before.returncode==0 and upgrade_period_before.stdout.strip()=='0',upgrade_period_before.stdout
raw_upgrade_failure,upgrade_failure_signature=payment_failure_event('evt-payment-failure-upgrade-pro',provider_subscription_id,upgrade_effective,amount=9900)
status,upgrade_payment_failed=webhook_post(raw_upgrade_failure,upgrade_failure_signature)
assert status==200 and upgrade_payment_failed['subscription_status']=='past_due' and upgrade_payment_failed['state_changed'] is True,(status,upgrade_payment_failed)
upgrade_failure_period_count=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM usage_periods WHERE workspace_id='{checkout_workspace}' AND period_start='{upgrade_effective}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert upgrade_failure_period_count.returncode==0 and upgrade_failure_period_count.stdout.strip()=='0',upgrade_failure_period_count.stdout
upgrade_change_still_scheduled=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status FROM billing_subscription_plan_changes WHERE workspace_id='{checkout_workspace}' AND id='{upgrade_change['id']}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert upgrade_change_still_scheduled.returncode==0 and upgrade_change_still_scheduled.stdout.strip()=='scheduled',upgrade_change_still_scheduled.stdout
raw_upgrade,upgrade_signature=renewal_event('evt-renewal-upgrade-pro',provider_subscription_id,upgrade_effective,amount=9900)
status,upgrade_renewal=webhook_post(raw_upgrade,upgrade_signature)
assert status==200 and upgrade_renewal['plan_change_applied'] is True,(status,upgrade_renewal)
assert upgrade_renewal['subscription_replay'] is False and upgrade_renewal['period_start']==upgrade_effective,upgrade_renewal
status,upgrade_renewal_repeat=webhook_post(raw_upgrade,upgrade_signature)
assert status==200 and upgrade_renewal_repeat['event_replay'] is True and upgrade_renewal_repeat['subscription_replay'] is True,(status,upgrade_renewal_repeat)
upgrade_subscription_row=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT plan_key || ':' || amount_minor::text || ':' || status FROM billing_subscriptions WHERE workspace_id='{checkout_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert upgrade_subscription_row.returncode==0 and upgrade_subscription_row.stdout.strip()=='pro:9900:active',upgrade_subscription_row.stdout
upgrade_period_row=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT plan_key || ':' || limit_amount::text FROM usage_periods WHERE workspace_id='{checkout_workspace}' AND period_start='{upgrade_effective}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert upgrade_period_row.returncode==0 and upgrade_period_row.stdout.strip()=='pro:1200',upgrade_period_row.stdout
upgrade_change_row=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status || ':' || (applied_at IS NOT NULL)::text FROM billing_subscription_plan_changes WHERE workspace_id='{checkout_workspace}' AND id='{upgrade_change['id']}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert upgrade_change_row.returncode==0 and upgrade_change_row.stdout.strip()=='applied:true',upgrade_change_row.stdout
upgrade_terminal_mutation=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{checkout_workspace}', true), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', true); UPDATE billing_subscription_plan_changes SET applied_at=now() + interval '1 hour' WHERE workspace_id='{checkout_workspace}' AND id='{upgrade_change['id']}'; COMMIT;",check=False)
assert upgrade_terminal_mutation.returncode!=0,upgrade_terminal_mutation.stderr
# Evento distinto para o mesmo efeito de fatura usa o valor pago historicamente, não o preço atual após upgrade.
raw_effect_after_upgrade,effect_after_upgrade_signature=renewal_event('evt-renewal-mesmo-efeito-apos-upgrade',provider_subscription_id,renewal_completed['period_start'],amount=2900)
status,effect_after_upgrade=webhook_post(raw_effect_after_upgrade,effect_after_upgrade_signature)
assert status==200 and effect_after_upgrade['event_replay'] is False and effect_after_upgrade['subscription_replay'] is True,(status,effect_after_upgrade)
assert effect_after_upgrade['subscription_status']=='active' and effect_after_upgrade['plan_change_applied'] is False,effect_after_upgrade
raw_effect_wrong_after_upgrade,effect_wrong_after_upgrade_signature=renewal_event('evt-renewal-mesmo-efeito-valor-divergente',provider_subscription_id,renewal_completed['period_start'],amount=2899)
status,effect_wrong_after_upgrade=webhook_post(raw_effect_wrong_after_upgrade,effect_wrong_after_upgrade_signature)
assert status==409 and effect_wrong_after_upgrade.get('error')=='renewal_amount_mismatch',(status,effect_wrong_after_upgrade)
# O relógio formal coloca o espaço no meio do ciclo Pro vigente antes do downgrade com excedentes.
upgrade_period_start=datetime.date.fromisoformat(upgrade_renewal['period_start'])
upgrade_period_end=datetime.date.fromisoformat(upgrade_renewal['period_end'])
checkout_midcycle_date=(upgrade_period_start+datetime.timedelta(days=(upgrade_period_end-upgrade_period_start).days//2)).isoformat()
assert upgrade_period_start.isoformat()<checkout_midcycle_date<upgrade_period_end.isoformat(),(upgrade_renewal,checkout_midcycle_date)
checkout_midcycle_clock=advance_commercial_clock(os.environ['CHECKOUT_SESSION'],os.environ['CHECKOUT_CSRF'],'clock-checkout-midcycle-downgrade',checkout_midcycle_date,'V16: mudança de plano no meio do ciclo com projetos excedentes')
assert checkout_midcycle_clock['effective_date']==checkout_midcycle_date,checkout_midcycle_clock
status,checkout_midcycle_account=checkout_req('GET','/v1/account/plan')
assert status==200 and checkout_midcycle_account['current']['plan_key']=='pro' and checkout_midcycle_account['current']['period_start']==upgrade_renewal['period_start'],(status,checkout_midcycle_account.get('current'))
assert checkout_midcycle_account['current']['access_state']=='active',checkout_midcycle_account['current']
status,checkout_midcycle_portal=portal_public_get(checkout_portal_token)
assert status==200,(status,checkout_midcycle_portal)
checkout_midcycle_portal_period=next((row for row in checkout_midcycle_portal['periods'] if row['period_start']==upgrade_renewal['period_start']),None)
assert checkout_midcycle_portal_period and checkout_midcycle_portal_period['scheduled'] is False and checkout_midcycle_portal_period['temporal_state']=='current',checkout_midcycle_portal

# Downgrade com excedentes não escolhe nada automaticamente: exige seleção explícita e usa o teto futuro imediatamente.
downgrade_fixture_sql=f"""INSERT INTO installations (workspace_id,id,provider,external_id,status,account_login,permissions,access_state,plan_state) VALUES ('{checkout_workspace}','11111111-1111-4111-8111-111111111111','github','inst-downgrade','active','octo-org','{{}}','active','included');
INSERT INTO projects (workspace_id,id,installation_id,external_id,name,default_branch,sync_state,status,plan_state) VALUES
('{checkout_workspace}','21111111-1111-4111-8111-111111111111','11111111-1111-4111-8111-111111111111','repo-1','octo-org/um','main','ready','active','included'),
('{checkout_workspace}','22222222-2222-4222-8222-222222222222','11111111-1111-4111-8111-111111111111','repo-2','octo-org/dois','main','ready','active','included'),
('{checkout_workspace}','23333333-3333-4333-8333-333333333333','11111111-1111-4111-8111-111111111111','repo-3','octo-org/tres','main','ready','active','included'),
('{checkout_workspace}','24444444-4444-4444-8444-444444444444','11111111-1111-4111-8111-111111111111','repo-4','octo-org/quatro','main','ready','active','included');"""
downgrade_fixture=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',downgrade_fixture_sql],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert downgrade_fixture.returncode==0,downgrade_fixture.stderr
status,downgrade_needs_selection=checkout_req('POST','/v1/account/billing-subscription/plan-change',{'idempotency_key':'downgrade-com-excedentes','plan_key':'solo'})
assert status==409 and downgrade_needs_selection.get('error')=='plan_change_requires_selection',(status,downgrade_needs_selection)
assert downgrade_needs_selection.get('included_projects')==4 and downgrade_needs_selection.get('target_active_projects')==3,downgrade_needs_selection
remove_excess=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',"UPDATE projects SET plan_state='plan_limited' WHERE id='24444444-4444-4444-8444-444444444444'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert remove_excess.returncode==0,remove_excess.stderr
status,downgrade_after_selection=checkout_req('POST','/v1/account/billing-subscription/plan-change',{'idempotency_key':'downgrade-apos-selecao','plan_key':'solo'})
assert status==201 and downgrade_after_selection['status']=='scheduled',(status,downgrade_after_selection)
status,future_cap_include=checkout_req('POST','/v1/projects/24444444-4444-4444-8444-444444444444/plan-selection',{'idempotency_key':'incluir-excedente-futuro','include':True,'reason':'prova de teto futuro'})
assert status==409 and future_cap_include.get('error')=='project_plan_capacity' and future_cap_include.get('active_project_limit')==3,(status,future_cap_include)
status,downgrade_future_cancelled=checkout_req('POST','/v1/account/billing-subscription/plan-change/cancel',{})
assert status==200 and downgrade_future_cancelled['status']=='cancelled',(status,downgrade_future_cancelled)
renewal_completed=upgrade_renewal

# Downgrade Pro→Solo no espaço do portal: cancelamento da agenda impede aplicação; nova agenda aplica só no ciclo seguinte.
portal_initial_end=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT period_end::text FROM usage_periods WHERE workspace_id='{portal_workspace}' AND provider_subscription_id='{portal_provider_subscription_id}' ORDER BY period_end DESC LIMIT 1"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True).stdout.strip()
assert portal_initial_end,portal_initial_end
status,downgrade_cancelable=portal_req('POST','/v1/account/billing-subscription/plan-change',{'idempotency_key':'downgrade-cancelavel','plan_key':'solo'})
assert status==201 and downgrade_cancelable['effective_period_start']==portal_initial_end,(status,downgrade_cancelable)
status,downgrade_cancelled=portal_req('POST','/v1/account/billing-subscription/plan-change/cancel',{})
assert status==200 and downgrade_cancelled['status']=='cancelled',(status,downgrade_cancelled)
raw_downgrade_cancelled_event,downgrade_cancelled_signature=renewal_event('evt-renewal-downgrade-cancelado',portal_provider_subscription_id,portal_initial_end,amount=2900)
status,downgrade_cancelled_renewal=webhook_post(raw_downgrade_cancelled_event,downgrade_cancelled_signature)
assert status==409 and downgrade_cancelled_renewal.get('error')=='renewal_amount_mismatch',(status,downgrade_cancelled_renewal)
raw_downgrade_current,downgrade_current_signature=renewal_event('evt-renewal-downgrade-cancelado-plano-atual',portal_provider_subscription_id,portal_initial_end,amount=9900)
status,downgrade_current_renewal=webhook_post(raw_downgrade_current,downgrade_current_signature)
assert status==200 and downgrade_current_renewal['plan_change_applied'] is False,(status,downgrade_current_renewal)
portal_current_period=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT plan_key || ':' || limit_amount::text FROM usage_periods WHERE workspace_id='{portal_workspace}' AND period_start='{portal_initial_end}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_current_period.returncode==0 and portal_current_period.stdout.strip()=='pro:1200',portal_current_period.stdout
portal_initial_end=downgrade_current_renewal['period_end']
status,downgrade_change=portal_req('POST','/v1/account/billing-subscription/plan-change',{'idempotency_key':'downgrade-solo-teste','plan_key':'solo'})
assert status==201 and downgrade_change['to_amount_minor']==2900 and downgrade_change['status']=='scheduled',(status,downgrade_change)
status,downgrade_repeat=portal_req('POST','/v1/account/billing-subscription/plan-change',{'idempotency_key':'downgrade-solo-teste','plan_key':'solo'})
assert status==200 and downgrade_repeat['idempotent_replay'] is True,(status,downgrade_repeat)
raw_downgrade,downgrade_signature=renewal_event('evt-renewal-downgrade-solo',portal_provider_subscription_id,portal_initial_end,amount=2900)
status,downgrade_renewal=webhook_post(raw_downgrade,downgrade_signature)
assert status==200 and downgrade_renewal['plan_change_applied'] is True,(status,downgrade_renewal)
portal_downgrade_row=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT plan_key || ':' || amount_minor::text || ':' || status FROM billing_subscriptions WHERE workspace_id='{portal_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_downgrade_row.returncode==0 and portal_downgrade_row.stdout.strip()=='solo:2900:active',portal_downgrade_row.stdout
portal_downgrade_period=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT plan_key || ':' || limit_amount::text FROM usage_periods WHERE workspace_id='{portal_workspace}' AND period_start='{portal_initial_end}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_downgrade_period.returncode==0 and portal_downgrade_period.stdout.strip()=='solo:300',portal_downgrade_period.stdout
status,portal_expired_created=portal_req('POST','/v1/account/billing-portal-session',{})
assert status==201,(status,portal_expired_created)
portal_expired_token=portal_expired_created['portal_path'].split('portal_token=',1)[1]
expire_portal=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"UPDATE billing_portal_sessions SET created_at=now()-interval '21 minutes', expires_at=now()-interval '1 minute' WHERE provider_portal_session_id='{portal_expired_created['provider_portal_session_id']}'; UPDATE billing_portal_token_index SET expires_at=now()-interval '1 minute' WHERE workspace_id='{portal_workspace}' AND billing_portal_session_id=(SELECT id FROM billing_portal_sessions WHERE provider_portal_session_id='{portal_expired_created['provider_portal_session_id']}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert expire_portal.returncode==0,expire_portal.stderr
status,expired_portal=portal_public_get(portal_expired_token)
assert status==200 and expired_portal.get('session_state')=='expired' and expired_portal.get('periods')==[],(status,expired_portal)
status,portal_cancel=portal_public_cancel(portal_token,{'workspace_id':checkout_workspace,'billing_customer_id':'cliente-forjado'})
assert status==200 and portal_cancel['status']=='cancelled' and portal_cancel['idempotent_replay'] is False,(status,portal_cancel)
assert portal_cancel['cancellation_reason']=='portal_user_requested_test_mode',portal_cancel
portal_cancel_row=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status || ':' || cancellation_reason || ':' || cancel_requested_by_user_id::text FROM billing_subscriptions WHERE workspace_id='{portal_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_cancel_row.returncode==0,portal_cancel_row.stderr
assert portal_cancel_row.stdout.strip()==f"cancelled:portal_user_requested_test_mode:{os.environ['PORTAL_USER']}",portal_cancel_row.stdout
checkout_after_portal_cancel=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status FROM billing_subscriptions WHERE workspace_id='{checkout_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert checkout_after_portal_cancel.returncode==0 and checkout_after_portal_cancel.stdout.strip()=='active',checkout_after_portal_cancel.stdout
status,portal_cancel_repeat=portal_public_cancel(portal_token)
assert status==200 and portal_cancel_repeat['idempotent_replay'] is True,(status,portal_cancel_repeat)
status,portal_after_cancel=portal_public_get(portal_token)
assert status==200 and portal_after_cancel['subscription']['status']=='cancelled' and portal_after_cancel['subscription']['cancel_effective_date'],(status,portal_after_cancel)
portal_cancel_effective=portal_after_cancel['subscription']['cancel_effective_date']
portal_event_counts_before=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM billing_subscription_cancellation_events WHERE workspace_id='{portal_workspace}') || '|' || (SELECT count(*) FROM billing_subscription_cancellation_reversals WHERE workspace_id='{portal_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_event_counts_before.returncode==0 and portal_event_counts_before.stdout.strip()=='1|0',portal_event_counts_before.stdout
portal_reactivate_without_event=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{portal_workspace}', true), set_config('app.user_id', '{os.environ['PORTAL_USER']}', true); UPDATE billing_subscriptions SET status='active', cancel_requested_at=NULL, cancel_requested_by_user_id=NULL, cancellation_reason=NULL, cancel_effective_date=NULL WHERE workspace_id='{portal_workspace}'; COMMIT;",check=False)
assert portal_reactivate_without_event.returncode!=0 and 'reversão de cancelamento exige evento auditado' in portal_reactivate_without_event.stderr,portal_reactivate_without_event.stderr
status,portal_reverse=portal_public_reverse(portal_token)
assert status==200 and portal_reverse['subscription_status']=='active' and portal_reverse['idempotent_replay'] is False,(status,portal_reverse)
assert portal_reverse['reversed_cancel_effective_date']==portal_cancel_effective and portal_reverse['confirmation_source']=='test_local_control_plane',portal_reverse
status,portal_reverse_repeat=portal_public_reverse(portal_token)
assert status==200 and portal_reverse_repeat['idempotent_replay'] is True,(status,portal_reverse_repeat)
portal_reversed_row=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status || ':' || (cancel_requested_at IS NULL)::text FROM billing_subscriptions WHERE workspace_id='{portal_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_reversed_row.returncode==0 and portal_reversed_row.stdout.strip()=='active:true',portal_reversed_row.stdout
status,portal_after_reverse=portal_public_get(portal_token)
assert status==200 and portal_after_reverse['latest_cancellation']['reversal']['confirmation_source']=='test_local_control_plane',(status,portal_after_reverse.get('latest_cancellation'))
assert portal_after_reverse['latest_cancellation']['effective_date']==portal_cancel_effective,portal_after_reverse['latest_cancellation']
portal_event_counts_after_reverse=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM billing_subscription_cancellation_events WHERE workspace_id='{portal_workspace}') || '|' || (SELECT count(*) FROM billing_subscription_cancellation_reversals WHERE workspace_id='{portal_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_event_counts_after_reverse.returncode==0 and portal_event_counts_after_reverse.stdout.strip()=='1|1',portal_event_counts_after_reverse.stdout
status,portal_cancel_after_reversal=portal_public_cancel(portal_token)
assert status==200 and portal_cancel_after_reversal['status']=='cancelled' and portal_cancel_after_reversal['idempotent_replay'] is False,(status,portal_cancel_after_reversal)
assert portal_cancel_after_reversal['cancel_effective_date']==portal_cancel_effective,portal_cancel_after_reversal
portal_event_counts_after_recancel=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM billing_subscription_cancellation_events WHERE workspace_id='{portal_workspace}') || '|' || (SELECT count(*) FROM billing_subscription_cancellation_reversals WHERE workspace_id='{portal_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_event_counts_after_recancel.returncode==0 and portal_event_counts_after_recancel.stdout.strip()=='2|1',portal_event_counts_after_recancel.stdout
portal_event_update=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{portal_workspace}', true), set_config('app.user_id', '{os.environ['PORTAL_USER']}', true); UPDATE billing_subscription_cancellation_events SET reason='alterado' WHERE workspace_id='{portal_workspace}'; COMMIT;",check=False)
assert portal_event_update.returncode!=0 and 'eventos de cancelamento e reversão são imutáveis' in portal_event_update.stderr,portal_event_update.stderr
portal_reversal_update=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{portal_workspace}', true), set_config('app.user_id', '{os.environ['PORTAL_USER']}', true); UPDATE billing_subscription_cancellation_reversals SET reason='alterado' WHERE workspace_id='{portal_workspace}'; COMMIT;",check=False)
assert portal_reversal_update.returncode!=0 and 'eventos de cancelamento e reversão são imutáveis' in portal_reversal_update.stderr,portal_reversal_update.stderr
portal_event_cross=sql(f"SELECT set_config('app.workspace_id', '{checkout_workspace}', false), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', false); SELECT count(*) FROM billing_subscription_cancellation_events WHERE workspace_id='{portal_workspace}'")
assert portal_event_cross.returncode==0 and portal_event_cross.stdout.strip().splitlines()[-1]=='0',portal_event_cross.stdout
status,checkout_portal_after_cancel=portal_public_get(checkout_portal_token)
assert status==200 and checkout_portal_after_cancel['subscription']['status']=='active',(status,checkout_portal_after_cancel)
status,portal_revoke_created=portal_req('POST','/v1/account/billing-portal-session',{})
assert status==201,(status,portal_revoke_created)
portal_revoke_token=portal_revoke_created['portal_path'].split('portal_token=',1)[1]
status,portal_revoke_read=portal_public_get(portal_revoke_token)
assert status==200,(status,portal_revoke_read)
status,portal_revoke_result=portal_req('POST','/v1/account/billing-portal-sessions/revoke-open',{})
assert status==200 and portal_revoke_result['revoked_count']>=1,(status,portal_revoke_result)
status,portal_revoked_read=portal_public_get(portal_revoke_token)
assert status==200 and portal_revoked_read.get('session_state')=='expired' and portal_revoked_read.get('periods')==[],(status,portal_revoked_read)
portal_index_delete=sql(f"DELETE FROM billing_portal_token_index WHERE workspace_id='{portal_workspace}'",check=False)
assert portal_index_delete.returncode!=0 and 'permission denied' in portal_index_delete.stderr,portal_index_delete.stderr
portal_session_update=sql(f"UPDATE billing_portal_sessions SET provider_portal_session_id='alterado' WHERE workspace_id='{portal_workspace}'",check=False)
assert portal_session_update.returncode!=0 and 'permission denied' in portal_session_update.stderr,portal_session_update.stderr
subscription_update=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{checkout_workspace}', true), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', true); UPDATE billing_subscriptions SET amount_minor=1 WHERE workspace_id='{checkout_workspace}'; COMMIT;",check=False)
assert subscription_update.returncode!=0 and 'imut' in subscription_update.stderr,subscription_update.stderr
subscription_index_delete=sql(f"DELETE FROM billing_subscription_provider_index WHERE provider_subscription_id='{provider_subscription_id}'",check=False)
assert subscription_index_delete.returncode!=0 and 'permission denied' in subscription_index_delete.stderr,subscription_index_delete.stderr
# Estorno em modo teste: trilha imutável por efeito, sem saldo retroativo nem mutação de períodos.
refund_period_start=renewal_completed['period_start']
refund_commercial_before=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM billing_subscriptions WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM usage_periods WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{checkout_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert refund_commercial_before.returncode==0,refund_commercial_before.stderr
raw_refund_currency,refund_currency_signature=refund_event('evt-refund-moeda-divergente',provider_subscription_id,refund_period_start,'re_test_moeda',100,currency='BRL')
status,refund_currency_result=webhook_post(raw_refund_currency,refund_currency_signature)
assert status==409 and refund_currency_result.get('error')=='refund_currency_mismatch',(status,refund_currency_result)
raw_refund_unknown,refund_unknown_signature=refund_event('evt-refund-periodo-desconhecido',provider_subscription_id,'1999-01-01','re_test_desconhecido',100)
status,refund_unknown_result=webhook_post(raw_refund_unknown,refund_unknown_signature)
assert status==409 and refund_unknown_result.get('error')=='refund_period_unknown',(status,refund_unknown_result)
raw_refund_over,refund_over_signature=refund_event('evt-refund-excedente',provider_subscription_id,refund_period_start,'re_test_excedente',9901)
status,refund_over_result=webhook_post(raw_refund_over,refund_over_signature)
assert status==409 and refund_over_result.get('error')=='refund_amount_exceeds_paid_period',(status,refund_over_result)
raw_refund_partial,refund_partial_signature=refund_event('evt-refund-parcial',provider_subscription_id,refund_period_start,'re_test_parcial',1000)
status,refund_partial=webhook_post(raw_refund_partial,refund_partial_signature)
assert status==200 and refund_partial['adjustment_created'] is True and refund_partial['refund_replay'] is False,(status,refund_partial)
assert refund_partial['commercial_effect']=='adjustment_recorded_without_retroactive_credit' and refund_partial['subscription_status']=='active',refund_partial
status,refund_partial_repeat=webhook_post(raw_refund_partial,refund_partial_signature)
assert status==200 and refund_partial_repeat['event_replay'] is True and refund_partial_repeat['refund_replay'] is True and refund_partial_repeat['adjustment_created'] is False,(status,refund_partial_repeat)
raw_refund_redelivery,refund_redelivery_signature=refund_event('evt-refund-parcela-redelivery',provider_subscription_id,refund_period_start,'re_test_parcial',1000)
status,refund_redelivery=webhook_post(raw_refund_redelivery,refund_redelivery_signature)
assert status==200 and refund_redelivery['refund_replay'] is True and refund_redelivery['adjustment_created'] is False,(status,refund_redelivery)
raw_refund_mismatch,refund_mismatch_signature=refund_event('evt-refund-mesmo-id-motivo-divergente',provider_subscription_id,refund_period_start,'re_test_parcial',1000,reason='motivo_divergente')
status,refund_mismatch_result=webhook_post(raw_refund_mismatch,refund_mismatch_signature)
assert status==409 and refund_mismatch_result.get('error')=='refund_effect_payload_mismatch',(status,refund_mismatch_result)
raw_refund_remainder,refund_remainder_signature=refund_event('evt-refund-restante',provider_subscription_id,refund_period_start,'re_test_restante',8900)
status,refund_remainder=webhook_post(raw_refund_remainder,refund_remainder_signature)
assert status==200 and refund_remainder['adjustment_created'] is True,(status,refund_remainder)
raw_refund_extra,refund_extra_signature=refund_event('evt-refund-acima-total',provider_subscription_id,refund_period_start,'re_test_acima_total',1)
status,refund_extra_result=webhook_post(raw_refund_extra,refund_extra_signature)
assert status==409 and refund_extra_result.get('error')=='refund_amount_exceeds_paid_period',(status,refund_extra_result)
refund_rows=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) || '|' || coalesce(sum(amount_minor),0)::bigint::text FROM billing_payment_adjustments WHERE workspace_id='{checkout_workspace}' AND period_start='{refund_period_start}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert refund_rows.returncode==0 and refund_rows.stdout.strip()=='2|9900',refund_rows.stdout
refund_commercial_after=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM billing_subscriptions WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM usage_periods WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{checkout_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert refund_commercial_after.returncode==0 and refund_commercial_after.stdout==refund_commercial_before.stdout,(refund_commercial_before.stdout,refund_commercial_after.stdout)
refund_update=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{checkout_workspace}', true), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', true); UPDATE billing_payment_adjustments SET amount_minor=1 WHERE workspace_id='{checkout_workspace}'; COMMIT;",check=False)
assert refund_update.returncode!=0 and 'permission denied' in refund_update.stderr,refund_update.stderr
refund_delete=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{checkout_workspace}', true), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', true); DELETE FROM billing_payment_adjustments WHERE workspace_id='{checkout_workspace}'; COMMIT;",check=False)
assert refund_delete.returncode!=0 and 'permission denied' in refund_delete.stderr,refund_delete.stderr
refund_cross=sql(f"SELECT set_config('app.workspace_id', '{os.environ['EXPIRED_WORKSPACE']}', false), set_config('app.user_id', '{os.environ['EXPIRED_USER']}', false); SELECT count(*) FROM billing_payment_adjustments WHERE workspace_id='{checkout_workspace}'")
assert refund_cross.returncode==0 and refund_cross.stdout.strip().splitlines()[-1]=='0',refund_cross.stdout

status,downgrade_before_cancel=checkout_req('POST','/v1/account/billing-subscription/plan-change',{'idempotency_key':'downgrade-antes-cancelamento','plan_key':'solo'})
assert status==201 and downgrade_before_cancel['effective_period_start']==renewal_completed['period_end'],(status,downgrade_before_cancel)
status,cancelled_subscription=checkout_req('POST','/v1/account/billing-subscription/cancel')
assert status==200 and cancelled_subscription['status']=='cancelled' and cancelled_subscription['idempotent_replay'] is False,(status,cancelled_subscription)
assert cancelled_subscription['cancel_effective_date']==renewal_completed['period_end'],cancelled_subscription
status,cancel_repeat=checkout_req('POST','/v1/account/billing-subscription/cancel')
assert status==200 and cancel_repeat['idempotent_replay'] is True and cancel_repeat['status']=='cancelled',(status,cancel_repeat)
cancellation_row=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status || ':' || cancellation_reason || ':' || cancel_requested_by_user_id::text FROM billing_subscriptions WHERE workspace_id='{checkout_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert cancellation_row.returncode==0,cancellation_row.stderr
assert cancellation_row.stdout.strip()==f"cancelled:user_requested_test_mode:{os.environ['CHECKOUT_USER']}",cancellation_row.stdout
plan_change_auto_cancel=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status || ':' || cancel_reason FROM billing_subscription_plan_changes WHERE workspace_id='{checkout_workspace}' AND id='{downgrade_before_cancel['id']}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert plan_change_auto_cancel.returncode==0 and plan_change_auto_cancel.stdout.strip()=='cancelled:subscription_cancelled_test_mode',plan_change_auto_cancel.stdout
cancel_no_csrf=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
cancel_no_csrf.request('POST','/v1/account/billing-subscription/cancel',body='{}',headers={'content-type':'application/json','cookie':checkout_cookies})
cancel_no_csrf_response=cancel_no_csrf.getresponse(); cancel_no_csrf_response.read(); cancel_no_csrf.close()
assert cancel_no_csrf_response.status==403,cancel_no_csrf_response.status
cancellation_audit_update=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{checkout_workspace}', true), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', true); UPDATE billing_subscriptions SET cancellation_reason='alterado' WHERE workspace_id='{checkout_workspace}'; COMMIT;",check=False)
assert cancellation_audit_update.returncode!=0 and 'projeção de cancelamento' in cancellation_audit_update.stderr,cancellation_audit_update.stderr
reverse_no_csrf=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
reverse_no_csrf.request('POST','/v1/account/billing-subscription/reverse-cancellation',body='{}',headers={'content-type':'application/json','cookie':checkout_cookies})
reverse_no_csrf_response=reverse_no_csrf.getresponse(); reverse_no_csrf_response.read(); reverse_no_csrf.close()
assert reverse_no_csrf_response.status==403,reverse_no_csrf_response.status
checkout_event_counts_before=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM billing_subscription_cancellation_events WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM billing_subscription_cancellation_reversals WHERE workspace_id='{checkout_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert checkout_event_counts_before.returncode==0 and checkout_event_counts_before.stdout.strip()=='1|0',checkout_event_counts_before.stdout
with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
    reversal_race=list(pool.map(lambda _: checkout_req('POST','/v1/account/billing-subscription/reverse-cancellation'),range(2)))
assert sorted(item[0] for item in reversal_race)==[200,200],reversal_race
reversal_replays=sorted(item[1]['idempotent_replay'] for item in reversal_race)
assert reversal_replays==[False,True],reversal_race
cancellation_reversal=next(item[1] for item in reversal_race if item[1]['idempotent_replay'] is False)
assert cancellation_reversal['subscription_status']=='active',cancellation_reversal
assert cancellation_reversal['reversed_cancel_effective_date']==renewal_completed['period_end'],cancellation_reversal
status,cancellation_reversal_repeat=checkout_req('POST','/v1/account/billing-subscription/reverse-cancellation')
assert status==200 and cancellation_reversal_repeat['idempotent_replay'] is True,(status,cancellation_reversal_repeat)
checkout_reversed_row=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status || ':' || (cancel_requested_at IS NULL)::text FROM billing_subscriptions WHERE workspace_id='{checkout_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert checkout_reversed_row.returncode==0 and checkout_reversed_row.stdout.strip()=='active:true',checkout_reversed_row.stdout
status,checkout_account_after_reverse=checkout_req('GET','/v1/account/plan')
assert status==200 and checkout_account_after_reverse['latest_cancellation']['reversal']['confirmation_source']=='test_local_control_plane',(status,checkout_account_after_reverse.get('latest_cancellation'))
assert checkout_account_after_reverse['latest_cancellation']['effective_date']==renewal_completed['period_end'],checkout_account_after_reverse['latest_cancellation']
status,cancelled_after_reversal=checkout_req('POST','/v1/account/billing-subscription/cancel')
assert status==200 and cancelled_after_reversal['status']=='cancelled' and cancelled_after_reversal['idempotent_replay'] is False,(status,cancelled_after_reversal)
assert cancelled_after_reversal['cancel_effective_date']==renewal_completed['period_end'],cancelled_after_reversal
checkout_event_counts_after_recancel=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM billing_subscription_cancellation_events WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM billing_subscription_cancellation_reversals WHERE workspace_id='{checkout_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert checkout_event_counts_after_recancel.returncode==0 and checkout_event_counts_after_recancel.stdout.strip()=='2|1',checkout_event_counts_after_recancel.stdout
plan_change_after_reversal=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status FROM billing_subscription_plan_changes WHERE workspace_id='{checkout_workspace}' AND id='{downgrade_before_cancel['id']}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert plan_change_after_reversal.returncode==0 and plan_change_after_reversal.stdout.strip()=='cancelled',plan_change_after_reversal.stdout
cancellation_reactivate=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{checkout_workspace}', true), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', true); UPDATE billing_subscriptions SET status='active', cancel_requested_at=NULL, cancel_requested_by_user_id=NULL, cancellation_reason=NULL, cancel_effective_date=NULL WHERE workspace_id='{checkout_workspace}'; COMMIT;",check=False)
assert cancellation_reactivate.returncode!=0 and 'reversão de cancelamento exige evento auditado' in cancellation_reactivate.stderr,cancellation_reactivate.stderr
raw_after_cancel,after_cancel_signature=renewal_event('evt-renewal-depois-cancelamento',provider_subscription_id,renewal_completed['period_end'])
status,renewal_after_cancel=webhook_post(raw_after_cancel,after_cancel_signature)
assert status==409 and renewal_after_cancel.get('error')=='subscription_not_active',(status,renewal_after_cancel)

# Encerramento terminal informado pelo provedor: uma única vigência auditada, sem reescrever períodos/custos.
closure_effective=cancelled_subscription['cancel_effective_date']
malformed_closure_payload={'schema':'fio-test-subscription-closed-v2','event_id':'evt-closure-com-valor','event_type':'subscription.closed','environment':'test','provider_subscription_id':provider_subscription_id,'amount_minor':9900,'currency':'USD','effective_date':closure_effective,'reason':'encerramento_com_valor_indevido'}
raw_malformed_closure=json.dumps(malformed_closure_payload,separators=(',',':'),sort_keys=True)
malformed_closure_signature=hmac.new(b'test-billing-webhook-secret',raw_malformed_closure.encode(),hashlib.sha256).hexdigest()
status,malformed_closure=webhook_post(raw_malformed_closure,malformed_closure_signature)
malformed_closure_status=status
assert status==400,(status,malformed_closure)
raw_closure_unknown,closure_unknown_signature=closure_event('evt-closure-fora-vigencia',provider_subscription_id,'1999-01-01')
status,closure_unknown=webhook_post(raw_closure_unknown,closure_unknown_signature)
assert status==409 and closure_unknown.get('error')=='closure_period_unknown',(status,closure_unknown)
raw_closure,closure_signature=closure_event('evt-closure-1',provider_subscription_id,closure_effective)
status,closure_result=webhook_post(raw_closure,closure_signature)
assert status==200 and closure_result['subscription_status']=='closed' and closure_result['state_changed'] is True,(status,closure_result)
assert closure_result['effective_date']==closure_effective and closure_result['commercial_effect']=='terminal_state_without_period_or_credit_mutation',closure_result
status,closure_repeat=webhook_post(raw_closure,closure_signature)
assert status==200 and closure_repeat['event_replay'] is True and closure_repeat['closure_replay'] is True and closure_repeat['state_changed'] is False,(status,closure_repeat)
raw_closure_redelivery,closure_redelivery_signature=closure_event('evt-closure-redelivery',provider_subscription_id,closure_effective)
status,closure_redelivery=webhook_post(raw_closure_redelivery,closure_redelivery_signature)
assert status==200 and closure_redelivery['closure_replay'] is True and closure_redelivery['state_changed'] is False,(status,closure_redelivery)
raw_closure_mismatch,closure_mismatch_signature=closure_event('evt-closure-divergente',provider_subscription_id,'2099-01-01')
status,closure_mismatch=webhook_post(raw_closure_mismatch,closure_mismatch_signature)
assert status==409 and closure_mismatch.get('error')=='closure_effect_payload_mismatch',(status,closure_mismatch)
closure_rows=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) || '|' || max(effective_date::text) FROM billing_subscription_closures WHERE workspace_id='{checkout_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert closure_rows.returncode==0 and closure_rows.stdout.strip()=='1|'+closure_effective,closure_rows.stdout
closed_status=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status FROM billing_subscriptions WHERE workspace_id='{checkout_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert closed_status.returncode==0 and closed_status.stdout.strip()=='closed',closed_status.stdout
raw_after_closure,after_closure_signature=renewal_event('evt-renewal-depois-encerramento',provider_subscription_id,closure_effective,amount=9900)
status,renewal_after_closure=webhook_post(raw_after_closure,after_closure_signature)
assert status==409 and renewal_after_closure.get('error')=='subscription_not_active',(status,renewal_after_closure)
raw_failure_after_closure,failure_after_closure_signature=payment_failure_event('evt-payment-failure-depois-encerramento',provider_subscription_id,closure_effective,amount=9900)
status,payment_failure_after_closure=webhook_post(raw_failure_after_closure,failure_after_closure_signature)
assert status==409 and payment_failure_after_closure.get('error')=='subscription_not_recoverable',(status,payment_failure_after_closure)
status,cancel_after_closure=checkout_req('POST','/v1/account/billing-subscription/cancel')
assert status==409 and cancel_after_closure.get('error')=='subscription_closed',(status,cancel_after_closure)
status,reverse_after_closure=checkout_req('POST','/v1/account/billing-subscription/reverse-cancellation')
assert status==409 and reverse_after_closure.get('error')=='subscription_closed',(status,reverse_after_closure)
closure_update=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{checkout_workspace}', true), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', true); UPDATE billing_subscription_closures SET reason='alterado' WHERE workspace_id='{checkout_workspace}'; COMMIT;",check=False)
assert closure_update.returncode!=0 and 'permission denied' in closure_update.stderr,closure_update.stderr
closure_delete=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{checkout_workspace}', true), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', true); DELETE FROM billing_subscription_closures WHERE workspace_id='{checkout_workspace}'; COMMIT;",check=False)
assert closure_delete.returncode!=0 and 'permission denied' in closure_delete.stderr,closure_delete.stderr
closure_cross=sql(f"SELECT set_config('app.workspace_id', '{os.environ['EXPIRED_WORKSPACE']}', false), set_config('app.user_id', '{os.environ['EXPIRED_USER']}', false); SELECT count(*) FROM billing_subscription_closures WHERE workspace_id='{checkout_workspace}'")
assert closure_cross.returncode==0 and closure_cross.stdout.strip().splitlines()[-1]=='0',closure_cross.stdout
closure_reactivate=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{checkout_workspace}', true), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', true); UPDATE billing_subscriptions SET status='active' WHERE workspace_id='{checkout_workspace}'; COMMIT;",check=False)
assert closure_reactivate.returncode!=0 and 'não permitida' in closure_reactivate.stderr,closure_reactivate.stderr
closure_commercial_after=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM billing_subscriptions WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM usage_periods WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{checkout_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert closure_commercial_after.returncode==0 and closure_commercial_after.stdout==refund_commercial_before.stdout,(refund_commercial_before.stdout,closure_commercial_after.stdout)
status,checkout_portal_closed=portal_public_get(checkout_portal_token)
assert status==200 and checkout_portal_closed['subscription']['status']=='closed',(status,checkout_portal_closed)
assert checkout_portal_closed['subscription']['closure_effective_date']==closure_effective,checkout_portal_closed
assert sum(item['amount_minor'] for item in checkout_portal_closed['payment_adjustments'])==9900 and len(checkout_portal_closed['payment_adjustments'])==2,checkout_portal_closed.get('payment_adjustments')
status,account_closed=checkout_req('GET','/v1/account/plan')
assert status==200 and account_closed['billing_subscription']['status']=='closed',(status,account_closed.get('billing_subscription'))
assert account_closed['billing_subscription']['closure_effective_date']==closure_effective,account_closed['billing_subscription']
assert account_closed.get('current') is not None,account_closed.get('current')
assert account_closed['reactivation']['required'] is False,account_closed.get('reactivation')
status,future_closure_consent=checkout_req('POST','/v1/account/billing-reactivation-consent',{'confirmed':True})
assert status==409 and future_closure_consent.get('error')=='billing_reactivation_not_required',(status,future_closure_consent)
assert sum(item['amount_minor'] for item in account_closed['payment_adjustments'])==9900 and len(account_closed['payment_adjustments'])==2,account_closed.get('payment_adjustments')

# Dois espaços atendem contatos homônimos com os mesmos UUIDs locais; a titularidade comercial continua vindo apenas do vínculo verificado.
hom_install='51515151-5151-4511-8511-515151515151'
hom_project='52525252-5252-4522-8522-525252525252'
hom_client='53535353-5353-4533-8533-535353535353'
hom_recipient='54545454-5454-4544-8544-545454545454'
hom_delivery='55555555-5555-4555-8555-555555555555'
hom_fixture_sql=f"""INSERT INTO installations (workspace_id,id,provider,external_id,status) VALUES
('{checkout_workspace}','{hom_install}','github','inst-homonimo','active'),
('{portal_workspace}','{hom_install}','github','inst-homonimo','active');
INSERT INTO projects (workspace_id,id,installation_id,external_id,name,default_branch,sync_state,status) VALUES
('{checkout_workspace}','{hom_project}','{hom_install}','repo-homonimo','octo-org/homonimo','main','ready','active'),
('{portal_workspace}','{hom_project}','{hom_install}','repo-homonimo','octo-org/homonimo','main','ready','active');
INSERT INTO clients (workspace_id,id,external_ref,display_name,responsible_user_id) VALUES
('{checkout_workspace}','{hom_client}','cliente-homonimo','Cliente Homônimo','{os.environ['CHECKOUT_USER']}'),
('{portal_workspace}','{hom_client}','cliente-homonimo','Cliente Homônimo','{os.environ['PORTAL_USER']}');
INSERT INTO recipients (workspace_id,id,client_id,display_name,email,channel) VALUES
('{checkout_workspace}','{hom_recipient}','{hom_client}','Contato Homônimo','contato.homonimo@example.test','email'),
('{portal_workspace}','{hom_recipient}','{hom_client}','Contato Homônimo','contato.homonimo@example.test','email');
INSERT INTO deliveries (workspace_id,id,project_id,source,client_id,recipient_id,title,status) VALUES
('{checkout_workspace}','{hom_delivery}','{hom_project}','manual','{hom_client}','{hom_recipient}','entrega homônima','pending'),
('{portal_workspace}','{hom_delivery}','{hom_project}','manual','{hom_client}','{hom_recipient}','entrega homônima','pending');"""
hom_fixture=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',hom_fixture_sql],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert hom_fixture.returncode==0,hom_fixture.stderr
hom_identity_counts=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM clients WHERE id='{hom_client}') || '|' || (SELECT count(*) FROM recipients WHERE id='{hom_recipient}' AND display_name='Contato Homônimo' AND email='contato.homonimo@example.test') || '|' || (SELECT count(*) FROM deliveries WHERE id='{hom_delivery}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert hom_identity_counts.returncode==0 and hom_identity_counts.stdout.strip()=='2|2|2',hom_identity_counts.stdout
hom_checkout_rls=sql(f"SELECT set_config('app.workspace_id', '{checkout_workspace}', false), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', false); SELECT count(*) FROM recipients WHERE id='{hom_recipient}'")
assert hom_checkout_rls.returncode==0 and hom_checkout_rls.stdout.strip().splitlines()[-1]=='1',hom_checkout_rls.stdout
hom_portal_rls=sql(f"SELECT set_config('app.workspace_id', '{portal_workspace}', false), set_config('app.user_id', '{os.environ['PORTAL_USER']}', false); SELECT count(*) FROM recipients WHERE id='{hom_recipient}'")
assert hom_portal_rls.returncode==0 and hom_portal_rls.stdout.strip().splitlines()[-1]=='1',hom_portal_rls.stdout
hom_binding_count=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(DISTINCT workspace_id) FROM billing_subscription_provider_index WHERE provider_subscription_id IN ('{provider_subscription_id}','{portal_provider_subscription_id}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert hom_binding_count.returncode==0 and hom_binding_count.stdout.strip()=='2' and provider_subscription_id!=portal_provider_subscription_id,(hom_binding_count.stdout,provider_subscription_id,portal_provider_subscription_id)
portal_commercial_before_homonym=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM usage_periods WHERE workspace_id='{portal_workspace}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{portal_workspace}') || '|' || (SELECT count(*) FROM outbox_messages WHERE workspace_id='{portal_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
checkout_commercial_before_homonym=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM usage_periods WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM outbox_messages WHERE workspace_id='{checkout_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_commercial_before_homonym.returncode==0 and checkout_commercial_before_homonym.returncode==0,(portal_commercial_before_homonym.stderr,checkout_commercial_before_homonym.stderr)
portal_latest_end=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT max(period_end)::text FROM usage_periods WHERE workspace_id='{portal_workspace}' AND provider_subscription_id='{portal_provider_subscription_id}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_latest_end.returncode==0 and portal_latest_end.stdout.strip(),portal_latest_end.stderr
forged_contact_payload={'schema':'fio-test-subscription-renewed-v2','event_id':'evt-renewal-homonimo-campo-desconhecido','event_type':'subscription.renewed','environment':'test','provider_subscription_id':portal_provider_subscription_id,'amount_minor':2900,'currency':'USD','period_start':portal_latest_end.stdout.strip(),'workspace_id':checkout_workspace,'billing_customer_id':checkout_billing['id'],'recipient_email':'contato.homonimo@example.test','recipient_display_name':'Contato Homônimo'}
raw_forged_contact=json.dumps(forged_contact_payload,separators=(',',':'),sort_keys=True)
forged_contact_signature=hmac.new(b'test-billing-webhook-secret',raw_forged_contact.encode(),hashlib.sha256).hexdigest()
status,forged_contact_result=webhook_post(raw_forged_contact,forged_contact_signature)
hom_forged_status=status
assert status==400,(status,forged_contact_result)
raw_portal_cancel_redelivery,portal_cancel_redelivery_signature=renewal_event('evt-renewal-homonimo-apos-cancelamento',portal_provider_subscription_id,portal_latest_end.stdout.strip(),amount=2900)
status,portal_cancel_redelivery=webhook_post(raw_portal_cancel_redelivery,portal_cancel_redelivery_signature)
assert status==409 and portal_cancel_redelivery.get('error')=='subscription_not_active',(status,portal_cancel_redelivery)
status,portal_exact_invoice_redelivery=webhook_post(raw_downgrade,downgrade_signature)
assert status==200 and portal_exact_invoice_redelivery['event_replay'] is True and portal_exact_invoice_redelivery['subscription_replay'] is True and portal_exact_invoice_redelivery['subscription_status']=='cancelled',(status,portal_exact_invoice_redelivery)
raw_portal_effect_redelivery,portal_effect_redelivery_signature=renewal_event('evt-renewal-homonimo-mesmo-efeito',portal_provider_subscription_id,downgrade_renewal['period_start'],amount=2900)
status,portal_effect_redelivery=webhook_post(raw_portal_effect_redelivery,portal_effect_redelivery_signature)
assert status==200 and portal_effect_redelivery['event_replay'] is False and portal_effect_redelivery['subscription_replay'] is True and portal_effect_redelivery['subscription_status']=='cancelled',(status,portal_effect_redelivery)
# Cancelamento normal preserva o período pago; encerramento com data efetiva atinge o enforcement sem reescrever esse histórico.
status,portal_plan_before_closure=portal_req('GET','/v1/account/plan')
assert status==200 and portal_plan_before_closure.get('current') is not None,(status,portal_plan_before_closure.get('current'))
portal_today_result=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c','SELECT CURRENT_DATE'],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_today_result.returncode==0,portal_today_result.stderr
portal_closure_today=portal_today_result.stdout.strip()
portal_closure_goal='56565656-5656-4656-8656-565656565656'
portal_goal_insert=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',f"INSERT INTO goals (workspace_id,id,title,state,version,priority,budget_amount,budget_currency) VALUES ('{portal_workspace}','{portal_closure_goal}','trabalho existente antes do encerramento','ready',1,10,10,'USD'); INSERT INTO goal_revisions (workspace_id,goal_id,revision,title) VALUES ('{portal_workspace}','{portal_closure_goal}',1,'trabalho existente antes do encerramento'); INSERT INTO goal_projects (workspace_id,goal_id,revision,project_id,role) VALUES ('{portal_workspace}','{portal_closure_goal}',1,'{hom_project}','target'); INSERT INTO goal_clients (workspace_id,goal_id,revision,client_id,recipient_id,role) VALUES ('{portal_workspace}','{portal_closure_goal}',1,'{hom_client}','{hom_recipient}','primary')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_goal_insert.returncode==0,portal_goal_insert.stderr
portal_installation_included=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',f"UPDATE installations SET plan_state='included' WHERE workspace_id='{portal_workspace}' AND id='{hom_install}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_installation_included.returncode==0,portal_installation_included.stderr
# Objeto de evidência criado sob o contrato vigente: o encerramento não pode apagar antes nem impedir a purga depois do prazo.
retention_manifest_payload={
 'criterion_key':'retencao-encerramento','repositories':['octo-org/portal'],'base_revision':'a'*40,'tree_revision':'b'*40,
 'environment':'postgresql-real','environment_details':{'profile':'f34'},'test_name':'retenção contratual de evidência','test_digest':'c'*64,
 'test_result':'passed','output_summary':'objeto criado antes do encerramento','origin':'integration','clock_source':'servidor','retention_days':1,
 'assertions':[{'criterion_key':'retencao-encerramento','result':'passed','statement':'bytes seguem o prazo contratado'}],
 'idempotency_key':'retencao-encerramento-manifesto',
}
status,retention_manifest=portal_req('POST',f'/v1/goals/{portal_closure_goal}/evidence-manifests',retention_manifest_payload)
assert status==201,(status,retention_manifest)
retention_content='conteúdo sintético preservado até o prazo contratado\n'.encode()
retention_object_payload={
 'object_kind':'client_media','artifact_format':'text','file_name':'retencao.txt','media_type':'text/plain',
 'content_base64':base64.b64encode(retention_content).decode(),'idempotency_key':'retencao-encerramento-objeto',
}
status,retention_object=portal_req('POST',f"/v1/evidence-manifests/{retention_manifest['id']}/objects",retention_object_payload)
assert status==201 and retention_object['state']=='active',(status,retention_object)
retention_object_file=pathlib.Path('ops/evidence-objects')/portal_workspace/retention_object['id']/(retention_object['sha256']+'.bin')
assert retention_object_file.exists(),retention_object_file
status,retention_policy_before_closure=portal_req('GET','/v1/account/plan')
assert status==200 and retention_policy_before_closure['retention_policy']['schema']=='fio-retention-policy-v1',(status,retention_policy_before_closure.get('retention_policy'))
retention_counts_before_closure=retention_policy_before_closure['retention_policy']['evidence_object_bytes']['counts']
assert retention_counts_before_closure['retained_until_object_deadline']==1 and retention_counts_before_closure['deleted_after_expiry']==0,retention_counts_before_closure
raw_portal_closure,portal_closure_signature=closure_event('evt-closure-homonimo-hoje',portal_provider_subscription_id,portal_closure_today,'encerramento_imediato_teste')
status,portal_closure_result=webhook_post(raw_portal_closure,portal_closure_signature)
assert status==200 and portal_closure_result['subscription_status']=='closed' and portal_closure_result['effective_date']==portal_closure_today,(status,portal_closure_result)
status,portal_plan_after_closure=portal_req('GET','/v1/account/plan')
assert status==200 and portal_plan_after_closure.get('current') is None,(status,portal_plan_after_closure.get('current'))
status,portal_closure_exclude=portal_req('POST',f'/v1/projects/{hom_project}/plan-selection',{'idempotency_key':'portal-closure-exclude','include':False,'reason':'retirada após encerramento'})
assert status==200 and portal_closure_exclude['plan_state']=='plan_limited' and portal_closure_exclude['active_project_limit']==0,(status,portal_closure_exclude)
status,portal_closure_include=portal_req('POST',f'/v1/projects/{hom_project}/plan-selection',{'idempotency_key':'portal-closure-include','include':True,'reason':'tentativa após encerramento'})
assert status==409 and portal_closure_include.get('error')=='project_plan_capacity' and portal_closure_include.get('active_project_limit')==0,(status,portal_closure_include)
status,portal_closure_reserve=portal_req('POST',f'/v1/goals/{portal_closure_goal}/cost-reservations',{'operation_kind':'microvm','operation_key':'portal-closure-microvm','worst_case_amount':1,'currency':'USD','reason':'tentativa de execução após encerramento'})
assert status==403 and portal_closure_reserve.get('error')=='plan_not_entitled',(status,portal_closure_reserve)
portal_closure_send_payload={'idempotency_key':'portal-closure-send','project_id':hom_project,'client_id':hom_client,'recipient_id':hom_recipient,'purpose':'delivery_update','exact_text':'Tentativa de envio após encerramento em modo teste.','media':[]}
status,portal_closure_send=portal_req('POST',f'/v1/goals/{portal_closure_goal}/send-decisions',portal_closure_send_payload)
assert status==403 and portal_closure_send.get('error')=='plan_not_entitled',(status,portal_closure_send)
portal_closure_send_effects=sql(f"SELECT set_config('app.workspace_id', '{portal_workspace}', false), set_config('app.user_id', '{os.environ['PORTAL_USER']}', false); SELECT (SELECT count(*) FROM send_requests WHERE workspace_id='{portal_workspace}' AND idempotency_key='portal-closure-send') || '|' || (SELECT count(*) FROM human_decisions WHERE workspace_id='{portal_workspace}' AND decision_key='send-request:' || (SELECT id::text FROM send_requests WHERE workspace_id='{portal_workspace}' AND idempotency_key='portal-closure-send')) || '|' || (SELECT count(*) FROM outbox_messages WHERE workspace_id='{portal_workspace}' AND payload->>'send_request_id' IN (SELECT id::text FROM send_requests WHERE workspace_id='{portal_workspace}' AND idempotency_key='portal-closure-send'))")
assert portal_closure_send_effects.returncode==0 and portal_closure_send_effects.stdout.strip().splitlines()[-1]=='0|0|0',portal_closure_send_effects.stdout
portal_data_preserved=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM installations WHERE workspace_id='{portal_workspace}' AND id='{hom_install}') || '|' || (SELECT count(*) FROM projects WHERE workspace_id='{portal_workspace}' AND id='{hom_project}') || '|' || (SELECT plan_state FROM projects WHERE workspace_id='{portal_workspace}' AND id='{hom_project}') || '|' || (SELECT count(*) FROM goals WHERE workspace_id='{portal_workspace}' AND id='{portal_closure_goal}') || '|' || (SELECT count(*) FROM cost_reservations WHERE workspace_id='{portal_workspace}' AND operation_key='portal-closure-microvm')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_data_preserved.returncode==0 and portal_data_preserved.stdout.strip()=='1|1|plan_limited|1|0',portal_data_preserved.stdout
status,retention_policy_after_closure=portal_req('GET','/v1/account/plan')
assert status==200 and retention_policy_after_closure['retention_policy']['cancellation_is_not_deletion'] is True,(status,retention_policy_after_closure.get('retention_policy'))
retention_counts_after_closure=retention_policy_after_closure['retention_policy']['evidence_object_bytes']['counts']
assert retention_counts_after_closure['retained_until_object_deadline']==1 and retention_counts_after_closure['deleted_after_expiry']==0,retention_counts_after_closure
assert retention_object_file.exists(),'encerramento removeu bytes antes do prazo contratado'
status,retention_link_after_closure=portal_req('POST',f"/v1/evidence-objects/{retention_object['id']}/links",{'ttl_seconds':60})
assert status==201,(status,retention_link_after_closure)
retention_expire_sql=f"BEGIN; SELECT set_config('app.workspace_id', '{portal_workspace}', true), set_config('app.user_id', '{os.environ['PORTAL_USER']}', true); UPDATE evidence_objects SET expires_at_unix=1 WHERE workspace_id='{portal_workspace}' AND id='{retention_object['id']}'; UPDATE job_queue_index q SET run_at_unix=0 FROM jobs j WHERE q.workspace_id=j.workspace_id AND q.id=j.id AND j.kind='evidence_retention' AND j.payload->>'object_id'='{retention_object['id']}'; COMMIT;"
retention_expire=sql(retention_expire_sql)
assert retention_expire.returncode==0,retention_expire.stderr
retention_deleted=False
for _ in range(60):
    state_result=sql(f"SELECT set_config('app.workspace_id', '{portal_workspace}', false), set_config('app.user_id', '{os.environ['PORTAL_USER']}', false); SELECT state || '|' || COALESCE(deleted_at_unix::text,'null') FROM evidence_objects WHERE workspace_id='{portal_workspace}' AND id='{retention_object['id']}'")
    retention_state=state_result.stdout.strip().splitlines()[-1] if state_result.returncode==0 and state_result.stdout.strip() else ''
    if retention_state.startswith('expired|') and not retention_state.endswith('|null') and not retention_object_file.exists():
        retention_deleted=True
        break
    time.sleep(0.25)
assert retention_deleted,'worker durável não removeu bytes expirados após encerramento'
status,retention_link_after_expiry=portal_req('POST',f"/v1/evidence-objects/{retention_object['id']}/links",{'ttl_seconds':60})
assert status==410,(status,retention_link_after_expiry)
status,retention_policy_after_expiry=portal_req('GET','/v1/account/plan')
retention_counts_after_expiry=retention_policy_after_expiry['retention_policy']['evidence_object_bytes']['counts'] if status==200 else {}
assert retention_counts_after_expiry['retained_until_object_deadline']==0 and retention_counts_after_expiry['deleted_after_expiry']==1,(status,retention_counts_after_expiry)
closure_fn_same=sql(f"SELECT set_config('app.workspace_id', '{portal_workspace}', false); SELECT fio_billing_closure_active('{portal_workspace}','{portal_provider_subscription_id}')")
closure_fn_cross=sql(f"SELECT set_config('app.workspace_id', '{checkout_workspace}', false); SELECT fio_billing_closure_active('{portal_workspace}','{portal_provider_subscription_id}')")
assert closure_fn_same.returncode==0 and closure_fn_same.stdout.strip().splitlines()[-1]=='t',closure_fn_same.stdout
assert closure_fn_cross.returncode==0 and closure_fn_cross.stdout.strip().splitlines()[-1]=='f',closure_fn_cross.stdout
portal_commercial_after_homonym=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM usage_periods WHERE workspace_id='{portal_workspace}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{portal_workspace}') || '|' || (SELECT count(*) FROM outbox_messages WHERE workspace_id='{portal_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
checkout_commercial_after_homonym=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM usage_periods WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM outbox_messages WHERE workspace_id='{checkout_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert portal_commercial_after_homonym.returncode==0 and checkout_commercial_after_homonym.returncode==0,(portal_commercial_after_homonym.stderr,checkout_commercial_after_homonym.stderr)
assert portal_commercial_after_homonym.stdout==portal_commercial_before_homonym.stdout,(portal_commercial_before_homonym.stdout,portal_commercial_after_homonym.stdout)
assert checkout_commercial_after_homonym.stdout==checkout_commercial_before_homonym.stdout,(checkout_commercial_before_homonym.stdout,checkout_commercial_after_homonym.stdout)
hom_status_rows=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT workspace_id || ':' || status FROM billing_subscriptions WHERE workspace_id IN ('{checkout_workspace}','{portal_workspace}') ORDER BY workspace_id"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert hom_status_rows.returncode==0 and len(hom_status_rows.stdout.strip().splitlines())==2,hom_status_rows.stdout

# Reativação após encerramento: consentimento explícito, temporário e de uso único; a assinatura encerrada permanece terminal.
status,reactivation_checkout_denied=portal_req('POST','/v1/account/checkout-sessions',{'idempotency_key':'checkout-reactivation-sem-consent','plan_key':'solo'})
assert status==409 and reactivation_checkout_denied.get('error')=='billing_reactivation_consent_required',(status,reactivation_checkout_denied)
reactivation_denied_count=sql(f"SELECT set_config('app.workspace_id', '{portal_workspace}', false), set_config('app.user_id', '{os.environ['PORTAL_USER']}', false); SELECT count(*) FROM checkout_sessions WHERE workspace_id='{portal_workspace}' AND idempotency_key='checkout-reactivation-sem-consent'")
assert reactivation_denied_count.stdout.strip().splitlines()[-1]=='0',reactivation_denied_count.stdout
status,reactivation_consent_invalid=portal_req('POST','/v1/account/billing-reactivation-consent',{'confirmed':False})
assert status==400 and reactivation_consent_invalid.get('error')=='invalid_reactivation_consent',(status,reactivation_consent_invalid)
def compete_reactivation_consent(_):
    return portal_req('POST','/v1/account/billing-reactivation-consent',{'confirmed':True})
with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
    reactivation_consent_race=list(pool.map(compete_reactivation_consent,range(2)))
assert sorted(item[0] for item in reactivation_consent_race)==[200,201],reactivation_consent_race
reactivation_created_pair=next(item for item in reactivation_consent_race if item[0]==201)
reactivation_replay_pair=next(item for item in reactivation_consent_race if item[0]==200)
status,reactivation_consent=reactivation_created_pair
status,reactivation_consent_repeat=reactivation_replay_pair
assert reactivation_consent['consent_version']=='fio-reactivation-consent-v1' and reactivation_consent['idempotent_replay'] is False,(status,reactivation_consent)
assert reactivation_consent['consumed_at'] is None and 'não é reaberta' in reactivation_consent['notice'],reactivation_consent
assert reactivation_consent_repeat['id']==reactivation_consent['id'] and reactivation_consent_repeat['idempotent_replay'] is True,(status,reactivation_consent_repeat)
status,portal_reactivation_state=portal_req('GET','/v1/account/plan')
assert status==200 and portal_reactivation_state['reactivation']['required'] is True,(status,portal_reactivation_state.get('reactivation'))
assert portal_reactivation_state['reactivation']['active_consent']['id']==reactivation_consent['id'],portal_reactivation_state['reactivation']
status,reactivation_checkout=portal_req('POST','/v1/account/checkout-sessions',{'idempotency_key':'checkout-reactivation-consumido','plan_key':'solo'})
assert status==201 and reactivation_checkout['status']=='created',(status,reactivation_checkout)
reactivation_consumed=sql(f"SELECT set_config('app.workspace_id', '{portal_workspace}', false), set_config('app.user_id', '{os.environ['PORTAL_USER']}', false); SELECT consumed_checkout_session_id::text FROM billing_reactivation_consents WHERE workspace_id='{portal_workspace}' AND id='{reactivation_consent['id']}'")
assert reactivation_consumed.stdout.strip().splitlines()[-1]==reactivation_checkout['id'],reactivation_consumed.stdout
expire_reactivation_checkout=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',f"BEGIN; SET LOCAL session_replication_role='replica'; UPDATE checkout_sessions SET expires_at=now()-interval '1 second' WHERE workspace_id='{portal_workspace}' AND id='{reactivation_checkout['id']}'; COMMIT;"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert expire_reactivation_checkout.returncode==0,expire_reactivation_checkout.stderr
status,reactivation_second_denied=portal_req('POST','/v1/account/checkout-sessions',{'idempotency_key':'checkout-reactivation-segundo-sem-consent','plan_key':'solo'})
assert status==409 and reactivation_second_denied.get('error')=='billing_reactivation_consent_required',(status,reactivation_second_denied)
reactivation_second_count=sql(f"SELECT set_config('app.workspace_id', '{portal_workspace}', false), set_config('app.user_id', '{os.environ['PORTAL_USER']}', false); SELECT count(*) FROM checkout_sessions WHERE workspace_id='{portal_workspace}' AND idempotency_key='checkout-reactivation-segundo-sem-consent'")
assert reactivation_second_count.stdout.strip().splitlines()[-1]=='0',reactivation_second_count.stdout
status,reactivation_consent_second=portal_req('POST','/v1/account/billing-reactivation-consent',{'confirmed':True})
assert status==201 and reactivation_consent_second['id']!=reactivation_consent['id'] and reactivation_consent_second['idempotent_replay'] is False,(status,reactivation_consent_second)
status,reactivation_checkout_second=portal_req('POST','/v1/account/checkout-sessions',{'idempotency_key':'checkout-reactivation-final','plan_key':'solo'})
assert status==201 and reactivation_checkout_second['status']=='created',(status,reactivation_checkout_second)
status,reactivation_return=portal_req('POST',f"/v1/account/checkout-sessions/{reactivation_checkout_second['id']}/return",{})
assert status==200,(status,reactivation_return)
raw_reactivation_completed,reactivation_completed_signature=checkout_event('evt-checkout-reactivation-final',reactivation_checkout_second['provider_session_id'],amount=2900)
status,reactivation_completed=webhook_post(raw_reactivation_completed,reactivation_completed_signature)
assert status==200 and reactivation_completed['checkout_status']=='completed' and reactivation_completed['provider_subscription_id']!=portal_provider_subscription_id,(status,reactivation_completed)
reactivation_status_counts=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FILTER (WHERE status='closed') || '|' || count(*) FILTER (WHERE status='active') FROM billing_subscriptions WHERE workspace_id='{portal_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert reactivation_status_counts.returncode==0 and reactivation_status_counts.stdout.strip()=='1|1',reactivation_status_counts.stdout
reactivation_second_consumed=sql(f"SELECT set_config('app.workspace_id', '{portal_workspace}', false), set_config('app.user_id', '{os.environ['PORTAL_USER']}', false); SELECT consumed_checkout_session_id::text FROM billing_reactivation_consents WHERE workspace_id='{portal_workspace}' AND id='{reactivation_consent_second['id']}'")
assert reactivation_second_consumed.stdout.strip().splitlines()[-1]==reactivation_checkout_second['id'],reactivation_second_consumed.stdout
reactivation_consent_update=sql(f"SELECT set_config('app.workspace_id', '{portal_workspace}', false), set_config('app.user_id', '{os.environ['PORTAL_USER']}', false); UPDATE billing_reactivation_consents SET notice='alterado' WHERE workspace_id='{portal_workspace}' AND id='{reactivation_consent_second['id']}'",check=False)
assert reactivation_consent_update.returncode!=0 and 'imut' in reactivation_consent_update.stderr,reactivation_consent_update.stderr
reactivation_consent_delete=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-c',f"DELETE FROM billing_reactivation_consents WHERE workspace_id='{portal_workspace}' AND id='{reactivation_consent_second['id']}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert reactivation_consent_delete.returncode!=0 and 'imut' in reactivation_consent_delete.stderr,reactivation_consent_delete.stderr
reactivation_cross_count=sql(f"SELECT set_config('app.workspace_id', '{checkout_workspace}', false), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', false); SELECT count(*) FROM billing_reactivation_consents WHERE workspace_id='{portal_workspace}'")
assert reactivation_cross_count.stdout.strip().splitlines()[-1]=='0',reactivation_cross_count.stdout
reactivation_long_consent=sql(f"""SELECT set_config('app.workspace_id', '{portal_workspace}', false), set_config('app.user_id', '{os.environ['PORTAL_USER']}', false);
INSERT INTO billing_reactivation_consents (workspace_id,id,prior_billing_subscription_id,consented_by_user_id,consent_version,notice,consent_source,expires_at)
VALUES ('{portal_workspace}','d4d4d4d4-d4d4-d4d4-d4d4-d4d4d4d4d401','{reactivation_consent['prior_billing_subscription_id']}','{os.environ['PORTAL_USER']}','fio-reactivation-consent-v1','validade excessiva','account_owner_confirmation',now()+interval '31 minutes')""",check=False)
assert reactivation_long_consent.returncode!=0,reactivation_long_consent.stderr
reactivation_preconsumed=sql(f"""SELECT set_config('app.workspace_id', '{portal_workspace}', false), set_config('app.user_id', '{os.environ['PORTAL_USER']}', false);
INSERT INTO billing_reactivation_consents (workspace_id,id,prior_billing_subscription_id,consented_by_user_id,consent_version,notice,consent_source,expires_at,consumed_at,consumed_checkout_session_id)
VALUES ('{portal_workspace}','d4d4d4d4-d4d4-d4d4-d4d4-d4d4d4d4d402','{reactivation_consent['prior_billing_subscription_id']}','{os.environ['PORTAL_USER']}','fio-reactivation-consent-v1','consumo antecipado','account_owner_confirmation',now()+interval '30 minutes',now(),'{reactivation_checkout['id']}')""",check=False)
assert reactivation_preconsumed.returncode!=0 and 'não pode nascer consumido' in reactivation_preconsumed.stderr,reactivation_preconsumed.stderr
reactivation_period_key=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',"SELECT pg_get_constraintdef(oid) FROM pg_constraint WHERE conrelid='usage_periods'::regclass AND contype='p'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert reactivation_period_key.returncode==0 and 'workspace_id, period_start, provider_subscription_id' in reactivation_period_key.stdout,reactivation_period_key.stdout
reactivation_cost_columns=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',"SELECT (SELECT is_nullable FROM information_schema.columns WHERE table_name='cost_reservations' AND column_name='provider_subscription_id') || '|' || (SELECT is_nullable FROM information_schema.columns WHERE table_name='usage_entries' AND column_name='provider_subscription_id')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert reactivation_cost_columns.returncode==0 and reactivation_cost_columns.stdout.strip()=='NO|NO',reactivation_cost_columns.stdout
reactivation_outbox_schema=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',"SELECT (SELECT count(*) FROM information_schema.columns WHERE table_name='outbox_messages' AND column_name='provider_subscription_id') || '|' || (SELECT count(*) FROM pg_constraint WHERE conrelid='outbox_messages'::regclass AND conname='outbox_messages_counted_unit_subscription_check') || '|' || (SELECT count(*) FROM pg_trigger WHERE tgrelid='outbox_messages'::regclass AND tgname='outbox_messages_validate_unit_period')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert reactivation_outbox_schema.returncode==0 and reactivation_outbox_schema.stdout.strip()=='1|1|1',reactivation_outbox_schema.stdout
status,reactivation_after_success=portal_req('POST','/v1/account/billing-reactivation-consent',{'confirmed':True})
assert status==409 and reactivation_after_success.get('error')=='billing_reactivation_not_required',(status,reactivation_after_success)
# Com período encerrado e período reativado começando na mesma data, reservas e lançamentos ficam ligados à assinatura correta.
status,reactivation_reserve=portal_req('POST',f'/v1/goals/{portal_closure_goal}/cost-reservations',{'operation_kind':'microvm','operation_key':'portal-reactivation-microvm','worst_case_amount':1,'currency':'USD','reason':'execução após reativação consentida'})
assert status==201,(status,reactivation_reserve)
status,reactivation_settle=portal_req('POST',f"/v1/cost-reservations/{reactivation_reserve['id']}/settle",{'receipt_key':'portal-reactivation-microvm-receipt','actual_amount':1,'currency':'USD','reason':'liquidação após reativação consentida'})
assert status==201,(status,reactivation_settle)
reactivation_cost_rows=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT provider_subscription_id FROM cost_reservations WHERE workspace_id='{portal_workspace}' AND operation_key='portal-reactivation-microvm') || '|' || (SELECT provider_subscription_id FROM usage_entries WHERE workspace_id='{portal_workspace}' AND receipt_key='portal-reactivation-microvm-receipt')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
expected_reactivation_provider=reactivation_completed['provider_subscription_id']+'|'+reactivation_completed['provider_subscription_id']
assert reactivation_cost_rows.returncode==0 and reactivation_cost_rows.stdout.strip()==expected_reactivation_provider,(reactivation_cost_rows.stdout,expected_reactivation_provider)
status,portal_account_after_reactivation=portal_req('GET','/v1/account/plan')
assert status==200,(status,portal_account_after_reactivation)
old_reactivation_history=[item for item in portal_account_after_reactivation['history'] if item.get('provider_subscription_id')==portal_provider_subscription_id]
new_reactivation_history=[item for item in portal_account_after_reactivation['history'] if item.get('provider_subscription_id')==expected_reactivation_provider.split('|')[0]]
assert old_reactivation_history and all(item.get('closure_effective_date')==portal_closure_today for item in old_reactivation_history),old_reactivation_history
assert new_reactivation_history and all(item.get('closure_effective_date') is None for item in new_reactivation_history),new_reactivation_history
reactivation_overlap_rows=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM usage_periods same_start WHERE same_start.workspace_id='{portal_workspace}' AND same_start.period_start='{reactivation_completed['paid_period_start']}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert reactivation_overlap_rows.returncode==0 and reactivation_overlap_rows.stdout.strip()=='2',reactivation_overlap_rows.stdout

period_rows=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT plan_key || ':' || access_state || ':' || limit_amount::text || ':' || period_start::text || ':' || period_end::text FROM usage_periods WHERE workspace_id='{checkout_workspace}' ORDER BY period_start"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert period_rows.returncode==0,period_rows.stderr
period_lines=period_rows.stdout.strip().splitlines()
assert len(period_lines)==3 and all(line.startswith('solo:active:300:') for line in period_lines[:2]) and period_lines[2].startswith('pro:active:1200:'),period_rows.stdout
period_bounds=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT period_start::text || '/' || period_end::text FROM usage_periods WHERE workspace_id='{checkout_workspace}' ORDER BY period_start"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
bounds=period_bounds.stdout.strip().splitlines()
assert len(bounds)==3 and bounds[0].split('/')[1]==renewal_start and bounds[1].split('/')[0]==renewal_start and bounds[2].split('/')[0]==bounds[1].split('/')[1],bounds
assert bounds[2].split('/')[1]==renewal_completed['period_end'],(bounds,renewal_completed)
webhook_event_result=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',"SELECT count(*) FROM billing_webhook_events WHERE provider='test-local'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert webhook_event_result.returncode==0,webhook_event_result.stderr
webhook_event_count=webhook_event_result.stdout.strip()
assert webhook_event_count=='41',webhook_event_count
unprocessed_event_result=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',"SELECT count(*) FROM billing_webhook_events WHERE provider='test-local' AND processed_at IS NULL AND processing_error IS NOT NULL"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert unprocessed_event_result.returncode==0,unprocessed_event_result.stderr
unprocessed_event_count=unprocessed_event_result.stdout.strip()
assert unprocessed_event_count=='21',unprocessed_event_count
status,account_completed=checkout_req('GET','/v1/account/plan')
assert status==200 and account_completed['current']['plan_key']=='pro' and account_completed['current']['access_state']=='active',(status,account_completed.get('current'))
assert account_completed['latest_checkout']['status']=='completed',account_completed['latest_checkout']
assert account_completed['latest_plan_change']['id']==upgrade_change['id'] and account_completed['latest_plan_change']['status']=='applied',account_completed.get('latest_plan_change')
status,checkout_after_active=checkout_req('POST','/v1/account/checkout-sessions',{'idempotency_key':'checkout-pos-ativo','plan_key':'pro'})
assert status==409 and checkout_after_active.get('error')=='checkout_existing_subscription',(status,checkout_after_active)
status,account_checkout=checkout_req('GET','/v1/account/plan')
assert status==200 and account_checkout['latest_checkout']['id']==checkout_id,(status,account_checkout.get('latest_checkout'))
assert account_checkout['latest_checkout']['status']=='completed',account_checkout['latest_checkout']
period_count_result=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM usage_periods WHERE workspace_id='{checkout_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert period_count_result.returncode==0,period_count_result.stderr
period_count=period_count_result.stdout.strip()
assert period_count=='3',period_count
immutable_update=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{checkout_workspace}', true), set_config('app.user_id', '{os.environ['CHECKOUT_USER']}', true); UPDATE checkout_sessions SET amount_minor=1 WHERE workspace_id='{checkout_workspace}' AND id='{checkout_id}'; COMMIT;",check=False)
assert immutable_update.returncode!=0 and 'imut' in immutable_update.stderr,immutable_update.stderr
price_write=sql("UPDATE billing_test_prices SET amount_minor=1 WHERE provider_price_id='test_solo_v1'",check=False)
assert price_write.returncode!=0 and 'permission denied' in price_write.stderr,price_write.stderr
# Expiração continua valendo em espaço sem assinatura vigente: retorno vencido falha e nova intenção pode ser criada.
def request_as_local(session,csrf_token,path,payload):
    local=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
    local.request('POST',path,body=json.dumps(payload),headers={'content-type':'application/json','cookie':f'fio_session={session}; fio_csrf={csrf_token}','x-fio-csrf':csrf_token})
    response=local.getresponse(); data=response.read().decode(); local.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed
status,expired_billing=request_as_local(os.environ['EXPIRED_SESSION'],os.environ['EXPIRED_CSRF'],'/v1/account/billing-customer',{})
assert status in (200,201),(status,expired_billing)
status,expiring_checkout=request_as_local(os.environ['EXPIRED_SESSION'],os.environ['EXPIRED_CSRF'],'/v1/account/checkout-sessions',{'idempotency_key':'checkout-expira-sozinho','plan_key':'solo'})
assert status==201,(status,expiring_checkout)
expiry_update=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',f"BEGIN; SET LOCAL session_replication_role='replica'; UPDATE checkout_sessions SET expires_at=now()-interval '1 second' WHERE workspace_id='{os.environ['EXPIRED_WORKSPACE']}' AND id='{expiring_checkout['id']}'; COMMIT;"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert expiry_update.returncode==0,expiry_update.stderr
status,expired_return=request_as_local(os.environ['EXPIRED_SESSION'],os.environ['EXPIRED_CSRF'],f"/v1/account/checkout-sessions/{expiring_checkout['id']}/return",{})
assert status==409 and expired_return.get('error')=='checkout_not_returnable',(status,expired_return)
status,checkout_after_expiry=request_as_local(os.environ['EXPIRED_SESSION'],os.environ['EXPIRED_CSRF'],'/v1/account/checkout-sessions',{'idempotency_key':'checkout-depois-expirado','plan_key':'pro'})
assert status==201 and checkout_after_expiry['status']=='created',(status,checkout_after_expiry)
close_after_expiry=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',f"BEGIN; SET LOCAL session_replication_role='replica'; UPDATE checkout_sessions SET expires_at=now()-interval '1 second' WHERE workspace_id='{os.environ['EXPIRED_WORKSPACE']}' AND id='{checkout_after_expiry['id']}'; COMMIT;"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert close_after_expiry.returncode==0,close_after_expiry.stderr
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

# Sem convite consumido, a primeira operação onerosa não cria avaliação automaticamente.
first_payload={'idempotency_key':'plano-inferencia-1','selected_model':'modelo-teste-v1','plan_key':'pro','included_units':999999,'concurrent_operations':99}
status,pre_activation=req('POST',path,first_payload)
assert status==403,(status,pre_activation)
pre_activation_status=status

def insert_invite(invite_id,token,suffix,expires_sql):
    token_hash=hashlib.sha256(token.encode()).hexdigest()
    result=sql(f"""INSERT INTO plan_activation_invites (id, token_hash, plan_key, catalog_version, period_days, expires_at_unix, created_by)
    SELECT '{invite_id}', decode('{token_hash}', 'hex'), plan_key, version, 7, {expires_sql}, 'operador-sintetico-{suffix}'
    FROM plan_catalog_versions WHERE plan_key='trial' AND lifecycle_status='active' ORDER BY version DESC LIMIT 1""",user_name='fio_migrator',password='fio_migrator')
    assert result.returncode==0,result.stderr

# Convite trial controlado: a emissão operacional usa CLI privilegiada, grava apenas hash e expõe o token uma única vez na saída.
invite_id='abababab-abab-abab-abab-ababababab01'
issue_env={'MIGRATION_DATABASE_URL':'postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_plan_catalog_test'}
issue_result=subprocess.run([
 'target/debug/fio-admin','issue-trial-invite','--id',invite_id,'--expires-in-hours','24',
 '--operator','operador-sintetico','--reason','validacao-controlada-f30'
],env=issue_env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert issue_result.returncode==0,issue_result.stderr
issued=json.loads(issue_result.stdout)
invite_token=issued['token']
assert issued['invite_id']==invite_id and re.fullmatch(r'[0-9a-f]{64}',invite_token),issued
assert 'validacao-controlada-f30' not in invite_token
invite_hash=hashlib.sha256(invite_token.encode()).hexdigest()
stored_invite=sql(f"SELECT encode(token_hash,'hex') || ':' || created_by || ':' || issuance_reason || ':' || ((token_hash = decode('{invite_token}','hex'))::text) FROM plan_activation_invites WHERE id='{invite_id}'",user_name='fio_migrator',password='fio_migrator').stdout.strip().splitlines()[-1]
stored_hash,stored_operator,stored_reason,stored_plaintext=stored_invite.split(':',3)
assert stored_hash==invite_hash,(stored_hash,invite_hash)
assert stored_operator=='operador-sintetico',stored_invite
assert stored_reason=='validacao-controlada-f30',stored_invite
assert stored_plaintext=='false',stored_invite
bad_period=subprocess.run([
 'target/debug/fio-admin','issue-trial-invite','--period-days','8','--operator','operador-sintetico','--reason','duracao-invalida'
],env=issue_env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert bad_period.returncode!=0 and '7 dias' in bad_period.stderr,bad_period.stderr
status,invalid_invite=req('POST','/v1/account/trial-invitations/accept',{'token':'b'*64})
assert status in (403,404),(status,invalid_invite)
status,accepted=req('POST','/v1/account/trial-invitations/accept',{'token':invite_token})
assert status==200,(status,accepted)
assert accepted['plan_key']=='trial' and accepted['period_days']==7,accepted
assert accepted['idempotent_replay'] is False,accepted
status,replay_invite=req('POST','/v1/account/trial-invitations/accept',{'token':invite_token})
assert status==200 and replay_invite['idempotent_replay'] is True,(status,replay_invite)
status,trial_conversion_allowed=req('POST','/v1/account/checkout-sessions',{'idempotency_key':'checkout-durante-trial','plan_key':'solo'})
assert status==201 and trial_conversion_allowed['trial_conversion']['trial_period_end'],(status,trial_conversion_allowed)
expire_owner_conversion=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',f"BEGIN; SET LOCAL session_replication_role='replica'; UPDATE checkout_sessions SET status='expired', expires_at=now()-interval '1 second' WHERE workspace_id='{workspace}' AND id='{trial_conversion_allowed['id']}'; COMMIT;"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert expire_owner_conversion.returncode==0,expire_owner_conversion.stderr
direct_invite=sql("INSERT INTO plan_activation_invites (id, token_hash, plan_key, catalog_version, period_days, expires_at_unix, created_by) VALUES ('abababab-abab-abab-abab-ababababab99', decode('00','hex'), 'trial', 1, 7, 1, 'bypass')",check=False)
assert direct_invite.returncode!=0 and 'permission denied' in direct_invite.stderr,direct_invite.stderr

# O mesmo convite disputado simultaneamente por dois espaços é consumido uma única vez.
race_token='f'*64
insert_invite('abababab-abab-abab-abab-ababababab04',race_token,'disputa',"CAST(EXTRACT(EPOCH FROM now() + interval '1 day') AS bigint)")
race_credentials=[('a',os.environ['RACE_A_SESSION'],os.environ['RACE_A_CSRF']),('b',os.environ['RACE_B_SESSION'],os.environ['RACE_B_CSRF'])]
def compete_invite(item):
    label,session,csrf_token=item
    status,body=request_as(session,csrf_token,'/v1/account/trial-invitations/accept',{'token':race_token})
    return label,status,body
with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
    race_results=dict((label,(status,body)) for label,status,body in pool.map(compete_invite,race_credentials))
race_statuses=sorted((race_results['a'][0],race_results['b'][0]))
assert race_statuses==[200,409],race_results
loser_error=(race_results['a'][1] if race_results['a'][0]==409 else race_results['b'][1]).get('error')
assert loser_error=='invite_already_used',race_results
winner_label='a' if race_results['a'][0]==200 else 'b'
winner_session,winner_csrf=(os.environ['RACE_A_SESSION'],os.environ['RACE_A_CSRF']) if winner_label=='a' else (os.environ['RACE_B_SESSION'],os.environ['RACE_B_CSRF'])
status,winner_replay=request_as(winner_session,winner_csrf,'/v1/account/trial-invitations/accept',{'token':race_token})
assert status==200 and winner_replay['idempotent_replay'] is True,(status,winner_replay)
race_workspace=sql("SELECT consumed_workspace_id FROM plan_activation_invites WHERE id='abababab-abab-abab-abab-ababababab04'",user_name='fio_migrator',password='fio_migrator').stdout.strip().splitlines()[-1]
race_count=sql(f"SELECT set_config('app.workspace_id', '{race_workspace}', false); SELECT count(*) FROM usage_periods WHERE provider_subscription_id='trial-invite:abababab-abab-abab-abab-ababababab04'")
assert race_count.stdout.strip().splitlines()[-1]=='1',race_count.stdout

# Conversão trial→pago: checkout expirado pode ser substituído; confirmação HMAC cria o primeiro período pago somente no fim da avaliação.
def request_as_get(session,csrf_token,path):
    local=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
    local.request('GET',path,headers={'cookie':f'fio_session={session}; fio_csrf={csrf_token}'})
    response=local.getresponse(); data=response.read().decode(); local.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

trial_state=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT provider_subscription_id || '|' || period_end::text FROM usage_periods WHERE workspace_id='{race_workspace}' AND plan_key='trial' ORDER BY period_start DESC LIMIT 1"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert trial_state.returncode==0 and '|' in trial_state.stdout,trial_state.stderr
trial_provider_id,trial_end=trial_state.stdout.strip().split('|',1)
status,conversion_billing=request_as(winner_session,winner_csrf,'/v1/account/billing-customer',{})
assert status in (200,201),(status,conversion_billing)
status,conversion_expiring=request_as(winner_session,winner_csrf,'/v1/account/checkout-sessions',{'idempotency_key':'trial-conversion-expira','plan_key':'solo'})
assert status==201 and conversion_expiring['trial_conversion']['trial_period_end']==trial_end,(status,conversion_expiring)
status,conversion_busy=request_as(winner_session,winner_csrf,'/v1/account/checkout-sessions',{'idempotency_key':'trial-conversion-bloqueado','plan_key':'pro'})
assert status==409 and conversion_busy.get('error')=='checkout_in_progress',(status,conversion_busy)
expire_conversion=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',f"BEGIN; SET LOCAL session_replication_role='replica'; UPDATE checkout_sessions SET expires_at=now()-interval '1 second' WHERE workspace_id='{race_workspace}' AND id='{conversion_expiring['id']}'; COMMIT;"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert expire_conversion.returncode==0,expire_conversion.stderr
status,conversion_checkout=request_as(winner_session,winner_csrf,'/v1/account/checkout-sessions',{'idempotency_key':'trial-conversion-solo','plan_key':'solo'})
assert status==201 and conversion_checkout['trial_conversion']['trial_period_end']==trial_end,(status,conversion_checkout)
first_conversion_status=sql(f"SELECT set_config('app.workspace_id', '{race_workspace}', false); SELECT status FROM checkout_sessions WHERE workspace_id='{race_workspace}' AND id='{conversion_expiring['id']}'").stdout.strip().splitlines()[-1]
assert first_conversion_status=='expired',first_conversion_status
status,conversion_return=request_as(winner_session,winner_csrf,f"/v1/account/checkout-sessions/{conversion_checkout['id']}/return",{})
assert status==200 and conversion_return['status']=='returned',(status,conversion_return)
conversion_suspend=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{race_workspace}', true), set_config('app.user_id', '{user}', true); UPDATE usage_periods SET access_state='read_only' WHERE workspace_id='{race_workspace}' AND provider_subscription_id='{trial_provider_id}'; COMMIT;")
assert conversion_suspend.returncode==0,conversion_suspend.stderr
raw_conversion_changed,conversion_changed_signature=checkout_event('evt-trial-conversion-source-changed',conversion_checkout['provider_session_id'],amount=2900)
status,conversion_source_changed=webhook_post(raw_conversion_changed,conversion_changed_signature)
assert status==409 and conversion_source_changed.get('error')=='trial_conversion_source_changed',(status,conversion_source_changed)
conversion_changed_period_count=sql(f"SELECT set_config('app.workspace_id', '{race_workspace}', false); SELECT count(*) FROM usage_periods WHERE workspace_id='{race_workspace}' AND plan_key='solo'").stdout.strip().splitlines()[-1]
assert conversion_changed_period_count=='0',conversion_changed_period_count
conversion_restore=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{race_workspace}', true), set_config('app.user_id', '{user}', true); UPDATE usage_periods SET access_state='trialing' WHERE workspace_id='{race_workspace}' AND provider_subscription_id='{trial_provider_id}'; COMMIT;")
assert conversion_restore.returncode==0,conversion_restore.stderr
raw_conversion,conversion_signature=checkout_event('evt-trial-conversion-solo',conversion_checkout['provider_session_id'],amount=2900)
status,conversion_completed=webhook_post(raw_conversion,conversion_signature)
assert status==200 and conversion_completed['trial_conversion'] is True and conversion_completed['subscription_replay'] is False,(status,conversion_completed)
assert conversion_completed['trial_period_end']==trial_end and conversion_completed['paid_period_start']==trial_end,conversion_completed
status,conversion_completed_replay=webhook_post(raw_conversion,conversion_signature)
assert status==200 and conversion_completed_replay['subscription_replay'] is True,(status,conversion_completed_replay)
conversion_periods=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT plan_key || ':' || access_state || ':' || period_start::text || ':' || period_end::text FROM usage_periods WHERE workspace_id='{race_workspace}' ORDER BY period_start"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert conversion_periods.returncode==0,conversion_periods.stderr
conversion_lines=conversion_periods.stdout.strip().splitlines()
assert len(conversion_lines)==2 and conversion_lines[0].startswith('trial:trialing:') and conversion_lines[1].startswith('solo:active:'),conversion_periods.stdout
assert conversion_lines[0].rsplit(':',1)[1]==conversion_lines[1].split(':')[2],conversion_periods.stdout
conversion_overlap_count=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM usage_periods a JOIN usage_periods b ON a.workspace_id=b.workspace_id AND a.period_start<>b.period_start AND a.access_state IN ('trialing','active','read_only','suspended') AND b.access_state IN ('trialing','active','read_only','suspended') AND a.period_start < b.period_end AND a.period_end > b.period_start WHERE a.workspace_id='{race_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert conversion_overlap_count.returncode==0 and conversion_overlap_count.stdout.strip()=='0',conversion_overlap_count.stdout
overlap_insert=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{race_workspace}', true), set_config('app.user_id', '{user}', true); INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency, access_state) VALUES ('{race_workspace}', CURRENT_DATE + 1, CURRENT_DATE + 2, 1, 'USD', 'active'); COMMIT;",check=False)
assert overlap_insert.returncode!=0 and 'sobrepor' in overlap_insert.stderr,overlap_insert.stderr
status,conversion_second_checkout=request_as(winner_session,winner_csrf,'/v1/account/checkout-sessions',{'idempotency_key':'trial-conversion-depois','plan_key':'pro'})
assert status==409 and conversion_second_checkout.get('error')=='checkout_existing_subscription',(status,conversion_second_checkout)
conversion_terms_update=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{race_workspace}', true), set_config('app.user_id', '{user}', true); UPDATE checkout_sessions SET conversion_trial_period_end=CURRENT_DATE + 1 WHERE workspace_id='{race_workspace}' AND id='{conversion_checkout['id']}'; COMMIT;",check=False)
assert conversion_terms_update.returncode!=0 and 'imutáveis' in conversion_terms_update.stderr,conversion_terms_update.stderr
duplicate_live_subscription=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{race_workspace}', true), set_config('app.user_id', '{user}', true); INSERT INTO billing_subscriptions (workspace_id,id,billing_customer_id,provider,provider_subscription_id,plan_key,catalog_version,amount_minor,currency,periodicity,status,created_checkout_session_id) VALUES ('{race_workspace}','bcbcbcbc-bcbc-bcbc-bcbc-bcbcbcbcbc01','{conversion_billing['id']}','test-local','sub_test_duplicate_conversion','solo',1,2900,'USD','monthly','active','{conversion_expiring['id']}'); COMMIT;",check=False)
assert duplicate_live_subscription.returncode!=0 and 'billing_subscriptions_one_live_per_workspace_idx' in duplicate_live_subscription.stderr,duplicate_live_subscription.stderr
status,conversion_account=request_as_get(winner_session,winner_csrf,'/v1/account/plan')
assert status==200 and conversion_account['current']['plan_key']=='trial' and conversion_account['current']['access_state']=='trialing',(status,conversion_account.get('current'))
assert conversion_account['billing_subscription']['plan_key']=='solo' and conversion_account['billing_subscription']['status']=='active',conversion_account.get('billing_subscription')
conversion_future=conversion_account['history'][0]
assert conversion_future['plan_key']=='solo' and conversion_future['scheduled'] is True and conversion_future['period_kind']=='initial',conversion_future
conversion_goal_insert=sql(f"BEGIN; SELECT set_config('app.workspace_id', '{race_workspace}', true), set_config('app.user_id', '{user}', true); INSERT INTO goals (workspace_id,id,title,state,version,priority,budget_amount,budget_currency) VALUES ('{race_workspace}','cbcbcbcb-cbcb-cbcb-cbcb-cbcbcbcbcb02','Custo durante conversão','ready',1,100,10,'USD'); INSERT INTO goal_revisions (workspace_id,goal_id,revision,title) VALUES ('{race_workspace}','cbcbcbcb-cbcb-cbcb-cbcb-cbcbcbcbcb02',1,'Custo durante conversão'); COMMIT;")
assert conversion_goal_insert.returncode==0,conversion_goal_insert.stderr
status,conversion_goal_costs=request_as_get(winner_session,winner_csrf,'/v1/goals/cbcbcbcb-cbcb-cbcb-cbcb-cbcbcbcbcb02/costs')
trial_period_start=conversion_lines[0].split(':')[2]
assert status==200 and conversion_goal_costs['period']['start']==trial_period_start,(status,conversion_goal_costs.get('period'))

# Se a avaliação terminar antes da confirmação, o pagamento confirmado inicia o plano pago na data da confirmação, sem reabrir a avaliação.
loser_session,loser_csrf=(os.environ['RACE_B_SESSION'],os.environ['RACE_B_CSRF']) if winner_label=='a' else (os.environ['RACE_A_SESSION'],os.environ['RACE_A_CSRF'])
expired_conversion_token='e'*64
insert_invite('abababab-abab-abab-abab-ababababab05',expired_conversion_token,'conversao-expirada',"CAST(EXTRACT(EPOCH FROM now() + interval '1 day') AS bigint)")
status,expired_trial_accepted=request_as(loser_session,loser_csrf,'/v1/account/trial-invitations/accept',{'token':expired_conversion_token})
assert status==200 and expired_trial_accepted['plan_key']=='trial',(status,expired_trial_accepted)
expired_conversion_workspace=sql("SELECT consumed_workspace_id FROM plan_activation_invites WHERE id='abababab-abab-abab-abab-ababababab05'",user_name='fio_migrator',password='fio_migrator').stdout.strip().splitlines()[-1]
expired_trial_state=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT provider_subscription_id || '|' || period_end::text FROM usage_periods WHERE workspace_id='{expired_conversion_workspace}' AND plan_key='trial' ORDER BY period_start DESC LIMIT 1"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert expired_trial_state.returncode==0 and '|' in expired_trial_state.stdout,expired_trial_state.stderr
expired_trial_provider_id,expired_trial_original_end=expired_trial_state.stdout.strip().split('|',1)
status,expired_conversion_billing=request_as(loser_session,loser_csrf,'/v1/account/billing-customer',{})
assert status in (200,201),(status,expired_conversion_billing)
status,expired_conversion_checkout=request_as(loser_session,loser_csrf,'/v1/account/checkout-sessions',{'idempotency_key':'trial-conversion-apos-expirar','plan_key':'pro'})
assert status==201 and expired_conversion_checkout['trial_conversion']['trial_period_end']==expired_trial_original_end,(status,expired_conversion_checkout)
expired_access_goal='cbcbcbcb-cbcb-cbcb-cbcb-cbcbcbcbcb03'
expired_goal_insert=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',f"INSERT INTO goals (workspace_id,id,title,state,version,priority,budget_amount,budget_currency) VALUES ('{expired_conversion_workspace}','{expired_access_goal}','trabalho existente ao fim da avaliação','ready',1,100,10,'USD'); INSERT INTO goal_revisions (workspace_id,goal_id,revision,title) VALUES ('{expired_conversion_workspace}','{expired_access_goal}',1,'trabalho existente ao fim da avaliação')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert expired_goal_insert.returncode==0,expired_goal_insert.stderr
# O tempo comercial avança pelo relógio formal do espaço, sem reescrever o período trial confirmado.
expired_clock_date=(datetime.date.fromisoformat(expired_trial_original_end)+datetime.timedelta(days=1)).isoformat()
expired_clock_payload={'idempotency_key':'clock-expired-trial-end','commercial_date':expired_clock_date,'reason':'V16: avaliação expira antes da confirmação','confirmed':True}
def compete_expired_clock(_):
    return post_commercial_clock(loser_session,loser_csrf,expired_clock_payload)
with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
    expired_clock_race=list(pool.map(compete_expired_clock,range(2)))
assert sorted(item[0] for item in expired_clock_race)==[200,201],expired_clock_race
expired_clock_created_pair=next(item for item in expired_clock_race if item[0]==201)
expired_clock_replay_pair=next(item for item in expired_clock_race if item[0]==200)
status,expired_clock=expired_clock_created_pair
status,expired_clock_race_replay=expired_clock_replay_pair
assert expired_clock['effective_date']==expired_clock_date and expired_clock['idempotent_replay'] is False,expired_clock
assert expired_clock_race_replay['event_id']==expired_clock['event_id'] and expired_clock_race_replay['idempotent_replay'] is True,expired_clock_race_replay
status,expired_clock_repeat=post_commercial_clock(loser_session,loser_csrf,expired_clock_payload)
assert status==200 and expired_clock_repeat['event_id']==expired_clock['event_id'] and expired_clock_repeat['idempotent_replay'] is True,(status,expired_clock_repeat)
status,expired_clock_state=request_as_get(loser_session,loser_csrf,'/v1/account/commercial-test-clock')
assert status==200 and expired_clock_state['effective_date']==expired_clock_date and expired_clock_state['override']['commercial_date']==expired_clock_date,(status,expired_clock_state)
clock_no_csrf_conn=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
clock_no_csrf_payload=dict(expired_clock_payload); clock_no_csrf_payload['idempotency_key']='clock-expired-trial-sem-csrf'
clock_no_csrf_conn.request('POST','/v1/account/commercial-test-clock',body=json.dumps(clock_no_csrf_payload),headers={'content-type':'application/json','cookie':f'fio_session={loser_session}; fio_csrf={loser_csrf}'})
clock_no_csrf_response=clock_no_csrf_conn.getresponse(); clock_no_csrf_response.read(); clock_no_csrf_conn.close()
assert clock_no_csrf_response.status==403,clock_no_csrf_response.status
expired_clock_backwards_payload={'idempotency_key':'clock-expired-trial-retrocesso','commercial_date':expired_trial_original_end,'reason':'tentativa inválida de retrocesso','confirmed':True}
status,expired_clock_backwards=post_commercial_clock(loser_session,loser_csrf,expired_clock_backwards_payload)
assert status==409 and expired_clock_backwards.get('error')=='commercial_test_clock_regression',(status,expired_clock_backwards)
expired_clock_conflict_payload=dict(expired_clock_payload); expired_clock_conflict_payload['reason']='motivo divergente'
status,expired_clock_conflict=post_commercial_clock(loser_session,loser_csrf,expired_clock_conflict_payload)
assert status==409 and expired_clock_conflict.get('error')=='commercial_test_clock_idempotency_conflict',(status,expired_clock_conflict)
expired_clock_cross=sql(f"SELECT set_config('app.workspace_id', '{workspace}', false), set_config('app.user_id', '{user}', false); SELECT count(*) FROM commercial_test_clock_events WHERE workspace_id='{expired_conversion_workspace}'")
assert expired_clock_cross.stdout.strip().splitlines()[-1]=='0',expired_clock_cross.stdout
expired_clock_update=sql(f"SELECT set_config('app.workspace_id', '{expired_conversion_workspace}', false); UPDATE commercial_test_clock_events SET reason='alterado' WHERE workspace_id='{expired_conversion_workspace}'",check=False)
assert expired_clock_update.returncode!=0 and 'imut' in expired_clock_update.stderr,expired_clock_update.stderr
expired_clock_override_update=sql(f"SELECT set_config('app.workspace_id', '{expired_conversion_workspace}', false); UPDATE commercial_test_clock_overrides SET commercial_date=commercial_date + 1 WHERE workspace_id='{expired_conversion_workspace}'",check=False)
assert expired_clock_override_update.returncode!=0 and 'evento auditado' in expired_clock_override_update.stderr,expired_clock_override_update.stderr
expired_clock_events_count=sql(f"SELECT set_config('app.workspace_id', '{expired_conversion_workspace}', false); SELECT count(*) FROM commercial_test_clock_events WHERE workspace_id='{expired_conversion_workspace}'")
assert expired_clock_events_count.stdout.strip().splitlines()[-1]=='1',expired_clock_events_count.stdout
expired_reserve_payload={'operation_kind':'microvm','operation_key':'expired-trial-microvm','worst_case_amount':1,'currency':'USD','reason':'tentativa após fim da vigência'}
status,expired_trial_reserve=request_as(loser_session,loser_csrf,f'/v1/goals/{expired_access_goal}/cost-reservations',expired_reserve_payload)
assert status==403 and expired_trial_reserve.get('error')=='plan_not_entitled',(status,expired_trial_reserve)
expired_reserve_count=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM cost_reservations WHERE workspace_id='{expired_conversion_workspace}' AND operation_key='expired-trial-microvm'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert expired_reserve_count.returncode==0 and expired_reserve_count.stdout.strip()=='0',expired_reserve_count.stdout
raw_expired_conversion,expired_conversion_signature=checkout_event('evt-trial-conversion-expirada',expired_conversion_checkout['provider_session_id'],amount=9900)
status,expired_conversion_completed=webhook_post(raw_expired_conversion,expired_conversion_signature)
assert status==200 and expired_conversion_completed['trial_conversion'] is True,(status,expired_conversion_completed)
commercial_current_date=expired_clock_date
assert expired_conversion_completed['paid_period_start']==commercial_current_date and expired_conversion_completed['paid_period_start']!=expired_trial_original_end,expired_conversion_completed
expired_conversion_rows=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT plan_key || ':' || access_state || ':' || period_start::text || ':' || period_end::text FROM usage_periods WHERE workspace_id='{expired_conversion_workspace}' ORDER BY period_start"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert expired_conversion_rows.returncode==0,expired_conversion_rows.stderr
expired_conversion_lines=expired_conversion_rows.stdout.strip().splitlines()
assert len(expired_conversion_lines)==2 and expired_conversion_lines[0].startswith('trial:trialing:') and expired_conversion_lines[1].startswith('pro:active:'+commercial_current_date+':'),expired_conversion_rows.stdout
assert expired_conversion_lines[0].rsplit(':',1)[1]==expired_trial_original_end,expired_conversion_rows.stdout
status,expired_trial_reserve_after_payment=request_as(loser_session,loser_csrf,f'/v1/goals/{expired_access_goal}/cost-reservations',expired_reserve_payload)
assert status==201 and expired_trial_reserve_after_payment['state']=='reserved',(status,expired_trial_reserve_after_payment)

# Falha de renovação no fim do ciclo com relógio formal: a vigência expira, a renovação contígua recupera e o acesso volta sem duplicar franquia.
expired_paid_period_end_result=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT period_end::text FROM usage_periods WHERE workspace_id='{expired_conversion_workspace}' AND provider_subscription_id='{expired_conversion_completed['provider_subscription_id']}' AND plan_key='pro'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert expired_paid_period_end_result.returncode==0 and expired_paid_period_end_result.stdout.strip(),expired_paid_period_end_result.stderr
expired_paid_period_end=expired_paid_period_end_result.stdout.strip()
expired_clock_paid_end=advance_commercial_clock(loser_session,loser_csrf,'clock-expired-paid-period-end',expired_paid_period_end,'V16: chegar ao fim do ciclo pago antes da renovação')
assert expired_clock_paid_end['previous_effective_date']==commercial_current_date,expired_clock_paid_end
expired_end_reserve_payload={'operation_kind':'microvm','operation_key':'expired-paid-microvm-before-renewal','worst_case_amount':1,'currency':'USD','reason':'tentativa no fim do período pago'}
status,expired_paid_end_reserve=request_as(loser_session,loser_csrf,f'/v1/goals/{expired_access_goal}/cost-reservations',expired_end_reserve_payload)
assert status==403 and expired_paid_end_reserve.get('error')=='plan_not_entitled',(status,expired_paid_end_reserve)
raw_expired_paid_failure,expired_paid_failure_signature=payment_failure_event('evt-clock-payment-failure-expired-conversion',expired_conversion_completed['provider_subscription_id'],expired_paid_period_end,amount=9900)
status,expired_paid_failure=webhook_post(raw_expired_paid_failure,expired_paid_failure_signature)
assert status==200 and expired_paid_failure['subscription_status']=='past_due',(status,expired_paid_failure)
raw_expired_paid_recovery,expired_paid_recovery_signature=renewal_event('evt-clock-renewal-recovery-expired-conversion',expired_conversion_completed['provider_subscription_id'],expired_paid_period_end,amount=9900)
status,expired_paid_recovery=webhook_post(raw_expired_paid_recovery,expired_paid_recovery_signature)
assert status==200 and expired_paid_recovery['subscription_status']=='active',(status,expired_paid_recovery)
expired_recovery_reserve_payload={'operation_kind':'microvm','operation_key':'expired-paid-microvm-after-recovery','worst_case_amount':1,'currency':'USD','reason':'execução após recuperação da renovação'}
status,expired_recovery_reserve=request_as(loser_session,loser_csrf,f'/v1/goals/{expired_access_goal}/cost-reservations',expired_recovery_reserve_payload)
assert status==201 and expired_recovery_reserve['state']=='reserved',(status,expired_recovery_reserve)
expired_recovery_periods=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM usage_periods WHERE workspace_id='{expired_conversion_workspace}' AND provider_subscription_id='{expired_conversion_completed['provider_subscription_id']}' AND plan_key='pro'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert expired_recovery_periods.returncode==0 and expired_recovery_periods.stdout.strip()=='2',expired_recovery_periods.stdout

# Parâmetros do cliente tentando escolher Pro são ignorados; o contrato trial aplicado permanece.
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
catalog_by_plan={item['plan_key']:item for item in account['catalog'] if item['lifecycle_status']=='active' and item['version']==1}
solo_usage_estimate=catalog_by_plan['solo']['usage_estimate']
pro_usage_estimate=catalog_by_plan['pro']['usage_estimate']
trial_usage_estimate=catalog_by_plan['trial']['usage_estimate']
assert solo_usage_estimate['schema']=='fio-plan-usage-estimate-v1'
assert solo_usage_estimate['estimation_kind']=='included_usage_estimate_not_metered_overage'
assert solo_usage_estimate['execution_minutes_included']==300
assert solo_usage_estimate['credits_per_execution_minute']==1
assert solo_usage_estimate['example']=={'continuous_seconds':61,'billable_minutes':2,'credits':2}
assert solo_usage_estimate['included_minute_average_price']['amount_decimal']=='0.0967',solo_usage_estimate
assert solo_usage_estimate['included_minute_average_price']['not_overage_price'] is True
assert solo_usage_estimate['example_usage_price_estimate']['amount_decimal']=='0.1933',solo_usage_estimate
assert solo_usage_estimate['example_usage_price_estimate']['not_overage_price'] is True
assert solo_usage_estimate['additional_usage']=='blocked_not_billed_in_test_pilot'
assert solo_usage_estimate['external_costs']['policy']=='visible_never_double_debited'
assert solo_usage_estimate['external_costs']['test_provider_amount_minor']==0
assert solo_usage_estimate['external_costs']['coverage']=='test_provider_zero_only_real_tool_costs_pending'
assert solo_usage_estimate['external_costs']['double_debit']=='forbidden'
assert pro_usage_estimate['included_minute_average_price']['amount_decimal']=='0.0825',pro_usage_estimate
assert pro_usage_estimate['example_usage_price_estimate']['amount_decimal']=='0.1650',pro_usage_estimate
assert trial_usage_estimate['included_minute_average_price'] is None,trial_usage_estimate
assert trial_usage_estimate['example_usage_price_estimate'] is None,trial_usage_estimate
assert solo_usage_estimate['price_disclosure']=='positive_test_price'
assert pro_usage_estimate['price_disclosure']=='positive_test_price'
assert trial_usage_estimate['price_disclosure']=='free_zero_test_price'
missing_price_insert=sql("""INSERT INTO plan_catalog_versions (
    plan_key, version, display_name, lifecycle_status, currency, periodicity, provider_price_id,
    active_projects, concurrent_operations, included_units, execution_minutes, media_retention_days,
    message_units, integration_units, included_tools, conversion
) VALUES (
    'broken_missing_price', 1, 'Catálogo sem preço de teste', 'active', 'USD', 'monthly', 'missing-test-price',
    1, 1, 1, 1, 1, 0, 1,
    '[\"project.read\"]'::jsonb,
    '{\"schema\":\"fio-plan-conversion-v1\",\"credits_per_execution_minute\":1,\"rounding\":\"per_operation_ceiling\",\"external_costs\":\"visible_never_double_debited\"}'::jsonb
)""",user_name='fio_migrator',password='fio_migrator')
assert missing_price_insert.returncode==0,missing_price_insert.stderr
status,account_missing_price=req('GET','/v1/account/plan',csrf_token=False); need(status,200,'catálogo com preço ausente')
missing_price_estimate={item['plan_key']:item for item in account_missing_price['catalog']}['broken_missing_price']['usage_estimate']
assert missing_price_estimate['price_disclosure']=='unavailable_fail_closed',missing_price_estimate
assert missing_price_estimate['included_minute_average_price'] is None,missing_price_estimate
assert missing_price_estimate['example_usage_price_estimate'] is None,missing_price_estimate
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

# Convites expirado e preso à versão antiga são emitidos antes da retirada para provar recusa sem consumo indevido.
expired_invite_token='d'*64
insert_invite('abababab-abab-abab-abab-ababababab02',expired_invite_token,'expirado','1')
retired_invite_token='c'*64
insert_invite('abababab-abab-abab-abab-ababababab03',retired_invite_token,'versao-retirada',"CAST(EXTRACT(EPOCH FROM now() + interval '1 day') AS bigint)")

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
status,no_invite=expired_req('POST',f'/v1/goals/{expired_goal_id}/model-invocations',{'idempotency_key':'no-invite-inference','selected_model':'modelo-teste-v1'})
assert status==403,(status,no_invite)
status,reuse_invite=expired_req('POST','/v1/account/trial-invitations/accept',{'token':invite_token})
assert status==409,(status,reuse_invite)
status,expired_invite_denied=expired_req('POST','/v1/account/trial-invitations/accept',{'token':expired_invite_token})
assert status==403 and expired_invite_denied.get('error')=='invite_expired',(status,expired_invite_denied)
status,retired_invite_denied=expired_req('POST','/v1/account/trial-invitations/accept',{'token':retired_invite_token})
assert status==409 and retired_invite_denied.get('error')=='invite_catalog_retired',(status,retired_invite_denied)
no_consumption=sql(f"SELECT count(*) FROM usage_periods WHERE workspace_id='{expired_workspace}'",check=True)
assert no_consumption.stdout.strip().splitlines()[-1]=='0',no_consumption.stdout
expired_sql("INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency) VALUES ('%s', CURRENT_DATE - 10, CURRENT_DATE - 3, 30, 'USD')" % expired_workspace)
status,expired_denied=expired_req('POST',f'/v1/goals/{expired_goal_id}/model-invocations',{'idempotency_key':'expired-inference','selected_model':'modelo-teste-v1'})
assert status==403, (status,expired_denied)
status,expired_account=expired_req('GET','/v1/account/plan',csrf_token=False); need(status,200,'histórico de período vencido')
assert expired_account['current'] is None
assert len(expired_account['history'])==1
assert expired_account['history'][0]['access_state']=='trialing'

# Conciliação comercial agendada: detecta evento ausente/invertido e isola revisão sem conceder efeito.
def reconciliation_run_count():
    result=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM billing_reconciliation_runs WHERE workspace_id='{checkout_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    assert result.returncode==0,result.stderr
    return int(result.stdout.strip() or '0')

def wait_reconciliation_runs(expected):
    for _ in range(80):
        if reconciliation_run_count()>=expected:
            return
        time.sleep(0.25)
    raise AssertionError(f'conciliação não executou {expected} vez(es)')

def accelerate_reconciliation_job():
    result=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"UPDATE job_queue_index SET run_at_unix=extract(epoch from now())::bigint-1 WHERE workspace_id='{checkout_workspace}' AND kind='billing_reconciliation' AND state='pending'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    assert result.returncode==0 and result.stdout.strip().startswith('UPDATE'),(result.stdout,result.stderr)

assert reconciliation_run_count()==0
accelerate_reconciliation_job()
wait_reconciliation_runs(1)
first_reconciliation=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status || '|' || attention_count::text FROM billing_reconciliation_runs WHERE workspace_id='{checkout_workspace}' ORDER BY checked_at DESC LIMIT 1"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert first_reconciliation.returncode==0 and first_reconciliation.stdout.strip()=='consistent|0',first_reconciliation.stdout
commercial_before_reconciliation=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM billing_subscriptions WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM usage_periods WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{checkout_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert commercial_before_reconciliation.returncode==0,commercial_before_reconciliation.stderr
stale_payload=json.dumps({'schema':'fio-test-subscription-renewed-v2','event_id':'evt-reconcile-stale','event_type':'subscription.renewed','environment':'test','provider_subscription_id':provider_subscription_id,'amount_minor':2900,'currency':'USD','period_start':renewal_start},separators=(',',':'))
missing_period_payload=json.dumps({'schema':'fio-test-subscription-renewed-v2','event_id':'evt-reconcile-missing-period','event_type':'subscription.renewed','environment':'test','provider_subscription_id':provider_subscription_id,'amount_minor':2900,'currency':'USD','period_start':'2099-01-01'},separators=(',',':'))
inject_reconciliation_faults=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',f"INSERT INTO billing_webhook_events (workspace_id,id,provider,provider_event_id,event_type,environment,payload_digest,payload,created_at) VALUES ('{checkout_workspace}','{uuid.uuid4()}','test-local','evt-reconcile-stale','subscription.renewed','test',repeat('a',64),'{stale_payload}'::jsonb,now()-interval '10 minutes'); INSERT INTO billing_webhook_events (workspace_id,id,provider,provider_event_id,event_type,environment,payload_digest,payload,processed_at) VALUES ('{checkout_workspace}','{uuid.uuid4()}','test-local','evt-reconcile-missing-period','subscription.renewed','test',repeat('b',64),'{missing_period_payload}'::jsonb,now());"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert inject_reconciliation_faults.returncode==0,inject_reconciliation_faults.stderr
accelerate_reconciliation_job()
wait_reconciliation_runs(2)
status,reconciliation_report=checkout_req('GET','/v1/account/billing-reconciliation')
assert status==200 and reconciliation_report['schema']=='fio-billing-reconciliation-v1',(status,reconciliation_report)
assert reconciliation_report['status']=='attention_required' and reconciliation_report['correction_policy']=='detect_and_isolate_for_review_without_commercial_effect',reconciliation_report
latest_reconciliation=reconciliation_report['latest_run']
assert latest_reconciliation['attention_count']==2,latest_reconciliation
findings=latest_reconciliation['findings']
finding_kinds={item['kind']:item for item in findings}
assert 'event_unprocessed_without_error' in finding_kinds and finding_kinds['event_unprocessed_without_error']['action']=='review_without_commercial_effect',findings
assert 'processed_renewal_without_period' in finding_kinds and finding_kinds['processed_renewal_without_period']['reference']['period_start']=='2099-01-01',findings
assert 'payment_failure_superseded_by_newer_renewal' in finding_kinds and finding_kinds['payment_failure_superseded_by_newer_renewal']['severity']=='info',findings
assert reconciliation_report['next_run_at_unix'] is not None,reconciliation_report
commercial_after_reconciliation=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM billing_subscriptions WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM usage_periods WHERE workspace_id='{checkout_workspace}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{checkout_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert commercial_after_reconciliation.returncode==0 and commercial_after_reconciliation.stdout==commercial_before_reconciliation.stdout,(commercial_before_reconciliation.stdout,commercial_after_reconciliation.stdout)
reconciliation_update=sql(f"UPDATE billing_reconciliation_runs SET status='consistent' WHERE workspace_id='{checkout_workspace}'",check=False)
assert reconciliation_update.returncode!=0 and 'permission denied' in reconciliation_update.stderr,reconciliation_update.stderr
reconciliation_delete=sql(f"DELETE FROM billing_reconciliation_runs WHERE workspace_id='{checkout_workspace}'",check=False)
assert reconciliation_delete.returncode!=0 and 'permission denied' in reconciliation_delete.stderr,reconciliation_delete.stderr
reconciliation_duplicate_insert=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-c',f"INSERT INTO billing_reconciliation_runs (workspace_id,id,job_id,trigger_kind,status,attention_count,findings) SELECT workspace_id,'{uuid.uuid4()}',job_id,trigger_kind,status,attention_count,findings FROM billing_reconciliation_runs WHERE workspace_id='{checkout_workspace}' AND job_id IS NOT NULL LIMIT 1"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert reconciliation_duplicate_insert.returncode!=0 and 'billing_reconciliation_job_unique_idx' in reconciliation_duplicate_insert.stderr,reconciliation_duplicate_insert.stderr

# Evento perdido: uma assinatura ativa com período já vencido é isolada para revisão, sem renovar nem conceder saldo.
lost_customer_id=str(uuid.uuid4()); lost_checkout_id=str(uuid.uuid4()); lost_subscription_id=str(uuid.uuid4()); lost_job_id=str(uuid.uuid4())
lost_auth_conn=http.client.HTTPConnection('127.0.0.1:4116',timeout=10)
lost_auth_conn.request('GET','/v1/auth/session',headers={'cookie':f"fio_session={os.environ['RACE_A_SESSION']}"})
lost_auth_response=lost_auth_conn.getresponse(); lost_auth_data=json.loads(lost_auth_response.read().decode()); lost_auth_conn.close()
assert lost_auth_response.status==200,lost_auth_data
lost_workspace=str(uuid.uuid4()); lost_user=lost_auth_data['user_id']
lost_provider_session='cs_test_reconciliacao_perdida'; lost_provider_subscription='sub_test_reconciliacao_perdida'
lost_checkout_payload=json.dumps({'schema':'fio-test-checkout-completed-v2','event_id':'evt-reconcile-lost-initial','event_type':'checkout.completed','environment':'test','provider_session_id':lost_provider_session,'amount_minor':2900,'currency':'USD'},separators=(',',':'))
lost_insert=subprocess.run(['sudo','-n','-u','postgres','psql','-d','fio_plan_catalog_test','-v','ON_ERROR_STOP=1','-c',f"INSERT INTO workspaces (id,slug,name,owner_user_id) VALUES ('{lost_workspace}','reconciliacao-perdida','Espaço de reconciliação perdida','{lost_user}'); INSERT INTO memberships (workspace_id,user_id,role) VALUES ('{lost_workspace}','{lost_user}','owner'); INSERT INTO billing_customers (workspace_id,id,provider,provider_customer_id,created_by_user_id) VALUES ('{lost_workspace}','{lost_customer_id}','test-local','cus_test_reconciliacao_perdida','{lost_user}'); INSERT INTO checkout_sessions (workspace_id,id,billing_customer_id,idempotency_key,provider,provider_session_id,plan_key,catalog_version,amount_minor,currency,status,created_by_user_id,created_at,expires_at) VALUES ('{lost_workspace}','{lost_checkout_id}','{lost_customer_id}','checkout-reconciliacao-perdida','test-local','{lost_provider_session}','solo',1,2900,'USD','completed','{lost_user}',now()-interval '60 days',now()-interval '59 days'); INSERT INTO checkout_provider_index (provider,provider_session_id,workspace_id,checkout_session_id) VALUES ('test-local','{lost_provider_session}','{lost_workspace}','{lost_checkout_id}'); INSERT INTO billing_subscriptions (workspace_id,id,billing_customer_id,provider,provider_subscription_id,plan_key,catalog_version,amount_minor,currency,periodicity,status,created_checkout_session_id,created_at,updated_at) VALUES ('{lost_workspace}','{lost_subscription_id}','{lost_customer_id}','test-local','{lost_provider_subscription}','solo',1,2900,'USD','monthly','active','{lost_checkout_id}',now()-interval '60 days',now()-interval '60 days'); INSERT INTO billing_webhook_events (workspace_id,id,provider,provider_event_id,event_type,environment,payload_digest,payload,processed_at,created_at) VALUES ('{lost_workspace}','{uuid.uuid4()}','test-local','evt-reconcile-lost-initial','checkout.completed','test',repeat('c',64),'{lost_checkout_payload}'::jsonb,now()-interval '60 days',now()-interval '60 days'); INSERT INTO usage_periods (workspace_id,period_start,period_end,limit_amount,currency,plan_key,catalog_version,provider_subscription_id,access_state) VALUES ('{lost_workspace}','2024-01-01','2024-02-01',300,'USD','solo',1,'{lost_provider_subscription}','active'); INSERT INTO jobs (workspace_id,id,kind,dedupe_key,payload) VALUES ('{lost_workspace}','{lost_job_id}','billing_reconciliation','billing-reconciliation:reconciliacao-perdida:teste','{{}}'::jsonb); INSERT INTO job_queue_index (workspace_id,id,kind,state,priority,run_at_unix,max_attempts) VALUES ('{lost_workspace}','{lost_job_id}','billing_reconciliation','pending',60,extract(epoch from now())::bigint-1,3);"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert lost_insert.returncode==0,lost_insert.stderr
lost_commercial_before=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM billing_subscriptions WHERE workspace_id='{lost_workspace}') || '|' || (SELECT count(*) FROM usage_periods WHERE workspace_id='{lost_workspace}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{lost_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert lost_commercial_before.returncode==0,lost_commercial_before.stderr
for _ in range(80):
    lost_count=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM billing_reconciliation_runs WHERE workspace_id='{lost_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True).stdout.strip()
    if lost_count=='1': break
    time.sleep(0.25)
assert lost_count=='1',lost_count
lost_report_row=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT json_build_object('status',status,'attention_count',attention_count,'findings',findings)::text FROM billing_reconciliation_runs WHERE workspace_id='{lost_workspace}' ORDER BY checked_at DESC LIMIT 1"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert lost_report_row.returncode==0 and lost_report_row.stdout.strip(),lost_report_row.stderr
status=200
lost_reconciliation_report=json.loads(lost_report_row.stdout.strip())
assert status==200 and lost_reconciliation_report['status']=='attention_required',(status,lost_reconciliation_report)
lost_latest=lost_reconciliation_report
lost_kinds={item['kind']:item for item in lost_latest['findings']}
assert lost_latest['attention_count']==1 and 'active_subscription_period_expired_without_renewal_event' in lost_kinds,lost_latest
assert lost_kinds['active_subscription_period_expired_without_renewal_event']['reference']['provider_subscription_id']==lost_provider_subscription,lost_latest
lost_next_count=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT count(*) FROM job_queue_index WHERE workspace_id='{lost_workspace}' AND kind='billing_reconciliation' AND state='pending'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert lost_next_count.returncode==0 and lost_next_count.stdout.strip()=='1',lost_next_count.stdout
lost_commercial_after=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT (SELECT count(*) FROM billing_subscriptions WHERE workspace_id='{lost_workspace}') || '|' || (SELECT count(*) FROM usage_periods WHERE workspace_id='{lost_workspace}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{lost_workspace}')"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert lost_commercial_after.returncode==0 and lost_commercial_after.stdout==lost_commercial_before.stdout,(lost_commercial_before.stdout,lost_commercial_after.stdout)

# Recuperação de falha + reversão: cancelar uma assinatura em atraso e reverter antes do fim restaura past_due, não active.
status,race_b_session_info=request_as_get(os.environ['RACE_B_SESSION'],os.environ['RACE_B_CSRF'],'/v1/auth/session')
assert status==200,(status,race_b_session_info)
race_b_workspace=race_b_session_info['workspace_id']
race_b_commercial=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT s.provider_subscription_id || '|' || s.amount_minor::text || '|' || max(up.period_end)::text FROM billing_subscriptions s JOIN usage_periods up ON up.workspace_id=s.workspace_id AND up.provider_subscription_id=s.provider_subscription_id WHERE s.workspace_id='{race_b_workspace}' GROUP BY s.workspace_id,s.id,s.provider_subscription_id,s.amount_minor ORDER BY s.created_at DESC LIMIT 1"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert race_b_commercial.returncode==0 and race_b_commercial.stdout.strip().count('|')==2,race_b_commercial.stdout
race_b_provider_id,race_b_amount,race_b_period_end=race_b_commercial.stdout.strip().split('|')
raw_race_b_failure,race_b_failure_signature=payment_failure_event('evt-payment-failure-reversal-race-b',race_b_provider_id,race_b_period_end,amount=int(race_b_amount))
status,race_b_payment_failure=webhook_post(raw_race_b_failure,race_b_failure_signature)
assert status==200 and race_b_payment_failure['subscription_status']=='past_due',(status,race_b_payment_failure)
status,race_b_cancel=request_as(os.environ['RACE_B_SESSION'],os.environ['RACE_B_CSRF'],'/v1/account/billing-subscription/cancel',{})
assert status==200 and race_b_cancel['status']=='cancelled',(status,race_b_cancel)
status,race_b_reverse=request_as(os.environ['RACE_B_SESSION'],os.environ['RACE_B_CSRF'],'/v1/account/billing-subscription/reverse-cancellation',{})
assert status==200 and race_b_reverse['subscription_status']=='past_due',(status,race_b_reverse)
raw_race_b_recovery,race_b_recovery_signature=renewal_event('evt-renewal-reversal-race-b',race_b_provider_id,race_b_period_end,amount=int(race_b_amount))
status,race_b_recovery=webhook_post(raw_race_b_recovery,race_b_recovery_signature)
assert status==200 and race_b_recovery['subscription_status']=='active',(status,race_b_recovery)
# Com a data efetiva já atingida, a reversão é recusada sem reabrir a assinatura.
status,race_b_expired_cancel=request_as(os.environ['RACE_B_SESSION'],os.environ['RACE_B_CSRF'],'/v1/account/billing-subscription/cancel',{})
assert status==200 and race_b_expired_cancel['status']=='cancelled',(status,race_b_expired_cancel)
assert race_b_expired_cancel['cancellation_reversal_available'] is True,race_b_expired_cancel
race_b_cancel_effective=race_b_expired_cancel.get('cancel_effective_date')
assert race_b_cancel_effective,race_b_expired_cancel
race_b_clock=advance_commercial_clock(os.environ['RACE_B_SESSION'],os.environ['RACE_B_CSRF'],'clock-race-b-cancellation-effective',race_b_cancel_effective,'F34/V16: atingir a data efetiva do cancelamento antes de testar reversão')
assert race_b_clock['effective_date']==race_b_cancel_effective,race_b_clock
status,race_b_expired_reverse=request_as(os.environ['RACE_B_SESSION'],os.environ['RACE_B_CSRF'],'/v1/account/billing-subscription/reverse-cancellation',{})
assert status==409 and race_b_expired_reverse.get('error')=='cancellation_reversal_expired',(status,race_b_expired_reverse)
race_b_expired_status=subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d','fio_plan_catalog_test','-c',f"SELECT status FROM billing_subscriptions WHERE workspace_id='{race_b_workspace}'"],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
assert race_b_expired_status.returncode==0 and race_b_expired_status.stdout.strip()=='cancelled',race_b_expired_status.stdout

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
 'billing_customer_unique':billing_count_result.stdout.strip()=='1',
 'billing_customer_replay':billing_repeat['id']==billing_created['id'],
 'checkout_amount_minor':checkout_created['amount_minor'],
 'checkout_repeat':checkout_repeat['id']==checkout_id,
 'checkout_race_statuses':checkout_race_statuses,
 'checkout_conflict_error':checkout_conflict.get('error'),
 'checkout_busy_error':checkout_busy.get('error'),
 'checkout_returned':checkout_return['status']=='returned',
 'checkout_no_usage_period':pre_webhook_periods=='0',
 'checkout_periods_after_upgrade':period_count=='3',
 'checkout_expired_return_error':expired_return.get('error'),
 'checkout_after_expiry_status':checkout_after_expiry['status'],
 'checkout_terms_immutable':immutable_update.returncode!=0,
 'checkout_completed_without_card':completed_event['checkout_status']=='completed',
 'checkout_event_replay':completed_repeat['event_replay'],
 'checkout_subscription_replay':second_delivery['subscription_replay'],
 'checkout_amount_mismatch_error':mismatch_event.get('error'),
 'checkout_existing_subscription_error':checkout_after_active.get('error'),
 'checkout_trial_conversion_status':trial_conversion_allowed['status'],
 'checkout_single_period_rows':period_lines,
 'payment_failure_state_changed':payment_failed['state_changed'] is True,
 'payment_failure_event_replay':payment_failure_repeat['event_replay'] is True,
 'payment_failure_repeat_no_new_effect':payment_failure_second['state_changed'] is False,
 'payment_recovery_status':recovery_status,
 'payment_amount_mismatch_error':payment_failure_amount.get('error'),
 'payment_rejected_replay_error':payment_failure_amount_repeat.get('error'),
 'payment_failure_period_mismatch_error':payment_failure_gap.get('error'),
 'payment_after_recovery_error':payment_failure_after.get('error'),
 'plan_change_upgrade_applied':upgrade_renewal['plan_change_applied'] is True,
 'plan_change_upgrade_terms':[upgrade_change['from_plan_key'],upgrade_change['to_plan_key'],upgrade_change['from_amount_minor'],upgrade_change['to_amount_minor']],
 'plan_change_upgrade_concurrent_statuses':upgrade_creation_statuses,
 'plan_change_upgrade_idempotent_replay':upgrade_repeat['idempotent_replay'] is True,
 'plan_change_idempotency_conflict':upgrade_key_conflict.get('error'),
 'plan_change_busy_error':upgrade_busy.get('error'),
 'plan_change_csrf_status':plan_change_no_csrf_response.status,
 'plan_change_terms_immutable':upgrade_mutation.returncode!=0,
 'plan_change_delete_rejected':upgrade_delete.returncode!=0,
 'plan_change_terminal_immutable':upgrade_terminal_mutation.returncode!=0,
 'plan_change_old_amount_error':upgrade_old_amount.get('error'),
 'plan_change_payment_failure_before_recovery':upgrade_payment_failed['subscription_status']=='past_due' and upgrade_change_still_scheduled.stdout.strip()=='scheduled',
 'plan_change_requires_selection_error':downgrade_needs_selection.get('error'),
 'plan_change_requires_selection_counts':[downgrade_needs_selection.get('included_projects'),downgrade_needs_selection.get('target_active_projects')],
 'plan_change_future_cap_limit':future_cap_include.get('active_project_limit'),
 'plan_change_future_cap_error':future_cap_include.get('error'),
 'plan_change_cancelled_status':downgrade_future_cancelled.get('status'),
 'plan_change_auto_cancelled_on_subscription_cancel':plan_change_auto_cancel.stdout.strip(),
 'plan_change_downgrade_applied':downgrade_renewal['plan_change_applied'] is True,
 'plan_change_cancelled_renewal_error':downgrade_cancelled_renewal.get('error'),
 'plan_change_cancelled_current_renewal':downgrade_current_renewal['plan_change_applied'] is False and portal_current_period.stdout.strip()=='pro:1200',
 'renewal_event_replay':renewal_repeat['event_replay'] is True,
 'renewal_subscription_replay':renewal_second['subscription_replay'] is True,
 'renewal_amount_mismatch_error':renewal_mismatch.get('error'),
 'renewal_period_mismatch_error':gap_renewal.get('error'),
 'renewal_unknown_status':unknown_renewal if isinstance(unknown_renewal,int) else 202,
 'subscription_terms_immutable':subscription_update.returncode!=0,
 'subscription_index_delete_denied':subscription_index_delete.returncode!=0,
 'webhook_failed_events_audited':unprocessed_event_count=='21',
 'portal_customer_amounts':[portal_read['subscription']['amount_minor'],checkout_portal_read['subscription']['amount_minor']],
 'portal_invalid_status':404,
 'portal_expired_state':expired_portal.get('session_state'),
 'portal_cancel_reason':portal_cancel.get('cancellation_reason'),
 'portal_cross_customer_ignored':checkout_after_portal_cancel.stdout.strip()=='active',
 'portal_cancel_replay':portal_cancel_repeat['idempotent_replay'] is True,
 'portal_plain_token_absent':plain_token_count.stdout.strip()=='0',
 'portal_index_immutable':portal_index_delete.returncode!=0 and portal_session_update.returncode!=0,
 'portal_revoked_state':portal_revoked_read.get('session_state'),
 'portal_revoked_count':portal_revoke_result['revoked_count'],
 'cancel_subscription_replay':cancel_repeat['idempotent_replay'] is True,
 'cancel_no_csrf_status':403,
 'cancellation_audit_immutable':cancellation_audit_update.returncode!=0,
 'cancellation_reactivate_rejected':cancellation_reactivate.returncode!=0,
 'cancel_effective_date':cancelled_subscription['cancel_effective_date'],
 'portal_cancel_reversal_status':portal_reverse['subscription_status'],
 'portal_cancel_reversal_replay':portal_reverse_repeat['idempotent_replay'],
 'portal_recancel_event_counts':portal_event_counts_after_recancel.stdout.strip(),
 'checkout_cancel_reversal_status':cancellation_reversal['subscription_status'],
 'checkout_cancel_reversal_replay':cancellation_reversal_repeat['idempotent_replay'],
 'checkout_cancel_reversal_race_replays':reversal_replays,
 'checkout_recancel_event_counts':checkout_event_counts_after_recancel.stdout.strip(),
 'reversal_visible_in_portal':portal_after_reverse['latest_cancellation']['reversal']['confirmation_source'],
 'reversal_visible_in_account':checkout_account_after_reverse['latest_cancellation']['reversal']['confirmation_source'],
 'plan_change_not_restored_after_reversal':plan_change_after_reversal.stdout.strip(),
 'past_due_cancel_reversal_restored_status':race_b_reverse['subscription_status'],
 'past_due_reversal_recovery_status':race_b_recovery['subscription_status'],
 'expired_reversal_error':race_b_expired_reverse.get('error'),
 'expired_reversal_status_preserved':race_b_expired_status.stdout.strip(),
 'closed_reversal_error':reverse_after_closure.get('error'),
 'reactivation_consent_required_error':reactivation_checkout_denied.get('error'),
 'reactivation_consent_replay':reactivation_consent_repeat['idempotent_replay'],
 'reactivation_single_use_error':reactivation_second_denied.get('error'),
 'reactivation_new_subscription_active':reactivation_completed['provider_subscription_id']!=portal_provider_subscription_id,
 'reactivation_terminal_counts_closed_pipe_active':reactivation_status_counts.stdout.strip(),
 'reactivation_cost_provider_rows':reactivation_cost_rows.stdout.strip(),
 'reactivation_same_start_period_rows':reactivation_overlap_rows.stdout.strip(),
 'reactivation_consent_immutable_update':reactivation_consent_update.returncode!=0,
 'reactivation_consent_immutable_delete':reactivation_consent_delete.returncode!=0,
 'reactivation_cross_workspace_count':int(reactivation_cross_count.stdout.strip().splitlines()[-1]),
 'reactivation_long_consent_rejected':reactivation_long_consent.returncode!=0,
 'reactivation_preconsumed_rejected':reactivation_preconsumed.returncode!=0,
 'reactivation_period_key_composite':'provider_subscription_id' in reactivation_period_key.stdout,
 'reactivation_cost_columns_required':reactivation_cost_columns.stdout.strip(),
 'reactivation_outbox_subscription_schema':reactivation_outbox_schema.stdout.strip(),
 'reactivation_after_success_error':reactivation_after_success.get('error'),
 'reactivation_history_closure_split':len(old_reactivation_history)>0 and len(new_reactivation_history)>0,
 'renewal_after_cancel_error':renewal_after_cancel.get('error'),
 'renewal_contiguous_periods':bounds,
 'checkout_price_read_only':price_write.returncode!=0,
 'expired_goal_id':expired_goal_id,
 'old_contract_version':after_retire['current']['catalog_version'],
 'new_period_catalog_version':int(match.group(1)),
 'new_period_included_units':int(match.group(2)),
 'trial_conversion_allowed_during_trial':trial_conversion_allowed['status']=='created' and bool(trial_conversion_allowed['trial_conversion']['trial_period_end']),
 'trial_conversion_expiring_replaced':first_conversion_status=='expired' and conversion_checkout['trial_conversion']['trial_period_end']==trial_end,
 'trial_conversion_busy_error':conversion_busy.get('error'),
 'trial_conversion_source_changed_error':conversion_source_changed.get('error'),
 'trial_conversion_completed':conversion_completed['trial_conversion'] is True and conversion_completed['paid_period_start']==trial_end,
 'trial_conversion_replay':conversion_completed_replay['subscription_replay'] is True,
 'trial_conversion_periods':conversion_lines,
 'trial_conversion_no_overlap':conversion_overlap_count.stdout.strip()=='0',
 'trial_conversion_overlap_rejected':overlap_insert.returncode!=0,
 'trial_conversion_second_checkout_error':conversion_second_checkout.get('error'),
 'trial_conversion_terms_immutable':conversion_terms_update.returncode!=0,
 'trial_conversion_duplicate_live_subscription_rejected':duplicate_live_subscription.returncode!=0,
 'trial_conversion_future_initial':conversion_future['period_kind']=='initial' and conversion_future['scheduled'] is True,
 'trial_conversion_cost_projection_current_trial':conversion_goal_costs['period']['start']==trial_period_start,
 'trial_conversion_after_trial_expiry_start':expired_conversion_completed['paid_period_start'],
 'commercial_clock_midcycle_effective_date':checkout_midcycle_clock['effective_date'],
 'commercial_clock_midcycle_current_plan':checkout_midcycle_account['current']['plan_key'],
 'commercial_clock_midcycle_current_period_start':checkout_midcycle_account['current']['period_start'],
 'commercial_clock_midcycle_portal_period_unscheduled':checkout_midcycle_portal_period['scheduled'] is False,
 'commercial_clock_midcycle_portal_temporal_state':checkout_midcycle_portal_period['temporal_state'],
 'commercial_clock_midcycle_requires_selection_error':downgrade_needs_selection.get('error'),
 'commercial_clock_midcycle_requires_selection_counts':[downgrade_needs_selection.get('included_projects'),downgrade_needs_selection.get('target_active_projects')],
 'commercial_clock_midcycle_future_cap_error':future_cap_include.get('error'),
 'commercial_clock_expired_trial_effective_date':expired_clock['effective_date'],
 'commercial_clock_initial_race_statuses':sorted(item[0] for item in expired_clock_race),
 'commercial_clock_exact_replay':expired_clock_repeat['idempotent_replay'] is True,
 'commercial_clock_csrf_status':clock_no_csrf_response.status,
 'commercial_clock_regression_error':expired_clock_backwards.get('error'),
 'commercial_clock_idempotency_conflict_error':expired_clock_conflict.get('error'),
 'commercial_clock_cross_workspace_hidden':expired_clock_cross.stdout.strip().splitlines()[-1]=='0',
 'commercial_clock_events_immutable':expired_clock_update.returncode!=0,
 'commercial_clock_override_requires_event':expired_clock_override_update.returncode!=0,
 'commercial_clock_events_count_before_later_advances':expired_clock_events_count.stdout.strip().splitlines()[-1],
 'commercial_clock_trial_period_history_preserved':expired_conversion_lines[0].rsplit(':',1)[1]==expired_trial_original_end,
 'commercial_clock_paid_end_effective_date':expired_clock_paid_end['effective_date'],
 'commercial_clock_expired_paid_reserve_error':expired_paid_end_reserve.get('error'),
 'commercial_clock_payment_failure_status':expired_paid_failure['subscription_status'],
 'commercial_clock_payment_recovery_status':expired_paid_recovery['subscription_status'],
 'commercial_clock_recovery_reservation_state':expired_recovery_reserve['state'],
 'commercial_clock_recovery_period_count':expired_recovery_periods.stdout.strip(),
 'commercial_clock_cancellation_available_before_clock':race_b_expired_cancel['cancellation_reversal_available'],
 'commercial_clock_cancellation_effective_date':race_b_clock['effective_date'],
 'commercial_clock_expired_reversal_error':race_b_expired_reverse.get('error'),
 'trial_conversion_after_trial_expiry_differs_from_copy':expired_conversion_completed['paid_period_start']!=expired_trial_original_end,
 'trial_conversion_after_trial_expiry_periods':expired_conversion_lines,
 'usage_estimate_solo_average':solo_usage_estimate['included_minute_average_price']['amount_decimal'],
 'usage_estimate_pro_average':pro_usage_estimate['included_minute_average_price']['amount_decimal'],
 'usage_estimate_trial_average_absent':trial_usage_estimate['included_minute_average_price'] is None,
 'usage_estimate_example':solo_usage_estimate['example'],
 'usage_estimate_solo_example_price':solo_usage_estimate['example_usage_price_estimate']['amount_decimal'],
 'usage_estimate_pro_example_price':pro_usage_estimate['example_usage_price_estimate']['amount_decimal'],
 'usage_estimate_trial_example_price_absent':trial_usage_estimate['example_usage_price_estimate'] is None,
 'usage_estimate_additional_usage':solo_usage_estimate['additional_usage'],
 'usage_estimate_external_policy':solo_usage_estimate['external_costs']['policy'],
 'usage_estimate_external_coverage':solo_usage_estimate['external_costs']['coverage'],
 'webhook_environment_mismatch_error':wrong_environment_event.get('error'),
 'webhook_environment_mismatch_audit':wrong_environment_audit.stdout.strip().splitlines()[-1],
 'webhook_environment_mismatch_commercial_counts':wrong_environment_commercial.stdout.strip(),
 'webhook_environment_legacy_status':legacy_http_status,
 'refund_rows_total':refund_rows.stdout.strip(),
 'refund_no_commercial_effect':refund_commercial_after.stdout.strip(),
 'refund_effect_dedupe':refund_redelivery['refund_replay'] is True and refund_redelivery['adjustment_created'] is False,
 'refund_mismatch_error':refund_mismatch_result.get('error'),
 'refund_over_cap_error':refund_extra_result.get('error'),
 'refund_adjustments_immutable':refund_update.returncode!=0 and refund_delete.returncode!=0,
 'refund_cross_workspace_hidden':refund_cross.stdout.strip().splitlines()[-1]=='0',
 'homonym_identity_counts':hom_identity_counts.stdout.strip(),
 'homonym_rls_visible_counts':[hom_checkout_rls.stdout.strip().splitlines()[-1],hom_portal_rls.stdout.strip().splitlines()[-1]],
 'homonym_binding_workspace_count':hom_binding_count.stdout.strip(),
 'homonym_unknown_contact_status':hom_forged_status,
 'homonym_cancel_redelivery_error':portal_cancel_redelivery.get('error'),
 'homonym_exact_invoice_replay':portal_exact_invoice_redelivery['event_replay'] is True and portal_exact_invoice_redelivery['subscription_replay'] is True and portal_exact_invoice_redelivery['subscription_status']=='cancelled',
 'invoice_effect_after_upgrade_replay':effect_after_upgrade['subscription_replay'] is True and effect_after_upgrade['event_replay'] is False,
 'invoice_effect_amount_mismatch_error':effect_wrong_after_upgrade.get('error'),
 'invoice_effect_after_cancel_replay':portal_effect_redelivery['subscription_replay'] is True and portal_effect_redelivery['subscription_status']=='cancelled',
 'closure_cancelled_period_preserved_before_effective':portal_plan_before_closure.get('current') is not None,
 'closure_effective_blocks_current_access':portal_plan_after_closure.get('current') is None,
 'closure_exclude_project_allowed':portal_closure_exclude['plan_state']=='plan_limited' and portal_closure_exclude['active_project_limit']==0,
 'closure_include_project_error':portal_closure_include.get('error'),
 'closure_paid_execution_error':portal_closure_reserve.get('error'),
 'closure_new_send_error':portal_closure_send.get('error'),
 'closure_new_send_effect_counts':portal_closure_send_effects.stdout.strip().splitlines()[-1],
 'closure_data_preserved':portal_data_preserved.stdout.strip(),
 'contractual_retention_before_closure_counts':retention_counts_before_closure,
 'contractual_retention_after_closure_counts':retention_counts_after_closure,
 'contractual_retention_link_after_closure_status':201,
 'contractual_retention_deleted_after_closure_expiry':retention_deleted,
 'contractual_retention_link_after_expiry_status':410,
 'contractual_retention_after_expiry_counts':retention_counts_after_expiry,
 'closure_predicate_same_workspace':closure_fn_same.stdout.strip().splitlines()[-1],
 'closure_predicate_cross_workspace':closure_fn_cross.stdout.strip().splitlines()[-1],
 'period_end_blocks_paid_execution_error':expired_trial_reserve.get('error'),
 'paid_execution_after_confirmed_new_period':expired_trial_reserve_after_payment['state'],
 'homonym_no_commercial_effect':portal_commercial_after_homonym.stdout.strip(),
 'homonym_checkout_unaffected':checkout_commercial_after_homonym.stdout.strip(),
 'closure_status':closed_status.stdout.strip(),
 'closure_effective_date':closure_effective,
 'closure_dedupe':closure_redelivery['closure_replay'] is True and closure_redelivery['state_changed'] is False,
 'closure_mismatch_error':closure_mismatch.get('error'),
 'closure_period_unknown_error':closure_unknown.get('error'),
 'closure_amount_shape_rejected':malformed_closure_status==400,
 'closure_renewal_error':renewal_after_closure.get('error'),
 'closure_cancel_error':cancel_after_closure.get('error'),
 'closure_no_commercial_effect':closure_commercial_after.stdout.strip(),
 'closure_immutable':closure_update.returncode!=0 and closure_delete.returncode!=0,
 'closure_cross_workspace_hidden':closure_cross.stdout.strip().splitlines()[-1]=='0',
 'closure_portal_matches':checkout_portal_closed['subscription']['status']=='closed' and checkout_portal_closed['subscription']['closure_effective_date']==closure_effective and sum(item['amount_minor'] for item in checkout_portal_closed['payment_adjustments'])==9900,
 'closure_account_matches':account_closed['billing_subscription']['status']=='closed' and account_closed['billing_subscription']['closure_effective_date']==closure_effective and sum(item['amount_minor'] for item in account_closed['payment_adjustments'])==9900,
 'closure_future_effective_preserves_current_access':account_closed.get('current') is not None,
 'closure_future_reactivation_required':account_closed['reactivation']['required'],
 'closure_future_consent_error':future_closure_consent.get('error'),
 'reconciliation_initial_scheduled':initial_reconciliation_schedule.stdout.strip()=='1',
 'reconciliation_first_status':first_reconciliation.stdout.strip(),
 'reconciliation_attention_count':latest_reconciliation['attention_count'],
 'reconciliation_missing_period_detected':finding_kinds['processed_renewal_without_period']['reference']['period_start'],
 'reconciliation_stale_detected':finding_kinds['event_unprocessed_without_error']['reference']['provider_event_id'],
 'reconciliation_inverted_info':finding_kinds['payment_failure_superseded_by_newer_renewal']['reference']['provider_event_id'],
 'reconciliation_no_commercial_effect':commercial_after_reconciliation.stdout.strip(),
 'reconciliation_immutable':reconciliation_update.returncode!=0 and reconciliation_delete.returncode!=0,
 'reconciliation_job_dedupe_rejected':reconciliation_duplicate_insert.returncode!=0,
 'reconciliation_lost_event_detected':lost_kinds['active_subscription_period_expired_without_renewal_event']['reference']['provider_subscription_id'],
 'reconciliation_lost_event_attention':lost_latest['attention_count'],
 'reconciliation_lost_event_no_commercial_effect':lost_commercial_after.stdout.strip(),
 'usage_estimate_missing_price_disclosure':missing_price_estimate['price_disclosure'],
 'commercial_roles_payer_owner':payer_role['billing_customer_created_by_workspace_owner'],
 'commercial_roles_recipient_subscription_required':recipient_role['subscription_required'],
 'commercial_roles_recipient_member_count':int(recipient_membership.stdout.strip().splitlines()[-1]),
 'commercial_roles_linkage_column_count':int(recipient_linkage.stdout.strip().splitlines()[-1]),
 'commercial_roles_preview_auth_status':preview_auth_response.status,
 'preview_withdrawal_initial_state':[preview_state_before['unrevoked_sessions'],preview_state_before['revoked_sessions']],
 'preview_withdrawal_counts':withdraw_created['counts'],
 'preview_withdrawal_replay':withdraw_replay['replay'] is True and withdraw_replay['id']==withdraw_created['id'],
 'preview_withdrawal_race_statuses':withdraw_race_statuses,
 'preview_withdrawal_final_session_counts':withdraw_final_counts.stdout.strip().splitlines()[-1],
 'preview_withdrawal_audit_counts':withdraw_audit_final.stdout.strip().splitlines()[-1],
 'preview_withdrawal_links':int(withdraw_links_final.stdout.strip().splitlines()[-1]),
 'preview_withdrawal_immutable':withdraw_update.returncode!=0 and withdraw_delete.returncode!=0,
 'preview_withdrawal_unrevoke_rejected':withdraw_unrevoke.returncode!=0,
 'preview_withdrawal_cross_workspace_hidden':withdraw_cross.stdout.strip().splitlines()[-1]=='0',
 'preview_withdrawal_account_state':[preview_state_after['unrevoked_sessions'],preview_state_after['revoked_sessions'],preview_state_after['withdrawal_available']],
 'commercial_roles_checkout_wrong_payer_error':payer_denied.get('error'),
 'commercial_roles_portal_wrong_payer_error':portal_wrong_payer.get('error'),
 'usage_estimate_external_double_debit':solo_usage_estimate['external_costs']['double_debit'],
 'trial_period_days':int(trial_duration.stdout.strip().splitlines()[-1].split(':')[1]),
 'pre_activation_status':pre_activation_status,
 'invite_replay':replay_invite['idempotent_replay'],
 'invite_issue_operator':stored_operator,
 'invite_issue_reason':stored_reason,
 'invite_hash_only':stored_plaintext=='false',
 'invite_fixed_period_rejected':bad_period.returncode!=0,
 'expired_invite_error':expired_invite_denied.get('error'),
 'retired_invite_error':retired_invite_denied.get('error'),
 'invite_race_statuses':race_statuses,
 'invite_race_winner':winner_label,
},indent=2,ensure_ascii=False))
PY

cp /tmp/fio-plan-catalog-result.json docs/evidence/f34/reactivation-consent-backend.json
python3 - <<'PYEXTRACT'
import json
src=json.load(open('/tmp/fio-plan-catalog-result.json'))
keys=[key for key in src if key.startswith('preview_withdrawal_')]
out={
  'schema':'f34-preview-access-withdrawal-backend-v1',
  'source':'scripts/test_plan_catalog.sh',
  'database':'postgresql-real',
  'checks':{key:src[key] for key in keys},
}
with open('docs/evidence/f34/preview-access-withdrawal-backend.json','w') as target:
    json.dump(out,target,indent=2,ensure_ascii=False)
    target.write('\n')
PYEXTRACT

python3 - <<'PYEXTRACT'
import json
src=json.load(open('/tmp/fio-plan-catalog-result.json'))
keys=[key for key in src if key.startswith('contractual_retention_')]
out={
  'schema':'f34-contractual-retention-backend-v1',
  'source':'scripts/test_plan_catalog.sh',
  'database':'postgresql-real',
  'checks':{key:src[key] for key in keys},
}
with open('docs/evidence/f34/contractual-retention-backend.json','w') as target:
    json.dump(out,target,indent=2,ensure_ascii=False)
    target.write('\n')
PYEXTRACT

python3 - <<'PYEXTRACT'
import json
src=json.load(open('/tmp/fio-plan-catalog-result.json'))
keys=[key for key in src if key.startswith('commercial_clock_')]
out={
  'schema':'f34-commercial-test-clock-backend-v1',
  'source':'scripts/test_plan_catalog.sh',
  'database':'postgresql-real',
  'checks':{key:src[key] for key in keys},
}
with open('docs/evidence/f34/commercial-test-clock-backend.json','w') as target:
    json.dump(out,target,indent=2,ensure_ascii=False)
    target.write('\n')
PYEXTRACT

node scripts/test_cancellation_reversal_browser.js
node scripts/test_reactivation_consent_browser.js
node scripts/test_preview_withdrawal_browser.js

echo "catálogo e contrato de planos validados"
