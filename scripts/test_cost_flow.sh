#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_cost_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_cost_test;
CREATE DATABASE fio_cost_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4104
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_cost_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_cost_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
FIO_DEFAULT_WORKSPACE_COST_LIMIT=100 \
target/debug/fio-server >/tmp/fio-cost-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-cost-flow.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-cost-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-cost-headers -o /dev/null "$base/v1/auth/github/start"
  local location cookie
  location=$(extract_header location)
  cookie=$(extract_header set-cookie)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  cookie_state=$(printf '%s' "$cookie" | sed -n 's/fio_auth_state=\([^;]*\).*/\1/p')
  curl -sS -D /tmp/fio-cost-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$cookie_state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-cost-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-cost-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}
json_field() { python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1" < /tmp/fio-cost-body; }

login test-github-user
owner_session="$session_cookie"
owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-cost-body -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field workspace_id)
user=$(json_field user_id)
project=bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb
installation=aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_cost_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-custos', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$workspace', '$project', '$installation', 'repo-custos', 'octo-org/custos', 'ready', 'active');
-- Fixture comercial sintética para o teste de custos; não é ativação de trial por convite.
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('$workspace', CURRENT_DATE, (CURRENT_DATE + 7)::date, 100, 'USD');
COMMIT;
SQL

COST_BASE="$base" COST_SESSION="$owner_session" COST_CSRF="$owner_csrf" COST_PROJECT="$project" COST_WORKSPACE="$workspace" COST_USER="$user" python3 - <<'PY'
import http.client, json, os
from concurrent.futures import ThreadPoolExecutor

hostport=os.environ['COST_BASE'].removeprefix('http://')
session=os.environ['COST_SESSION']; csrf=os.environ['COST_CSRF']; project=os.environ['COST_PROJECT']
cookies=f'fio_session={session}; fio_csrf={csrf}'

def req(method,path,payload=None,auth=True,csrf_token=True):
    conn=http.client.HTTPConnection(hostport, timeout=10)
    body=None if payload is None else json.dumps(payload)
    headers={'content-type':'application/json'}
    if auth: headers['cookie']=cookies
    if csrf_token: headers['x-fio-csrf']=csrf
    conn.request(method,path,body=body,headers=headers)
    response=conn.getresponse()
    data=response.read().decode()
    conn.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

def expect(actual,wanted,label):
    if actual != wanted: raise SystemExit(f'{label}: esperado {wanted}, observado {actual}')

create={
 'idempotency_key':'cost-goal-create','title':'Operar correção com orçamento','action':'executar dentro do teto',
 'success_condition':'uso liquidado sem exceder 100','project_id':project,'priority':20,'budget_amount':100,
 'budget_currency':'USD','wait_condition':{'type':'deadline','deadline_unix':4102444800},
 'criteria':[{'key':'c1','description':'custo rastreável','expected_proof':{'kind':'ledger'},'review_policy':'required','source_versions':{'sdd':'1'}}]
}
status,goal=req('POST','/v1/goals',create); expect(status,201,'criar objetivo')
goal_id=goal['id']
open('/tmp/fio-cost-goal-id','w').write(goal_id)

invalid={'operation_kind':'microvm','operation_key':'invalid-zero','worst_case_amount':0,'currency':'USD'}
status,body=req('POST',f'/v1/goals/{goal_id}/cost-reservations',invalid); expect(status,400,'reserva sem custo calculável')
status,body=req('POST',f'/v1/goals/{goal_id}/cost-reservations',invalid,csrf_token=False); expect(status,403,'reserva sem CSRF')
status,body=req('GET',f'/v1/goals/{goal_id}/costs',csrf_token=False); expect(status,200,'consulta inicial')
expect(body['goal']['available'],100,'disponível inicial')

def reserve(i):
    payload={'operation_kind':'microvm','operation_key':f'boot-{i}','worst_case_amount':30,'currency':'USD','reason':'disputa de saldo'}
    return i,req('POST',f'/v1/goals/{goal_id}/cost-reservations',payload)

