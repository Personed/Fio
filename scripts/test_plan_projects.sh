#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
psql_bin="$(command -v psql || true)"
[[ -n "$psql_bin" ]] || { echo "psql não encontrado" >&2; exit 1; }
./scripts/dev_postgres.sh >/dev/null
cargo build -q -p fio-server
sudo -n -u postgres "$psql_bin" -d postgres -v ON_ERROR_STOP=1 >/dev/null 2>&1 <<'SQL' || true
SELECT pg_terminate_backend(pid) FROM pg_stat_activity
WHERE datname = 'fio_plan_project_test' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS fio_plan_project_test;
CREATE DATABASE fio_plan_project_test OWNER fio_migrator;
SQL

bind=127.0.0.1:4118
base="http://${bind}"
DATABASE_URL=postgres://fio_app:fio_app@127.0.0.1:5432/fio_plan_project_test \
MIGRATION_DATABASE_URL=postgres://fio_migrator:fio_migrator@127.0.0.1:5432/fio_plan_project_test \
FIO_BIND="$bind" \
FIO_AUTH_TEST_MODE=true \
FIO_GITHUB_TEST_MODE=true \
GITHUB_APP_SLUG=fio-test-app \
target/debug/fio-server >/tmp/fio-plan-project-flow.log 2>&1 &
server_pid=$!
cleanup() { kill "$server_pid" >/dev/null 2>&1 || true; }
trap cleanup EXIT
for attempt in $(seq 1 100); do
  curl -fsS "$base/health/ready" >/dev/null 2>&1 && break
  sleep 0.5
  if [[ "$attempt" == 100 ]]; then cat /tmp/fio-plan-project-flow.log >&2; exit 1; fi
done

extract_header() { tr -d '\r' < /tmp/fio-plan-project-headers | sed -n "s/^$1: //p" | head -1; }
curl -sS -D /tmp/fio-plan-project-headers -o /dev/null "$base/v1/auth/github/start"
location=$(extract_header location)
state=$(printf '%s' "$location" | sed -n 's/.*state=\([0-9a-f]\+\).*/\1/p')
curl -sS -D /tmp/fio-plan-project-headers -o /dev/null \
  -H "Cookie: fio_auth_state=$state" \
  "$base/v1/auth/github/callback?code=test-github-user&state=$state"
session_cookie=$(tr -d '\r' < /tmp/fio-plan-project-headers | sed -n 's/^set-cookie: fio_session=\([^;]*\).*/\1/p' | head -1)
csrf_cookie=$(tr -d '\r' < /tmp/fio-plan-project-headers | sed -n 's/^set-cookie: fio_csrf=\([^;]*\).*/\1/p' | head -1)
[[ -n "$session_cookie" && -n "$csrf_cookie" ]]
cookies="fio_session=$session_cookie; fio_csrf=$csrf_cookie"

curl -sS -o /tmp/fio-plan-project-session -H "Cookie: $cookies" "$base/v1/auth/session"
workspace=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-project-session"))["workspace_id"])')
user=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-project-session"))["user_id"])')

curl -sS -D /tmp/fio-plan-project-headers -o /dev/null \
  -H "Cookie: $cookies" \
  "$base/v1/integrations/github/install/start?return_to=/projetos&test_installation_id=987002"
install_location=$(extract_header location)
[[ "$install_location" == /v1/integrations/github/callback* ]]
curl -sS -D /tmp/fio-plan-project-headers -o /dev/null -H "Cookie: $cookies" "$base$install_location"
[[ "$(extract_header location)" == "/projetos" ]]

curl -sS -o /tmp/fio-plan-project-installations -H "Cookie: $cookies" "$base/v1/integrations/github/installations"
installation_id=$(python3 -c 'import json; print(json.load(open("/tmp/fio-plan-project-installations"))[0]["id"])')
status=$(curl -sS -o /tmp/fio-plan-project-sync -w '%{http_code}' -X POST \
  -H "Cookie: $cookies" -H "x-fio-csrf: $csrf_cookie" \
  "$base/v1/integrations/github/installations/$installation_id/sync")
