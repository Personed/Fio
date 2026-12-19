#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_v16_journey_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_v16_journey_test;
CREATE DATABASE fio_v16_journey_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4129
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_v16_journey_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_v16_journey_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
FIO_BILLING_TEST_WEBHOOK_SECRET=test-billing-webhook-secret \
target/debug/fio-server >/tmp/fio-v16-journey.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; rm -f /tmp/fio-v16-browser-env.json /tmp/fio-v16-headers /tmp/fio-v16-body; }
trap cleanup EXIT
for attempt in $(seq 1 140); do
  if curl -fsS "$base/health/ready" >/dev/null 2>&1 && grep -q 'migrações aplicadas' /tmp/fio-v16-journey.log 2>/dev/null; then
    break
  fi
  sleep 0.5
  if [[ "$attempt" == 140 ]]; then cat /tmp/fio-v16-journey.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-v16-headers | sed -n "s/^$1: //p" | head -1; }
curl -sS -D /tmp/fio-v16-headers -o /dev/null "$base/v1/auth/github/start"
location=$(extract_header location)
state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
curl -sS -D /tmp/fio-v16-headers -o /dev/null \
  -H "Cookie: fio_auth_state=$state" \
  "$base/v1/auth/github/callback?code=test-github-user&state=$state"
session_cookie=$(tr -d '\r' < /tmp/fio-v16-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
csrf_cookie=$(tr -d '\r' < /tmp/fio-v16-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
curl -sS -o /tmp/fio-v16-body -H "Cookie: fio_session=$session_cookie" "$base/v1/auth/session"
workspace=$(python3 -c 'import json; print(json.load(open("/tmp/fio-v16-body"))["workspace_id"])')
user=$(python3 -c 'import json; print(json.load(open("/tmp/fio-v16-body"))["user_id"])')

export V16_BASE="$base" V16_SESSION="$session_cookie" V16_CSRF="$csrf_cookie" V16_WORKSPACE="$workspace" V16_USER="$user"
python3 - <<'PY'
import datetime, hashlib, hmac, http.client, json, os, subprocess

DB='fio_v16_journey_test'
BASE=os.environ['V16_BASE']
HOST=BASE.removeprefix('http://')
SESSION=os.environ['V16_SESSION']
CSRF=os.environ['V16_CSRF']
WORKSPACE=os.environ['V16_WORKSPACE']
USER=os.environ['V16_USER']
INSTALLATION='11111111-1111-4111-8111-111111111111'
PROJECTS=[
 '21111111-1111-4111-8111-111111111111',
 '22222222-2222-4222-8222-222222222222',
 '23333333-3333-4333-8333-333333333333',
 '24444444-4444-4444-8444-444444444444',
]
GOAL='31111111-1111-4111-8111-111111111111'

def api(method,path,payload=None,csrf=True):
    conn=http.client.HTTPConnection(HOST,timeout=10)
    body=None if payload is None else json.dumps(payload)
    headers={'content-type':'application/json','cookie':f'fio_session={SESSION}; fio_csrf={CSRF}'}
    if csrf: headers['x-fio-csrf']=CSRF
    conn.request(method,path,body=body,headers=headers)
    response=conn.getresponse(); data=response.read().decode(); conn.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

def sql(command,check=True):
    return subprocess.run(['psql','-At','-h','127.0.0.1','-U','fio_app','-d',DB,'-v','ON_ERROR_STOP=1','-c',command],env={'PGPASSWORD':'fio_app'},stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,check=check)

def sudo_sql(command,check=True):
    return subprocess.run(['sudo','-n','-u','postgres','psql','-At','-d',DB,'-v','ON_ERROR_STOP=1','-c',command],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,check=check)

def workspace_sql(command,check=True):
    return sql(f"BEGIN; SELECT set_config('app.workspace_id', '{WORKSPACE}', true), set_config('app.user_id', '{USER}', true); {command}; COMMIT;",check=check)

def scalar(command):
    result=sudo_sql(command)
    return result.stdout.strip()

def post_clock(key,date,reason):
    return api('POST','/v1/account/commercial-test-clock',{'idempotency_key':key,'commercial_date':date,'reason':reason,'confirmed':True})

def advance_clock(key,date,reason):
    status,body=post_clock(key,date,reason)
    assert status==201 and body['effective_date']==date,(status,body)
    status,replay=post_clock(key,date,reason)
    assert status==200 and replay['event_id']==body['event_id'] and replay['idempotent_replay'] is True,(status,replay)
    return body

def webhook_post(raw,signature):
    conn=http.client.HTTPConnection(HOST,timeout=10)
    conn.request('POST','/v1/billing/test-provider/events',body=raw,headers={'content-type':'application/json','x-fio-test-signature':'sha256='+signature})
    response=conn.getresponse(); data=response.read().decode(); conn.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

def signed(payload):
    raw=json.dumps(payload,separators=(',',':'),sort_keys=True)
    return raw,hmac.new(b'test-billing-webhook-secret',raw.encode(),hashlib.sha256).hexdigest()

def checkout_event(event_id,session,amount=9900):
    return signed({'schema':'fio-test-checkout-completed-v2','event_id':event_id,'event_type':'checkout.completed','environment':'test','provider_session_id':session,'amount_minor':amount,'currency':'USD'})

def renewal_event(event_id,subscription,period_start,amount=2900):
    return signed({'schema':'fio-test-subscription-renewed-v2','event_id':event_id,'event_type':'subscription.renewed','environment':'test','provider_subscription_id':subscription,'amount_minor':amount,'currency':'USD','period_start':period_start})

def payment_failure_event(event_id,subscription,period_start,amount=2900):
    return signed({'schema':'fio-test-subscription-payment-failed-v2','event_id':event_id,'event_type':'subscription.payment_failed','environment':'test','provider_subscription_id':subscription,'amount_minor':amount,'currency':'USD','period_start':period_start})

def refund_event(event_id,subscription,period_start,refund_id,amount):
    return signed({'schema':'fio-test-subscription-refunded-v2','event_id':event_id,'event_type':'subscription.refunded','environment':'test','provider_subscription_id':subscription,'provider_refund_id':refund_id,'amount_minor':amount,'currency':'USD','period_start':period_start,'reason':'estorno_v16_teste'})

def portal_get(token):
    conn=http.client.HTTPConnection(HOST,timeout=10)
    conn.request('GET',f'/v1/billing-test-portal?token={token}')
    response=conn.getresponse(); data=response.read().decode(); conn.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

def period_row(periods,start):
    return next((row for row in periods if row['period_start']==start),None)

fixture=f"""INSERT INTO installations (workspace_id,id,provider,external_id,status,account_login,permissions,access_state,plan_state) VALUES ('{WORKSPACE}','{INSTALLATION}','github','inst-v16','active','octo-org','{{}}','active','included');
INSERT INTO installation_repositories (workspace_id,installation_id,external_id,owner_login,name,full_name,default_branch,access_state,permissions,metadata) VALUES
('{WORKSPACE}','{INSTALLATION}','repo-v16-1','octo-org','v16-um','octo-org/v16-um','main','active','{{}}','{{}}'),
('{WORKSPACE}','{INSTALLATION}','repo-v16-2','octo-org','v16-dois','octo-org/v16-dois','main','active','{{}}','{{}}'),
('{WORKSPACE}','{INSTALLATION}','repo-v16-3','octo-org','v16-tres','octo-org/v16-tres','main','active','{{}}','{{}}'),
('{WORKSPACE}','{INSTALLATION}','repo-v16-4','octo-org','v16-quatro','octo-org/v16-quatro','main','active','{{}}','{{}}');
INSERT INTO projects (workspace_id,id,installation_id,external_id,name,default_branch,sync_state,status,plan_state) VALUES
('{WORKSPACE}','{PROJECTS[0]}','{INSTALLATION}','repo-v16-1','octo-org/v16-um','main','ready','active','included'),
('{WORKSPACE}','{PROJECTS[1]}','{INSTALLATION}','repo-v16-2','octo-org/v16-dois','main','ready','active','included'),
('{WORKSPACE}','{PROJECTS[2]}','{INSTALLATION}','repo-v16-3','octo-org/v16-tres','main','ready','active','included'),
('{WORKSPACE}','{PROJECTS[3]}','{INSTALLATION}','repo-v16-4','octo-org/v16-quatro','main','ready','active','included');
INSERT INTO goals (workspace_id,id,title,state,version,priority,budget_amount,budget_currency) VALUES ('{WORKSPACE}','{GOAL}','jornada comercial v16','ready',1,10,10,'USD');
INSERT INTO goal_revisions (workspace_id,goal_id,revision,title) VALUES ('{WORKSPACE}','{GOAL}',1,'jornada comercial v16');
INSERT INTO goal_projects (workspace_id,goal_id,revision,project_id,role) VALUES ('{WORKSPACE}','{GOAL}',1,'{PROJECTS[0]}','target');"""
status,billing=api('POST','/v1/account/billing-customer',{})
assert status==201,(status,billing)
status,checkout=api('POST','/v1/account/checkout-sessions',{'idempotency_key':'v16-checkout-pro','plan_key':'pro'})
assert status==201 and checkout['plan_key']=='pro',(status,checkout)
raw,signature=checkout_event('evt-v16-checkout-pro',checkout['provider_session_id'])
status,completed=webhook_post(raw,signature)
assert status==200 and completed['checkout_status']=='completed',(status,completed)
subscription=completed['provider_subscription_id']
initial_start=completed['paid_period_start']
initial_end=scalar(f"SELECT period_end::text FROM usage_periods WHERE workspace_id='{WORKSPACE}' AND provider_subscription_id='{subscription}' AND period_start='{initial_start}'")
assert initial_end and initial_end!=initial_start,(initial_start,initial_end)
status,portal_session=api('POST','/v1/account/billing-portal-session',{})
assert status==201,(status,portal_session)
portal_token=portal_session['portal_path'].split('portal_token=',1)[1]
workspace_sql(fixture)

status,initial_reserve=api('POST',f'/v1/goals/{GOAL}/cost-reservations',{'operation_kind':'microvm','operation_key':'v16-initial-microvm','worst_case_amount':1,'currency':'USD','reason':'execução inicial paga'})
assert status==201,(status,initial_reserve)
status,initial_settle=api('POST',f"/v1/cost-reservations/{initial_reserve['id']}/settle",{'receipt_key':'v16-initial-receipt','actual_amount':1,'currency':'USD','reason':'liquidação inicial'})
assert status==201,(status,initial_settle)

start_date=datetime.date.fromisoformat(initial_start)
end_date=datetime.date.fromisoformat(initial_end)
midcycle=(start_date+datetime.timedelta(days=(end_date-start_date).days//2)).isoformat()
assert start_date.isoformat()<midcycle<initial_end
midclock=advance_clock('v16-clock-midcycle',midcycle,'V16: reduzir plano no meio do ciclo')
status,mid_account=api('GET','/v1/account/plan')
assert status==200 and mid_account['current']['plan_key']=='pro' and mid_account['current']['period_start']==initial_start,(status,mid_account.get('current'))
status,mid_portal=portal_get(portal_token)
assert status==200 and mid_portal['subscription']['plan_key']=='pro' and mid_portal['subscription']['amount_minor']==9900,(status,mid_portal.get('subscription'))
mid_portal_period=period_row(mid_portal['periods'],initial_start)
assert mid_portal_period and mid_portal_period['period_end']==initial_end and mid_portal_period['scheduled'] is False and mid_portal_period['temporal_state']=='current',mid_portal_period

status,needs_selection=api('POST','/v1/account/billing-subscription/plan-change',{'idempotency_key':'v16-downgrade-needs-selection','plan_key':'solo'})
assert status==409 and needs_selection.get('error')=='plan_change_requires_selection',(status,needs_selection)
assert [needs_selection.get('included_projects'),needs_selection.get('target_active_projects')]==[4,3],needs_selection
status,exclude=api('POST',f'/v1/projects/{PROJECTS[3]}/plan-selection',{'idempotency_key':'v16-exclude-excess','include':False,'reason':'escolha explícita do excedente V16'})
assert status==200 and exclude['plan_state']=='plan_limited',(status,exclude)
status,downgrade=api('POST','/v1/account/billing-subscription/plan-change',{'idempotency_key':'v16-downgrade-solo','plan_key':'solo'})
assert status==201 and downgrade['status']=='scheduled' and downgrade['effective_period_start']==initial_end and downgrade['to_amount_minor']==2900,(status,downgrade)
status,scheduled_account=api('GET','/v1/account/plan')
assert status==200 and scheduled_account['latest_plan_change']['id']==downgrade['id'] and scheduled_account['latest_plan_change']['effective_period_start']==initial_end,(status,scheduled_account.get('latest_plan_change'))

endclock=advance_clock('v16-clock-period-end',initial_end,'V16: chegar ao fim do ciclo para falhar renovação')
status,end_reserve=api('POST',f'/v1/goals/{GOAL}/cost-reservations',{'operation_kind':'microvm','operation_key':'v16-before-renewal-microvm','worst_case_amount':1,'currency':'USD','reason':'tentativa antes da renovação'})
assert status==403 and end_reserve.get('error')=='plan_not_entitled',(status,end_reserve)
raw,failure_signature=payment_failure_event('evt-v16-payment-failure',subscription,initial_end,amount=2900)
status,failure=webhook_post(raw,failure_signature)
assert status==200 and failure['subscription_status']=='past_due',(status,failure)
assert scalar(f"SELECT count(*) FROM usage_periods WHERE workspace_id='{WORKSPACE}' AND provider_subscription_id='{subscription}'")=='1'
raw,recovery_signature=renewal_event('evt-v16-renewal-recovery',subscription,initial_end,amount=2900)
status,recovery=webhook_post(raw,recovery_signature)
assert status==200 and recovery['subscription_status']=='active' and recovery['plan_change_applied'] is True,(status,recovery)
solo_start=recovery['period_start']; solo_end=recovery['period_end']
assert solo_start==initial_end and solo_end>solo_start,recovery
status,recovery_reserve=api('POST',f'/v1/goals/{GOAL}/cost-reservations',{'operation_kind':'microvm','operation_key':'v16-recovery-microvm','worst_case_amount':1,'currency':'USD','reason':'execução após recuperação'})
assert status==201,(status,recovery_reserve)
status,recovery_settle=api('POST',f"/v1/cost-reservations/{recovery_reserve['id']}/settle",{'receipt_key':'v16-recovery-receipt','actual_amount':1,'currency':'USD','reason':'liquidação após recuperação'})
assert status==201,(status,recovery_settle)
project_states=scalar(f"SELECT count(*) FILTER (WHERE plan_state='included') || '|' || count(*) FILTER (WHERE plan_state='plan_limited') || '|' || count(*) FROM projects WHERE workspace_id='{WORKSPACE}' AND installation_id='{INSTALLATION}'")
assert project_states=='3|1|4',project_states
status,recovery_portal=portal_get(portal_token)
assert status==200 and recovery_portal['subscription']['plan_key']=='solo' and recovery_portal['subscription']['amount_minor']==2900,(status,recovery_portal.get('subscription'))
recovery_portal_period=period_row(recovery_portal['periods'],solo_start)
assert recovery_portal_period and recovery_portal_period['period_end']==solo_end and recovery_portal_period['scheduled'] is False and recovery_portal_period['temporal_state']=='current',recovery_portal_period

status,cancel=api('POST','/v1/account/billing-subscription/cancel',{})
assert status==200 and cancel['status']=='cancelled' and cancel['cancel_effective_date']==solo_end,(status,cancel)
assert cancel['cancellation_reversal_available'] is True,cancel
status,cancelled_account=api('GET','/v1/account/plan')
assert status==200 and cancelled_account.get('current') is not None and cancelled_account['current']['period_start']==solo_start,(status,cancelled_account.get('current'))
status,cancel_paid_reserve=api('POST',f'/v1/goals/{GOAL}/cost-reservations',{'operation_kind':'microvm','operation_key':'v16-cancel-paid-microvm','worst_case_amount':1,'currency':'USD','reason':'execução ainda paga após cancelamento normal'})
assert status==201,(status,cancel_paid_reserve)
status,cancel_paid_settle=api('POST',f"/v1/cost-reservations/{cancel_paid_reserve['id']}/settle",{'receipt_key':'v16-cancel-paid-receipt','actual_amount':1,'currency':'USD','reason':'liquidação dentro do período pago'})
assert status==201,(status,cancel_paid_settle)
reversal_counts_before=scalar(f"SELECT (SELECT count(*) FROM billing_subscriptions WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM usage_periods WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM billing_payment_adjustments WHERE workspace_id='{WORKSPACE}')")
status,reversal=api('POST','/v1/account/billing-subscription/reverse-cancellation',{})
assert status==200 and reversal['subscription_status']=='active' and reversal['idempotent_replay'] is False,(status,reversal)
assert reversal['reversed_cancel_effective_date']==solo_end,reversal
reversal_counts_after=scalar(f"SELECT (SELECT count(*) FROM billing_subscriptions WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM usage_periods WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM billing_payment_adjustments WHERE workspace_id='{WORKSPACE}')")
assert reversal_counts_after==reversal_counts_before=='1|2|3|0',(reversal_counts_before,reversal_counts_after)
status,reversed_account=api('GET','/v1/account/plan')
assert status==200 and reversed_account['billing_subscription']['status']=='active' and reversed_account.get('current') is not None,(status,reversed_account.get('billing_subscription'))
status,cancel=api('POST','/v1/account/billing-subscription/cancel',{})
assert status==200 and cancel['status']=='cancelled' and cancel['cancel_effective_date']==solo_end and cancel['idempotent_replay'] is False,(status,cancel)
cancellation_counts=scalar(f"SELECT (SELECT count(*) FROM billing_subscription_cancellation_events WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM billing_subscription_cancellation_reversals WHERE workspace_id='{WORKSPACE}')")
assert cancellation_counts=='2|1',cancellation_counts

cancel_clock=advance_clock('v16-clock-cancel-effective',solo_end,'V16: atingir a data efetiva do cancelamento')
status,after_end_reserve=api('POST',f'/v1/goals/{GOAL}/cost-reservations',{'operation_kind':'microvm','operation_key':'v16-after-cancel-microvm','worst_case_amount':1,'currency':'USD','reason':'tentativa após a vigência cancelada'})
assert status==403 and after_end_reserve.get('error')=='plan_not_entitled',(status,after_end_reserve)
status,expired_reverse=api('POST','/v1/account/billing-subscription/reverse-cancellation',{})
assert status==409 and expired_reverse.get('error')=='cancellation_reversal_expired',(status,expired_reverse)

commercial_before=scalar(f"SELECT (SELECT count(*) FROM billing_subscriptions WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM usage_periods WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM billing_payment_adjustments WHERE workspace_id='{WORKSPACE}')")
assert commercial_before=='1|2|3|0',commercial_before
raw,refund_signature=refund_event('evt-v16-refund',subscription,solo_start,'re_v16_refund',1000)
status,refund=webhook_post(raw,refund_signature)
assert status==200 and refund['adjustment_created'] is True and refund['commercial_effect']=='adjustment_recorded_without_retroactive_credit',(status,refund)
raw_redelivery,refund_redelivery_signature=refund_event('evt-v16-refund-redelivery',subscription,solo_start,'re_v16_refund',1000)
status,refund_redelivery=webhook_post(raw_redelivery,refund_redelivery_signature)
assert status==200 and refund_redelivery['refund_replay'] is True and refund_redelivery['adjustment_created'] is False,(status,refund_redelivery)
raw_late_renewal,late_renewal_signature=renewal_event('evt-v16-renewal-after-cancel',subscription,solo_end,amount=2900)
status,late_renewal=webhook_post(raw_late_renewal,late_renewal_signature)
assert status==409 and late_renewal.get('error')=='subscription_not_active',(status,late_renewal)
commercial_after=scalar(f"SELECT (SELECT count(*) FROM billing_subscriptions WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM usage_periods WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM usage_entries WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM billing_payment_adjustments WHERE workspace_id='{WORKSPACE}')")
assert commercial_after=='1|2|3|1',commercial_after
adjustment_total=scalar(f"SELECT count(*) || '|' || coalesce(sum(amount_minor),0)::bigint::text FROM billing_payment_adjustments WHERE workspace_id='{WORKSPACE}'")
assert adjustment_total=='1|1000',adjustment_total
overlap_count=scalar(f"WITH p AS (SELECT row_number() OVER () AS rn, * FROM usage_periods WHERE workspace_id='{WORKSPACE}') SELECT count(*) FROM p a JOIN p b ON a.rn < b.rn AND a.provider_subscription_id=b.provider_subscription_id AND a.period_start < b.period_end AND a.period_end > b.period_start")
assert overlap_count=='0',overlap_count
data_preserved=scalar(f"SELECT (SELECT count(*) FROM installations WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM projects WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM goals WHERE workspace_id='{WORKSPACE}') || '|' || (SELECT count(*) FROM commercial_test_clock_events WHERE workspace_id='{WORKSPACE}')")
assert data_preserved=='1|4|1|3',data_preserved

status,final_account=api('GET','/v1/account/plan')
assert status==200,(status,final_account)
assert final_account['billing_subscription']['status']=='cancelled' and final_account['billing_subscription']['cancel_effective_date']==solo_end,final_account.get('billing_subscription')
assert final_account.get('current') is None,final_account.get('current')
assert final_account['reactivation']['required'] is True,final_account.get('reactivation')
assert final_account['billing_subscription']['plan_key']=='solo' and final_account['billing_subscription']['amount_minor']==2900,final_account['billing_subscription']
assert sum(item['amount_minor'] for item in final_account['payment_adjustments'])==1000 and len(final_account['payment_adjustments'])==1,final_account.get('payment_adjustments')
status,final_portal=portal_get(portal_token)
assert status==200,(status,final_portal)
assert final_portal['subscription']['status']=='cancelled' and final_portal['subscription']['cancel_effective_date']==solo_end,final_portal.get('subscription')
assert final_portal['subscription']['plan_key']==final_account['billing_subscription']['plan_key'] and final_portal['subscription']['amount_minor']==final_account['billing_subscription']['amount_minor'],(final_portal['subscription'],final_account['billing_subscription'])
assert sum(item['amount_minor'] for item in final_portal['payment_adjustments'])==1000 and len(final_portal['payment_adjustments'])==1,final_portal.get('payment_adjustments')
portal_period_starts=[row['period_start'] for row in final_portal['periods']]
assert portal_period_starts==[initial_start,solo_start],final_portal['periods']
assert [row['period_end'] for row in final_portal['periods']]==[initial_end,solo_end],final_portal['periods']
assert [row['temporal_state'] for row in final_portal['periods']]==['expired','expired'],final_portal['periods']

result={
 'schema':'f34-v16-commercial-journey-backend-v1',
 'database':'postgresql-real',
 'result':'passed',
 'midcycle_clock':midclock['effective_date'],
 'midcycle_account_plan':mid_account['current']['plan_key'],
 'midcycle_portal_period_matches':mid_portal_period['period_start']==initial_start and mid_portal_period['period_end']==initial_end and mid_portal_period['scheduled'] is False and mid_portal_period['temporal_state']=='current',
 'downgrade_requires_selection':needs_selection['error'],
 'downgrade_selection_counts':[needs_selection['included_projects'],needs_selection['target_active_projects']],
 'downgrade_effective_period_start':downgrade['effective_period_start'],
 'payment_failure_status':failure['subscription_status'],
 'recovery_status':recovery['subscription_status'],
 'recovery_plan_change_applied':recovery['plan_change_applied'],
 'project_states_after_downgrade':project_states,
 'cancel_effective_date':cancel['cancel_effective_date'],
 'cancellation_reversal_status':reversal['subscription_status'],
 'cancellation_event_reversal_counts':cancellation_counts,
 'commercial_counts_around_reversal':[reversal_counts_before,reversal_counts_after],
 'expired_reversal_error':expired_reverse['error'],
 'after_end_reserve_error':after_end_reserve['error'],
 'refund_effect':refund['commercial_effect'],
 'refund_redelivery_replay':refund_redelivery['refund_replay'],
 'late_renewal_error':late_renewal['error'],
 'commercial_counts_before_refund':commercial_before,
 'commercial_counts_after_refund':commercial_after,
 'adjustment_total':adjustment_total,
 'overlap_count':overlap_count,
 'data_preserved_counts':data_preserved,
 'portal_matches_account':final_portal['subscription']['status']==final_account['billing_subscription']['status'] and final_portal['subscription']['cancel_effective_date']==final_account['billing_subscription']['cancel_effective_date'] and sum(item['amount_minor'] for item in final_portal['payment_adjustments'])==sum(item['amount_minor'] for item in final_account['payment_adjustments']),
 'final_account_current_absent':final_account.get('current') is None,
 'reactivation_required_after_effective_cancel':final_account['reactivation']['required'] is True,
 'final_portal_temporal_states':[row['temporal_state'] for row in final_portal['periods']],
 'portal_periods':final_portal['periods'],
 'clock_events':int(data_preserved.split('|')[3]),
 'no_duplicate_charge_or_retroactive_balance':commercial_after=='1|2|3|1' and adjustment_total=='1|1000' and overlap_count=='0',
 'no_silent_project_removal':project_states=='3|1|4',
}
with open('docs/evidence/f34/v16-commercial-journey-backend.json','w') as target:
    json.dump(result,target,indent=2,ensure_ascii=False)
    target.write('\n')
with open('/tmp/fio-v16-browser-env.json','w') as target:
    json.dump({
        'session':SESSION,
        'csrf':CSRF,
        'portal_token':portal_token,
        'initial_start':initial_start,
        'initial_end':initial_end,
        'solo_start':solo_start,
        'solo_end':solo_end,
        'cancel_effective_date':solo_end,
        'refund_amount_minor':1000,
    },target)
print(json.dumps(result,ensure_ascii=False))
PY

node scripts/test_v16_commercial_browser.js

echo "jornada comercial V16 validada"
