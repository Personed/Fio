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
WHERE datname = 'fio_project_execution_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_project_execution_test;
CREATE DATABASE fio_project_execution_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4118
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_project_execution_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_project_execution_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
target/debug/fio-server >/tmp/fio-project-execution-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; sudo rm -rf ops/jailer-project-test 2>/dev/null || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-project-execution-flow.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-project-exec-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-project-exec-headers -o /dev/null "$base/v1/auth/github/start"
  local location cookie
  location=$(extract_header location)
  cookie=$(extract_header set-cookie)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  cookie_state=$(printf '%s' "$cookie" | sed -n 's/fio_auth_state=\([^;]*\).*/\1/p')
  curl -sS -D /tmp/fio-project-exec-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$cookie_state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-project-exec-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-project-exec-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}
json_field() { python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1" < /tmp/fio-project-exec-body; }

login test-github-user
owner_session="$session_cookie"; owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-project-exec-body -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field workspace_id)
user=$(json_field user_id)
project=81818181-8181-8181-8181-818181818181
installation=82828282-8282-8282-8282-828282828282
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_project_execution_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-execucao-projeto', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$workspace', '$project', '$installation', 'repo-execucao-projeto', 'octo-org/execucao-projeto', 'ready', 'active');
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('$workspace', CURRENT_DATE, (CURRENT_DATE + 7)::date, 100, 'USD');
COMMIT;
SQL

export EXEC_BASE="$base" EXEC_SESSION="$owner_session" EXEC_CSRF="$owner_csrf" EXEC_PROJECT="$project" EXEC_WORKSPACE="$workspace"
python3 - <<'PY' >/tmp/fio-project-execution-created.json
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

def package_for(script):
    return package_for_scripts({'test.js': script})

def package_for_scripts(scripts):
    stream=io.BytesIO()
    with tarfile.open(fileobj=stream,mode='w',format=tarfile.USTAR_FORMAT) as tar:
        for name,script in scripts.items():
            content=script.encode()
            info=tarfile.TarInfo(name)
            info.size=len(content)
            info.mode=0o644
            tar.addfile(info,io.BytesIO(content))
    return base64.b64encode(stream.getvalue()).decode()

prepare_script=r'''
const fs = require('fs');
fs.writeFileSync('/work/pipeline-state.json', JSON.stringify({ prepared: true }));
console.log('prepare-ok');
'''

test_script=r'''
const fs = require('fs');
const net = require('net');
const state = JSON.parse(fs.readFileSync('/work/pipeline-state.json', 'utf8'));
if (!state.prepared) {
  console.error('estado_da_preparacao_ausente');
  process.exit(7);
}
fs.mkdirSync('/work/out', { recursive: true });
const runtimeManifest = JSON.parse(fs.readFileSync('/opt/fio/runtime-manifest.json', 'utf8'));
const systemPackageRows = fs.readFileSync('/opt/fio/system-packages.tsv', 'utf8')
  .trim().split('\n').filter((line) => !line.startsWith('#')).length;
const expectedRuntime = {
  node: '22.12.0',
  playwright_core: '1.66.1',
  chrome_headless_shell: '161.0.8219.4',
  ffmpeg_revision: '1013',
  dejavu_fonts: '2.37',
};
for (const [key, expected] of Object.entries(expectedRuntime)) {
  if (runtimeManifest[key] !== expected) {
    console.error(`dependencia_runtime_divergente:${key}`);
    process.exit(9);
  }
}
fs.writeFileSync('/work/out/result.json', JSON.stringify({
  ok: true,
  args: process.argv.slice(2),
  prepared: state.prepared,
  runtime: {
    ubuntu_snapshot: runtimeManifest.ubuntu_snapshot,
    system_package_rows: systemPackageRows,
    system_package_manifest_sha256: runtimeManifest.system_package_manifest_sha256,
    node: runtimeManifest.node,
    playwright_core: runtimeManifest.playwright_core,
    chrome_headless_shell: runtimeManifest.chrome_headless_shell,
    ffmpeg_revision: runtimeManifest.ffmpeg_revision,
    dejavu_fonts: runtimeManifest.dejavu_fonts,
  },
}));
fs.writeFileSync('/work/out/secret.txt', 'token=abc123456789');
console.log('test-ok');
let network_blocked = false;
const socket = net.connect({ host: '1.1.1.1', port: 80 });
socket.on('connect', () => { console.error('network_open'); });
socket.on('error', () => { network_blocked = true; console.log('network_error'); });
setTimeout(() => { process.exit(network_blocked ? 0 : 1); }, 1200);
'''

report_script=r'''
const fs = require('fs');
const result = JSON.parse(fs.readFileSync('/work/out/result.json', 'utf8'));
if (!result.prepared || !result.ok) {
  console.error('resultado_intermediario_invalido');
  process.exit(8);
}
fs.writeFileSync('/work/out/report.json', JSON.stringify({ report: true, prepared: result.prepared }));
console.log('report-ok');
'''

