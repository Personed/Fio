import React, { useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import './styles.css';

type Area = 'conversa' | 'projetos' | 'decisoes';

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
  const atual = areas.find((item) => item.id === area) ?? areas[0];

  useEffect(() => {
    fetch('/health/ready')
      .then((response) => setSaude(response.ok ? 'pronto' : 'indisponivel'))
      .catch(() => setSaude('indisponivel'));
  }, []);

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
          <strong>Nenhum dado conectado ainda.</strong>
          <span>
            F01 entrega somente a base reproduzível. O estado vazio evita apresentar dados fictícios
            como se fossem reais.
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
