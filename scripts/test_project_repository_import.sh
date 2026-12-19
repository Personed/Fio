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

mock_port=4129
bind=127.0.0.1:4130
base="http://${bind}"
mock_log=/tmp/fio-repository-github-mock.log
server_log=/tmp/fio-repository-import-server.log
cat > /tmp/fio-github-repository-mock.py <<'PYMOCK'
import gzip
import io
import json
import sys
import tarfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 4129
VALID = '1' * 40
DELAYED = '2' * 40
REVOKE = '3' * 40
INVALID = '4' * 40
MISSING = '5' * 40
EVIL_REDIRECT = '6' * 40
REQUESTS = []
TOKEN_PERMISSIONS = []
VALID_COUNT = 0
LOCK = threading.Lock()

SCRIPT = r'''
const fs = require('fs');
if (!fs.existsSync('/work/README.md')) {
  console.error('readme_ausente');
  process.exit(3);
}
fs.mkdirSync('/work/out', { recursive: true });
fs.writeFileSync('/work/out/result.json', JSON.stringify({
  repository_import: true,
  readme: fs.readFileSync('/work/README.md', 'utf8').trim(),
}));
console.log('repository-import-ok');
'''
README = 'conteudo sintetico do repositorio\n'


def write_tar(entries, mtime):
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode='w', format=tarfile.USTAR_FORMAT) as tar:
        for item in entries:
            kind, name, data, mode = item
            info = tarfile.TarInfo(name)
            info.mtime = mtime
            info.mode = mode
            if kind == 'dir':
                info.type = tarfile.DIRTYPE
                info.size = 0
                tar.addfile(info)
            elif kind == 'symlink':
                info.type = tarfile.SYMTYPE
                info.linkname = data
                info.size = 0
                tar.addfile(info)
            else:
                payload = data.encode() if isinstance(data, str) else data
                info.type = tarfile.REGTYPE
                info.size = len(payload)
                tar.addfile(info, io.BytesIO(payload))
    return gzip.compress(raw.getvalue(), mtime=mtime)


def valid_archive(variant):
    root = 'octo-org-repo-import-' + VALID[:12]
    directory = ('dir', root + '/', '', 0o755)
    test = ('file', root + '/test.js', SCRIPT, 0o644)
    readme = ('file', root + '/README.md', README, 0o644)
    entries = [directory, test, readme] if variant == 1 else [directory, readme, test]
    return write_tar(entries, 1700000000 + variant)


def delayed_archive(revision):
    root = 'octo-org-repo-import-' + revision[:12]
    return write_tar([
        ('dir', root + '/', '', 0o755),
        ('file', root + '/test.js', SCRIPT, 0o644),
        ('file', root + '/README.md', README, 0o644),
    ], 1700000100)


def invalid_archive():
    root = 'octo-org-repo-import-' + INVALID[:12]
    return write_tar([
        ('dir', root + '/', '', 0o755),
        ('file', root + '/test.js', SCRIPT, 0o644),
        ('symlink', root + '/link.js', '/etc/passwd', 0o777),
    ], 1700000200)


def record(kind, path, auth_valid):
    with LOCK:
        REQUESTS.append({'kind': kind, 'path': path, 'auth_valid': auth_valid})


