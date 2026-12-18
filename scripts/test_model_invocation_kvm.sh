#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  echo "KVM indisponível; prova real bloqueada sem fallback ao host" >&2
  exit 2
fi
if [[ "$(id -u)" -ne 0 ]] && ! sudo -n true 2>/dev/null; then
  echo "a prova com jailer exige sudo não interativo ou root" >&2
  exit 2
fi
./scripts/dev_postgres.sh >/dev/null
mkdir -p ops/firecracker
./scripts/fetch_firecracker_assets.sh >/dev/null
./scripts/prepare_agent_rootfs.sh >/dev/null
: > ops/firecracker/empty-package.bin
cargo build -q -p fio-server -p fio-orchestrator
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_model_kvm_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_model_kvm_test;
CREATE DATABASE fio_model_kvm_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4113
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_model_kvm_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_model_kvm_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
target/debug/fio-server >/tmp/fio-model-kvm-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; sudo rm -rf ops/jailer-model-ledger ops/jailer-admission-a ops/jailer-admission-b 2>/dev/null || true; }
trap cleanup EXIT
for attempt in $(seq 1 140); do
  if curl -fsS "$base/health/ready" >/dev/null 2>&1 && grep -q 'migrações aplicadas' /tmp/fio-model-kvm-flow.log 2>/dev/null; then
    break
  fi
  sleep 0.5
  if [[ "$attempt" == 140 ]]; then cat /tmp/fio-model-kvm-flow.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-model-kvm-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-model-kvm-headers -o /dev/null "$base/v1/auth/github/start"
  local location
  location=$(extract_header location)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  curl -sS -D /tmp/fio-model-kvm-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-model-kvm-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-model-kvm-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}
json_field() { python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1" < /tmp/fio-model-kvm-body; }

login test-github-user
owner_session="$session_cookie"; owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-model-kvm-body -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field workspace_id)
user=$(json_field user_id)
project=12121212-1212-1212-1212-121212121212
installation=34343434-3434-3434-3434-343434343434
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_model_kvm_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-modelo-kvm', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$workspace', '$project', '$installation', 'repo-modelo-kvm', 'octo-org/modelo-kvm', 'ready', 'active');
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('$workspace', CURRENT_DATE, (CURRENT_DATE + 7)::date, 100, 'USD');
COMMIT;
SQL

create_goal() {
  local key="$1" title="$2"
  OWNER_SESSION="$owner_session" OWNER_CSRF="$owner_csrf" PROJECT="$project" KEY="$key" TITLE="$title" python3 - <<'PY'
import http.client,json,os
conn=http.client.HTTPConnection('127.0.0.1:4113')
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
payload={
 'idempotency_key':os.environ['KEY'],'title':os.environ['TITLE'],'action':'analisar antes de agir',
 'success_condition':'plano válido sem execução automática','project_id':os.environ['PROJECT'],'priority':10,'budget_amount':60,
 'budget_currency':'USD','request_text':'Pedido sintético autorizado para planejamento.','expected_outcome':'Plano tipado e custo reconciliado.',
 'request_origin':'manual_paste','sources':[{'key':'pedido','kind':'conversation','version':'v1','origin':'manual_paste','digest':'d'*64,'metadata':{}}],
 'criteria':[{'key':'c1','description':'plano válido','required':True,'expected_proof':{'kind':'check'},'review_policy':'required','source_versions':{'pedido':'v1'}}],
}
conn.request('POST','/v1/goals',body=json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['OWNER_CSRF']})
r=conn.getresponse(); data=r.read().decode()
if r.status != 201: raise SystemExit(f'criar objetivo: {r.status} {data}')
print(json.loads(data)['id'])
PY
}