with ThreadPoolExecutor(max_workers=10) as pool:
    results=list(pool.map(reserve,range(10)))
created=[(i,body) for i,(status,body) in results if status==201]
conflicts=[status for i,(status,body) in results if status==409]
expect(len(created),3,'autorizações na disputa')
expect(len(conflicts),7,'recusas na disputa')
first_index,first=created[0]
first_id=first['id']

repeat_payload={'operation_kind':'microvm','operation_key':f'boot-{first_index}','worst_case_amount':30,'currency':'USD','reason':'disputa de saldo'}
status,repeat=req('POST',f'/v1/goals/{goal_id}/cost-reservations',repeat_payload); expect(status,200,'repetição da mesma reserva')
expect(repeat['id'],first_id,'idempotência da reserva')
changed=dict(repeat_payload); changed['worst_case_amount']=31
status,body=req('POST',f'/v1/goals/{goal_id}/cost-reservations',changed); expect(status,409,'mesma chave com custo diferente')

status,summary=req('GET',f'/v1/goals/{goal_id}/costs',csrf_token=False); expect(status,200,'resumo após disputa')
expect(summary['goal']['reserved'],90,'reservado após disputa')
expect(summary['goal']['available'],10,'disponível após disputa')

settle={'receipt_key':'receipt-boot-a','actual_amount':25,'currency':'USD','reason':'microVM medida'}
status,entry=req('POST',f'/v1/cost-reservations/{first_id}/settle',settle); expect(status,201,'liquidação')
entry_id=entry['id']; expect(entry['amount'],25,'valor liquidado')
status,replayed=req('POST',f'/v1/cost-reservations/{first_id}/settle',settle); expect(status,200,'liquidação repetida')
expect(replayed['id'],entry_id,'recibo repetido não duplica')
wrong=dict(settle); wrong['actual_amount']=26
status,body=req('POST',f'/v1/cost-reservations/{first_id}/settle',wrong); expect(status,409,'mesmo recibo com valor divergente')
over={'receipt_key':'receipt-over','actual_amount':31,'currency':'USD'}
status,body=req('POST',f'/v1/cost-reservations/{first_id}/settle',over); expect(status,409,'liquidação depois de fechada')

second_index,second=created[1]
second_id=second['id']
status,uncertain=req('POST',f'/v1/cost-reservations/{second_id}/uncertain',{'reason':'timeout após possível envio'}); expect(status,200,'marcar incerto')
expect(uncertain['state'],'uncertain','estado incerto')
status,body=req('POST',f'/v1/cost-reservations/{second_id}/release',{'reason':'não consultei provedor'}); expect(status,409,'timeout não libera incerto')
late={'receipt_key':'receipt-late','actual_amount':30,'currency':'USD','reason':'recibo tardio reconciliado'}
status,late_entry=req('POST',f'/v1/cost-reservations/{second_id}/settle',late); expect(status,201,'recibo tardio liquida uma vez')

adjust={'receipt_key':'adjust-boot-a-1','amount':5,'currency':'USD','reason':'correção manual de tarifa'}
status,credit=req('POST',f'/v1/usage-entries/{entry_id}/credit-adjustment',adjust); expect(status,201,'ajuste compensatório')
expect(credit['entry_kind'],'credit_adjustment','tipo do ajuste')
status,credit_repeat=req('POST',f'/v1/usage-entries/{entry_id}/credit-adjustment',adjust); expect(status,200,'ajuste repetido')
expect(credit_repeat['id'],credit['id'],'ajuste repetido não duplica')
too_much=dict(adjust); too_much['receipt_key']='adjust-boot-a-2'; too_much['amount']=21
status,body=req('POST',f'/v1/usage-entries/{entry_id}/credit-adjustment',too_much); expect(status,409,'ajuste acima do débito')

status,summary=req('GET',f'/v1/goals/{goal_id}/costs',csrf_token=False); expect(status,200,'resumo liquidado')
expect(summary['goal']['used'],50,'uso com crédito compensatório')
expect(summary['goal']['reserved'],30,'reserva remanescente')
expect(summary['goal']['available'],20,'disponível com restante devolvido')
expect(summary['period']['workspace_used'],50,'uso do período')