class Handler(BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        return

    def send_json(self, status, payload):
        body = json.dumps(payload).encode()
        self.send_response(status)
        self.send_header('content-type', 'application/json')
        self.send_header('content-length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        if not self.path.startswith('/app/installations/') or not self.path.endswith('/access_tokens'):
            self.send_json(404, {'error': 'not_found'})
            return
        auth = self.headers.get('authorization', '')
        valid = auth == 'Bearer fio-github-test-mode-app'
        try:
            length = int(self.headers.get('content-length', '0'))
            payload = json.loads(self.rfile.read(length) or b'{}')
            permissions = payload.get('permissions', {})
        except Exception:
            permissions = {}
        with LOCK:
            TOKEN_PERMISSIONS.append(permissions)
        record('token', self.path, valid)
        if not valid:
            self.send_json(401, {'error': 'bad_app_auth'})
            return
        self.send_json(201, {'token': 'test-installation-token', 'expires_at': '2030-01-01T00:00:00Z'})

    def do_GET(self):
        global VALID_COUNT
        if self.path == '/debug/requests':
            with LOCK:
                self.send_json(200, {'requests': list(REQUESTS), 'valid_count': VALID_COUNT, 'token_permissions': list(TOKEN_PERMISSIONS)})
            return
        download_prefix = '/codeload/'
        if self.path.startswith(download_prefix):
            revision = self.path[len(download_prefix):].split('?', 1)[0]
            credential_absent = self.headers.get('authorization') is None
            record('archive-download:' + revision[:4], self.path, credential_absent)
            if not credential_absent:
                self.send_json(403, {'error': 'credential_forwarded_to_download_host'})
                return
            if revision in (DELAYED, REVOKE):
                time.sleep(3)
                payload = delayed_archive(revision)
            elif revision == INVALID:
                payload = invalid_archive()
            elif revision == VALID:
                with LOCK:
                    VALID_COUNT += 1
                    variant = VALID_COUNT
                payload = valid_archive(variant)
            else:
                self.send_json(404, {'error': 'unknown_download'})
                return
            self.send_response(200)
            self.send_header('content-type', 'application/gzip')
            self.send_header('content-length', str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)
            return
        prefix = '/repos/octo-org/repo-import/tarball/'
        if not self.path.startswith(prefix):
            self.send_json(404, {'error': 'not_found'})
            return
        revision = self.path[len(prefix):]
        auth = self.headers.get('authorization', '')
        valid_auth = auth == 'Bearer test-installation-token'
        record('archive-api:' + revision[:4], self.path, valid_auth)
        if not valid_auth:
            self.send_json(401, {'error': 'bad_token'})
            return
        if revision == MISSING:
            self.send_json(404, {'error': 'missing_revision'})
            return
        if revision not in (VALID, DELAYED, REVOKE, INVALID, EVIL_REDIRECT):
            self.send_json(404, {'error': 'unknown_revision'})
            return
        self.send_response(302)
        if revision == EVIL_REDIRECT:
            self.send_header('location', 'http://169.254.169.254/latest/meta-data')
        else:
            self.send_header('location', f'http://127.0.0.1:{PORT}/codeload/{revision}')
        self.send_header('content-length', '0')
        self.end_headers()


server = ThreadingHTTPServer(('127.0.0.1', PORT), Handler)
server.serve_forever()
PYMOCK
python3 /tmp/fio-github-repository-mock.py "$mock_port" >"$mock_log" 2>&1 & mock_pid=$!

sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_project_repository_import_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_project_repository_import_test;
CREATE DATABASE fio_project_repository_import_test OWNER fio_migrator;
SQL

DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_project_repository_import_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_project_repository_import_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
FIO_GITHUB_TEST_MODE=true \
GITHUB_API_BASE="http://127.0.0.1:$mock_port" \
target/debug/fio-server >"$server_log" 2>&1 &
server_pid=$!
cleanup() {
  kill "$server_pid" "$mock_pid" >/dev/null 2>&1 || true
  sudo rm -rf ops/jailer-repository-import 2>/dev/null || true
}
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat "$server_log" >&2; exit 1; fi
done
for attempt in $(seq 1 40); do
  curl -fsS "http://127.0.0.1:$mock_port/debug/requests" >/dev/null 2>&1 && break
  sleep 0.1
  if [[ "$attempt" == 40 ]]; then cat "$mock_log" >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-repo-import-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-repo-import-headers -o /dev/null "$base/v1/auth/github/start"
  local location cookie
  location=$(extract_header location)
  cookie=$(extract_header set-cookie)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  cookie_state=$(printf '%s' "$cookie" | sed -n 's/fio_auth_state=\([^;]*\).*/\1/p')
  curl -sS -D /tmp/fio-repo-import-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$cookie_state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-repo-import-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-repo-import-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}
json_field() { python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1" < /tmp/fio-repo-import-body; }

login test-github-user
owner_session="$session_cookie"; owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-repo-import-body -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field workspace_id)
user=$(json_field user_id)
project=91919191-9191-9191-9191-919191919191
installation=92929292-9292-9292-9292-929292929292
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_project_repository_import_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-importacao-repositorio', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$workspace', '$project', '$installation', 'repo-importacao', 'octo-org/repo-import', 'ready', 'active');
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('$workspace', CURRENT_DATE, (CURRENT_DATE + 7)::date, 100, 'USD');
COMMIT;
SQL

export REPO_BASE_HOST="$bind" REPO_SESSION="$owner_session" REPO_CSRF="$owner_csrf" REPO_PROJECT="$project" REPO_MOCK="127.0.0.1:$mock_port"
python3 - <<'PYCREATE' >/tmp/fio-repository-import-created.json
import http.client,json,os

hostport=os.environ['REPO_BASE_HOST']
session=os.environ['REPO_SESSION']; csrf=os.environ['REPO_CSRF']; project=os.environ['REPO_PROJECT']
cookies=f'fio_session={session}; fio_csrf={csrf}'
VALID='1'*40