create_invocation() {
  local goal="$1" key="$2" retry_of="${3:-}"
  OWNER_SESSION="$owner_session" OWNER_CSRF="$owner_csrf" GOAL_ID="$goal" KEY="$key" RETRY_OF="$retry_of" python3 - <<'PY'
import http.client,json,os
conn=http.client.HTTPConnection('127.0.0.1:4113')
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
payload={'idempotency_key':os.environ['KEY'],'selected_model':'modelo-teste-v1'}
if os.environ.get('RETRY_OF'):
 payload['retry_of']=os.environ['RETRY_OF']
path=f"/v1/goals/{os.environ['GOAL_ID']}/model-invocations"
conn.request('POST',path,body=json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['OWNER_CSRF']})
r=conn.getresponse(); data=r.read().decode()
if r.status not in (200,201): raise SystemExit(f'criar invocação: {r.status} {data}')
body=json.loads(data)
print(json.dumps({'id':body['id'],'attempt':body['attempt'],'status':body['status']}))
PY
}

run_worker() {
  local output="$1" behavior="${2:-valid}"
  sudo rm -rf ops/jailer-model-ledger 2>/dev/null || rm -rf ops/jailer-model-ledger
  sudo env \
    DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_model_kvm_test \
    FIO_CONTROL_SECRET=segredo-de-controle-sintetico-com-32bytes \
    FIO_FC_WORKDIR=ops/jailer-model-ledger \
    FIO_TEST_MODEL_BEHAVIOR="$behavior" \
    RUST_LOG=warn \
    target/debug/fio-orchestrator --once >"$output"
}

db_at_workspace() {
  PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_model_kvm_test -Atc \
    "SELECT set_config('app.workspace_id', '$workspace', false); $1" | tail -1
}

goal_id=$(create_goal model-kvm-goal 'Planejar correção isolada')
create_invocation "$goal_id" kvm-inferencia-1 > /tmp/fio-model-kvm-inv1.json
inv1=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-kvm-inv1.json"))["id"])')
run_worker /tmp/fio-model-kvm-worker1.json valid
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-model-kvm-worker1.json'))
assert run['processed'] is True and run['outcome']=='succeeded', run
assert run['destroyed_at']>0
PY
status1=$(db_at_workspace "SELECT status || ':' || COALESCE(estimated_cost_amount::text,'null') || ':' || COALESCE((microvm_id IS NOT NULL)::text,'false') FROM model_invocations WHERE id='$inv1'")
reservation1=$(db_at_workspace "SELECT state FROM cost_reservations WHERE id=(SELECT reservation_id FROM model_invocations WHERE id='$inv1')")
usage1=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
job1=$(db_at_workspace "SELECT state FROM job_queue_index WHERE id=(SELECT job_id FROM model_invocations WHERE id='$inv1')")
digest1=$(db_at_workspace "SELECT length(input_digest) || ':' || length(output_digest) FROM model_invocations WHERE id='$inv1'")
[[ "$status1" == "succeeded:2:true" ]]
[[ "$reservation1" == "settled" ]]
[[ "$usage1" == "1:2" ]]
[[ "$job1" == "done" ]]
[[ "$digest1" == "64:64" ]]
execution1=$(db_at_workspace "SELECT (execution_ms > 0)::text || ':' || COALESCE(execution_credit_amount::text,'null') || ':' || (execution_conversion->>'schema') FROM model_invocations WHERE id='$inv1'")
[[ "$execution1" == "true:1:fio-execution-metering-v1" ]]
model_cost1=$(db_at_workspace "SELECT COALESCE(model_cost_amount::text,'null') FROM model_invocations WHERE id='$inv1'")
[[ "$model_cost1" == "1" ]]
execution_mutation=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_model_kvm_test -v ON_ERROR_STOP=0 -c "SELECT set_config('app.workspace_id', '$workspace', false); UPDATE model_invocations SET execution_ms=0 WHERE id='$inv1'" 2>&1 || true)
[[ "$execution_mutation" == *"medição de execução liquidada é imutável"* ]]
model_mutation=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_model_kvm_test -v ON_ERROR_STOP=0 -c "SELECT set_config('app.workspace_id', '$workspace', false); UPDATE model_invocations SET model_cost_amount=99 WHERE id='$inv1'" 2>&1 || true)
[[ "$model_mutation" == *"custo de modelo liquidado é imutável"* ]]
ledger_reason1=$(db_at_workspace "SELECT reason FROM usage_entries WHERE goal_id='$goal_id' LIMIT 1")
[[ "$ledger_reason1" == *"execução microVM"* ]]

