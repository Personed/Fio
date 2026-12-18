#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_evidence_v29_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_evidence_v29_test;
CREATE DATABASE fio_evidence_v29_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4115
base="http://${bind}"
rm -rf /tmp/fio-evidence-v29-test
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_evidence_v29_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_evidence_v29_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
FIO_EVIDENCE_DIR=/tmp/fio-evidence-v29-test \
target/debug/fio-server >/tmp/fio-evidence-v29-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-evidence-v29-flow.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-evidence-v29-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-evidence-v29-headers -o /dev/null "$base/v1/auth/github/start"
  local location
  location=$(extract_header location)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  curl -sS -D /tmp/fio-evidence-v29-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-evidence-v29-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-evidence-v29-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}

login test-github-user
owner_session="$session_cookie"; owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-evidence-v29-body -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(python3 -c 'import json; print(json.load(open("/tmp/fio-evidence-v29-body"))["workspace_id"])')
user=$(python3 -c 'import json; print(json.load(open("/tmp/fio-evidence-v29-body"))["user_id"])')
project=bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb
installation=aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_evidence_v29_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-v29', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$workspace', '$project', '$installation', 'repo-v29', 'sintetico/v29-offline', 'ready', 'active');
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('$workspace', CURRENT_DATE, (CURRENT_DATE + 7)::date, 100, 'USD');
COMMIT;
SQL

login test-github-user-other
other_session="$session_cookie"; other_csrf="$csrf_cookie"
export EVIDENCE_V29_BASE="$base" OWNER_SESSION="$owner_session" OWNER_CSRF="$owner_csrf" OTHER_SESSION="$other_session" OTHER_CSRF="$other_csrf" PROJECT="$project" WORKSPACE="$workspace"
python3 - <<'PY' >/tmp/fio-evidence-v29-import.json
import base64, hashlib, http.client, json, os, pathlib

conn=http.client.HTTPConnection('127.0.0.1:4115')
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
csrf=os.environ['OWNER_CSRF']; project=os.environ['PROJECT']; workspace=os.environ['WORKSPACE']
root=pathlib.Path('docs/evidence/f55-v29')
fixture=pathlib.Path('scripts/fixtures/v29_offline.js')
if not root.is_dir() or not fixture.is_file():
    raise SystemExit('evidência V29 ou fixture ausente')

def req(method,path,payload=None,auth=True,csrf_token=True,raw=False,cookie_header=None,csrf_value=None):
    body=None if payload is None else json.dumps(payload)
    headers={'content-type':'application/json'}
    if auth: headers['cookie']=cookie_header or cookies
    if csrf_token: headers['x-fio-csrf']=csrf_value or csrf
    conn.request(method,path,body=body,headers=headers)
    response=conn.getresponse(); data=response.read()
    if raw: return response.status,data,dict(response.getheaders())
    text=data.decode()
    try: parsed=json.loads(text) if text else {}
    except json.JSONDecodeError: parsed={'raw':text}
    return response.status,parsed

def need(status, expected, label):
    if status != expected: raise SystemExit(f'{label}: esperado {expected}, observado {status}')

def b64(data): return base64.b64encode(data).decode()
def sha256(data): return hashlib.sha256(data).hexdigest()

assertions=json.loads((root/'assertions.json').read_bytes())
if assertions['classification']!='functional_pass' or assertions['video_validation']['invalid_video_evidence']:
    raise SystemExit('evidência V29 versionada não está íntegra')
fixture_digest=sha256(fixture.read_bytes())
base_digest=assertions['manifests']['base']['manifest_digest']
candidate_digest=assertions['manifests']['candidate']['manifest_digest']
run=json.loads((root/'v29-run.json').read_bytes())
operation=run['operation_id']

goal={
 'idempotency_key':'goal-evidence-v29','title':'Comprovar edição offline concorrente','action':'guardar prova V29',
 'success_condition':'evidência V29 disponível por critério','project_id':project,'priority':10,'budget_amount':100,
 'budget_currency':'USD','request_text':'Demonstração sintética V29.','expected_outcome':'Manifestos e artefatos íntegros.',
 'request_origin':'internal','criteria':[],'clients':[],'sources':[],'criterion_links':[],
}
status,body=req('POST','/v1/goals',goal,auth=False); need(status,401,'sem sessão')
status,body=req('POST','/v1/goals',goal,csrf_token=False); need(status,403,'sem csrf')
status,body=req('POST','/v1/goals',goal); need(status,201,'criar objetivo')
goal_id=body['id']