third_index,third=created[2]
third_id=third['id']
external={'operation_kind':'message','operation_key':'external-covered-1','worst_case_amount':20,'currency':'USD','covered_externally':True,'reason':'conta externa do cliente'}
status,covered=req('POST',f'/v1/goals/{goal_id}/cost-reservations',external); expect(status,201,'reserva coberta externamente')
expect(covered['covered_externally'],True,'marcação externa')
status,summary=req('GET',f'/v1/goals/{goal_id}/costs',csrf_token=False); expect(status,200,'resumo externo')
expect(summary['goal']['reserved'],30,'cobertura externa não debita objetivo')
expect(summary['period']['external_reserved_not_debited'],20,'custo externo visível')

import subprocess
sql=f"SELECT set_config('app.workspace_id', '{os.environ["COST_WORKSPACE"]}', false); UPDATE usage_periods SET limit_amount=80 WHERE workspace_id='{os.environ["COST_WORKSPACE"]}'"
subprocess.run(['psql','-h','127.0.0.1','-U','fio_app','-d','fio_cost_test','-c',sql],env={'PGPASSWORD':'fio_app'},check=True,stdout=subprocess.DEVNULL)
new_internal={'operation_kind':'media','operation_key':'media-1','worst_case_amount':1,'currency':'USD'}
status,body=req('POST',f'/v1/goals/{goal_id}/cost-reservations',new_internal); expect(status,409,'bloqueio pelo limite do espaço')
expect(body.get('error'),'insufficient_workspace_limit','motivo do bloqueio do espaço')

release={'reason':'provedor confirmou ausência do efeito'}
status,released=req('POST',f'/v1/cost-reservations/{third_id}/release',release); expect(status,200,'liberação confirmada')
expect(released['state'],'released','estado liberado')
status,summary=req('GET',f'/v1/goals/{goal_id}/costs',csrf_token=False); expect(status,200,'resumo após liberação')
expect(summary['goal']['reserved'],0,'reserva liberada some do bloqueio interno')

# Um timeout de um ciclo anterior liquidado tardiamente permanece no ciclo original.
old_reservation='dddddddd-dddd-dddd-dddd-dddddddddddd'
workspace=os.environ['COST_WORKSPACE']; user=os.environ['COST_USER']
sql=f"""
SELECT set_config('app.workspace_id', '{workspace}', false);
SELECT set_config('app.user_id', '{user}', false);
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('{workspace}', (date_trunc('month', now())::date - interval '1 month')::date, date_trunc('month', now())::date, 10000, 'USD')
ON CONFLICT DO NOTHING;
INSERT INTO cost_reservations (workspace_id, id, goal_id, period_start, operation_kind, operation_key, worst_case_amount, currency, state, reason, created_by_user_id)
VALUES ('{workspace}', '{old_reservation}', '{goal_id}', (date_trunc('month', now())::date - interval '1 month')::date, 'microvm', 'old-timeout', 30, 'USD', 'uncertain', 'timeout no ciclo anterior', '{user}');
"""
subprocess.run(['psql','-h','127.0.0.1','-U','fio_app','-d','fio_cost_test','-v','ON_ERROR_STOP=1','-c',sql],env={'PGPASSWORD':'fio_app'},check=True,stdout=subprocess.DEVNULL)
old_late={'receipt_key':'receipt-old-late','actual_amount':30,'currency':'USD','reason':'recibo tardio do ciclo anterior'}
status,old_entry=req('POST',f'/v1/cost-reservations/{old_reservation}/settle',old_late); expect(status,201,'liquidação tardia do ciclo anterior')
status,summary=req('GET',f'/v1/goals/{goal_id}/costs',csrf_token=False); expect(status,200,'resumo após virada de ciclo')
expect(summary['period']['workspace_used'],50,'ciclo atual não recebe custo antigo')
expect(summary['goal']['used'],80,'objetivo acumula liquidação no ciclo original')

