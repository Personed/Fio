import React, { useEffect, useMemo, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import './styles.css';

type Area = 'conversa' | 'projetos' | 'decisoes';
type Carregamento = 'verificando' | 'pronto' | 'erro' | 'expirado';

type Sessao = {
  user_id: string;
  workspace_id: string;
  display_name: string;
  workspace_name: string;
  workspace_slug: string;
};

type Instalacao = {
  id: string;
  external_id: string;
  account_login: string;
  access_state: string;
  missing_permissions: string[];
  repositories: number;
};

type Projeto = {
  id: string;
  name: string;
  default_branch: string;
  head_sha: string | null;
  sync_state: string;
  status: string;
  provider: string;
  installation_external_id: string;
  active_facts: number;
};

type Objetivo = {
  id: string;
  project_id?: string | null;
  title: string;
  state: string;
  version: number;
  priority: number;
  budget_amount: number;
  budget_currency: string;
};

type Mensagem = {
  id: string;
  seq?: number;
  role: 'user';
  body: string;
  created_at_unix: number;
};

type ResumoProjeto = {
  evaluation?: {
    check_state: string;
    next_action: string;
    missing: string[];
  };
};

type CustosObjetivo = {
  goal_state: string;
  period: {
    workspace_limit: number;
    workspace_used: number;
    workspace_reserved: number;
    workspace_available: number;
  };
  goal: {
    budget: number;
    used: number;
    reserved: number;
    available: number;
  };
};

function cookie(name: string) {
  return document.cookie
    .split(';')
    .map((part) => part.trim())
    .find((part) => part.startsWith(`${name}=`))
    ?.slice(name.length + 1);
}

async function api<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(path, init);
  if (!response.ok) {
    const error = new Error(`${response.status}`) as Error & { status: number };
    error.status = response.status;
    throw error;
  }
  return (await response.json()) as T;
}

function mutacao(method: string, payload: unknown) {
  const csrf = cookie('fio_csrf');
  return {
    method,
    headers: {
      'content-type': 'application/json',
      ...(csrf ? { 'x-fio-csrf': csrf } : {}),
    },
    body: JSON.stringify(payload),
  } satisfies RequestInit;
}

const areas: Array<{ id: Area; titulo: string; descricao: string }> = [
  { id: 'conversa', titulo: 'Conversa', descricao: 'Defina a entrega, os limites e o nível de autonomia.' },
  { id: 'projetos', titulo: 'Projetos', descricao: 'Acompanhe fontes, revisões e o próximo passo verificável.' },
  { id: 'decisoes', titulo: 'Decisões', descricao: 'Responda às escolhas que exigem escopo, custo ou permissão.' },
];