[[ "$status" == "200" ]]
status=$(curl -sS -o /tmp/fio-plan-project-sync-repeat -w '%{http_code}' -X POST \
  -H "Cookie: $cookies" -H "x-fio-csrf: $csrf_cookie" \
  "$base/v1/integrations/github/installations/$installation_id/sync")
[[ "$status" == "200" ]]
curl -sS -o /tmp/fio-plan-project-repos -H "Cookie: $cookies" \
  "$base/v1/integrations/github/installations/$installation_id/repositories"

export WORKSPACE="$workspace" USER_ID="$user" SESSION_COOKIE="$session_cookie" CSRF_COOKIE="$csrf_cookie"
python3 - <<'PY' >/tmp/fio-plan-projects-result.json
import concurrent.futures,http.client,json,os,subprocess
workspace=os.environ['WORKSPACE']; user=os.environ['USER_ID']
sync=json.load(open('/tmp/fio-plan-project-sync'))
repeat=json.load(open('/tmp/fio-plan-project-sync-repeat'))
repos=json.load(open('/tmp/fio-plan-project-repos'))
assert sync['synchronized_repositories']==2, sync
assert sync['plan_limited_repositories']==1, sync
assert repeat['plan_limited_repositories']==1, repeat
by_name={row['full_name']:row for row in repos}
assert sorted(by_name)==['octo-org/alpha','octo-org/beta'], repos
assert by_name['octo-org/alpha']['plan_state']=='included', repos
assert by_name['octo-org/beta']['plan_state']=='plan_limited', repos

conn=http.client.HTTPConnection('127.0.0.1:4118')
cookies=f"fio_session={os.environ['SESSION_COOKIE']}; fio_csrf={os.environ['CSRF_COOKIE']}"
conn.request('GET','/v1/projects',headers={'cookie':cookies})
response=conn.getresponse(); assert response.status==200
projects_list=json.loads(response.read().decode())
project_states={row['name']:row['plan_state'] for row in projects_list}
assert project_states['octo-org/alpha']=='included',projects_list
assert project_states['octo-org/beta']=='plan_limited',projects_list

def request(method,path,body=None,extra_headers=None):
    headers={'cookie':cookies}
    if extra_headers: headers.update(extra_headers)
    if body is not None:
        body=json.dumps(body); headers['content-type']='application/json'
    local=http.client.HTTPConnection('127.0.0.1:4118')
    local.request(method,path,body=body,headers=headers)
    response=local.getresponse(); data=response.read().decode()
    return response.status,dict(response.getheaders()),data

def select_plan(project,include,key,reason='escolha sintética da franquia'):
    status,_,data=request('POST',f'/v1/projects/{project}/plan-selection',{'idempotency_key':key,'include':include,'reason':reason},extra_headers={'x-fio-csrf':os.environ['CSRF_COOKIE']})
    try: parsed=json.loads(data) if data else {}
    except json.JSONDecodeError: parsed={'raw':data}
    return status,parsed

def sql_scalar(query):
    command=f"SELECT set_config('app.workspace_id', '{workspace}', false), set_config('app.user_id', '{user}', false); {query}"
    result=subprocess.run(['psql','-h','127.0.0.1','-U','fio_app','-d','fio_plan_project_test','-Atc',command],env={'PGPASSWORD':'fio_app'},stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,check=True)
    return result.stdout.strip().splitlines()[-1]
assert sql_scalar("SELECT count(*) FROM projects WHERE status='active'")=='2'
assert sql_scalar("SELECT count(*) FROM projects WHERE plan_state='plan_limited'")=='1'
alpha=sql_scalar("SELECT id FROM projects WHERE external_id='21'")
beta=sql_scalar("SELECT id FROM projects WHERE external_id='22'")

def sql_exec(query):
    command=f"SELECT set_config('app.workspace_id', '{workspace}', false), set_config('app.user_id', '{user}', false); {query}"
    subprocess.run(['psql','-h','127.0.0.1','-U','fio_app','-d','fio_plan_project_test','-v','ON_ERROR_STOP=1','-c',command],env={'PGPASSWORD':'fio_app'},stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,check=True)

