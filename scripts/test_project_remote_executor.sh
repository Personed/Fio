#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
if [[ ! -r /dev/kvm || ! -w /dev/kvm ]]; then
  echo "KVM indisponível; prova real bloqueada sem fallback ao host" >&2
  exit 2
fi
./scripts/dev_postgres.sh >/dev/null
mkdir -p ops/firecracker
if [[ ! -f ops/firecracker/project-runtime.squashfs ]] \
  || ! python3 -c 'import json,sys; json.load(open(sys.argv[1]))' ops/firecracker/project-runtime.squashfs.runtime-manifest.json 2>/dev/null; then
  ./scripts/fetch_firecracker_assets.sh >/dev/null
  ./scripts/prepare_project_runtime_rootfs.sh >/dev/null
fi
cargo build -q -p fio-server -p fio-orchestrator
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_project_remote_executor_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_project_remote_executor_test;
CREATE DATABASE fio_project_remote_executor_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4139
base="http://${bind}"
bridge_bind=127.0.0.1:4141
bridge="http://${bridge_bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_project_remote_executor_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_project_remote_executor_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
target/debug/fio-server >/tmp/fio-remote-executor-server.log 2>&1 &
server_pid=$!
bridge_pid=""
cleanup() {
  kill "$server_pid" ${bridge_pid:+$bridge_pid} >/dev/null 2>&1 || true
  sudo rm -rf ops/jailer-project-remote ops/jailer-project-capacity 2>/dev/null || true
}
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-remote-executor-server.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-remote-exec-headers | sed -n "s/^$1: //p" | head -1; }
curl -sS -D /tmp/fio-remote-exec-headers -o /dev/null "$base/v1/auth/github/start"
location=$(extract_header location)
cookie=$(extract_header set-cookie)
state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
cookie_state=$(printf '%s' "$cookie" | sed -n 's/fio_auth_state=\([^;]*\).*/\1/p')
curl -sS -D /tmp/fio-remote-exec-headers -o /dev/null \
  -H "Cookie: fio_auth_state=$cookie_state" \
  "$base/v1/auth/github/callback?code=test-github-user&state=$state"
