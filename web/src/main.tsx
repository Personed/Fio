import React, { useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import './styles.css';

type Area = 'conversa' | 'projetos' | 'decisoes';

type Sessao = {
  user_id: string;
  workspace_id: string;
  display_name: string;
  workspace_name: string;
  workspace_slug: string;
  reauthentication_required: boolean;
};

function cookie(name: string) {
  return document.cookie
    .split(';')
    .map((part) => part.trim())
    .find((part) => part.startsWith(`${name}=`))
    ?.slice(name.length + 1);
}

const areas: Array<{ id: Area; titulo: string; descricao: string }> = [
  {
    id: 'conversa',
    titulo: 'Conversa',
    descricao: 'Defina a entrega, os limites e o nível de autonomia.',
  },
  {
    id: 'projetos',
    titulo: 'Projetos',
    descricao: 'Acompanhe fontes, revisões e o próximo passo verificável.',
  },
  {
    id: 'decisoes',
    titulo: 'Decisões',
    descricao: 'Responda somente às escolhas que exigem escopo, custo ou permissão.',
  },
];

function App() {
  const [area, setArea] = useState<Area>('conversa');
  const [saude, setSaude] = useState<'verificando' | 'pronto' | 'indisponivel'>('verificando');
  const [sessao, setSessao] = useState<Sessao | null | 'verificando'>('verificando');
  const atual = areas.find((item) => item.id === area) ?? areas[0];

  useEffect(() => {
    fetch('/health/ready')
      .then((response) => setSaude(response.ok ? 'pronto' : 'indisponivel'))
      .catch(() => setSaude('indisponivel'));
    fetch('/v1/auth/session')
      .then(async (response) => setSessao(response.ok ? ((await response.json()) as Sessao) : null))
      .catch(() => setSessao(null));
  }, []);

  async function sair() {
    const csrf = cookie('fio_csrf');
    await fetch('/v1/auth/logout', {
      method: 'POST',
      headers: csrf ? { 'x-fio-csrf': csrf } : undefined,
    });
    setSessao(null);
  }

  return (
    <main className="shell">
      <section className="hero" aria-labelledby="titulo">
        <p className="eyebrow">Fio · base inicial</p>
        <h1 id="titulo">Um agente persistente para entregas verificáveis.</h1>
        <p>
          Esta primeira interface estabelece a estrutura visual das três áreas principais. As
          integrações e objetivos reais serão ligados nas próximas entregas.
        </p>
        <p className={`status status-${saude}`} role="status">
          Serviço: {saude === 'verificando' ? 'verificando' : saude === 'pronto' ? 'pronto' : 'indisponível'}
        </p>
        <div className="account" aria-label="Conta">
          {sessao === 'verificando' ? (
            <span>Verificando sessão…</span>
          ) : sessao ? (
            <>
              <span>
                {sessao.display_name} · {sessao.workspace_name}
              </span>
              <button type="button" onClick={sair}>Sair</button>
            </>
          ) : (
            <a className="login" href="/v1/auth/github/start?return_to=/">Entrar com GitHub</a>
          )}
        </div>
      </section>

      <nav className="tabs" aria-label="Áreas principais">
        {areas.map((item) => (
          <button
            key={item.id}
            type="button"
            aria-pressed={area === item.id}
            onClick={() => setArea(item.id)}
          >
            {item.titulo}
          </button>
        ))}
      </nav>

      <section className="panel" aria-live="polite">
        <h2>{atual.titulo}</h2>
        <p>{atual.descricao}</p>
        <div className="empty">
          <strong>{sessao ? 'Nenhum objetivo criado ainda.' : 'Entre para acessar seu espaço.'}</strong>
          <span>
            {sessao
              ? 'O estado vazio evita apresentar dados fictícios como se fossem reais. Objetivos reais entram nas próximas entregas.'
              : 'A sessão do painel é individual, revogável e separada das credenciais futuras de prévia do cliente.'}
          </span>
        </div>
      </section>
    </main>
  );
}

createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