create_invocation "$goal_id" kvm-inferencia-2 > /tmp/fio-model-kvm-inv2.json
inv2=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-kvm-inv2.json"))["id"])')
run_worker /tmp/fio-model-kvm-worker2.json invalid_json
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-model-kvm-worker2.json'))
assert run['processed'] is True and run['outcome']=='uncertain', run
assert run['error_kind'] in ('invalid_plan','execution_error'), run
PY
status2=$(db_at_workspace "SELECT status || ':' || error_kind FROM model_invocations WHERE id='$inv2'")
reservation2=$(db_at_workspace "SELECT state FROM cost_reservations WHERE id=(SELECT reservation_id FROM model_invocations WHERE id='$inv2')")
[[ "$status2" == uncertain:* ]]
[[ "$reservation2" == "uncertain" ]]

create_invocation "$goal_id" kvm-inferencia-3 "$inv2" > /tmp/fio-model-kvm-inv3.json
attempt3=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-kvm-inv3.json"))["attempt"])')
[[ "$attempt3" == "2" ]]
run_worker /tmp/fio-model-kvm-worker3.json valid
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-model-kvm-worker3.json'))
assert run['processed'] is True and run['outcome']=='succeeded', run
PY
usage_final=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
[[ "$usage_final" == "2:4" ]]
prompt_leaks=$(db_at_workspace "SELECT count(*) FROM model_invocations WHERE proposal::text LIKE '%Pedido sintético%' OR COALESCE(error_kind,'') LIKE '%Pedido sintético%'")
[[ "$prompt_leaks" == "0" ]]
microvm1=$(db_at_workspace "SELECT microvm_id FROM model_invocations WHERE id='$inv1'")
microvm3=$(db_at_workspace "SELECT microvm_id FROM model_invocations WHERE id=(SELECT id FROM model_invocations WHERE operation_key='model-inference:kvm-inferencia-3')")
[[ -n "$microvm1" && -n "$microvm3" && "$microvm1" != "$microvm3" ]]

create_invocation "$goal_id" kvm-inferencia-config > /tmp/fio-model-kvm-inv4.json
inv4=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-kvm-inv4.json"))["id"])')
sudo rm -rf ops/jailer-model-ledger 2>/dev/null || rm -rf ops/jailer-model-ledger
sudo env \
  DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_model_kvm_test \
  FIO_CONTROL_SECRET=segredo-de-controle-sintetico-com-32bytes \
  FIO_FC_WORKDIR=ops/jailer-model-ledger \
  FIO_MODEL_ALLOWED_MODELS=modelo-diverso \
  RUST_LOG=warn \
  target/debug/fio-orchestrator --once >/tmp/fio-model-kvm-worker4.json
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-model-kvm-worker4.json'))
assert run['processed'] is True and run['outcome']=='rejected_before_effect', run
assert 'lista autorizada' in run['reason'], run
PY
status4=$(db_at_workspace "SELECT status || ':' || error_kind FROM model_invocations WHERE id='$inv4'")
reservation4=$(db_at_workspace "SELECT state FROM cost_reservations WHERE id=(SELECT reservation_id FROM model_invocations WHERE id='$inv4')")
usage_after_config=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
[[ "$status4" == "failed:authorization_expired" ]]
[[ "$reservation4" == "released" ]]
[[ "$usage_after_config" == "2:4" ]]