owner_session=$(tr -d '\r' < /tmp/fio-remote-exec-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
owner_csrf=$(tr -d '\r' < /tmp/fio-remote-exec-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
curl -sS -o /tmp/fio-remote-exec-session -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(python3 -c 'import json; print(json.load(open("/tmp/fio-remote-exec-session"))["workspace_id"])')
user=$(python3 -c 'import json; print(json.load(open("/tmp/fio-remote-exec-session"))["user_id"])')
project=91919191-9191-9191-9191-919191919191
installation=92929292-9292-9292-9292-929292929292
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_project_remote_executor_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-execucao-remota', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$workspace', '$project', '$installation', 'repo-execucao-remota', 'octo-org/execucao-remota', 'ready', 'active');
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('$workspace', CURRENT_DATE, (CURRENT_DATE + 7)::date, 100, 'USD');
COMMIT;
SQL

export EXEC_BASE="$base" EXEC_SESSION="$owner_session" EXEC_CSRF="$owner_csrf" EXEC_PROJECT="$project"
python3 - <<'PY' >/tmp/fio-project-remote-executions.json
import base64,http.client,io,json,os,tarfile
hostport=os.environ['EXEC_BASE'].removeprefix('http://')
session=os.environ['EXEC_SESSION']; csrf=os.environ['EXEC_CSRF']; project=os.environ['EXEC_PROJECT']
cookies=f'fio_session={session}; fio_csrf={csrf}'

def req(method,path,payload=None):
    conn=http.client.HTTPConnection(hostport,timeout=15)
    body=None if payload is None else json.dumps(payload)
    conn.request(method,path,body=body,headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':csrf})
    response=conn.getresponse(); data=response.read().decode(); conn.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

def package(script):
    stream=io.BytesIO()
    with tarfile.open(fileobj=stream,mode='w',format=tarfile.USTAR_FORMAT) as tar:
        content=script.encode()
        info=tarfile.TarInfo('test.js'); info.size=len(content); info.mode=0o644
        tar.addfile(info,io.BytesIO(content))
    return {
      'format':'node22_script','entry_name':'test.js','command_args':[],
      'commands':[{'entry_name':'test.js','command_args':[]}],
      'dependencies':[{'name':'node','version':'22.12.0','source':'project_runtime_rootfs'}],
      'content_base64':base64.b64encode(stream.getvalue()).decode(),
    }

success_script=r'''
const fs = require('fs');
fs.mkdirSync('/work/out', { recursive: true });
fs.writeFileSync('/work/out/result.json', JSON.stringify({ remote: true, ok: true }));
console.log('remote-ok');
'''
cancel_script=r'''
console.log('remote-cancel-start');
setTimeout(() => { console.log('remote-cancel-finished'); }, 6000);
'''

goal_payload={
 'idempotency_key':'execucao-remota-goal','title':'Executar projeto por nó remoto','action':'validar separação controle/executor',
 'success_condition':'microVM executada sem banco direto no nó','project_id':project,'priority':10,'budget_amount':20,
 'budget_currency':'USD','request_text':'Pacote sintético autorizado.','expected_outcome':'Execução remota com reconciliação central.',
 'request_origin':'manual_paste','sources':[{'key':'pedido','kind':'conversation','version':'v1','origin':'manual_paste','digest':'e'*64,'metadata':{}}],
 'criteria':[{'key':'c1','description':'execução remota validada','required':True,'expected_proof':{'kind':'check'},'review_policy':'required','source_versions':{'pedido':'v1'}}],
}
status,goal=req('POST','/v1/goals',goal_payload)
assert status==201,(status,goal)
goal_id=goal['id']
created={}
for suffix,script in (('success',success_script),('cancel',cancel_script)):
    key='project-remote-'+suffix
    status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'microvm','operation_key':key,'worst_case_amount':1,'currency':'USD','reason':'execução remota autorizada'})
    assert status==201,(status,reservation)
    status,grant=req('POST','/v1/tool-grants',{'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800})
    assert status==201,(status,grant)
    payload={'idempotency_key':key,'tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
      'reservation_key':key,'reason':'validar executor remoto','arguments':{'kind':'node_test','criterion_key':'c1'},'package':package(script)}
    status,execution=req('POST','/v1/tool-executions',payload)
    assert status==201 and execution['status']=='queued',(status,execution)
    created[suffix]=execution['id']
created['goal_id']=goal_id
print(json.dumps(created))
PY
success_execution=$(python3 -c 'import json; print(json.load(open("/tmp/fio-project-remote-executions.json"))["success"])')
cancel_execution=$(python3 -c 'import json; print(json.load(open("/tmp/fio-project-remote-executions.json"))["cancel"])')
goal_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-project-remote-executions.json"))["goal_id"])')

db_at_workspace() {
  PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_project_remote_executor_test -Atc \
    "SELECT set_config('app.workspace_id', '$workspace', false); $1" | tail -1
}
queued_count=$(db_at_workspace "SELECT count(*) FROM job_queue_index WHERE kind='project.test_run' AND state='pending'")
usage_before=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
[[ "$queued_count" == "2" ]]
[[ "$usage_before" == "0:0" ]]

DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_project_remote_executor_test \
FIO_CONTROL_SECRET=segredo-de-controle-sintetico-com-32bytes \
FIO_EXECUTOR_CHANNEL_SECRET=segredo-do-canal-executor-com-32bytes \
FIO_EXECUTOR_CONTROL_BIND="$bridge_bind" \
RUST_LOG=warn \
target/debug/fio-orchestrator --control-bridge >/tmp/fio-remote-control-bridge.log 2>&1 &
bridge_pid=$!
for attempt in $(seq 1 60); do
  probe=$(curl -sS -o /dev/null -w '%{http_code}' "$bridge/internal/executor/project/heartbeat" 2>/dev/null || true)
  [[ "$probe" != "000" ]] && break
  sleep 0.2
  if [[ "$attempt" == 60 ]]; then cat /tmp/fio-remote-control-bridge.log >&2; exit 1; fi
done
unauthorized_status=$(curl -sS -o /tmp/fio-remote-unauthorized.json -w '%{http_code}' -X POST \
  -H 'content-type: application/json' --data '{"node_id":"remote-node-a"}' \
  "$bridge/internal/executor/project/claim")
[[ "$unauthorized_status" == "401" ]]

run_remote_worker() {
  sudo env -u FIO_CONTROL_SECRET \
    DATABASE_URL=postgres://fio_app:senha-invalida@127.0.0.1:1/banco-inacessivel \
    FIO_EXECUTOR_CHANNEL_SECRET=segredo-do-canal-executor-com-32bytes \
    FIO_EXECUTOR_CONTROL_URL="$bridge" \
    FIO_EXECUTOR_NODE_ID=remote-node-a \
    FIO_EXECUTOR_TEST_COMPLETION_REPLAY=true \
    FIO_FC_WORKDIR="${FIO_FC_WORKDIR:-ops/jailer-project-remote}" \
    RUST_LOG=warn \
    target/debug/fio-orchestrator --remote-project-once
}

run_remote_worker >/tmp/fio-project-remote-worker-success.json
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-project-remote-worker-success.json'))
assert run['processed'] is True and run['outcome']=='completed',run
assert run['accepted'] is True and run['exit_code']==0 and run['timed_out'] is False,run
assert run['completion_replay_outcome']=='already_reconciled',run
assert run['database_url_used'] is False and run['destroyed_at']>0,run
PY

success_state=$(db_at_workspace "SELECT status || ':' || (result->>'charge_amount') FROM tool_executions WHERE id='$success_execution'")
reservation_success=$(db_at_workspace "SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='project-remote-success'")
lease_count=$(db_at_workspace "SELECT count(*) FROM executor_project_leases WHERE execution_id='$success_execution'")
node_inventory=$(db_at_workspace "SELECT contract_version || ':' || slots || ':' || (kernel_digest ~ '^[0-9a-f]{64}$') || ':' || (project_rootfs_digest ~ '^[0-9a-f]{64}$') FROM executor_nodes WHERE node_id='remote-node-a'")
[[ "$success_state" == "completed:1" ]]
[[ "$reservation_success" == "settled" ]]
[[ "$lease_count" == "1" ]]
[[ "$node_inventory" == "3:1:true:true" ]]
for attempt in $(seq 1 40); do
  artifact_state=$(db_at_workspace "SELECT (SELECT count(*) FROM project_execution_artifact_staging WHERE execution_id='$success_execution' AND state='pending_import') || ':' || (SELECT count(*) FROM job_queue_index WHERE kind='project_artifact_import' AND state='done')")
  [[ "$artifact_state" == "0:1" ]] && break
  sleep 0.25
  if [[ "$attempt" == 40 ]]; then echo "importação remota de artefato não concluiu: $artifact_state" >&2; exit 1; fi
done
artifact_result=$(db_at_workspace "SELECT result->'artifact_import'->>'state' FROM tool_executions WHERE id='$success_execution'")
[[ "$artifact_result" == "completed" ]]
rls_leases_without_context=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_project_remote_executor_test -Atc "SELECT count(*) FROM executor_project_leases")
[[ "$rls_leases_without_context" == "0" ]]

run_remote_worker >/tmp/fio-project-remote-worker-cancel.json & cancel_worker=$!
for attempt in $(seq 1 160); do
  current_status=$(db_at_workspace "SELECT status FROM tool_executions WHERE id='$cancel_execution'")
  [[ "$current_status" == "running" ]] && break
  sleep 0.05
  if [[ "$attempt" == 160 ]]; then echo "execução remota de cancelamento não entrou em running" >&2; exit 1; fi
done
for attempt in $(seq 1 160); do
  sudo -n test -S "ops/jailer-project-remote/firecracker/$cancel_execution/root/control.sock" && break
  sleep 0.05
  if [[ "$attempt" == 160 ]]; then echo "microVM remota de cancelamento não expôs socket para prova" >&2; exit 1; fi
done
FIO_FC_WORKDIR=ops/jailer-project-capacity run_remote_worker >/tmp/fio-project-remote-worker-capacity.json
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-project-remote-worker-capacity.json'))
assert run['outcome']=='capacity_wait',run
assert run['database_url_used'] is False,run
PY
curl -sS -o /tmp/fio-remote-cancel-response.json -X POST \
  -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf" \
  "$base/v1/tool-executions/$cancel_execution/cancel"
python3 - <<'PY'
import json
body=json.load(open('/tmp/fio-remote-cancel-response.json'))
assert body['status']=='running' and body['cancel_requested'] is True,body
PY
wait "$cancel_worker"
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-project-remote-worker-cancel.json'))
assert run['processed'] is True,run
assert run['outcome']=='cancelled_during_execution',run
assert run['database_url_used'] is False,run
PY
cancel_state=$(db_at_workspace "SELECT status || ':' || terminal_reason FROM tool_executions WHERE id='$cancel_execution'")
cancel_reservation=$(db_at_workspace "SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='project-remote-cancel'")
usage_final=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
lease_final=$(db_at_workspace "SELECT count(*) FROM executor_project_leases WHERE execution_id IN ('$success_execution','$cancel_execution')")
[[ "$cancel_state" == "uncertain:cancelled_during_execution" ]]
[[ "$cancel_reservation" == "uncertain" ]]
[[ "$usage_final" == "1:1" ]]
[[ "$lease_final" == "2" ]]
if immutable_output=$(db_at_workspace "UPDATE executor_project_leases SET credential_digest=credential_digest" 2>&1); then
  echo "lease de executor aceitou mutação indevida" >&2
  exit 1
fi
[[ "$immutable_output" == *"lease de executor é imutável"* ]]
[[ ! -e "ops/jailer-project-remote/firecracker/$cancel_execution" ]]
queued_after=$(db_at_workspace "SELECT count(*) FROM job_queue_index WHERE kind='project.test_run' AND state IN ('pending','running')")
[[ "$queued_after" == "0" ]]

python3 - <<'PY' >/tmp/fio-project-remote-crash-execution.json
import base64,http.client,io,json,os,tarfile
hostport=os.environ['EXEC_BASE'].removeprefix('http://')
session=os.environ['EXEC_SESSION']; csrf=os.environ['EXEC_CSRF']; project=os.environ['EXEC_PROJECT']
goal_id=json.load(open('/tmp/fio-project-remote-executions.json'))['goal_id']
cookies=f'fio_session={session}; fio_csrf={csrf}'
def req(method,path,payload=None):
    conn=http.client.HTTPConnection(hostport,timeout=15)
    body=None if payload is None else json.dumps(payload)
    conn.request(method,path,body=body,headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':csrf})
    response=conn.getresponse(); data=response.read().decode(); conn.close()
    return response.status,json.loads(data) if data else {}
def package():
    script="console.log('crash-start'); setTimeout(() => console.log('crash-finished'), 6000);"
    stream=io.BytesIO()
    with tarfile.open(fileobj=stream,mode='w',format=tarfile.USTAR_FORMAT) as tar:
        content=script.encode(); info=tarfile.TarInfo('test.js'); info.size=len(content); info.mode=0o644
        tar.addfile(info,io.BytesIO(content))
    return {'format':'node22_script','entry_name':'test.js','command_args':[],'commands':[{'entry_name':'test.js','command_args':[]}], 'dependencies':[{'name':'node','version':'22.12.0','source':'project_runtime_rootfs'}], 'content_base64':base64.b64encode(stream.getvalue()).decode()}
key='project-remote-crash'
status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'microvm','operation_key':key,'worst_case_amount':1,'currency':'USD','reason':'recuperação de executor remoto'})
assert status==201,(status,reservation)
status,grant=req('POST','/v1/tool-grants',{'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800})
assert status==201,(status,grant)
payload={'idempotency_key':key,'tool_key':'project.test_run','project_id':project,'goal_id':goal_id,'reservation_key':key,'reason':'validar recuperação de executor remoto','arguments':{'kind':'node_test','criterion_key':'c1'},'package':package()}
status,execution=req('POST','/v1/tool-executions',payload)
assert status==201,(status,execution)
print(json.dumps({'execution_id':execution['id']}))
PY
crash_execution=$(python3 -c 'import json; print(json.load(open("/tmp/fio-project-remote-crash-execution.json"))["execution_id"])')
run_remote_worker >/tmp/fio-project-remote-worker-crash-first.json & crash_worker_shell=$!
for attempt in $(seq 1 160); do
  crash_status=$(db_at_workspace "SELECT status FROM tool_executions WHERE id='$crash_execution'")
  [[ "$crash_status" == "running" ]] && break
  sleep 0.05
  if [[ "$attempt" == 160 ]]; then echo "execução remota de crash não entrou em running" >&2; exit 1; fi
done
for attempt in $(seq 1 160); do
  sudo -n test -S "ops/jailer-project-remote/firecracker/$crash_execution/root/control.sock" && break
  sleep 0.05
  if [[ "$attempt" == 160 ]]; then echo "microVM remota de crash não expôs socket para prova" >&2; exit 1; fi
done
crash_target=""
for attempt in $(seq 1 40); do
  crash_sudo=$(pgrep -P "$crash_worker_shell" | head -1 || true)
  if [[ -n "$crash_sudo" ]]; then
    crash_target=$(pgrep -P "$crash_sudo" -f 'target/debug/fio-orchestrator' | head -1 || true)
  fi
  [[ -n "$crash_target" ]] && break
  sleep 0.05
  if [[ "$attempt" == 40 ]]; then echo "processo remoto de crash não foi identificado" >&2; exit 1; fi
done
sudo kill -9 "$crash_target" >/dev/null 2>&1 || true
wait "$crash_worker_shell" >/dev/null 2>&1 || true
sudo -n test -e "ops/jailer-project-remote/firecracker/$crash_execution" || { echo "resíduo de microVM não ficou presente antes da reconciliação" >&2; exit 1; }
db_at_workspace "UPDATE job_queue_index queue SET lease_expires_at_unix=0 FROM jobs job WHERE queue.workspace_id=job.workspace_id AND queue.id=job.id AND job.kind='project.test_run' AND job.payload->>'execution_id'='$crash_execution'" >/dev/null
run_remote_worker >/tmp/fio-project-remote-worker-crash-recovery.json
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-project-remote-worker-crash-recovery.json'))
assert run['database_url_used'] is False,run
assert run['orphans_reconciled']>=1,run
PY
crash_final=$(db_at_workspace "SELECT status || ':' || terminal_reason FROM tool_executions WHERE id='$crash_execution'")
crash_reservation=$(db_at_workspace "SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='project-remote-crash'")
crash_usage=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
crash_queue=$(db_at_workspace "SELECT state FROM job_queue_index queue JOIN jobs job ON job.workspace_id=queue.workspace_id AND job.id=queue.id WHERE job.payload->>'execution_id'='$crash_execution'")
[[ "$crash_final" == "uncertain:worker_interrupted_execution_uncertain" ]]
[[ "$crash_reservation" == "uncertain" ]]
[[ "$crash_usage" == "1:1" ]]
[[ "$crash_queue" == "done" ]]
[[ ! -e "ops/jailer-project-remote/firecracker/$crash_execution" ]]

echo "executor remoto validado: nó KVM sem DATABASE_URL funcional executou projeto em microVM exclusiva, inventário persistido, credencial de operação emitida pelo controle, artefato importado/sanitizado centralmente, custo liquidado uma vez, repetição de conclusão reconciliada sem duplicar cobrança, cancelamento destruiu a microVM sem custo indevido, crash do worker limpou órfão sem repetição automática, leases imutáveis com RLS e canal sem credencial recusado"
