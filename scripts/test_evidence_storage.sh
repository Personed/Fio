#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_evidence_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_evidence_test;
CREATE DATABASE fio_evidence_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4114
base="http://${bind}"
rm -rf /tmp/fio-evidence-storage-test
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_evidence_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_evidence_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
FIO_EVIDENCE_DIR=/tmp/fio-evidence-storage-test \
target/debug/fio-server >/tmp/fio-evidence-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-evidence-flow.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-evidence-headers | sed -n "s/^$1: //p" | head -1; }
login() {
  local code="$1"
  curl -sS -D /tmp/fio-evidence-headers -o /dev/null "$base/v1/auth/github/start"
  local location
  location=$(extract_header location)
  state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
  curl -sS -D /tmp/fio-evidence-headers -o /dev/null \
    -H "Cookie: fio_auth_state=$state" \
    "$base/v1/auth/github/callback?code=$code&state=$state"
  session_cookie=$(tr -d '\r' < /tmp/fio-evidence-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
  csrf_cookie=$(tr -d '\r' < /tmp/fio-evidence-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
}
json_field() { python3 -c 'import json,sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1" < /tmp/fio-evidence-body; }

login test-github-user
owner_session="$session_cookie"; owner_csrf="$csrf_cookie"
curl -sS -o /tmp/fio-evidence-body -H "Cookie: fio_session=$owner_session" "$base/v1/auth/session"
workspace=$(json_field workspace_id)
user=$(json_field user_id)
project=bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb
installation=aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa
PGPASSWORD=fio_app "$psql_bin" -h 127.0.0.1 -U fio_app -d fio_evidence_test -v ON_ERROR_STOP=1 >/dev/null <<SQL
BEGIN;
SELECT set_config('app.workspace_id', '$workspace', true), set_config('app.user_id', '$user', true);
INSERT INTO installations (workspace_id, id, provider, external_id, status)
VALUES ('$workspace', '$installation', 'github', 'instalacao-evidencia', 'active');
INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status)
VALUES ('$workspace', '$project', '$installation', 'repo-evidencia', 'octo-org/evidencia', 'ready', 'active');
INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency)
VALUES ('$workspace', CURRENT_DATE, (CURRENT_DATE + 7)::date, 100, 'USD');
COMMIT;
SQL

login test-github-user-other
other_session="$session_cookie"; other_csrf="$csrf_cookie"
export EVIDENCE_BASE="$base" OWNER_SESSION="$owner_session" OWNER_CSRF="$owner_csrf" OTHER_SESSION="$other_session" OTHER_CSRF="$other_csrf" PROJECT="$project" WORKSPACE="$workspace"
python3 - <<'PY' >/tmp/fio-evidence-result.json
import base64, hashlib, http.client, json, os, pathlib

conn=http.client.HTTPConnection('127.0.0.1:4114')
cookies=f"fio_session={os.environ['OWNER_SESSION']}; fio_csrf={os.environ['OWNER_CSRF']}"
csrf=os.environ['OWNER_CSRF']; project=os.environ['PROJECT']; workspace=os.environ['WORKSPACE']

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

goal={
 'idempotency_key':'goal-evidence','title':'Comprovar correção','action':'executar prova autorizada',
 'success_condition':'evidência disponível e íntegra','project_id':project,'priority':10,'budget_amount':100,
 'budget_currency':'USD','request_text':'Pedido sintético de prova.','expected_outcome':'Teste com evidência sanitizada.',
 'request_origin':'internal','criteria':[],'clients':[],'sources':[],'criterion_links':[],
}
status,body=req('POST','/v1/goals',goal,auth=False); need(status,401,'sem sessão')
status,body=req('POST','/v1/goals',goal,csrf_token=False); need(status,403,'sem csrf')
status,body=req('POST','/v1/goals',goal); need(status,201,'criar objetivo')
goal_id=body['id']

manifest={
 'criterion_key':'c1','repositories':['octo-org/evidencia'],'base_revision':'a'*40,'tree_revision':'b'*40,
 'environment':'linux-kvm-sintetico','environment_details':{'os':'linux','profile':'teste','nested':{'contact':'ana@example.test','deploy_key':'token=abc123456789'}},
 'test_name':'teste funcional sintético','test_digest':'c'*64,'test_result':'passed','output_summary':'fluxo passou; contato ana@example.test token=abc123456789','origin':'browser','clock_source':'servidor',
 'retention_days':1,'assertions':[{'criterion_key':'c1','result':'passed','statement':'fluxo sintético passou'}],
 'idempotency_key':'manifest-1',
}
excessive_retention=dict(manifest); excessive_retention['retention_days']=4; excessive_retention['idempotency_key']='manifest-retencao-excedente'
status,retention_denied=req('POST',f'/v1/goals/{goal_id}/evidence-manifests',excessive_retention)
assert status==403 and retention_denied.get('error')=='plan_media_retention_exceeded',(status,retention_denied)
status,created=req('POST',f'/v1/goals/{goal_id}/evidence-manifests',manifest); need(status,201,'criar manifesto')
manifest_id=created['id']
assert 'ana@example.test' not in created['output_summary'] and 'abc123456789' not in created['output_summary']
assert '[removido:email]' in created['output_summary'] and '[removido:named_secret]' in created['output_summary']
assert created['sanitization_report']['metadata_redactions']['output_summary']
assert created['sanitization_report']['metadata_redactions']['environment_details']
assert 'ana@example.test' not in str(created['environment_details']) and 'abc123456789' not in str(created['environment_details'])
status,replay=req('POST',f'/v1/goals/{goal_id}/evidence-manifests',manifest); need(status,200,'replay manifesto'); assert replay['id']==manifest_id
conflict=dict(manifest); conflict['test_name']='outro teste'
status,body=req('POST',f'/v1/goals/{goal_id}/evidence-manifests',conflict); need(status,409,'conflito idempotente manifesto')

def upload(name, content, kind='client_media', fmt='text', media='text/plain', key=None):
    return {
      'object_kind':kind,'artifact_format':fmt,'file_name':name,'media_type':media,
      'content_base64':b64(content),'idempotency_key':key or name,
    }

sensitive='cliente ana@example.test ligou +55 11 99999-0000\ntoken=abc123456789\nprazo 2026-02-10 versao 1.66.1\n'.encode()
status,obj=req('POST',f'/v1/evidence-manifests/{manifest_id}/objects',upload('cliente.txt',sensitive)); need(status,201,'upload cliente sanitizado')
client_object=obj['id']; assert obj['sanitization_status']=='redacted'
status,replay_obj=req('POST',f'/v1/evidence-manifests/{manifest_id}/objects',upload('cliente.txt',sensitive)); need(status,200,'replay objeto'); assert replay_obj['id']==client_object

secret='token=abc123456789\n'.encode()
status,body=req('POST',f'/v1/evidence-manifests/{manifest_id}/objects',upload('segredo.txt',secret,kind='technical_original')); need(status,422,'segredo bloqueado')
status,body=req('POST',f'/v1/evidence-manifests/{manifest_id}/objects',upload('arquivo cliente.txt',b'x')); need(status,422,'nome com espaço bloqueado')
status,body=req('POST',f'/v1/evidence-manifests/{manifest_id}/objects',upload('../saida.txt',b'x')); need(status,422,'nome com caminho bloqueado')

png=base64.b64decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==')
status,body=req('POST',f'/v1/evidence-manifests/{manifest_id}/objects',upload('captura.png',png,fmt='image',media='image/png')); need(status,422,'imagem cliente não sanitizável')
status,technical=req('POST',f'/v1/evidence-manifests/{manifest_id}/objects',upload('captura-tecnica.png',png,kind='technical_original',fmt='image',media='image/png')); need(status,201,'imagem técnica interna')
assert technical['sanitization_report']['visibility']=='internal_only'

large_content=b'a'*(2*1024*1024+1)
status,body=req('POST',f'/v1/evidence-manifests/{manifest_id}/objects',upload('grande.txt',large_content,key='grande')); need(status,413,'tamanho excedido')

status,link=req('POST',f'/v1/evidence-objects/{client_object}/links',{'ttl_seconds':60}); need(status,201,'criar link')
path=link['path']
status,content,headers=req('GET',path,raw=True,csrf_token=False); need(status,200,'ler conteúdo')
text=content.decode()
assert 'ana@example.test' not in text and 'abc123456789' not in text and '+55 11 99999-0000' not in text
assert '[removido:email]' in text, repr(text)
assert '[removido:named_secret]' in text, repr(text)
assert '2026-02-10' in text and '1.66.1' in text, repr(text)
assert headers.get('Cache-Control',headers.get('cache-control'))=='private, no-store', headers

# Criação idempotente concorrente converge para um único objeto.
import threading
concurrent_payload=upload('concorrente.txt',b'conteudo concorrente\n',key='objeto-concorrente')
results=[None]*5
def concurrent_upload(index):
    local=http.client.HTTPConnection('127.0.0.1:4114')
    body=json.dumps(concurrent_payload)
    local.request('POST',f'/v1/evidence-manifests/{manifest_id}/objects',body=body,headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':csrf})
    response=local.getresponse(); data=response.read().decode(); local.close()
    results[index]=(response.status,json.loads(data))
threads=[threading.Thread(target=concurrent_upload,args=(index,)) for index in range(5)]
for thread in threads: thread.start()
for thread in threads: thread.join()
statuses=sorted(item[0] for item in results)
assert statuses.count(201)==1 and statuses.count(200)==4, statuses
concurrent_id=results[0][1]['id']
assert all(item[1]['id']==concurrent_id for item in results), results
concurrent_sha=results[0][1]['sha256']

# Repetição após intenção pendente recupera escrita/ativação sem criar segundo objeto.
import subprocess
subprocess.run(['psql','-h','127.0.0.1','-U','fio_app','-d','fio_evidence_test','-v','ON_ERROR_STOP=1','-c',
  f"BEGIN; SELECT set_config('app.workspace_id', '{workspace}', true), set_config('app.user_id', '00000000-0000-0000-0000-000000000000', true); UPDATE evidence_objects SET state='pending' WHERE workspace_id='{workspace}' AND id='{concurrent_id}'; COMMIT;"],
  env=dict(os.environ,PGPASSWORD='fio_app'),check=True,stdout=subprocess.DEVNULL)
concurrent_file=pathlib.Path('/tmp/fio-evidence-storage-test')/workspace/concurrent_id/(concurrent_sha+'.bin')
assert concurrent_file.exists(), concurrent_file
concurrent_file.unlink()
status,recovered=req('POST',f'/v1/evidence-manifests/{manifest_id}/objects',concurrent_payload); need(status,200,'recuperação idempotente pendente')
assert recovered['id']==concurrent_id and recovered['state']=='active' and concurrent_file.exists()

# Limite de quantidade por manifesto é aplicado antes de novos bytes.
for index in range(17):
    payload=upload(f'limite-{index}.txt',f'linha {index}\n'.encode(),key=f'limite-{index}')
    status,created_limit=req('POST',f'/v1/evidence-manifests/{manifest_id}/objects',payload); need(status,201,f'objeto limite {index}')
status,body=req('POST',f'/v1/evidence-manifests/{manifest_id}/objects',upload('limite-extra.txt',b'excedente\n',key='limite-extra')); need(status,409,'quantidade excedida')

# Manifesto de teste falho permanece explícito e não é tratado como sucesso.
failed_manifest=dict(manifest)
failed_manifest.update({
 'idempotency_key':'manifest-failed','test_name':'teste funcional com falha','test_result':'failed',
 'output_summary':'passo final falhou; prova indisponível para aceite',
 'assertions':[{'criterion_key':'c1','result':'failed','statement':'resultado esperado não observado'}],
})
status,failed_created=req('POST',f'/v1/goals/{goal_id}/evidence-manifests',failed_manifest); need(status,201,'manifesto falho')
assert failed_created['test_result']=='failed'
failed_upload=upload('falha.txt',b'passo final falhou sem dados pessoais\n',key='falha.txt')
status,failed_object=req('POST',f"/v1/evidence-manifests/{failed_created['id']}/objects",failed_upload); need(status,201,'objeto de falha')

# Idempotência do objeto divergente não reutiliza a mesma chave.
conflict_obj=upload('cliente.txt',b'conteudo diferente',key='cliente.txt')
status,body=req('POST',f'/v1/evidence-manifests/{manifest_id}/objects',conflict_obj); need(status,409,'conflito idempotente objeto')

# Outro espaço não vê objeto nem link, mesmo conhecendo UUID/token vazado no teste.
other_cookies=f"fio_session={os.environ['OTHER_SESSION']}; fio_csrf={os.environ['OTHER_CSRF']}"
other_csrf=os.environ['OTHER_CSRF']
status,body=req('POST',f'/v1/evidence-objects/{client_object}/links',{'ttl_seconds':60},cookie_header=other_cookies,csrf_value=other_csrf); need(status,410,'criar link cruzado')
status,body,headers=req('GET',path,raw=True,csrf_token=False,cookie_header=other_cookies); need(status,404,'conteúdo cruzado')

# URL expirada não autoriza leitura.
import subprocess
subprocess.run(['psql','-h','127.0.0.1','-U','fio_app','-d','fio_evidence_test','-v','ON_ERROR_STOP=1','-c',
  f"BEGIN; SELECT set_config('app.workspace_id', '{workspace}', true), set_config('app.user_id', '00000000-0000-0000-0000-000000000000', true); UPDATE evidence_links SET expires_at_unix=1 WHERE workspace_id='{workspace}' AND object_id='{client_object}'; COMMIT;"],
  env=dict(os.environ,PGPASSWORD='fio_app'),check=True,stdout=subprocess.DEVNULL)
status,body,headers=req('GET',path,raw=True,csrf_token=False); need(status,403,'link expirado')

# Checksum divergente coloca o objeto em quarentena e não serve bytes adulterados.
status,link2=req('POST',f'/v1/evidence-objects/{client_object}/links',{'ttl_seconds':60}); need(status,201,'segundo link')
path2=link2['path']
object_file=pathlib.Path('/tmp/fio-evidence-storage-test')/workspace/client_object/(obj['sha256']+'.bin')
assert object_file.exists(), object_file
object_file.write_bytes(b'adulterado')
status,body,headers=req('GET',path2,raw=True,csrf_token=False); need(status,409,'checksum divergente')
status,listing=req('GET',f'/v1/goals/{goal_id}/evidence-manifests',csrf_token=False); need(status,200,'listar após quarentena')
objects=[m for m in listing['manifests'] if m['id']==manifest_id][0]['objects']
client_row=[row for row in objects if row['id']==client_object][0]
assert client_row['state']=='quarantined' and not client_row['available']

# Expiração remove o objeto do armazenamento; falha de remoção é repetida sem reexecutar efeito externo.
technical_id=technical['id']
technical_file=pathlib.Path('/tmp/fio-evidence-storage-test')/workspace/technical_id/(technical['sha256']+'.bin')
assert technical_file.exists(), technical_file
technical_dir=technical_file.parent
technical_dir.chmod(0o500)
retention_sql=f"BEGIN; SELECT set_config('app.workspace_id', '{workspace}', true), set_config('app.user_id', '00000000-0000-0000-0000-000000000000', true); UPDATE evidence_objects SET expires_at_unix=1 WHERE workspace_id='{workspace}' AND id='{technical_id}'; UPDATE job_queue_index q SET run_at_unix=0 FROM jobs j WHERE q.workspace_id=j.workspace_id AND q.id=j.id AND j.kind='evidence_retention' AND j.payload->>'object_id'='{technical_id}'; COMMIT;"
subprocess.run(['psql','-h','127.0.0.1','-U','fio_app','-d','fio_evidence_test','-v','ON_ERROR_STOP=1','-c',retention_sql],
  env=dict(os.environ,PGPASSWORD='fio_app'),check=True,stdout=subprocess.DEVNULL)
import time

def scalar_sql(sql):
    command=f"SELECT set_config('app.workspace_id', '{workspace}', false); {sql}"
    output=subprocess.check_output(['psql','-h','127.0.0.1','-U','fio_app','-d','fio_evidence_test','-Atc',command],env=dict(os.environ,PGPASSWORD='fio_app')).decode().strip().splitlines()
    return output[-1] if output else ''
for _ in range(40):
    if scalar_sql(f"SELECT state FROM evidence_objects WHERE workspace_id='{workspace}' AND id='{technical_id}'") == 'expired': break
    time.sleep(0.25)
time.sleep(0.8)
assert technical_file.exists(), 'falha de permissão não foi preservada para retry'
assert scalar_sql(f"SELECT COALESCE(deleted_at_unix::text,'null') FROM evidence_objects WHERE workspace_id='{workspace}' AND id='{technical_id}'") == 'null'
technical_dir.chmod(0o700)
subprocess.run(['psql','-h','127.0.0.1','-U','fio_app','-d','fio_evidence_test','-v','ON_ERROR_STOP=1','-c',
  f"BEGIN; SELECT set_config('app.workspace_id', '{workspace}', true), set_config('app.user_id', '00000000-0000-0000-0000-000000000000', true); UPDATE job_queue_index q SET run_at_unix=0, attempts=1 FROM jobs j WHERE q.workspace_id=j.workspace_id AND q.id=j.id AND j.kind='evidence_retention' AND j.payload->>'object_id'='{technical_id}'; COMMIT;"],
  env=dict(os.environ,PGPASSWORD='fio_app'),check=True,stdout=subprocess.DEVNULL)
for _ in range(40):
    if not technical_file.exists(): break
    time.sleep(0.25)
assert not technical_file.exists(), 'worker durável não removeu o objeto expirado após retry'
status,listing=req('GET',f'/v1/goals/{goal_id}/evidence-manifests',csrf_token=False); need(status,200,'listar expiração')
objects=[m for m in listing['manifests'] if m['id']==manifest_id][0]['objects']
technical_row=[row for row in objects if row['id']==technical_id][0]
assert technical_row['state']=='expired' and not technical_row['available'] and technical_row['deleted_at_unix'] is not None
assert not technical_file.exists(), 'objeto expirado continuou no armazenamento'

print(json.dumps({
 'goal_id': goal_id,
 'manifest_id': manifest_id,
 'client_object': client_object,
 'technical_object': technical['id'],
 'link_path': path,
 'sanitized_text': text,
}, indent=2), file=open('/tmp/fio-evidence-stage1.json','w'))
print(json.dumps({'stage1':'ok','manifest_id':manifest_id,'client_object':client_object,'technical_object':technical['id'],'failed_manifest':failed_created['id'],'sha256':obj['sha256'],'retention_limit_error':retention_denied.get('error')}, indent=2))
PY

echo "etapa inicial de evidências validada"