function App() {
  const [area, setArea] = useState<Area>('conversa');
  const [saude, setSaude] = useState<Carregamento>('verificando');
  const [sessao, setSessao] = useState<Sessao | null | 'verificando'>('verificando');
  const [instalacoes, setInstalacoes] = useState<Instalacao[]>([]);
  const [projetos, setProjetos] = useState<Projeto[]>([]);
  const [resumos, setResumos] = useState<Record<string, ResumoProjeto>>({});
  const [objetivos, setObjetivos] = useState<Objetivo[]>([]);
  const [custos, setCustos] = useState<Record<string, CustosObjetivo>>({});
  const [mensagens, setMensagens] = useState<Mensagem[]>([]);
  const ultimaMensagemSeqRef = useRef(0);
  const [reconexao, setReconexao] = useState<'conectado' | 'reconectando' | 'erro'>('conectado');
  const [activeProjectId, setActiveProjectId] = useState(() => localStorage.getItem('fio.projeto') ?? '');
  const [texto, setTexto] = useState('');
  const [objetivoForm, setObjetivoForm] = useState({
    title: '',
    action: 'acompanhar e verificar a entrega',
    success_condition: '',
    check_name: '',
    sha: '',
    budget_amount: 0,
    priority: 100,
  });
  const [erroAcao, setErroAcao] = useState('');
  const autenticado = sessao !== null && sessao !== 'verificando';

  async function carregar(incremental = true) {
    try {
      const prontidao = await fetch('/health/ready');
      setSaude(prontidao.ok ? 'pronto' : 'erro');
      try {
        const sessaoAtual = await api<Sessao>('/v1/auth/session');
        setSessao(sessaoAtual);
      } catch (error) {
        if ((error as { status?: number }).status === 401) {
          setSessao(null);
          setSaude('expirado');
          return;
        }
        throw error;
      }
      const [inst, proj, goals] = await Promise.all([
        api<Instalacao[]>('/v1/integrations/github/installations'),
        api<Projeto[]>('/v1/projects'),
        api<Objetivo[]>('/v1/goals'),
      ]);
      setInstalacoes(inst);
      setProjetos(proj);
      setObjetivos(goals);
      const msgs = await api<Mensagem[]>(`/v1/conversation/messages?since_seq=${incremental ? ultimaMensagemSeqRef.current : 0}`);
      if (msgs.length > 0) {
        setMensagens((atuais) => {
          const porId = new Map(atuais.map((mensagem) => [mensagem.id, mensagem]));
          msgs.forEach((mensagem) => porId.set(mensagem.id, mensagem));
          return [...porId.values()].sort((a, b) => (a.seq ?? 0) - (b.seq ?? 0));
        });
        ultimaMensagemSeqRef.current = Math.max(...msgs.map((mensagem) => mensagem.seq ?? 0), ultimaMensagemSeqRef.current);
      }
      const resumoEntries = await Promise.all(
        proj.slice(0, 20).map(async (projeto) => {
          try {
            return [projeto.id, await api<ResumoProjeto>(`/v1/projects/${projeto.id}/facts/summary`)] as const;
          } catch {
            return [projeto.id, {}] as const;
          }
        }),
      );
      setResumos(Object.fromEntries(resumoEntries));
      const custoEntries = await Promise.all(
        goals.slice(0, 30).map(async (objetivo) => {
          try {
            return [objetivo.id, await api<CustosObjetivo>(`/v1/goals/${objetivo.id}/costs`)] as const;
          } catch {
            return [objetivo.id, null] as const;
          }
        }),
      );
      setCustos(Object.fromEntries(custoEntries.filter((entry): entry is readonly [string, CustosObjetivo] => entry[1] !== null)));
      setReconexao((estado) => (estado === 'reconectando' ? 'conectado' : estado));
    } catch {
      setReconexao('erro');
    }
  }

  useEffect(() => {
    carregar(false);
    const intervalo = window.setInterval(() => {
      setReconexao((estado) => (estado === 'erro' ? 'reconectando' : estado));
      carregar(true);
    }, 6000);
    return () => window.clearInterval(intervalo);
  }, []);

  useEffect(() => {
    if (activeProjectId) localStorage.setItem('fio.projeto', activeProjectId);
  }, [activeProjectId]);

  const projetoAtivo = useMemo(
    () => projetos.find((projeto) => projeto.id === activeProjectId) ?? projetos[0],
    [activeProjectId, projetos],
  );
  const decisoes = objetivos.filter((objetivo) => ['waiting_decision', 'paused', 'verifying'].includes(objetivo.state));
  const criterioVisivel = objetivoForm.success_condition.trim() && objetivoForm.title.trim() && projetoAtivo;

  async function sair() {
    await fetch('/v1/auth/logout', { method: 'POST', headers: { 'x-fio-csrf': cookie('fio_csrf') ?? '' } });
    setSessao(null);
  }

  async function enviarMensagem(event: React.FormEvent) {
    event.preventDefault();
    const corpo = texto.trim();
    if (!corpo) return;
    setErroAcao('');
    try {
      const criada = await api<Mensagem>('/v1/conversation/messages', mutacao('POST', {
        idempotency_key: crypto.randomUUID(),
        body: corpo,
      }));
      setMensagens((atuais) => {
        if (atuais.some((mensagem) => mensagem.id === criada.id)) return atuais;
        return [...atuais, criada].sort((a, b) => (a.seq ?? 0) - (b.seq ?? 0));
      });
      ultimaMensagemSeqRef.current = Math.max(ultimaMensagemSeqRef.current, criada.seq ?? 0);
      setTexto('');
    } catch {
      setErroAcao('Não foi possível guardar a mensagem. Ela não foi enviada como ação.');
    }
  }

  async function criarObjetivo(event: React.FormEvent) {
    event.preventDefault();
    if (!projetoAtivo || !criterioVisivel) return;
    setErroAcao('');
    const wait = objetivoForm.check_name && objetivoForm.sha
      ? {
          type: 'event',
          event: 'github.check_run',
          check_name: objetivoForm.check_name,
          sha: objetivoForm.sha,
          criterion_key: 'c1',
        }
      : undefined;
    try {
      await api('/v1/goals', mutacao('POST', {
        idempotency_key: crypto.randomUUID(),
        title: objetivoForm.title,
        action: objetivoForm.action,
        success_condition: objetivoForm.success_condition,
        project_id: projetoAtivo.id,
        priority: Number(objetivoForm.priority),
        budget_amount: Number(objetivoForm.budget_amount),
        budget_currency: 'USD',
        wait_condition: wait,
        criteria: [{
          key: 'c1',
          description: objetivoForm.success_condition,
          required: true,
          expected_proof: wait ? { kind: 'check', check_name: objetivoForm.check_name, sha: objetivoForm.sha } : { kind: 'manual' },
          review_policy: 'required',
          source_versions: { interface: 'f12' },
        }],
      }));
      setObjetivoForm((form) => ({ ...form, title: '', success_condition: '', check_name: '', sha: '' }));
      await carregar(true);
    } catch {
      setErroAcao('Objetivo não criado. Revise o vínculo e o critério antes de tentar de novo.');
    }
  }

  async function transicao(objetivo: Objetivo, tipo: 'resume' | 'cancel' | 'pause') {
    setErroAcao('');
    try {
      await api(`/v1/goals/${objetivo.id}/${tipo}`, mutacao('POST', {
        idempotency_key: crypto.randomUUID(),
        expected_version: objetivo.version,
        reason: tipo === 'resume' ? 'retomado na fila de decisões' : tipo === 'pause' ? 'pausado a partir do projeto' : 'cancelado na fila de decisões',
      }));
      await carregar(true);
    } catch {
      setErroAcao('A decisão não foi aplicada; a versão pode ter mudado em outra aba.');
    }
  }

  return (
    <main className="shell">
      <header className="topbar">
        <div>
          <p className="eyebrow">Fio · primeiro objetivo</p>
          <h1>Entregas verificáveis, uma conversa por espaço.</h1>
        </div>
        <details className="conta-menu">
          <summary>Conta</summary>
          {sessao === 'verificando' ? <p>Verificando sessão…</p> : autenticado ? (
            <>
              <p>{sessao.display_name}<br /><small>{sessao.workspace_name}</small></p>
              <button type="button" onClick={sair}>Sair</button>
            </>
          ) : <a className="login" href="/v1/auth/github/start?return_to=/">Entrar com GitHub</a>}
        </details>
      </header>

      <section className="statusline" aria-live="polite">
        <span className={`status status-${saude}`}>Serviço: {saude === 'pronto' || saude === 'expirado' ? 'pronto' : saude === 'erro' ? 'erro' : 'verificando'}</span>
        {saude === 'expirado' && <span className="status status-expirado">Sessão: expirada ou revogada</span>}
        <span className={`status rede-${reconexao}`}>Atualização: {reconexao === 'conectado' ? 'incremental ativa' : reconexao === 'reconectando' ? 'reconectando' : 'falha; nova tentativa automática'}</span>
        {autenticado && <span className="contexto">Espaço: {sessao.workspace_name} · Cliente: não configurado · Projeto: {projetoAtivo?.name ?? 'nenhum'}</span>}
      </section>

      {!autenticado && sessao !== 'verificando' ? (
        <section className="panel onboarding">
          <h2>Comece com uma sessão individual</h2>
          <p>O painel é separado da prévia externa do cliente. Nenhum dado fictício é apresentado como atividade real.</p>
          <a className="primary" href="/v1/auth/github/start?return_to=/">Entrar com GitHub</a>
        </section>
      ) : autenticado && (
        <>
          <nav className="tabs" aria-label="Áreas principais">
            {areas.map((item) => <button key={item.id} type="button" aria-pressed={area === item.id} onClick={() => setArea(item.id)}>{item.titulo}</button>)}
          </nav>

          {area === 'conversa' && (
            <section className="panel grid-panel" aria-live="polite">
              <div className="conversa-col">
                <h2>Conversa</h2>
                <p>Uma identidade, uma conversa. Mensagens são persistidas; controles internos do runtime não aparecem aqui.</p>
                <div className="mensagens" aria-label="Mensagens">
                  {mensagens.length === 0 && objetivos.length === 0 ? <div className="empty"><strong>Nenhuma atividade ainda.</strong><span>Use a criação guiada para registrar o primeiro objetivo real.</span></div> : null}
                  {mensagens.map((mensagem) => <article className="mensagem" key={mensagem.id}><strong>Você</strong><p>{mensagem.body}</p></article>)}
                  {objetivos.map((objetivo) => <article className="mensagem sistema" key={objetivo.id}><strong>Objetivo registrado</strong><p>{objetivo.title} · estado {objetivo.state}{custos[objetivo.id] ? ` · ${custos[objetivo.id].goal.used} usado, ${custos[objetivo.id].goal.reserved} reservado, ${custos[objetivo.id].goal.available} disponível` : ''}</p></article>)}
                </div>
                <form onSubmit={enviarMensagem} className="composer">
                  <label htmlFor="mensagem">Mensagem para o histórico</label>
                  <textarea id="mensagem" value={texto} onChange={(event) => setTexto(event.target.value)} rows={3} />
                  <button type="submit">Guardar mensagem</button>
                </form>
              </div>

              <form className="objetivo-form" onSubmit={criarObjetivo}>
                <h2>Primeiro objetivo guiado</h2>
                <label>Repositório/objetivo ativo
                  <select value={projetoAtivo?.id ?? ''} onChange={(event) => setActiveProjectId(event.target.value)}>
                    {projetos.map((projeto) => <option key={projeto.id} value={projeto.id}>{projeto.name}</option>)}
                  </select>
                </label>
                {projetos.length === 0 && <div className="empty"><strong>Nenhum repositório concedido.</strong><span>Instale a GitHub App e conceda apenas os repositórios necessários.</span><a href="/v1/integrations/github/install/start?return_to=/">Conectar GitHub App</a></div>}
                {instalacoes.some((item) => item.access_state !== 'active') && <p className="aviso">Há instalação pausada/revogada; fatos antigos não autorizam nova ação.</p>}
                <label>Título<input value={objetivoForm.title} onChange={(event) => setObjetivoForm({ ...objetivoForm, title: event.target.value })} /></label>
                <label>Ação permitida<input value={objetivoForm.action} onChange={(event) => setObjetivoForm({ ...objetivoForm, action: event.target.value })} /></label>
                <label>Critério de sucesso<textarea value={objetivoForm.success_condition} onChange={(event) => setObjetivoForm({ ...objetivoForm, success_condition: event.target.value })} rows={3} /></label>
                <div className="duo">
                  <label>Check esperado (opcional)<input value={objetivoForm.check_name} onChange={(event) => setObjetivoForm({ ...objetivoForm, check_name: event.target.value })} placeholder="validacao-tecnica" /></label>
                  <label>SHA explícito<input value={objetivoForm.sha} onChange={(event) => setObjetivoForm({ ...objetivoForm, sha: event.target.value })} placeholder={projetoAtivo?.head_sha ?? 'sha da revisão'} /></label>
                </div>
                <div className="duo">
                  <label>Orçamento (unidades)<input type="number" min="0" value={objetivoForm.budget_amount} onChange={(event) => setObjetivoForm({ ...objetivoForm, budget_amount: Number(event.target.value) })} /></label>
                  <label>Prioridade<input type="number" min="1" value={objetivoForm.priority} onChange={(event) => setObjetivoForm({ ...objetivoForm, priority: Number(event.target.value) })} /></label>
                </div>
                <div className="criterio-revisao">
                  <strong>Critério antes de ativar</strong>
                  <p>{objetivoForm.success_condition || 'Descreva a prova esperada antes de criar o objetivo.'}</p>
                  {objetivoForm.check_name && <p>Retomada somente pelo check {objetivoForm.check_name} no SHA {objetivoForm.sha || 'não informado'}.</p>}
                </div>
                <button className="primary" type="submit" disabled={!criterioVisivel}>Ativar objetivo</button>
              </form>
            </section>
          )}

          {area === 'projetos' && (
            <section className="panel">
              <h2>Projetos</h2>
              <p>Status, origem, próximo passo e fatos preservados. Dados revogados permanecem marcados como obsoletos no servidor.</p>
              <div className="cards">
                {projetos.length === 0 && <div className="empty"><strong>Nenhum projeto vinculado.</strong><span>Conecte uma instalação e conceda um repositório para começar.</span></div>}
                {projetos.map((projeto) => {
                  const resumo = resumos[projeto.id]?.evaluation;
                  const ligados = objetivos.filter((objetivo) => objetivo.project_id === projeto.id && ['waiting_event', 'paused', 'waiting_decision'].includes(objetivo.state));
                  return (
                    <article className="card" key={projeto.id}>
                      <header><h3>{projeto.name}</h3><span>{projeto.status} · {projeto.sync_state}</span></header>
                      <dl>
                        <div><dt>Origem</dt><dd>{projeto.provider} · instalação {projeto.installation_external_id}</dd></div>
                        <div><dt>HEAD</dt><dd>{projeto.head_sha ?? 'desconhecido'} em {projeto.default_branch}</dd></div>
                        <div><dt>Fatos ativos</dt><dd>{projeto.active_facts}</dd></div>
                        <div><dt>Próximo passo</dt><dd>{resumo?.next_action ?? 'aguardando projeção'}</dd></div>
                      </dl>
                      {resumo?.missing?.length ? <p className="aviso">Falta: {resumo.missing.join(', ')}</p> : null}
                      <div className="card-actions">
                        <button type="button" onClick={() => setActiveProjectId(projeto.id)}>Usar como projeto ativo</button>
                        {ligados.slice(0, 1).map((objetivo) => (
                          <span key={objetivo.id}>
                            Objetivo ligado: {objetivo.state}
                            {objetivo.state !== 'paused' ? <button type="button" onClick={() => transicao(objetivo, 'pause')}>Pausar</button> : null}
                          </span>
                        ))}
                      </div>
                    </article>
                  );
                })}
              </div>
            </section>
          )}

          {area === 'decisoes' && (
            <section className="panel">
              <h2>Decisões</h2>
              <p>Somente escolhas que exigem escopo, custo ou permissão. Nenhuma ação externa é executada nesta fila.</p>
              {decisoes.length === 0 ? <div className="empty"><strong>Nenhuma decisão pendente.</strong><span>O estado vazio é real; novas decisões aparecem na atualização incremental.</span></div> : (
                <div className="cards">
                  {decisoes.map((objetivo) => (
                    <article className="card" key={objetivo.id}>
                      <header><h3>{objetivo.title}</h3><span>{objetivo.state} · versão {objetivo.version}</span></header>
                      <p>Orçamento {objetivo.budget_amount} {objetivo.budget_currency} · prioridade {objetivo.priority}</p>
                      {custos[objetivo.id] && (
                        <dl className="custos">
                          <div><dt>Objetivo</dt><dd>{custos[objetivo.id].goal.used} usado · {custos[objetivo.id].goal.reserved} reservado · {custos[objetivo.id].goal.available} disponível</dd></div>
                          <div><dt>Espaço no mês</dt><dd>{custos[objetivo.id].period.workspace_used} usado · {custos[objetivo.id].period.workspace_reserved} reservado · {custos[objetivo.id].period.workspace_available} disponível de {custos[objetivo.id].period.workspace_limit}</dd></div>
                        </dl>
                      )}
                      <div className="card-actions">
                        {objetivo.state === 'paused' && <button type="button" onClick={() => transicao(objetivo, 'resume')}>Retomar</button>}
                        {objetivo.state !== 'cancelled' && <button type="button" className="danger" onClick={() => transicao(objetivo, 'cancel')}>Cancelar objetivo</button>}
                      </div>
                    </article>
                  ))}
                </div>
              )}
            </section>
          )}
          {erroAcao && <p className="erro" role="alert">{erroAcao}</p>}
        </>
      )}
    </main>
  );
}

createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