artifact_map={
 'c1':['assertions.json','candidate-c1-reopen.png'],
 'c2':['candidate-c2-reconnected.png'],
 'c3':['candidate-distinct-a.webm','candidate-distinct-a.png','candidate-distinct-b.png'],
 'c4':['candidate-conflict-a.webm','candidate-conflict-choice.png','candidate-final-a.png','candidate-final-b.png','descricao.txt'],
}
formats={
 '.json':('json','application/json'),
 '.txt':('text','text/plain'),
 '.png':('image','image/png'),
 '.webm':('video','video/webm'),
}
manifests={}
objects={}
links={}
for key,names in artifact_map.items():
    upper=key.upper()
    criterion=assertions['criteria'][upper]
    manifest={
     'criterion_key':key,
     'repositories':['sintetico/v29-offline'],
     'base_revision':base_digest,
     'tree_revision':candidate_digest,
     'environment':'firecracker-kvm-v29-sintetico',
     'environment_details':{
       'runner':assertions['environment']['runner'],
       'microvm_id':run['microvm_id'],
       'operation_id':operation,
       'network_control':assertions['environment']['network_control'],
       'clock_control':assertions['environment']['clock_control'],
       'external_network':assertions['environment']['external_network'],
     },
     'test_name':'fio-v29-offline-assertions-v1',
     'test_digest':fixture_digest,
     'test_result':'passed',
     'output_summary':f"{upper}: {criterion['description']} — resultado {criterion['result']} com controle negativo detectado",
     'origin':'kvm',
     'clock_source':'playwright_clock_install',
     'retention_days':3,
     'assertions':[{
       'criterion_key':key,
       'result':criterion['result'],
       'proof_status':criterion['proof_status'],
       'negative_result':criterion['negative_result'],
       'statement':criterion['description'],
     }],
     'idempotency_key':f'v29-{key}-manifest',
    }
    status,created=req('POST',f'/v1/goals/{goal_id}/evidence-manifests',manifest); need(status,201,f'criar manifesto {key}')
    status,replay=req('POST',f'/v1/goals/{goal_id}/evidence-manifests',manifest); need(status,200,f'replay manifesto {key}')
    if replay['id']!=created['id']: raise SystemExit(f'replay divergiu em {key}')
    manifests[key]=created['id']
    objects[key]={}
    for name in names:
        data=(root/name).read_bytes()
        suffix=pathlib.Path(name).suffix
        fmt,media=formats[suffix]
        object_kind='client_media' if suffix in ('.json','.txt') else 'technical_original'
        payload={
          'object_kind':object_kind,
          'artifact_format':fmt,
          'file_name':name,
          'media_type':media,
          'content_base64':b64(data),
          'idempotency_key':f'v29-{key}-{name}',
        }
        status,obj=req('POST',f"/v1/evidence-manifests/{created['id']}/objects",payload); need(status,201,f'upload {name}')
        if obj['sha256']!=sha256(data) or obj['size_bytes']!=len(data) or obj['state']!='active':
            raise SystemExit(f'objeto {name} não preservou digest/tamanho/estado')
        expected_status='passed' if object_kind=='client_media' else 'restricted_original'
        if obj['sanitization_status']!=expected_status:
            raise SystemExit(f'objeto {name} com sanitização inesperada: {obj["sanitization_status"]}')
        status,replayed=req('POST',f"/v1/evidence-manifests/{created['id']}/objects",payload); need(status,200,f'replay {name}')
        if replayed['id']!=obj['id']: raise SystemExit(f'replay divergiu para {name}')
        objects[key][name]={'id':obj['id'],'sha256':obj['sha256'],'bytes':len(data)}

# Um link curto autorizado serve os bytes íntegros do vídeo de conflito; outro espaço não cria link nem lê.
video=objects['c4']['candidate-conflict-a.webm']['id']
status,link=req('POST',f'/v1/evidence-objects/{video}/links',{'ttl_seconds':120}); need(status,201,'criar link de vídeo')
status,content,headers=req('GET',link['path'],raw=True,csrf_token=False); need(status,200,'ler vídeo por link')
expected=(root/'candidate-conflict-a.webm').read_bytes()
if content!=expected: raise SystemExit('bytes do vídeo divergiram após transporte F26')
if headers.get('Cache-Control',headers.get('cache-control'))!='private, no-store':
    raise SystemExit('cache-control privado ausente')
links['conflict_video']=link['path']
other_cookies=f"fio_session={os.environ['OTHER_SESSION']}; fio_csrf={os.environ['OTHER_CSRF']}"
status,body=req('POST',f'/v1/evidence-objects/{video}/links',{'ttl_seconds':60},cookie_header=other_cookies,csrf_value=os.environ['OTHER_CSRF']); need(status,410,'link cruzado')
status,body,headers=req('GET',link['path'],raw=True,csrf_token=False,cookie_header=other_cookies); need(status,404,'leitura cruzada')

status,listing=req('GET',f'/v1/goals/{goal_id}/evidence-manifests',csrf_token=False); need(status,200,'listar manifestos')
by_key={row['criterion_key']:row for row in listing['manifests']}
if sorted(by_key)!=sorted(artifact_map): raise SystemExit('critérios ausentes na listagem')
for key,names in artifact_map.items():
    row=by_key[key]
    if row['test_result']!='passed' or row['test_digest']!=fixture_digest:
        raise SystemExit(f'manifesto {key} perdeu resultado/digest')
    present={obj['file_name']:obj for obj in row['objects']}
    if sorted(present)!=sorted(names): raise SystemExit(f'objetos ausentes em {key}')
    if any(not obj['available'] for obj in present.values()): raise SystemExit(f'objeto indisponível em {key}')

print(json.dumps({
  'stage':'v29_evidence_import_ok',
  'goal_id':goal_id,
  'manifests':manifests,
  'objects':objects,
  'video_link_object_id':video,
  'fixture_digest':fixture_digest,
  'base_manifest_digest':base_digest,
  'candidate_manifest_digest':candidate_digest,
  'criteria':sorted(manifests),
  'video_bytes_verified':len(expected),
},indent=2,ensure_ascii=False))
PY

echo "importação V29 em evidências validada"