create_invocation "$goal_id" kvm-inferencia-expirada > /tmp/fio-model-kvm-inv5.json
inv5=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-kvm-inv5.json"))["id"])')
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_model_kvm_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
UPDATE goals SET version = version + 1 WHERE workspace_id='$workspace' AND id='$goal_id';
COMMIT;
SQL
run_worker /tmp/fio-model-kvm-worker5.json valid
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-model-kvm-worker5.json'))
assert run['processed'] is True and run['outcome']=='rejected_before_effect', run
assert 'autorização expirou' in run['reason'], run
PY
status5=$(db_at_workspace "SELECT status || ':' || error_kind FROM model_invocations WHERE id='$inv5'")
reservation5=$(db_at_workspace "SELECT state FROM cost_reservations WHERE id=(SELECT reservation_id FROM model_invocations WHERE id='$inv5')")
usage_after_expiry=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
[[ "$status5" == "failed:authorization_expired" ]]
[[ "$reservation5" == "released" ]]
[[ "$usage_after_expiry" == "2:4" ]]

create_invocation "$goal_id" kvm-inferencia-sem-kvm > /tmp/fio-model-kvm-inv6.json
inv6=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-kvm-inv6.json"))["id"])')
sudo rm -rf ops/jailer-model-ledger 2>/dev/null || rm -rf ops/jailer-model-ledger
sudo env \
  DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_model_kvm_test \
  FIO_CONTROL_SECRET=segredo-de-controle-sintetico-com-32bytes \
  FIO_FC_WORKDIR=ops/jailer-model-ledger \
  FIO_KVM_PATH=/dev/null \
  RUST_LOG=warn \
  target/debug/fio-orchestrator --once >/tmp/fio-model-kvm-worker6.json
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-model-kvm-worker6.json'))
assert run['processed'] is True and run['outcome']=='failed_before_effect', run
assert run['error_kind']=='executor_unavailable', run
PY
status6=$(db_at_workspace "SELECT status || ':' || error_kind || ':' || COALESCE((microvm_id IS NULL)::text,'true') FROM model_invocations WHERE id='$inv6'")
reservation6=$(db_at_workspace "SELECT state FROM cost_reservations WHERE id=(SELECT reservation_id FROM model_invocations WHERE id='$inv6')")
usage_after_no_kvm=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
[[ "$status6" == "failed:executor_unavailable:true" ]]
[[ "$reservation6" == "released" ]]
[[ "$usage_after_no_kvm" == "2:4" ]]

# Reverificação de assinatura antes da execução: a fila é admitida com acesso ativo,
# mas o worker falha fechado sem microVM/custo quando o contrato vira somente leitura.
create_invocation "$goal_id" kvm-inferencia-plano-leitura > /tmp/fio-model-kvm-inv-plan.json
inv_plan=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-kvm-inv-plan.json"))["id"])')
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_model_kvm_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
UPDATE usage_periods SET access_state='read_only'
WHERE workspace_id='$workspace';
COMMIT;
SQL
run_worker /tmp/fio-model-kvm-worker-plan.json valid
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-model-kvm-worker-plan.json'))
assert run['processed'] is True and run['outcome']=='rejected_before_effect', run
assert 'assinatura sem direito' in run['reason'], run
PY
status_plan=$(db_at_workspace "SELECT status || ':' || error_kind || ':' || COALESCE((microvm_id IS NULL)::text,'true') FROM model_invocations WHERE id='$inv_plan'")
reservation_plan=$(db_at_workspace "SELECT state FROM cost_reservations WHERE id=(SELECT reservation_id FROM model_invocations WHERE id='$inv_plan')")
usage_after_plan=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
[[ "$status_plan" == "failed:authorization_expired:true" ]]
[[ "$reservation_plan" == "released" ]]
[[ "$usage_after_plan" == "2:4" ]]
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_model_kvm_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
UPDATE usage_periods SET access_state='trialing'
WHERE workspace_id='$workspace';
COMMIT;
SQL