def req(method,path,payload=None):
    conn=http.client.HTTPConnection(hostport,timeout=15)
    conn.request(method,path,body=None if payload is None else json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':csrf})
    response=conn.getresponse(); data=response.read().decode(); conn.close()
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return response.status,parsed

def package(revision):
    return {
      'format':'node22_script',
      'entry_name':'test.js',
      'command_args':[],
      'commands':[{'entry_name':'test.js','command_args':[]}],
      'dependencies':[
        {'name':'node','version':'22.12.0','source':'project_runtime_rootfs'},
        {'name':'playwright-core','version':'1.66.1','source':'project_runtime_rootfs'},
        {'name':'chrome-headless-shell','version':'161.0.8219.4','source':'project_runtime_rootfs'},
        {'name':'ffmpeg','version':'1013','source':'project_runtime_rootfs'},
        {'name':'dejavu-fonts','version':'2.37','source':'project_runtime_rootfs'},
      ],
      'source':{'kind':'github_repository_archive','revision':revision},
    }

goal_payload={
 'idempotency_key':'repo-import-goal','title':'Executar teste de repositório','action':'importar revisão autorizada',
 'success_condition':'execução em microVM sem credencial no convidado','project_id':project,'priority':10,'budget_amount':20,
 'budget_currency':'USD','request_text':'Importação sintética autorizada.','expected_outcome':'Revisão executada isoladamente.',
 'request_origin':'manual_paste','sources':[{'key':'pedido','kind':'conversation','version':'v1','origin':'manual_paste','digest':'e'*64,'metadata':{}}],
 'criteria':[{'key':'c1','description':'repositório executado','required':True,'expected_proof':{'kind':'check'},'review_policy':'required','source_versions':{'pedido':'v1'}}],
}
status,goal=req('POST','/v1/goals',goal_payload)
assert status==201,(status,goal)
goal_id=goal['id']

def create_execution(suffix,revision):
    reserve={'operation_kind':'microvm','operation_key':'repo-import-'+suffix,'worst_case_amount':1,'currency':'USD','reason':'importação autorizada'}
    status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',reserve)
    assert status==201,(status,reservation)
    grant={'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800}
    status,grant_body=req('POST','/v1/tool-grants',grant)
    assert status==201,(status,grant_body)
    payload={'idempotency_key':'repo-import-'+suffix,'tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
      'reservation_key':'repo-import-'+suffix,'reason':'importar revisão de repositório autorizada','arguments':{'kind':'node_test','criterion_key':'c1'},'package':package(revision)}
    status,execution=req('POST','/v1/tool-executions',payload)
    assert status==201,(status,execution)
    return payload,execution

payload,execution=create_execution('valid',VALID)
assert execution['status']=='admitting',execution
status,repeat=req('POST','/v1/tool-executions',payload)
assert status==200 and repeat['id']==execution['id'] and repeat['status'] in ('admitting','queued'),(status,repeat)
invalid_revision_payload=dict(payload)
invalid_revision_payload['idempotency_key']='repo-import-invalid-revision'
invalid_revision_payload['package']=package('A'*40)
status,invalid_revision=req('POST','/v1/tool-executions',invalid_revision_payload)
assert status==400 and invalid_revision.get('error')=='invalid_execution_repository_revision',(status,invalid_revision)
both_payload=dict(payload)
both_payload['idempotency_key']='repo-import-both-sources'
both_payload['package']=dict(package(VALID))
both_payload['package']['content_base64']='AA=='
status,both=req('POST','/v1/tool-executions',both_payload)
assert status==400 and both.get('error')=='invalid_execution_package_source',(status,both)
executable_payload=dict(payload)
executable_payload['idempotency_key']='repo-import-executable-source'
executable_payload['package']=dict(package(VALID))
executable_payload['package']['format']='executable'
executable_payload['package']['dependencies']=[]
status,executable_source=req('POST','/v1/tool-executions',executable_payload)
assert status==400 and executable_source.get('error')=='invalid_execution_package_source',(status,executable_source)
print(json.dumps({'goal_id':goal_id,'execution_id':execution['id'],'valid_revision':VALID,'package':payload['package']}))
PYCREATE
execution_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-repository-import-created.json"))["execution_id"])')
goal_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-repository-import-created.json"))["goal_id"])')

db_at_workspace() {
  PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_project_repository_import_test -Atc \
    "SELECT set_config('app.workspace_id', '$workspace', false); $1" | tail -1
}
initial_counts=$(db_at_workspace "SELECT (SELECT count(*) FROM project_execution_packages WHERE execution_id='$execution_id') || ':' || (SELECT count(*) FROM jobs WHERE kind='project_package_prepare' AND payload->>'execution_id'='$execution_id') || ':' || (SELECT count(*) FROM jobs WHERE kind='project.test_run' AND payload->>'execution_id'='$execution_id')")
[[ "$initial_counts" == "0:1:0" || "$initial_counts" == "1:1:1" ]]
usage_before_prepare=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
[[ "$usage_before_prepare" == "0:0" ]]

for attempt in $(seq 1 100); do
  prepared=$(db_at_workspace "SELECT execution.status || ':' || (SELECT count(*) FROM project_execution_packages WHERE execution_id=execution.id) FROM tool_executions execution WHERE execution.id='$execution_id'")
  [[ "$prepared" == "queued:1" ]] && break
  sleep 0.1
  if [[ "$attempt" == 100 ]]; then
    echo "preparação da revisão não concluiu: $prepared" >&2
    cat "$server_log" >&2
    exit 1
  fi
done
first_digest=$(db_at_workspace "SELECT package_digest FROM project_execution_packages WHERE execution_id='$execution_id'")
[[ "$first_digest" =~ ^[0-9a-f]{64}$ ]]

sudo rm -rf ops/jailer-repository-import 2>/dev/null || rm -rf ops/jailer-repository-import
sudo env \
  DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_project_repository_import_test \
  FIO_CONTROL_SECRET=segredo-de-controle-sintetico-com-32bytes \
  FIO_FC_WORKDIR=ops/jailer-repository-import \
  RUST_LOG=warn \
  target/debug/fio-orchestrator --once | tee /tmp/fio-repository-worker-valid.json >/dev/null
python3 - <<'PYVALIDRUN'
import json
run=json.load(open('/tmp/fio-repository-worker-valid.json'))
assert run['processed'] is True and run['outcome']=='completed',run
assert run['exit_code']==0 and run['timed_out'] is False and run['destroyed_at']>0,run
PYVALIDRUN
curl -sS -o /tmp/fio-repo-import-body -H "Cookie: fio_session=$owner_session" "$base/v1/tool-executions/$execution_id"
python3 - <<'PYVALIDRESULT'
import json
body=json.load(open('/tmp/fio-repo-import-body'))
assert body['status']=='completed',body
result=body['result']
assert result['outcome']=='passed' and result['exit_code']==0,result
assert result['microvm_id'] and result['destroyed_at_epoch_seconds']>0,result
assert result['network']=='default_deny',result
assert result['pipeline']['command_count']==1,result
assert result['dependencies'][0]['name']=='node',result
PYVALIDRESULT

# Segunda resposta do mesmo commit chega com ordem/metadados de tar/gzip diferentes; o digest normalizado precisa ser o mesmo.
python3 - <<'PYSECOND' >/tmp/fio-repository-import-second.json
import http.client,json,os
hostport=os.environ['REPO_BASE_HOST']; session=os.environ['REPO_SESSION']; csrf=os.environ['REPO_CSRF']; project=os.environ['REPO_PROJECT']
created=json.load(open('/tmp/fio-repository-import-created.json'))
goal_id=created['goal_id']; VALID=created['valid_revision']; package=created['package']
cookies=f'fio_session={session}; fio_csrf={csrf}'
def req(method,path,payload=None):
    conn=http.client.HTTPConnection(hostport,timeout=15)
    conn.request(method,path,body=None if payload is None else json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':csrf})
    response=conn.getresponse(); data=response.read().decode(); conn.close()
    return response.status,json.loads(data) if data else {}
status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'microvm','operation_key':'repo-import-valid-2','worst_case_amount':1,'currency':'USD','reason':'repetição determinística'})
assert status==201,(status,reservation)
status,grant=req('POST','/v1/tool-grants',{'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800})
assert status==201,(status,grant)
payload={'idempotency_key':'repo-import-valid-2','tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
 'reservation_key':'repo-import-valid-2','reason':'comprovar normalização determinística','arguments':{'kind':'node_test','criterion_key':'c1'},'package':package}
status,execution=req('POST','/v1/tool-executions',payload)
assert status==201 and execution['status']=='admitting',(status,execution)
print(json.dumps({'execution_id':execution['id'],'goal_id':goal_id}))
PYSECOND
second_execution_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-repository-import-second.json"))["execution_id"])')
for attempt in $(seq 1 100); do
  prepared=$(db_at_workspace "SELECT execution.status || ':' || (SELECT count(*) FROM project_execution_packages WHERE execution_id=execution.id) FROM tool_executions execution WHERE execution.id='$second_execution_id'")
  [[ "$prepared" == "queued:1" ]] && break
  sleep 0.1
  if [[ "$attempt" == 100 ]]; then echo "segunda preparação não concluiu: $prepared" >&2; exit 1; fi
done
second_digest=$(db_at_workspace "SELECT package_digest FROM project_execution_packages WHERE execution_id='$second_execution_id'")
[[ "$second_digest" == "$first_digest" ]]
curl -sS -o /tmp/fio-repo-import-body -X POST -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf" "$base/v1/tool-executions/$second_execution_id/cancel"
python3 - <<'PYCANCELQUEUED'
import json
body=json.load(open('/tmp/fio-repo-import-body'))
assert body['status']=='cancelled',body
PYCANCELQUEUED
second_reservation=$(db_at_workspace "SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='repo-import-valid-2'")
[[ "$second_reservation" == "released" ]]

# Cancelamento enquanto o download está em andamento não permite pacote, microVM nem custo mesmo quando a resposta chega depois.
python3 - <<'PYCANCELPREP' >/tmp/fio-repository-import-cancel-prepare.json
import http.client,json,os
hostport=os.environ['REPO_BASE_HOST']; session=os.environ['REPO_SESSION']; csrf=os.environ['REPO_CSRF']; project=os.environ['REPO_PROJECT']
created=json.load(open('/tmp/fio-repository-import-created.json'))
goal_id=created['goal_id']; package=created['package']; package=dict(package)
package['source']={'kind':'github_repository_archive','revision':'2'*40}
cookies=f'fio_session={session}; fio_csrf={csrf}'
def req(method,path,payload=None):
    conn=http.client.HTTPConnection(hostport,timeout=15)
    conn.request(method,path,body=None if payload is None else json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':csrf})
    response=conn.getresponse(); data=response.read().decode(); conn.close()
    return response.status,json.loads(data) if data else {}
suffix='cancel-prepare'
status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'microvm','operation_key':'repo-import-'+suffix,'worst_case_amount':1,'currency':'USD','reason':'cancelamento durante preparação'})
assert status==201,(status,reservation)
status,grant=req('POST','/v1/tool-grants',{'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800})
assert status==201,(status,grant)
payload={'idempotency_key':'repo-import-'+suffix,'tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
 'reservation_key':'repo-import-'+suffix,'reason':'cancelar importação em preparação','arguments':{'kind':'node_test','criterion_key':'c1'},'package':package}
status,execution=req('POST','/v1/tool-executions',payload)
assert status==201 and execution['status']=='admitting',(status,execution)
print(json.dumps({'execution_id':execution['id'],'goal_id':goal_id}))
PYCANCELPREP
cancel_prepare_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-repository-import-cancel-prepare.json"))["execution_id"])')
for attempt in $(seq 1 50); do
  archive_seen=$(curl -fsS "http://127.0.0.1:$mock_port/debug/requests" | python3 -c 'import json,sys; data=json.load(sys.stdin); print(sum(1 for item in data["requests"] if item["kind"]=="archive-api:2222"))')
  [[ "$archive_seen" == "1" ]] && break
  sleep 0.1
  if [[ "$attempt" == 50 ]]; then echo "download adiado não foi iniciado" >&2; exit 1; fi
done
curl -sS -o /tmp/fio-repo-import-body -X POST -H "Cookie: fio_session=$owner_session; fio_csrf=$owner_csrf" -H "x-fio-csrf: $owner_csrf" "$base/v1/tool-executions/$cancel_prepare_id/cancel"
python3 - <<'PYCANCELPREPCHECK'
import json
body=json.load(open('/tmp/fio-repo-import-body'))
assert body['status']=='cancelled',body
PYCANCELPREPCHECK
sleep 4
cancel_prepare_counts=$(db_at_workspace "SELECT (SELECT count(*) FROM project_execution_packages WHERE execution_id='$cancel_prepare_id') || ':' || (SELECT count(*) FROM jobs WHERE kind='project.test_run' AND payload->>'execution_id'='$cancel_prepare_id') || ':' || (SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='repo-import-cancel-prepare')")
[[ "$cancel_prepare_counts" == "0:0:released" ]]

# Revogação da instalação entre admissão e finalização falha fechada antes de microVM/custo.
python3 - <<'PYREVOKE' >/tmp/fio-repository-import-revoked.json
import http.client,json,os
hostport=os.environ['REPO_BASE_HOST']; session=os.environ['REPO_SESSION']; csrf=os.environ['REPO_CSRF']; project=os.environ['REPO_PROJECT']
created=json.load(open('/tmp/fio-repository-import-created.json'))
goal_id=created['goal_id']; package=dict(created['package'])
package['source']={'kind':'github_repository_archive','revision':'3'*40}
cookies=f'fio_session={session}; fio_csrf={csrf}'
def req(method,path,payload=None):
    conn=http.client.HTTPConnection(hostport,timeout=15)
    conn.request(method,path,body=None if payload is None else json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':csrf})
    response=conn.getresponse(); data=response.read().decode(); conn.close()
    return response.status,json.loads(data) if data else {}
suffix='revoke-prepare'
status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'microvm','operation_key':'repo-import-'+suffix,'worst_case_amount':1,'currency':'USD','reason':'revogação durante preparação'})
assert status==201,(status,reservation)
status,grant=req('POST','/v1/tool-grants',{'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800})
assert status==201,(status,grant)
payload={'idempotency_key':'repo-import-'+suffix,'tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
 'reservation_key':'repo-import-'+suffix,'reason':'provar revogação antes do efeito','arguments':{'kind':'node_test','criterion_key':'c1'},'package':package}
status,execution=req('POST','/v1/tool-executions',payload)
assert status==201 and execution['status']=='admitting',(status,execution)
print(json.dumps({'execution_id':execution['id'],'goal_id':goal_id}))
PYREVOKE
revoked_execution_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-repository-import-revoked.json"))["execution_id"])')
for attempt in $(seq 1 50); do
  archive_seen=$(curl -fsS "http://127.0.0.1:$mock_port/debug/requests" | python3 -c 'import json,sys; data=json.load(sys.stdin); print(sum(1 for item in data["requests"] if item["kind"]=="archive-api:3333"))')
  [[ "$archive_seen" == "1" ]] && break
  sleep 0.1
  if [[ "$attempt" == 50 ]]; then echo "download de revogação não foi iniciado" >&2; exit 1; fi
done
db_at_workspace "UPDATE installations SET status='suspended' WHERE id='$installation';" >/dev/null
for attempt in $(seq 1 80); do
  revoked_state=$(db_at_workspace "SELECT status || ':' || terminal_reason FROM tool_executions WHERE id='$revoked_execution_id'")
  [[ "$revoked_state" == "failed:installation_not_active" ]] && break
  sleep 0.1
  if [[ "$attempt" == 80 ]]; then echo "revogação não falhou fechada: $revoked_state" >&2; exit 1; fi
done
revoked_counts=$(db_at_workspace "SELECT (SELECT count(*) FROM project_execution_packages WHERE execution_id='$revoked_execution_id') || ':' || (SELECT count(*) FROM jobs WHERE kind='project.test_run' AND payload->>'execution_id'='$revoked_execution_id') || ':' || (SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='repo-import-revoke-prepare')")
[[ "$revoked_counts" == "0:0:released" ]]
db_at_workspace "UPDATE installations SET status='active' WHERE id='$installation';" >/dev/null

# Mudança do repositório alvo entre admissão e finalização expira a intenção antes da microVM.
python3 - <<'PYRENAMED' >/tmp/fio-repository-import-renamed.json
import http.client,json,os
hostport=os.environ['REPO_BASE_HOST']; session=os.environ['REPO_SESSION']; csrf=os.environ['REPO_CSRF']; project=os.environ['REPO_PROJECT']
created=json.load(open('/tmp/fio-repository-import-created.json'))
goal_id=created['goal_id']; package=dict(created['package'])
package['source']={'kind':'github_repository_archive','revision':'3'*40}
cookies=f'fio_session={session}; fio_csrf={csrf}'
def req(method,path,payload=None):
    conn=http.client.HTTPConnection(hostport,timeout=15)
    conn.request(method,path,body=None if payload is None else json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':csrf})
    response=conn.getresponse(); data=response.read().decode(); conn.close()
    return response.status,json.loads(data) if data else {}
suffix='rename-prepare'
status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'microvm','operation_key':'repo-import-'+suffix,'worst_case_amount':1,'currency':'USD','reason':'mudança de alvo durante preparação'})
assert status==201,(status,reservation)
status,grant=req('POST','/v1/tool-grants',{'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800})
assert status==201,(status,grant)
payload={'idempotency_key':'repo-import-'+suffix,'tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
 'reservation_key':'repo-import-'+suffix,'reason':'provar expiração por mudança de alvo','arguments':{'kind':'node_test','criterion_key':'c1'},'package':package}
status,execution=req('POST','/v1/tool-executions',payload)
assert status==201 and execution['status']=='admitting',(status,execution)
print(json.dumps({'execution_id':execution['id'],'goal_id':goal_id}))
PYRENAMED
renamed_execution_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-repository-import-renamed.json"))["execution_id"])')
for attempt in $(seq 1 50); do
  archive_seen=$(curl -fsS "http://127.0.0.1:$mock_port/debug/requests" | python3 -c 'import json,sys; data=json.load(sys.stdin); print(sum(1 for item in data["requests"] if item["kind"]=="archive-api:3333"))')
  [[ "$archive_seen" == "2" ]] && break
  sleep 0.1
  if [[ "$attempt" == 50 ]]; then echo "download de renomeação não foi iniciado" >&2; exit 1; fi
done
db_at_workspace "UPDATE projects SET name='octo-org/repo-renomeado' WHERE id='$project';" >/dev/null
for attempt in $(seq 1 80); do
  renamed_state=$(db_at_workspace "SELECT status || ':' || terminal_reason FROM tool_executions WHERE id='$renamed_execution_id'")
  [[ "$renamed_state" == "failed:repository_prepare_policy_changed" ]] && break
  sleep 0.1
  if [[ "$attempt" == 80 ]]; then echo "mudança de alvo não falhou fechada: $renamed_state" >&2; exit 1; fi
done
renamed_counts=$(db_at_workspace "SELECT (SELECT count(*) FROM project_execution_packages WHERE execution_id='$renamed_execution_id') || ':' || (SELECT count(*) FROM jobs WHERE kind='project.test_run' AND payload->>'execution_id'='$renamed_execution_id') || ':' || (SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='repo-import-rename-prepare')")
[[ "$renamed_counts" == "0:0:released" ]]
db_at_workspace "UPDATE projects SET name='octo-org/repo-import' WHERE id='$project';" >/dev/null

# Arquivo com symlink é rejeitado antes da microVM; revisão ausente também falha sem custo.
python3 - <<'PYNEGATIVE' >/tmp/fio-repository-import-negative.json
import http.client,json,os
hostport=os.environ['REPO_BASE_HOST']; session=os.environ['REPO_SESSION']; csrf=os.environ['REPO_CSRF']; project=os.environ['REPO_PROJECT']
created=json.load(open('/tmp/fio-repository-import-created.json'))
goal_id=created['goal_id']; base_package=created['package']
cookies=f'fio_session={session}; fio_csrf={csrf}'
def req(method,path,payload=None):
    conn=http.client.HTTPConnection(hostport,timeout=15)
    conn.request(method,path,body=None if payload is None else json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':csrf})
    response=conn.getresponse(); data=response.read().decode(); conn.close()
    return response.status,json.loads(data) if data else {}
def create(suffix,revision):
    package=dict(base_package); package['source']={'kind':'github_repository_archive','revision':revision}
    status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'microvm','operation_key':'repo-import-'+suffix,'worst_case_amount':1,'currency':'USD','reason':'prova negativa de importação'})
    assert status==201,(status,reservation)
    status,grant=req('POST','/v1/tool-grants',{'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800})
    assert status==201,(status,grant)
    payload={'idempotency_key':'repo-import-'+suffix,'tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
     'reservation_key':'repo-import-'+suffix,'reason':'prova negativa de importação','arguments':{'kind':'node_test','criterion_key':'c1'},'package':package}
    status,execution=req('POST','/v1/tool-executions',payload)
    assert status==201,(status,execution)
    return execution['id']
print(json.dumps({'invalid_id':create('invalid-archive','4'*40),'missing_id':create('missing-archive','5'*40),'evil_id':create('evil-redirect','6'*40)}))
PYNEGATIVE
invalid_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-repository-import-negative.json"))["invalid_id"])')
missing_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-repository-import-negative.json"))["missing_id"])')
evil_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-repository-import-negative.json"))["evil_id"])')
for attempt in $(seq 1 100); do
  invalid_state=$(db_at_workspace "SELECT status || ':' || terminal_reason FROM tool_executions WHERE id='$invalid_id'")
  missing_state=$(db_at_workspace "SELECT status || ':' || terminal_reason FROM tool_executions WHERE id='$missing_id'")
  evil_state=$(db_at_workspace "SELECT status || ':' || terminal_reason FROM tool_executions WHERE id='$evil_id'")
  [[ "$invalid_state" == "failed:repository_archive_invalid" && "$missing_state" == "failed:repository_archive_unavailable" && "$evil_state" == "failed:repository_archive_invalid" ]] && break
  sleep 0.1
  if [[ "$attempt" == 100 ]]; then echo "falhas negativas não reconciliaram: $invalid_state / $missing_state / $evil_state" >&2; exit 1; fi
done
negative_counts=$(db_at_workspace "SELECT (SELECT count(*) FROM project_execution_packages WHERE execution_id IN ('$invalid_id','$missing_id','$evil_id')) || ':' || (SELECT count(*) FROM jobs WHERE kind='project.test_run' AND payload->>'execution_id' IN ('$invalid_id','$missing_id','$evil_id')) || ':' || (SELECT count(*) FROM cost_reservations WHERE operation_key IN ('repo-import-invalid-archive','repo-import-missing-archive','repo-import-evil-redirect') AND state='released')")
[[ "$negative_counts" == "0:0:3" ]]

# Uma preparação cujo trabalho morre sem resposta é reconciliada como falha antes do efeito, sem custo.
python3 - <<'PYDEADPREP' >/tmp/fio-repository-import-dead-prepare.json
import http.client,json,os
hostport=os.environ['REPO_BASE_HOST']; session=os.environ['REPO_SESSION']; csrf=os.environ['REPO_CSRF']; project=os.environ['REPO_PROJECT']
created=json.load(open('/tmp/fio-repository-import-created.json'))
goal_id=created['goal_id']; package=created['package']
cookies=f'fio_session={session}; fio_csrf={csrf}'
def req(method,path,payload=None):
    conn=http.client.HTTPConnection(hostport,timeout=15)
    conn.request(method,path,body=None if payload is None else json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':csrf})
    response=conn.getresponse(); data=response.read().decode(); conn.close()
    return response.status,json.loads(data) if data else {}
suffix='dead-prepare'
status,reservation=req('POST',f'/v1/goals/{goal_id}/cost-reservations',{'operation_kind':'microvm','operation_key':'repo-import-'+suffix,'worst_case_amount':1,'currency':'USD','reason':'reconciliação de preparação morta'})
assert status==201,(status,reservation)
status,grant=req('POST','/v1/tool-grants',{'capability':'test','project_id':project,'goal_id':goal_id,'max_cost_amount':1,'currency':'USD','uses_allowed':1,'valid_until_unix':4102444800})
assert status==201,(status,grant)
payload={'idempotency_key':'repo-import-'+suffix,'tool_key':'project.test_run','project_id':project,'goal_id':goal_id,
 'reservation_key':'repo-import-'+suffix,'reason':'provar reconciliação de preparação morta','delay_seconds':2,
 'arguments':{'kind':'node_test','criterion_key':'c1'},'package':package}
status,execution=req('POST','/v1/tool-executions',payload)
assert status==201 and execution['status']=='admitting',(status,execution)
print(json.dumps({'execution_id':execution['id'],'goal_id':goal_id}))
PYDEADPREP
dead_prepare_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-repository-import-dead-prepare.json"))["execution_id"])')
db_at_workspace "UPDATE job_queue_index SET state='dead', lease_owner=NULL, lease_expires_at_unix=NULL WHERE kind='project_package_prepare' AND id IN (SELECT id FROM jobs WHERE payload->>'execution_id'='$dead_prepare_id');" >/dev/null
for attempt in $(seq 1 80); do
  dead_state=$(db_at_workspace "SELECT status || ':' || terminal_reason FROM tool_executions WHERE id='$dead_prepare_id'")
  [[ "$dead_state" == "failed:repository_prepare_worker_exhausted" ]] && break
  sleep 0.1
  if [[ "$attempt" == 80 ]]; then echo "preparação morta não reconciliou: $dead_state" >&2; exit 1; fi
done
dead_counts=$(db_at_workspace "SELECT (SELECT count(*) FROM project_execution_packages WHERE execution_id='$dead_prepare_id') || ':' || (SELECT count(*) FROM jobs WHERE kind='project.test_run' AND payload->>'execution_id'='$dead_prepare_id') || ':' || (SELECT state FROM cost_reservations WHERE operation_kind='microvm' AND operation_key='repo-import-dead-prepare')")
[[ "$dead_counts" == "0:0:released" ]]

usage_final=$(db_at_workspace "SELECT count(*) || ':' || COALESCE(sum(amount),0) FROM usage_entries WHERE goal_id='$goal_id'")
preparation_audit=$(db_at_workspace "SELECT COALESCE(sum((decision='allowed')::int),0) || ':' || COALESCE(sum((decision='denied')::int),0) FROM tool_policy_audit WHERE phase='preparation'")
reservation_states=$(db_at_workspace "SELECT COALESCE(sum((state='released')::int),0) || ':' || COALESCE(sum((state='settled')::int),0) FROM cost_reservations WHERE operation_kind='microvm'")
[[ "$preparation_audit" == "2:6" ]]
[[ "$reservation_states" == "8:1" ]]
mock_debug=$(curl -fsS "http://127.0.0.1:$mock_port/debug/requests")
token_requests=$(printf '%s' "$mock_debug" | python3 -c 'import json,sys; data=json.load(sys.stdin); print(str(sum(1 for item in data["requests"] if item["kind"]=="token" and item["auth_valid"]))+":"+str(sum(1 for item in data["requests"] if item["kind"].startswith("archive-api:") and item["auth_valid"]))+":"+str(sum(1 for item in data["requests"] if item["kind"].startswith("archive-download:") and item["auth_valid"])))')
evil_downloads=$(printf '%s' "$mock_debug" | python3 -c 'import json,sys; data=json.load(sys.stdin); print(sum(1 for item in data["requests"] if item["kind"].startswith("archive-download:6666")))')
token_scopes=$(printf '%s' "$mock_debug" | python3 -c 'import json,sys; data=json.load(sys.stdin); print(str(len(data["token_permissions"]))+":"+str(sum(1 for item in data["token_permissions"] if item=={"contents":"read"})))')
[[ "$usage_final" == "1:1" ]]
[[ "$token_requests" == "8:8:6" ]]
[[ "$evil_downloads" == "0" ]]
[[ "$token_scopes" == "8:8" ]]

# Outro espaço não lê a intenção, a fonte nem a execução pelo identificador.
login test-github-user-other
other_session="$session_cookie"
curl -sS -o /tmp/fio-repo-import-body -H "Cookie: fio_session=$other_session" "$base/v1/auth/session"
other_workspace=$(json_field workspace_id)
other_status=$(curl -sS -o /tmp/fio-repo-import-body -w '%{http_code}' -H "Cookie: fio_session=$other_session" "$base/v1/tool-executions/$execution_id")
[[ "$other_status" == "404" ]]
cross_sources=$(PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_project_repository_import_test -Atc "SELECT set_config('app.workspace_id', '$other_workspace', false); SELECT count(*) FROM project_execution_package_sources WHERE execution_id='$execution_id'" | tail -1)
[[ "$cross_sources" == "0" ]]

echo "importação de repositório validada: revisão GitHub exata baixada somente no servidor com credencial fora da microVM, tar normalizado deterministicamente, execução KVM real, digest estável, cancelamento em preparação, revogação/mudança de alvo antes do efeito, recuperação de preparação morta, symlink/revisão ausente/redirecionamento fora do host autorizado sem custo e repetição sem duplicar efeito"