def create_goal(project,key):
    payload={
      'idempotency_key':key,'title':'Usar projeto do plano','action':'analisar','success_condition':'acesso aplicado',
      'project_id':project,'priority':1,'budget_amount':1,'budget_currency':'USD','request_text':'sintético',
      'expected_outcome':'projeto admitido conforme plano','request_origin':'internal','criteria':[],'clients':[],'sources':[],'criterion_links':[],
    }
    conn.request('POST','/v1/goals',body=json.dumps(payload),headers={'content-type':'application/json','cookie':cookies,'x-fio-csrf':os.environ['CSRF_COOKIE']})
    response=conn.getresponse(); return response.status,response.read().decode()
status_alpha,body_alpha=create_goal(alpha,'goal-project-included')
assert status_alpha==201,(status_alpha,body_alpha)
status_beta,body_beta=create_goal(beta,'goal-project-limited')
assert status_beta==403,(status_beta,body_beta)

# A franquia cheia não promove automaticamente o excedente: a escolha exige liberar uma vaga.
status,denied_capacity=select_plan(beta,True,'plan-choice-beta-full')
assert status==409,(status,denied_capacity)
assert denied_capacity.get('error')=='project_plan_capacity',denied_capacity
assert sql_scalar("SELECT plan_state FROM projects WHERE id='%s'" % beta)=='plan_limited'

# Um terceiro projeto excedente permite provar que duas escolhas simultâneas disputam uma única vaga.
delta='bcbcbcbc-bcbc-bcbc-bcbc-bcbcbcbcbcbc'
sql_exec(f"""INSERT INTO projects (workspace_id, id, installation_id, external_id, name, sync_state, status, plan_state)
SELECT workspace_id, '{delta}', id, '23', 'octo-org/delta', 'ready', 'active', 'plan_limited'
FROM installations WHERE workspace_id='{workspace}' AND external_id='987002'""")

status,excluded=select_plan(alpha,False,'plan-choice-alpha-out')
assert status==200,(status,excluded)
assert excluded['plan_state']=='plan_limited',excluded
status,replayed=select_plan(alpha,False,'plan-choice-alpha-out')
assert status==200 and replayed.get('idempotent_replay') is True,(status,replayed)
assert sql_scalar("SELECT count(*) FROM project_plan_selection_events WHERE idempotency_key='plan-choice-alpha-out'")=='1'

def compete(args):
    project,key=args
    return key,select_plan(project,True,key,'disputa simultânea sintética')
with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
    race=dict(pool.map(compete,[(beta,'plan-choice-race-beta'),(delta,'plan-choice-race-delta')]))
race_statuses=sorted((race['plan-choice-race-beta'][0],race['plan-choice-race-delta'][0]))
assert race_statuses==[200,409],race
winner='beta' if race['plan-choice-race-beta'][0]==200 else 'delta'
winner_id=beta if winner=='beta' else delta
loser_id=delta if winner=='beta' else beta
assert race[f'plan-choice-race-{winner}'][1].get('plan_state')=='included',race
assert race['plan-choice-race-beta' if winner=='delta' else 'plan-choice-race-delta'][1].get('error')=='project_plan_capacity',race
assert sql_scalar("SELECT count(*) FROM projects WHERE status='active' AND plan_state='included'")=='1'

# Se a disputa escolher delta, devolvemos a vaga e escolhemos beta explicitamente;
# se beta já venceu, a repetição da mesma chave comprova idempotência sem efeito duplo.
if winner=='delta':
    status,out=select_plan(delta,False,'plan-choice-delta-out')
    assert status==200,(status,out)
    status,in_beta=select_plan(beta,True,'plan-choice-beta-in')
    assert status==200 and in_beta['plan_state']=='included',(status,in_beta)
else:
    status,replay_beta=select_plan(beta,True,'plan-choice-race-beta')
    assert status==200 and replay_beta.get('idempotent_replay') is True,(status,replay_beta)