# Capacidade do executor: duas invocações concorrentes disputam uma única vaga.
# Uma entra na microVM lenta determinística; a outra volta para a fila antes do efeito,
# sem custo, e só então é processada quando a vaga é liberada.
create_invocation "$goal_id" kvm-inferencia-capacidade-a > /tmp/fio-model-kvm-cap-a.json
cap_a=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-kvm-cap-a.json"))["id"])')
create_invocation "$goal_id" kvm-inferencia-capacidade-b > /tmp/fio-model-kvm-cap-b.json
cap_b=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-kvm-cap-b.json"))["id"])')
usage_before_capacity=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
[[ "$usage_before_capacity" == "2:4" ]]
run_capacity_worker() {
  local output="$1" workdir="$2"
  sudo rm -rf "$workdir" 2>/dev/null || rm -rf "$workdir"
  sudo env     DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_model_kvm_test     FIO_CONTROL_SECRET=segredo-de-controle-sintetico-com-32bytes     FIO_FC_WORKDIR="$workdir"     FIO_EXECUTOR_MAX_CONCURRENT_MICROVMS=1     FIO_TEST_MODEL_BEHAVIOR=delayed     FIO_ORCHESTRATOR_ID="admission-$(basename "$workdir")"     RUST_LOG=warn     target/debug/fio-orchestrator --once >"$output"
}
run_capacity_worker /tmp/fio-model-kvm-capacity-worker-a.json ops/jailer-admission-a &
capacity_pid_a=$!
sleep 0.2
run_capacity_worker /tmp/fio-model-kvm-capacity-worker-b.json ops/jailer-admission-b &
capacity_pid_b=$!
wait "$capacity_pid_a" "$capacity_pid_b"
python3 - <<'PY'
import json
runs=[json.load(open('/tmp/fio-model-kvm-capacity-worker-a.json')),json.load(open('/tmp/fio-model-kvm-capacity-worker-b.json'))]
outcomes=sorted(run.get('outcome') for run in runs)
assert outcomes==['executor_capacity_wait','succeeded'], runs
assert all(run.get('processed') is True for run in runs), runs
PY
cap_pending_after_race=$(db_at_workspace "SELECT count(*) FROM model_invocations WHERE id IN ('$cap_a','$cap_b') AND status='pending'")
cap_done_after_race=$(db_at_workspace "SELECT count(*) FROM model_invocations WHERE id IN ('$cap_a','$cap_b') AND status='succeeded'")
cap_usage_after_race=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
cap_queue_pending=$(db_at_workspace "SELECT count(*) FROM job_queue_index queue JOIN model_invocations mi ON mi.workspace_id=queue.workspace_id AND mi.job_id=queue.id WHERE mi.id IN ('$cap_a','$cap_b') AND queue.state='pending'")
[[ "$cap_pending_after_race" == "1" ]]
[[ "$cap_done_after_race" == "1" ]]
[[ "$cap_usage_after_race" == "3:6" ]]
[[ "$cap_queue_pending" == "1" ]]
run_capacity_worker /tmp/fio-model-kvm-capacity-worker-final.json ops/jailer-admission-a
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-model-kvm-capacity-worker-final.json'))
assert run['processed'] is True and run['outcome']=='succeeded', run
PY
cap_final_pending=$(db_at_workspace "SELECT count(*) FROM model_invocations WHERE id IN ('$cap_a','$cap_b') AND status='pending'")
cap_final_done=$(db_at_workspace "SELECT count(*) FROM model_invocations WHERE id IN ('$cap_a','$cap_b') AND status='succeeded'")
cap_final_usage=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
cap_final_reservations=$(db_at_workspace "SELECT count(*) FROM cost_reservations WHERE id IN ((SELECT reservation_id FROM model_invocations WHERE id='$cap_a'),(SELECT reservation_id FROM model_invocations WHERE id='$cap_b')) AND state='settled'")
[[ "$cap_final_pending" == "0" ]]
[[ "$cap_final_done" == "2" ]]
[[ "$cap_final_usage" == "4:8" ]]
[[ "$cap_final_reservations" == "2" ]]