package={
 'format':'node22_script',
 'entry_name':'prepare.js',
 'command_args':[],
 'commands':[
   {'entry_name':'prepare.js','command_args':[]},
   {'entry_name':'test.js','command_args':['--teste-sintetico']},
   {'entry_name':'report.js','command_args':[]},
 ],
 'dependencies':[
   {'name':'node','version':'22.12.0','source':'project_runtime_rootfs'},
   {'name':'playwright-core','version':'1.66.1','source':'project_runtime_rootfs'},
   {'name':'chrome-headless-shell','version':'161.0.8219.4','source':'project_runtime_rootfs'},
   {'name':'ffmpeg','version':'1013','source':'project_runtime_rootfs'},
   {'name':'dejavu-fonts','version':'2.37','source':'project_runtime_rootfs'},
 ],
 'content_base64':package_for_scripts({
   'prepare.js':prepare_script,
   'test.js':test_script,
   'report.js':report_script,
 }),
}
goal_payload={
 'idempotency_key':'execucao-projeto-goal','title':'Executar teste isolado','action':'validar pacote sintético',
 'success_condition':'execução em microVM com custo reconciliado','project_id':project,'priority':10,'budget_amount':20,
 'budget_currency':'USD','request_text':'Pacote de teste sintético autorizado.','expected_outcome':'Teste executado sem rede e com descarte.',
 'request_origin':'manual_paste','sources':[{'key':'pedido','kind':'conversation','version':'v1','origin':'manual_paste','digest':'e'*64,'metadata':{}}],
 'criteria':[{'key':'c1','description':'teste isolado executado','required':True,'expected_proof':{'kind':'check'},'review_policy':'required','source_versions':{'pedido':'v1'}}],
}
status,goal=req('POST','/v1/goals',goal_payload)
assert status==201,(status,goal)
goal_id=goal['id']
reserve={'operation_kind':'microvm','operation_key':'project-test-1','worst_case_amount':1,'currency':'USD','reason':'execução isolada autorizada'}
status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',reserve)
assert status==201,(status,reservation)
grant={'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800}
status,grant_body=req('POST','/v1/tool-grants',grant)
assert status==201,(status,grant_body)
execute_payload={'idempotency_key':'project-test-1','tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
 'reservation_key':'project-test-1','reason':'validar pacote sintético autorizado','arguments':{'kind':'node_test','criterion_key':'c1'},'package':package}
status,execution=req('POST','/v1/tool-executions',execute_payload)
assert status==201,(status,execution)
assert execution['status']=='queued',execution
status,repeat=req('POST','/v1/tool-executions',execute_payload)
assert status==200 and repeat['id']==execution['id'],(status,repeat)
mismatched_pipeline=dict(execute_payload)
mismatched_pipeline['idempotency_key']='project-test-mismatched-pipeline'
mismatched_package=dict(package)
mismatched_package['entry_name']='test.js'
mismatched_pipeline['package']=mismatched_package
status,mismatched=req('POST','/v1/tool-executions',mismatched_pipeline)
assert status==400 and mismatched.get('error')=='invalid_execution_pipeline',(status,mismatched)
oversized_pipeline=dict(execute_payload)
oversized_pipeline['idempotency_key']='project-test-oversized-pipeline'
oversized_package=dict(package)
oversized_package['commands']=package['commands']+[{'entry_name':'report.js','command_args':[]},{'entry_name':'report.js','command_args':[]}]
oversized_pipeline['package']=oversized_package
status,oversized=req('POST','/v1/tool-executions',oversized_pipeline)
assert status==400 and oversized.get('error')=='invalid_execution_pipeline',(status,oversized)
unknown_dependency_payload=dict(execute_payload)
unknown_dependency_payload['idempotency_key']='project-test-unknown-dependency'
unknown_dependency_package=dict(package)
unknown_dependency_package['dependencies']=[{'name':'playwright-core','version':'0.0.1','source':'project_runtime_rootfs'}]
unknown_dependency_payload['package']=unknown_dependency_package
status,unknown_dependency=req('POST','/v1/tool-executions',unknown_dependency_payload)
assert status==400 and unknown_dependency.get('error')=='invalid_execution_dependencies',(status,unknown_dependency)
invalid_criterion_payload=dict(execute_payload)
invalid_criterion_payload['idempotency_key']='project-test-invalid-criterion'
invalid_criterion_payload['arguments']={'kind':'node_test','criterion_key':'criterio-inexistente'}
status,invalid_criterion=req('POST','/v1/tool-executions',invalid_criterion_payload)
assert status==422 and invalid_criterion.get('error')=='invalid_execution_criterion',(status,invalid_criterion)
nonstring_criterion_payload=dict(invalid_criterion_payload)
nonstring_criterion_payload['idempotency_key']='project-test-nonstring-criterion'
nonstring_criterion_payload['arguments']={'kind':'node_test','criterion_key':1}
status,nonstring_criterion=req('POST','/v1/tool-executions',nonstring_criterion_payload)
assert status==422 and nonstring_criterion.get('error')=='invalid_execution_criterion',(status,nonstring_criterion)
reserve2={'operation_kind':'microvm','operation_key':'project-test-2','worst_case_amount':1,'currency':'USD','reason':'segunda execução para simultaneidade do plano'}
status,reservation2=req('POST',f'/v1/goals/{goal_id}/cost-reservations',reserve2)
assert status==201,(status,reservation2)
grant2={'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800}
status,grant2_body=req('POST','/v1/tool-grants',grant2)
assert status==201,(status,grant2_body)
execute2={'idempotency_key':'project-test-2','tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
 'reservation_key':'project-test-2','reason':'validar simultaneidade do plano','arguments':{'kind':'node_test'},'package':package}
status,execution2=req('POST','/v1/tool-executions',execute2)
assert status==201 and execution2['status']=='queued',(status,execution2)
print(json.dumps({'goal_id':goal_id,'execution_id':execution['id'],'execution2_id':execution2['id'],'package':package}))
PY
execution_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-project-execution-created.json"))["execution_id"])')
execution2_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-project-execution-created.json"))["execution2_id"])')
goal_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-project-execution-created.json"))["goal_id"])')

db_at_workspace() {
  PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_project_execution_test -Atc \
    "SELECT set_config('app.workspace_id', '$workspace', false); $1" | tail -1
}
queued_state=$(db_at_workspace "SELECT queue.state || ':' || execution.status FROM job_queue_index queue JOIN jobs job ON job.workspace_id=queue.workspace_id AND job.id=queue.id JOIN tool_executions execution ON execution.workspace_id=queue.workspace_id AND execution.id=(job.payload->>'execution_id')::uuid WHERE execution.id='$execution_id'")
usage_before=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
invalid_criterion_rows=$(db_at_workspace "SELECT count(*) FROM tool_executions WHERE idempotency_key IN ('project-test-invalid-criterion','project-test-nonstring-criterion','project-test-mismatched-pipeline','project-test-oversized-pipeline','project-test-unknown-dependency')")
[[ "$queued_state" == "pending:queued" ]]
[[ "$usage_before" == "0:0" ]]
[[ "$invalid_criterion_rows" == "0" ]]

sudo rm -rf ops/jailer-project-test 2>/dev/null || rm -rf ops/jailer-project-test
for attempt in $(seq 1 40); do
  max_project_run_at=$(db_at_workspace "SELECT COALESCE(max(run_at_unix),0) FROM job_queue_index WHERE kind='project.test_run' AND state='pending'")
  [[ "$(date +%s)" -ge "$max_project_run_at" ]] && break
  sleep 0.1
  if [[ "$attempt" == 40 ]]; then
    echo "jobs de projeto não ficaram elegíveis" >&2
    exit 1
  fi
done
run_project_worker() {
  sudo env \
    DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_project_execution_test \
    FIO_CONTROL_SECRET=segredo-de-controle-sintetico-com-32bytes \
    FIO_FC_WORKDIR=ops/jailer-project-test \
    RUST_LOG=warn \
    target/debug/fio-orchestrator --once
}
run_project_worker >/tmp/fio-project-worker-success-a.json & worker_a=$!
for attempt in $(seq 1 100); do
  running_before_race=$(db_at_workspace "SELECT count(*) FROM tool_executions WHERE id IN ('$execution_id','$execution2_id') AND status='running'")
  [[ "$running_before_race" == "1" ]] && break
  sleep 0.05
  if [[ "$attempt" == 100 ]]; then
    echo "primeira execução não entrou em running para a disputa de simultaneidade" >&2
    exit 1
  fi
done
run_project_worker >/tmp/fio-project-worker-success-b.json & worker_b=$!
wait "$worker_a"
wait "$worker_b"

python3 - <<'PY'
import json
runs=[json.load(open('/tmp/fio-project-worker-success-a.json')),json.load(open('/tmp/fio-project-worker-success-b.json'))]
outcomes=sorted(run['outcome'] for run in runs)
assert outcomes==['completed','plan_capacity_wait'],runs
completed=[run for run in runs if run['outcome']=='completed'][0]
assert completed['processed'] is True and completed['exit_code']==0 and completed['timed_out'] is False and completed['destroyed_at']>0,completed
PY
state_after_race=$(db_at_workspace "SELECT (SELECT count(*) FROM tool_executions WHERE id IN ('$execution_id','$execution2_id') AND status='completed') || ':' || (SELECT count(*) FROM tool_executions WHERE id IN ('$execution_id','$execution2_id') AND status='queued')")
[[ "$state_after_race" == "1:1" ]]
sleep 3
run_project_worker >/tmp/fio-project-worker-success.json
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-project-worker-success.json'))
assert run['processed'] is True and run['outcome']=='completed',run
assert run['exit_code']==0 and run['timed_out'] is False and run['destroyed_at']>0,run
PY

for attempt in $(seq 1 40); do
  artifact_wait=$(db_at_workspace "SELECT (SELECT count(*) FROM project_execution_artifact_staging WHERE execution_id IN ('$execution_id','$execution2_id') AND state='pending_import') || ':' || (SELECT count(*) FROM job_queue_index WHERE kind='project_artifact_import' AND state='done')")
  [[ "$artifact_wait" == "0:2" ]] && break
  sleep 0.25
  if [[ "$attempt" == 40 ]]; then
    echo "importação de artefatos não concluiu: $artifact_wait" >&2
    exit 1
  fi
done

curl -sS -o /tmp/fio-project-exec-body -H "Cookie: fio_session=$owner_session" "$base/v1/tool-executions/$execution_id"
python3 - <<'PY'
import json
body=json.load(open('/tmp/fio-project-exec-body'))
assert body['status']=='completed',body
result=body['result']
assert result['outcome']=='passed',result
assert result['exit_code']==0 and result['timed_out'] is False,result
assert result['microvm_id'] and result['destroyed_at_epoch_seconds']>0,result
assert result['network']=='default_deny',result
assert result['pipeline']=={'command_count':3,'stop_on_failure':True,'shared_workdir':'/work'},result
assert result['dependency_manifest_schema']=='fio-project-runtime-dependencies-v1',result
dependencies=result['dependencies']
assert [(item['name'],item['version'],item['source']) for item in dependencies]==[
 ('node','22.12.0','project_runtime_rootfs'),
 ('playwright-core','1.66.1','project_runtime_rootfs'),
 ('chrome-headless-shell','161.0.8219.4','project_runtime_rootfs'),
 ('ffmpeg','1013','project_runtime_rootfs'),
 ('dejavu-fonts','2.37','project_runtime_rootfs'),
],dependencies
assert all(len(item['sha256'])==64 and item['origin'].startswith('https://') for item in dependencies),dependencies
commands=result['commands']
assert [command['entry_name'] for command in commands]==['prepare.js','test.js','report.js'],commands
assert all(command['exit_code']==0 and not command['timed_out'] for command in commands),commands
assert 'prepare-ok' in commands[0]['stdout_excerpt'],commands
assert 'test-ok' in commands[1]['stdout_excerpt'],commands
assert 'network_error' in commands[1]['stdout_excerpt'],commands
assert 'report-ok' in commands[2]['stdout_excerpt'],commands
assert 'network_open' not in commands[1]['stdout_excerpt'] + commands[1]['stderr_excerpt'],commands
assert result['stdout_excerpt']=='report-ok\n',result
assert result['artifact_count']>=3,result
assert any(file['path']=='result.json' and len(file['sha256'])==64 for file in result['artifact_files']),result
assert any(file['path']=='report.json' and len(file['sha256'])==64 for file in result['artifact_files']),result
assert any(file['path']=='secret.txt' for file in result['artifact_files']),result
assert result['charge_amount']==1,result
artifact_import=result['artifact_import']
assert artifact_import['state']=='completed_with_rejections',artifact_import
assert artifact_import['imported_count']==2 and artifact_import['rejected_count']==1 and artifact_import['pending_count']==0,artifact_import
assert artifact_import['manifest_id'],artifact_import
objects={item['path']:item for item in artifact_import['objects']}
assert objects['result.json']['state']=='imported' and objects['result.json']['evidence_object_id'],objects
assert objects['secret.txt']['state']=='rejected' and 'segredo' in objects['secret.txt']['error'],objects
PY
cp /tmp/fio-project-exec-body /tmp/fio-project-exec-pipeline.json
curl -sS -o /tmp/fio-project-exec-body-2 -H "Cookie: fio_session=$owner_session" "$base/v1/tool-executions/$execution2_id"
python3 - <<'PY'
import json
body=json.load(open('/tmp/fio-project-exec-body-2'))
assert body['status']=='completed' and body['result']['outcome']=='passed',body
assert body['result']['charge_amount']==1,body
PY
usage_after=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
reservation_after=$(db_at_workspace "SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='project-test-1'")
job_after=$(db_at_workspace "SELECT state FROM job_queue_index queue JOIN jobs job ON job.workspace_id=queue.workspace_id AND job.id=queue.id WHERE job.payload->>'execution_id'='$execution_id'")
[[ "$usage_after" == "2:2" ]]
[[ "$reservation_after" == "settled" ]]
[[ "$job_after" == "done" ]]
reservation2_after=$(db_at_workspace "SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='project-test-2'")
job2_after=$(db_at_workspace "SELECT state FROM job_queue_index queue JOIN jobs job ON job.workspace_id=queue.workspace_id AND job.id=queue.id WHERE job.payload->>'execution_id'='$execution2_id'")
[[ "$reservation2_after" == "settled" ]]
[[ "$job2_after" == "done" ]]
dependency_db=$(db_at_workspace "SELECT jsonb_array_length(dependencies) || ':' || jsonb_array_length(source_manifest->'dependencies') FROM project_execution_packages WHERE execution_id='$execution_id'")
[[ "$dependency_db" == "5:5" ]]

artifact_db=$(db_at_workspace "SELECT count(*) FILTER (WHERE state='imported') || ':' || count(*) FILTER (WHERE state='rejected') || ':' || count(*) FILTER (WHERE state='pending_import') || ':' || COALESCE(sum(octet_length(content)),0) FROM project_execution_artifact_staging WHERE execution_id IN ('$execution_id','$execution2_id')")
evidence_db=$(db_at_workspace "SELECT (SELECT count(*) FROM evidence_manifests) || ':' || (SELECT count(*) FROM evidence_objects WHERE state='active') || ':' || (SELECT count(*) FROM evidence_objects WHERE file_name='secret.txt')")
[[ "$artifact_db" == "4:2:0:0" ]]
[[ "$evidence_db" == "2:4:0" ]]
artifact_storage_key=$(db_at_workspace "SELECT object_row.storage_key FROM evidence_objects object_row JOIN project_execution_artifact_staging staging ON staging.workspace_id=object_row.workspace_id AND staging.evidence_object_id=object_row.id WHERE staging.execution_id='$execution_id' AND staging.artifact_path='result.json'")
[[ -n "$artifact_storage_key" ]]
[[ -f "ops/evidence-objects/$artifact_storage_key" ]]
python3 - "$artifact_storage_key" <<'PY'
import hashlib,json,pathlib,sys
path=pathlib.Path('ops/evidence-objects')/sys.argv[1]
content=path.read_bytes()
assert hashlib.sha256(content).hexdigest()+'.bin' == path.name, (path,hashlib.sha256(content).hexdigest())
parsed=json.loads(content.decode())
assert parsed['ok'] is True and '--teste-sintetico' in parsed['args'],parsed
assert parsed['runtime']=={'ubuntu_snapshot':'20261218T000000Z','system_package_rows':53,'system_package_manifest_sha256':'fc4cba9d6b4798025d485f3289ebfd9b5a7d8b623b0fa7d205cf067923b55924','node':'22.12.0','playwright_core':'1.66.1','chrome_headless_shell':'161.0.8219.4','ffmpeg_revision':'1013','dejavu_fonts':'2.37'},parsed
assert b'abc123456789' not in content
PY

curl -sS -o /tmp/fio-project-evidence.json -H "Cookie: fio_session=$owner_session" "$base/v1/goals/$goal_id/evidence-manifests"
python3 - <<'PY'
import json
body=json.load(open('/tmp/fio-project-evidence.json'))
manifests=body['manifests']
assert len(manifests)==2,body
for manifest in manifests:
    assert manifest['origin']=='kvm' and manifest['environment']=='firecracker-kvm',manifest
    assert manifest['criterion_key']=='c1',manifest
    assert manifest['test_result']=='passed' and manifest['retention_days']>=1,manifest
    assert len(manifest['objects'])==2,manifest
    objects_by_name={object_row['file_name']:object_row for object_row in manifest['objects']}
    assert set(objects_by_name)=={'result.json','report.json'},objects_by_name
    for object_row in objects_by_name.values():
        assert object_row['state']=='active',object_row
        assert object_row['artifact_format']=='json' and object_row['sanitization_status']=='restricted_original',object_row
assert all('secret' not in object_row['file_name'] for manifest in manifests for object_row in manifest['objects']),manifests
PY

# Repetir a intenção depois da conclusão não cria nova microVM, novo job ou segundo débito.
python3 - <<'PY'
import http.client,json,os
created=json.load(open('/tmp/fio-project-execution-created.json'))
conn=http.client.HTTPConnection('127.0.0.1:4118',timeout=10)
cookies=f"fio_session={os.environ['EXEC_SESSION']}; fio_csrf={os.environ['EXEC_CSRF']}"
payload={'idempotency_key':'project-test-1','tool_key':'project.test_run','project_id':os.environ['EXEC_PROJECT'],'goal_id':created['goal_id'],
 'reservation_key':'project-test-1','reason':'validar pacote sintético autorizado','arguments':{'kind':'node_test','criterion_key':'c1'},'package':created['package']}
conn.request('POST','/v1/tool-executions',body=json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['EXEC_CSRF']})
r=conn.getresponse(); body=json.loads(r.read().decode())
assert r.status==200 and body['id']==created['execution_id'] and body['status']=='completed',(r.status,body)
PY
usage_final=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
job_count=$(db_at_workspace "SELECT count(*) FROM jobs WHERE kind='project.test_run' AND payload->>'execution_id'='$execution_id'")
import_job_count=$(db_at_workspace "SELECT count(*) FROM jobs WHERE kind='project_artifact_import' AND payload->>'execution_id'='$execution_id'")
[[ "$usage_final" == "2:2" ]]
[[ "$job_count" == "1" ]]
[[ "$import_job_count" == "1" ]]

# Divergência entre manifesto declarado e runtime da rootfs falha antes do efeito, sem microVM nem custo.
python3 - <<'PY' >/tmp/fio-project-execution-runtime-mismatch.json
import http.client,json,os
created=json.load(open('/tmp/fio-project-execution-created.json'))
cookies=f"fio_session={os.environ['EXEC_SESSION']}; fio_csrf={os.environ['EXEC_CSRF']}"
def req(method,path,payload=None):
    conn=http.client.HTTPConnection('127.0.0.1:4118',timeout=10)
    conn.request(method,path,body=None if payload is None else json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['EXEC_CSRF']})
    r=conn.getresponse(); data=r.read().decode(); conn.close()
    return r.status,json.loads(data) if data else {}
