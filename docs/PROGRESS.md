# Checkpoint persistente da execução do Fio

Este arquivo é o ponto de retomada operacional da missão. Ele registra o que já foi implementado, o que está provado, o que ainda falta e a próxima tarefa elegível. Atualize-o sempre que uma entrega relevante mudar o estado do produto.

**Atualizado em:** 16 de dezembro de 2026
**Base obrigatória:** `710aa74d35f8774677a3be3854886ce148c39a00` — planejamento v0.2
**Pilha atual:** PR #66 (F01) → PR #67 (F02) → PR #69 (F05) → PR #70 (F03) → PR #71 (F04) sobre `main`
**Estado geral:** fundação M0 em revisão; nenhuma issue encerrada; nenhuma homologação externa declarada.

## Regras operacionais em vigor

- Continuar autonomamente para a próxima dependência satisfeita; não parar em PR ou milestone intermediário.
- Não usar Docker, Docker Compose, Docker Engine ou Kubernetes no produto, desenvolvimento ou CI.
- Não executar código de cliente no host quando KVM/Firecracker estiver indisponível.
- Não compartilhar microVMs entre clientes ou operações; não manter microVM residente durante espera.
- Não alterar silenciosamente modelo ou provedor.
- Não usar simulador/mocks para declarar homologação real.
- Não realizar cobrança real, publicação em produção, envio externo ou ação irreversível sem autorização específica.
- CI verde não é evidência suficiente de runtime ou fluxo de usuário.
- Não remover testes, reduzir critérios ou descaracterizar o produto para facilitar conclusão.

## Estado por frente

### F01 · [#2](https://github.com/Personed/Fio/issues/2) · PR [#66](https://github.com/Personed/Fio/pull/66)

Implementado na branch `devin/1797437550-f01-base-firecracker`:

- workspace Cargo com domínio, aplicação, adaptadores, servidor Axum e módulo Firecracker;
- web React/TypeScript inicial em português com Conversa, Projetos e Decisões;
- PostgreSQL nativo local sem Docker;
- liveness/readiness distintos e OpenAPI inicial;
- CI sem serviços Docker com PostgreSQL nativo;
- instalação, validação e boot real Firecracker/Jailer/KVM com cgroup v2, UID/GID 65534, rede desabilitada e descarte;
- cenário sintético determinístico de edição offline com dois clientes e eventos de PR, revisão e retorno, sem envio de mensagens;
- suíte portátil separada do ensaio KVM por `just test` e `just test-kvm`.

Evidências já coletadas:

- 3 boots Firecracker reais: início em cerca de 376–393 ms, RSS cerca de 55–56 MB, cgroup `memory.max=134217728`, UID/GID 65534, rede desabilitada e destruição observada;
- falha controlada com banco desligado: liveness 200 e readiness 503; interface exibiu indisponibilidade;
- teste visual preliminar da revisão antiga confirmou navegação, estado vazio honesto, teclado e viewport pequeno; não é validação final da revisão sincronizada;
- CI do PR #66 estava verde em `b2442c34` no último checkpoint.

Ainda pendente em F01:

- repetir validação visual da revisão final sincronizada;
- atualizar corpo do PR #66 com evidências finais;
- encerrar a issue #2 somente após critérios completos e aceite.

### F02 · [#3](https://github.com/Personed/Fio/issues/3) · PR [#67](https://github.com/Personed/Fio/pull/67)

Implementado na branch `devin/1797438402-f02-isolamento-workspace`:

- migração `0002_workspace_isolation.sql` com usuários, workspaces, memberships, instalações, projetos, objetivos, revisões, critérios, dependências, clientes, destinatários e entregas;
- chaves primárias e estrangeiras compostas por `workspace_id`;
- papéis `fio_migrator` e `fio_app` separados;
- RLS ativada/forçada com contexto local de transação;
- teste real com pool de tamanho 1, dois espaços e dados sintéticos A/B;
- migração do zero e atualização de banco pré-existente simulada em PostgreSQL real.

Evidência local em `5ed83652`: `just check`, `just test` e `just e2e` passaram; sem contexto houve 0 linhas/alterações; contexto B não alterou A; referências cruzadas falharam; um cliente com dois destinatários e duas entregas foi persistido. CI do PR #67 estava verde no último checkpoint.

### F05 · [#6](https://github.com/Personed/Fio/issues/6) · PR [#69](https://github.com/Personed/Fio/pull/69)

Implementado na branch `devin/1797440800-f05-estados-entrega`:

- agregado de objetivo com especificação completa, critérios, orçamento, permissões, espera com condição de retomada e zero inferência em espera;
- transições exaustivamente validadas, revisões, histórico de eventos, replay determinístico e idempotência;
- evidências compatíveis com revisão/escopo/critérios;
- dimensões independentes de demonstração, resposta do cliente, implantação e revisão por fonte;
- reabertura após mudanças solicitadas sem destruir histórico;
- `docs/ESTADOS.md` documentando invariantes e significado operacional.

Validação integrada em `3fd2d5f8`: `just check`, `just test` e `just e2e` passaram sobre F02. CI do PR #69 estava verde no último checkpoint.