assert sql_scalar("SELECT plan_state FROM projects WHERE id='%s'" % beta)=='included'
assert sql_scalar("SELECT plan_state FROM projects WHERE id='%s'" % alpha)=='plan_limited'
assert sql_scalar("SELECT plan_state FROM projects WHERE id='%s'" % delta)=='plan_limited'
status_alpha_after,body_alpha_after=create_goal(alpha,'goal-project-alpha-after-choice')
assert status_alpha_after==403,(status_alpha_after,body_alpha_after)
status_beta_after,body_beta_after=create_goal(beta,'goal-project-beta-after-choice')
assert status_beta_after==201,(status_beta_after,body_beta_after)
conflict_key=select_plan(delta,True,'plan-choice-alpha-out')
assert conflict_key[0]==409,conflict_key

# Um período expirado não pode permitir admissão de novo projeto, mesmo depois
# que o único projeto incluído é arquivado por uma operação de dados de teste.
sql_exec(f"UPDATE projects SET status='archived', updated_at=now() WHERE id IN ('{alpha}','{beta}','{delta}')")
sql_exec("UPDATE installations SET status='removed', updated_at=now()")
sql_exec(f"""INSERT INTO usage_periods (workspace_id, period_start, period_end, limit_amount, currency, access_state)
VALUES ('{workspace}', '2026-01-01', '2026-02-01', 30, 'USD', 'expired')""")

status,headers,_=request('GET','/v1/integrations/github/install/start?return_to=/projetos&test_installation_id=987003')
assert status in (302,303),(status,headers)
install_path=headers.get('location') or headers.get('Location')
assert install_path and install_path.startswith('/v1/integrations/github/callback'),headers
status,headers,_=request('GET',install_path)
assert status in (302,303),(status,headers)
status,_,installations_body=request('GET','/v1/integrations/github/installations')
installations=json.loads(installations_body)
gamma_installation=next(row['id'] for row in installations if row['external_id']=='987003')
status,_,gamma_sync_body=request('POST',f'/v1/integrations/github/installations/{gamma_installation}/sync',extra_headers={'x-fio-csrf':os.environ['CSRF_COOKIE']})
assert status==200,(status,gamma_sync_body)
gamma_sync=json.loads(gamma_sync_body)
assert gamma_sync['synchronized_repositories']==1,gamma_sync
assert gamma_sync['plan_limited_repositories']==1,gamma_sync
status,_,gamma_repos_body=request('GET',f'/v1/integrations/github/installations/{gamma_installation}/repositories')
gamma_repos=json.loads(gamma_repos_body)
assert gamma_repos[0]['full_name']=='octo-org/gamma',gamma_repos
assert gamma_repos[0]['plan_state']=='plan_limited',gamma_repos
status,_,installations_after_body=request('GET','/v1/integrations/github/installations')
gamma_installation_row=next(row for row in json.loads(installations_after_body) if row['external_id']=='987003')
assert gamma_installation_row['plan_state']=='plan_limited',gamma_installation_row
assert sql_scalar("SELECT count(*) FROM projects WHERE status='active' AND plan_state='included'")=='0'
print(json.dumps({
 'stage':'plan_projects_ok',
 'installation_sync':sync,
 'alpha_project':alpha,
 'beta_project':beta,
 'included_goal_status':status_alpha,
 'limited_goal_status':status_beta,
 'capacity_denied_error':denied_capacity.get('error'),
 'choice_race_statuses':race_statuses,
 'choice_race_winner':winner,
 'alpha_after_choice_goal_status':status_alpha_after,
 'beta_after_choice_goal_status':status_beta_after,
 'post_choice_plan_states':{
   'octo-org/alpha':sql_scalar("SELECT plan_state FROM projects WHERE id='%s'" % alpha),
   'octo-org/beta':sql_scalar("SELECT plan_state FROM projects WHERE id='%s'" % beta),
   'octo-org/delta':sql_scalar("SELECT plan_state FROM projects WHERE id='%s'" % delta),
 },
 'plan_states':{name:row['plan_state'] for name,row in by_name.items()},
 'expired_gamma_sync':gamma_sync,
 'expired_gamma_plan_state':gamma_repos[0]['plan_state'],
 'project_list_states':project_states,
},indent=2,ensure_ascii=False))
PY

echo "limite de projetos do plano validado"