goal_id=created['goal_id']; project=os.environ['EXEC_PROJECT']
status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'microvm','operation_key':'project-test-runtime-mismatch','worst_case_amount':1,'currency':'USD','reason':'prova de divergência de runtime'})
assert status==201,(status,reservation)
status,grant=req('POST','/v1/tool-grants',{'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800})
assert status==201,(status,grant)
payload={'idempotency_key':'project-test-runtime-mismatch','tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
 'reservation_key':'project-test-runtime-mismatch','reason':'validar falha fechada de dependência divergente','arguments':{'kind':'node_test'},'package':created['package']}
status,execution=req('POST','/v1/tool-executions',payload)
assert status==201 and execution['status']=='queued',(status,execution)
print(json.dumps({'execution_id':execution['id'],'goal_id':goal_id}))
PY
mismatch_execution_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-project-execution-runtime-mismatch.json"))["execution_id"])')
runtime_sidecar=ops/firecracker/project-runtime.squashfs.runtime-manifest.json
rm -f /tmp/fio-project-runtime-manifest.backup
cp "$runtime_sidecar" /tmp/fio-project-runtime-manifest.backup
chmod 0644 "$runtime_sidecar"
python3 - <<'PY'
import json
path='ops/firecracker/project-runtime.squashfs.runtime-manifest.json'
data=json.load(open(path))
data['node']='0.0.0-divergente'
with open(path,'w') as output:
    json.dump(data,output)
PY
if ! run_project_worker >/tmp/fio-project-worker-runtime-mismatch.json; then
  cat /tmp/fio-project-runtime-manifest.backup > "$runtime_sidecar"
  chmod 0444 "$runtime_sidecar"
  echo "worker da divergência de runtime retornou erro inesperado" >&2
  exit 1
fi
cat /tmp/fio-project-runtime-manifest.backup > "$runtime_sidecar"
chmod 0444 "$runtime_sidecar"
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-project-worker-runtime-mismatch.json'))
assert run['processed'] is True and run['outcome']=='failed_before_effect',run
assert run['error_kind']=='invalid_execution_contract',run
assert 'dependência de runtime divergente' in run['detail'],run
PY
mismatch_status=$(db_at_workspace "SELECT status || ':' || terminal_reason FROM tool_executions WHERE id='$mismatch_execution_id'")
mismatch_reservation=$(db_at_workspace "SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='project-test-runtime-mismatch'")
mismatch_usage=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
[[ "$mismatch_status" == "failed:invalid_execution_contract" ]]
[[ "$mismatch_reservation" == "released" ]]
[[ "$mismatch_usage" == "2:2" ]]

# Cancelamento antes da reivindicação é terminal, idempotente, não cria microVM e libera a reserva sem custo.
python3 - <<'PY' >/tmp/fio-project-execution-cancelled.json
import http.client,json,os
created=json.load(open('/tmp/fio-project-execution-created.json'))
conn=http.client.HTTPConnection('127.0.0.1:4118',timeout=10)
cookies=f"fio_session={os.environ['EXEC_SESSION']}; fio_csrf={os.environ['EXEC_CSRF']}"
headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['EXEC_CSRF']}
def req(method,path,payload=None):
    conn=http.client.HTTPConnection('127.0.0.1:4118',timeout=10)
    conn.request(method,path,body=None if payload is None else json.dumps(payload),headers=headers)
    r=conn.getresponse(); data=r.read().decode(); conn.close()
    return r.status,json.loads(data) if data else {}
goal_id=created['goal_id']; project=os.environ['EXEC_PROJECT']
status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'microvm','operation_key':'project-test-cancel','worst_case_amount':1,'currency':'USD','reason':'cancelamento autorizado'})
assert status==201,(status,reservation)
status,grant=req('POST','/v1/tool-grants',{'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800})
assert status==201,(status,grant)
payload={'idempotency_key':'project-test-cancel','tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
 'reservation_key':'project-test-cancel','reason':'cancelar antes da microVM','delay_seconds':120,'arguments':{'kind':'node_test'},'package':created['package']}
status,execution=req('POST','/v1/tool-executions',payload)
assert status==201 and execution['status']=='queued',(status,execution)
status,cancelled=req('POST',f"/v1/tool-executions/{execution['id']}/cancel")
assert status==200 and cancelled['status']=='cancelled',(status,cancelled)
status,repeated=req('POST',f"/v1/tool-executions/{execution['id']}/cancel")
assert status==200 and repeated['id']==execution['id'] and repeated['status']=='cancelled',(status,repeated)
print(json.dumps({'execution_id':execution['id'],'goal_id':goal_id}))
PY
cancel_execution_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-project-execution-cancelled.json"))["execution_id"])')
cancel_reservation=$(db_at_workspace "SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='project-test-cancel'")
cancel_job=$(db_at_workspace "SELECT state FROM job_queue_index queue JOIN jobs job ON job.workspace_id=queue.workspace_id AND job.id=queue.id WHERE job.payload->>'execution_id'='$cancel_execution_id'")
cancel_audit=$(db_at_workspace "SELECT count(*) FROM tool_policy_audit WHERE execution_id='$cancel_execution_id' AND phase='execution' AND deny_reason='cancelled_before_execution'")
cancel_usage=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
[[ "$cancel_reservation" == "released" ]]
[[ "$cancel_job" == "cancelled" ]]
[[ "$cancel_audit" == "1" ]]
[[ "$cancel_usage" == "2:2" ]]
if sudo -n -u postgres "$psql_bin" -d fio_project_execution_test -v ON_ERROR_STOP=1 -c "UPDATE project_execution_packages SET package_digest=repeat('0',64) WHERE execution_id='$execution_id'" >/tmp/fio-project-package-mutation.out 2>&1; then
  echo "pacote de execução aceitou mutação indevida" >&2
  exit 1
fi
grep -q 'pacote de execução é imutável' /tmp/fio-project-package-mutation.out
# Recuperação conservadora após queda do worker: execução running com lease expirada vira incerta, sem custo nem repetição automática.
python3 - <<'PY' >/tmp/fio-project-execution-crash.json
import http.client,json,os
created=json.load(open('/tmp/fio-project-execution-created.json'))
cookies=f"fio_session={os.environ['EXEC_SESSION']}; fio_csrf={os.environ['EXEC_CSRF']}"
def req(method,path,payload=None):
    conn=http.client.HTTPConnection('127.0.0.1:4118',timeout=10)
    conn.request(method,path,body=None if payload is None else json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['EXEC_CSRF']})
    r=conn.getresponse(); data=r.read().decode(); conn.close()
    return r.status,json.loads(data) if data else {}
goal_id=created['goal_id']; project=os.environ['EXEC_PROJECT']
status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'microvm','operation_key':'project-test-crash','worst_case_amount':1,'currency':'USD','reason':'recuperação de queda'})
assert status==201,(status,reservation)
status,grant=req('POST','/v1/tool-grants',{'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800})
assert status==201,(status,grant)
payload={'idempotency_key':'project-test-crash','tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
 'reservation_key':'project-test-crash','reason':'simular worker interrompido','arguments':{'kind':'node_test'},'package':created['package']}
status,execution=req('POST','/v1/tool-executions',payload)
assert status==201 and execution['status']=='queued',(status,execution)
print(json.dumps({'execution_id':execution['id'],'goal_id':goal_id}))
PY
crash_execution_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-project-execution-crash.json"))["execution_id"])')
db_at_workspace "UPDATE tool_executions SET status='running' WHERE id='$crash_execution_id';" >/dev/null
db_at_workspace "UPDATE job_queue_index SET state='running', lease_owner='worker-caido', lease_generation=lease_generation+1, lease_expires_at_unix=1 WHERE id=(SELECT id FROM jobs WHERE payload->>'execution_id'='$crash_execution_id');" >/dev/null
sudo rm -rf ops/jailer-project-test 2>/dev/null || rm -rf ops/jailer-project-test
sudo mkdir -p "ops/jailer-project-test/firecracker/$crash_execution_id/root"
sudo touch "ops/jailer-project-test/firecracker/$crash_execution_id/root/residuo-do-worker"
sudo env   DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_project_execution_test   FIO_CONTROL_SECRET=segredo-de-controle-sintetico-com-32bytes   FIO_FC_WORKDIR=ops/jailer-project-test   RUST_LOG=warn   target/debug/fio-orchestrator --once >/tmp/fio-project-worker-crash.json
[[ ! -e "ops/jailer-project-test/firecracker/$crash_execution_id" ]]
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-project-worker-crash.json'))
assert run['processed'] is True and run['outcome']=='uncertain',run
PY
crash_status=$(db_at_workspace "SELECT status || ':' || terminal_reason FROM tool_executions WHERE id='$crash_execution_id'")
crash_reservation=$(db_at_workspace "SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='project-test-crash'")
crash_usage=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
crash_audit=$(db_at_workspace "SELECT count(*) FROM tool_policy_audit WHERE execution_id='$crash_execution_id' AND phase='execution' AND result LIKE 'worker interrompido%'")
[[ "$crash_status" == "uncertain:worker_interrupted_execution_uncertain" ]]
[[ "$crash_reservation" == "uncertain" ]]
[[ "$crash_usage" == "2:2" ]]
[[ "$crash_audit" == "1" ]]

# Cancelamento de execução já reivindicada é melhor-esforço: a microVM homônima é destruída e, sem certeza de efeito, a reserva fica incerta sem débito.
python3 - <<'PY' >/tmp/fio-project-execution-running-cancel.json
import base64,http.client,io,json,os,tarfile
created=json.load(open('/tmp/fio-project-execution-created.json'))
cookies=f"fio_session={os.environ['EXEC_SESSION']}; fio_csrf={os.environ['EXEC_CSRF']}"
def req(method,path,payload=None):
    conn=http.client.HTTPConnection('127.0.0.1:4118',timeout=10)
    conn.request(method,path,body=None if payload is None else json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['EXEC_CSRF']})
    r=conn.getresponse(); data=r.read().decode(); conn.close()
    return r.status,json.loads(data) if data else {}
def package_for(script):
    stream=io.BytesIO()
    with tarfile.open(fileobj=stream,mode='w',format=tarfile.USTAR_FORMAT) as tar:
        content=script.encode(); info=tarfile.TarInfo('long.js'); info.size=len(content); info.mode=0o644
        tar.addfile(info,io.BytesIO(content))
    return base64.b64encode(stream.getvalue()).decode()
script="""
console.log('execucao longa iniciada');
setTimeout(() => { console.log('execucao longa concluida indevidamente'); process.exit(0); }, 10000);
"""
package={'format':'node22_script','entry_name':'long.js','command_args':[],'content_base64':package_for(script)}
goal_id=created['goal_id']; project=os.environ['EXEC_PROJECT']
status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'microvm','operation_key':'project-test-running-cancel','worst_case_amount':1,'currency':'USD','reason':'cancelamento em execução'})
assert status==201,(status,reservation)
status,grant=req('POST','/v1/tool-grants',{'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800})
assert status==201,(status,grant)
payload={'idempotency_key':'project-test-running-cancel','tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
 'reservation_key':'project-test-running-cancel','reason':'cancelar microVM em execução','arguments':{'kind':'node_test'},'package':package}
status,execution=req('POST','/v1/tool-executions',payload)
assert status==201 and execution['status']=='queued',(status,execution)
print(json.dumps({'execution_id':execution['id'],'goal_id':goal_id}))
PY
running_cancel_execution_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-project-execution-running-cancel.json"))["execution_id"])')
sudo rm -rf ops/jailer-project-test 2>/dev/null || rm -rf ops/jailer-project-test
run_project_worker >/tmp/fio-project-worker-running-cancel.json & running_worker=$!
for attempt in $(seq 1 100); do
  current_status=$(db_at_workspace "SELECT status FROM tool_executions WHERE id='$running_cancel_execution_id'")
  [[ "$current_status" == "running" ]] && break
  sleep 0.1
  if [[ "$attempt" == 100 ]]; then echo "execução longa não entrou em running" >&2; exit 1; fi
done
for attempt in $(seq 1 1200); do
  sudo -n test -S "ops/jailer-project-test/firecracker/$running_cancel_execution_id/root/control.sock" && break
  sleep 0.05
  if [[ "$attempt" == 1200 ]]; then kill "$running_worker" >/dev/null 2>&1 || true; echo "microVM da execução longa não expôs canal" >&2; exit 1; fi
done
sleep 1
curl -sS -o /tmp/fio-project-exec-body -X POST   -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf"   "$base/v1/tool-executions/$running_cancel_execution_id/cancel"
python3 - <<'PY'
import json
body=json.load(open('/tmp/fio-project-exec-body'))
assert body['status']=='running' and body['cancel_requested'] is True,body
PY
wait "$running_worker"
python3 - <<'PY'
import json
run=json.load(open('/tmp/fio-project-worker-running-cancel.json'))
assert run['processed'] is True and run['outcome'] in ('uncertain','cancelled_before_effect'),run
if run['outcome']=='uncertain':
    assert run.get('error_kind')=='cancelled_during_execution',run
PY
running_cancel_status=$(db_at_workspace "SELECT status || ':' || terminal_reason FROM tool_executions WHERE id='$running_cancel_execution_id'")
running_cancel_reservation=$(db_at_workspace "SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='project-test-running-cancel'")
running_cancel_usage=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
[[ "$running_cancel_status" =~ ^(uncertain:cancelled_during_execution|cancelled:cancelled_before_effect)$ ]]
[[ "$running_cancel_reservation" =~ ^(uncertain|released)$ ]]
[[ "$running_cancel_usage" == "2:2" ]]
[[ ! -e "ops/jailer-project-test/firecracker/$running_cancel_execution_id" ]]

completed_cancel_status=$(curl -sS -o /tmp/fio-project-exec-body -w '%{http_code}' -X POST   -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf"   "$base/v1/tool-executions/$execution_id/cancel")
[[ "$completed_cancel_status" == "409" ]]

login test-github-user-other
other_status=$(curl -sS -o /tmp/fio-project-exec-body -w '%{http_code}' -H "Cookie: fio_session=$session_cookie" "$base/v1/tool-executions/$execution_id")
[[ "$other_status" == "404" ]]

echo "execução de projeto validada: fila durável sem custo/microVM em espera, pacote digestado, concessão/reserva/plano revalidados, Node fixado em microVM KVM exclusiva com rootfs SquashFS e runtime de sistema por snapshot autorizado, pipeline de três comandos com estado efêmero compartilhado/resultados separados, manifesto de dependências do runtime fixado por fonte autorizada e divergência da rootfs falhando antes do efeito, simultaneidade do plano serializada, rede bloqueada, artefato confinado, descarte, custo único reconciliado, bytes de artefato persistidos em evidência sanitizada com segredo bloqueado e staging limpo, cancelamento pendente/em execução com destruição e reconciliação sem custo indevido, recuperação de queda com remoção de resíduo e sem repetição/custo, pacote imutável, repetição sem duplicar e isolamento por espaço"