# Repetições concorrentes do mesmo recibo também convergem para um único lançamento.
concurrent_reserve={'operation_kind':'paid_review','operation_key':'review-concurrent','worst_case_amount':10,'currency':'USD'}
status,concurrent_reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',concurrent_reserve); expect(status,201,'reserva para recibo concorrente')
concurrent_receipt={'receipt_key':'receipt-concurrent','actual_amount':10,'currency':'USD'}
def settle_same(_):
    return req('POST',f"/v1/cost-reservations/{concurrent_reservation['id']}/settle",concurrent_receipt)
with ThreadPoolExecutor(max_workers=5) as pool:
    settle_results=list(pool.map(settle_same,range(5)))
settle_statuses=sorted(status for status,body in settle_results)
expect(settle_statuses,[200,200,200,200,201],'recibos concorrentes convergem')
expect(len({body['id'] for status,body in settle_results}),1,'um único lançamento concorrente')

pause={'idempotency_key':'cost-pause','expected_version':1,'reason':'pausar novas despesas'}
status,paused=req('POST',f'/v1/goals/{goal_id}/pause',pause); expect(status,200,'pausar objetivo')
status,body=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'transcription','operation_key':'audio-1','worst_case_amount':1,'currency':'USD'}); expect(status,409,'nova despesa em objetivo pausado')
status,summary=req('GET',f'/v1/goals/{goal_id}/costs',csrf_token=False); expect(status,200,'consulta continua em pausa')
print(json.dumps({'goal_id':goal_id,'entry_id':entry_id,'created':len(created),'conflicts':len(conflicts)}))
PY

goal_id=$(cat /tmp/fio-cost-goal-id)
entries_count=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_cost_test -tA \
  -c "SELECT set_config('app.workspace_id', '$workspace', false); SELECT count(*) FROM usage_entries" | tail -1 | tr -d '[:space:]')
[[ "$entries_count" == "5" ]]
reservations_count=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_cost_test -tA \
  -c "SELECT set_config('app.workspace_id', '$workspace', false); SELECT count(*) FROM cost_reservations" | tail -1 | tr -d '[:space:]')
[[ "$reservations_count" == "6" ]]

if PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_cost_test \
  -c "SELECT set_config('app.workspace_id', '$workspace', false); UPDATE usage_entries SET amount = amount + 1" >/dev/null 2>/tmp/fio-cost-immutable.err; then
  echo "usage_entries permitiu mutação" >&2
  exit 1
fi
grep -qi "imut" /tmp/fio-cost-immutable.err

login test-github-user-other
curl -sS -o /tmp/fio-cost-body -H "Cookie: fio_session=$session_cookie" "$base/v1/auth/session"
other_workspace=$(json_field workspace_id)
other_user=$(json_field user_id)
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_cost_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$other_workspace', true), set_config('app.user_id', '$other_user', true);
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('$other_workspace', CURRENT_DATE, (CURRENT_DATE + 7)::date, 100, 'USD');
COMMIT;
SQL
other_status=$(curl -sS -o /tmp/fio-cost-body -w '%{http_code}' \
  -H "Cookie: fio_session=$session_cookie" \
  "$base/v1/goals/$goal_id/costs")
[[ "$other_status" == "404" ]]
reserve_status=$(curl -sS -o /tmp/fio-cost-body -w '%{http_code}' -X POST \
  -H "Cookie: fio_session=$session_cookie; fio_csrf=$csrf_cookie" \
  -H "x-fio-csrf: $csrf_cookie" -H 'content-type: application/json' \
  --data '{"operation_kind":"other","operation_key":"cross","worst_case_amount":1,"currency":"USD"}' \
  "$base/v1/goals/$goal_id/cost-reservations")
[[ "$reserve_status" == "404" ]]

echo 'fluxo de custos validado: disputa 10x30/100 com três autorizações, liquidação única, recibo tardio, incerteza, ajuste imutável, cobertura externa, limite do espaço, pausa e isolamento'