### F03 · [#4](https://github.com/Personed/Fio/issues/4) · PR [#70](https://github.com/Personed/Fio/pull/70)

Implementado na branch `devin/1797441600-f03-login-sessao`:

- OAuth GitHub com state persistido em hash, uso único, expiração curta, cookie HttpOnly e retorno validado;
- troca real de código no servidor quando credenciais GitHub existirem; modo determinístico somente para testes locais;
- identidade por ID estável numérico do GitHub, criação idempotente de usuário/workspace/membership;
- sessão opaca aleatória, hash no banco, expiração, revogação atômica e CSRF double-submit;
- workspace derivado da sessão no servidor, nunca de parâmetro arbitrário;
- logout invalidando a mesma sessão em outras abas;
- separação estrutural entre sessão do painel e sessões futuras de prévia;
- interface inicial com entrar/sair e conta autenticada.

Evidência em `f1450a7d`: `just check`, `just test` e `just e2e` passaram; callback repetido retornou 401; logout sem CSRF 403 e com CSRF 204; duas leituras posteriores 401; expiração controlada 401; workspace arbitrário ignorado; token de prévia não abriu painel; consulta RLS cruzada retornou 0. CI do PR #70 estava verde no último checkpoint.

Pendência externa: credenciais OAuth reais ainda não configuradas; modo determinístico não é homologação.

### F04 · [#5](https://github.com/Personed/Fio/issues/5) · PR [#71](https://github.com/Personed/Fio/pull/71)

Implementado na branch `devin/1797442600-f04-fila-duravel`:

- `inbox_events`, `jobs`, `job_queue_index`, `work_transitions`, `outbox_messages`, `outbox_queue_index` e `outbox_receipts`;
- evento único, transição e intenção de trabalho na mesma transação;
- índices globais mínimos sem payload/destino e dados do espaço sob RLS;
- lotes pequenos com `FOR UPDATE SKIP LOCKED`, lease, geração, prazo, prioridade com envelhecimento, limite por espaço e teto de lote;
- recuperação de leases sem aceitar resultado antigo;
- retry limitado, estado `dead`, cancelamento e agenda por `run_at_unix`;
- outbox transacional, deduplicação separada de transporte e efeito de negócio;
- lease de envio vencido vira `uncertain`; não há reenvio antes de reconciliação;
- recibos únicos reconciliam estado; recibo repetido não gera novo efeito;
- agendadores Rust para trabalhos e envio com shutdown controlado.

Evidência em `37e7a7c`: banco vazio e pré-existente passaram com 1 teste RLS + 2 testes de fila cada; dois consumidores não venceram o mesmo item; geração antiga foi rejeitada; dois recibos não repetiram efeito; duas notificações do mesmo commit reutilizaram um job; `just test` e `just e2e` passaram. Sender externo nos testes é controlado; não é homologação de provedor real.

Pendente em F04: ligar fila a webhooks/handlers de negócio/provedores reais e reconciliação externa efetiva.

### Firecracker/KVM

Somente o alicerce de F01 existe. Ainda faltam contrato tipado controle ↔ orquestrador ↔ convidado, VM separada de agente e de trabalho, execução real de comandos, canal autenticado de curta duração, artefatos, inatividade real, retomada, política de rede, snapshots seguros e benchmarks completos em nó separado.

## Próximas tarefas elegíveis

1. Corrigir qualquer falha de CI na pilha #66/#67/#69/#70/#71.
2. Iniciar F06 ([#7](https://github.com/Personed/Fio/issues/7)), pois F02 e F05 já têm implementação na pilha; medir perfis reais de 1 GiB e 2 GiB sem extrapolar assinantes por RAM.
3. Em paralelo, preparar F07 ([#8](https://github.com/Personed/Fio/issues/8)) com adaptador GitHub determinístico e prova externa pendente, sem declarar homologação sem credenciais.
4. Repetir evidência visual de F01/F03 quando a interface estiver estável.
5. Atualizar este checkpoint após cada entrega relevante e comentar a issue central #1.

## Bloqueios e pendências externas

- Nenhuma credencial de GitHub App, CodeRabbit, WhatsApp ou pagamentos foi configurada nesta sessão.
- Homologação externa, piloto, estabilização e períodos reais não foram simulados.
- Não há deploy, cobrança real ou envio externo autorizado.
- KVM existe nesta máquina, mas a arquitetura completa ainda não está implementada.

## Como retomar após reinício ou compactação

1. Entrar em `/home/ubuntu/repos/Fio`.
2. Executar `git fetch origin` e conferir `git status`, branches, worktrees e pilha no GitHub.
3. Ler este arquivo, `AGENTS.md`, `PRD.md`, `SDD.md`, `ROADMAP.md`, `docs/VALIDACAO.md`, `docs/ASSINATURAS.md` e ADRs 0001/0002.
4. Conferir issue central #1 e a pilha #66 → #67 → #69 → #70 → #71.
5. Não sobrescrever documentação v0.2 com versões antigas.
6. Continuar na primeira tarefa elegível listada acima, mantendo evidências e atualizando este checkpoint.