# Simultaneidade comercial: com duas vagas técnicas livres, o plano trial mantém apenas
# uma execução running. A segunda volta à fila sem custo e é processada depois.
create_invocation "$goal_id" kvm-inferencia-plano-cap-a > /tmp/fio-model-kvm-plan-cap-a.json
plan_cap_a=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-kvm-plan-cap-a.json"))["id"])')
create_invocation "$goal_id" kvm-inferencia-plano-cap-b > /tmp/fio-model-kvm-plan-cap-b.json
plan_cap_b=$(python3 -c 'import json; print(json.load(open("/tmp/fio-model-kvm-plan-cap-b.json"))["id"])')
run_plan_capacity_worker() {
  local output="$1" workdir="$2"
  sudo rm -rf "$workdir" 2>/dev/null || rm -rf "$workdir"
  sudo env     DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_model_kvm_test     FIO_CONTROL_SECRET=segredo-de-controle-sintetico-com-32bytes     FIO_FC_WORKDIR="$workdir"     FIO_EXECUTOR_MAX_CONCURRENT_MICROVMS=2     FIO_TEST_MODEL_BEHAVIOR=delayed     FIO_ORCHESTRATOR_ID="plan-admission-$(basename "$workdir")"     RUST_LOG=warn     target/debug/fio-orchestrator --once >"$output"
}
run_plan_capacity_worker /tmp/fio-model-kvm-plan-capacity-worker-a.json ops/jailer-plan-admission-a &
plan_capacity_pid_a=$!
sleep 0.2
run_plan_capacity_worker /tmp/fio-model-kvm-plan-capacity-worker-b.json ops/jailer-plan-admission-b &
plan_capacity_pid_b=$!
wait "$plan_capacity_pid_a" "$plan_capacity_pid_b"
python3 - <<'PY'
import json
runs=[json.load(open('/tmp/fio-model-kvm-plan-capacity-worker-a.json')),json.load(open('/tmp/fio-model-kvm-plan-capacity-worker-b.json'))]
outcomes=sorted(run.get('outcome') for run in runs)
assert outcomes==['plan_capacity_wait','succeeded'], runs
assert all(run.get('processed') is True for run in runs), runs
PY
plan_cap_pending=$(db_at_workspace "SELECT count(*) FROM model_invocations WHERE id IN ('$plan_cap_a','$plan_cap_b') AND status='pending'")
plan_cap_done=$(db_at_workspace "SELECT count(*) FROM model_invocations WHERE id IN ('$plan_cap_a','$plan_cap_b') AND status='succeeded'")
plan_cap_usage=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
plan_wait_transitions=$(db_at_workspace "SELECT count(*) FROM work_transitions WHERE reason='simultaneidade do plano temporariamente ocupada'")
[[ "$plan_cap_pending" == "1" ]]
[[ "$plan_cap_done" == "1" ]]
[[ "$plan_cap_usage" == "5:10" ]]
[[ "$plan_wait_transitions" == "1" ]]
run_plan_capacity_worker /tmp/fio-model-kvm-plan-capacity-worker-final.json ops/jailer-plan-admission-a
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-model-kvm-plan-capacity-worker-final.json'))
assert run['processed'] is True and run['outcome']=='succeeded', run
PY
plan_cap_final_pending=$(db_at_workspace "SELECT count(*) FROM model_invocations WHERE id IN ('$plan_cap_a','$plan_cap_b') AND status='pending'")
plan_cap_final_done=$(db_at_workspace "SELECT count(*) FROM model_invocations WHERE id IN ('$plan_cap_a','$plan_cap_b') AND status='succeeded'")
plan_cap_final_usage=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
[[ "$plan_cap_final_pending" == "0" ]]
[[ "$plan_cap_final_done" == "2" ]]
[[ "$plan_cap_final_usage" == "6:12" ]]

echo "sucesso: $status1 · reserva $reservation1 · uso $usage1 · fila $job1"
echo "falha controlada: $status2 · reserva $reservation2 · nova tentativa autorizada attempt=$attempt3"
echo "inferência KVM validada: fila durável, microVM descartada, recibo sanitizado, custo liquidado uma vez, incerteza preservada, retry autorizado, microVMs distintas, admission control com reenfileiramento antes do efeito, expiração de configuração e expiração por mudança do objetivo, reverificação de assinatura, simultaneidade do plano com reenfileiramento e recusa sem KVM"
