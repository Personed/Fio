# Checkpoint persistente da execução do Fio

Este arquivo é o ponto de retomada operacional da missão. Ele registra o que já foi implementado, o que está provado, o que ainda falta e a próxima tarefa elegível. Atualize-o sempre que uma entrega relevante mudar o estado do produto.

**Atualizado em:** 16 de dezembro de 2026  
**Base obrigatória:** `710aa74d35f8774677a3be3854886ce148c39a00` — planejamento v0.2  
**Pilha atual:** PR #66 (F01) → PR #67 (F02) sobre `main`  
**Estado geral:** fundação inicial em revisão; nenhuma issue está encerrada; M0 continua em execução.

## Regras operacionais em vigor

- Continuar autonomamente para a próxima dependência satisfeita; não parar em PR ou milestone intermediário.
- Não usar Docker, Docker Compose, Docker Engine ou Kubernetes no produto, desenvolvimento ou CI.
- Não executar código de cliente no host quando KVM/Firecracker estiver indisponível.
- Não compartilhar microVMs entre clientes ou operações.
- Não manter microVM residente durante espera e não consumir inferência em espera.
- Não alterar silenciosamente modelo ou provedor.
- Não usar simulador/mocks para declarar homologação real.
- Não realizar cobrança real, publicação em produção, envio externo ou ação irreversível sem autorização específica.
- CI verde não é evidência suficiente de runtime ou fluxo de usuário.
- Não remover testes, reduzir critérios ou descaracterizar o produto para facilitar conclusão.

## Estado por frente

### F01 · [#2](https://github.com/Personed/Fio/issues/2) · PR [#66](https://github.com/Personed/Fio/pull/66)

Implementado na branch `devin/1797437550-f01-base-firecracker`:

- workspace Cargo com domínio, aplicação, adaptadores, servidor Axum e módulo Firecracker;
- web React/TypeScript inicial em português com áreas Conversa, Projetos e Decisões;
- PostgreSQL nativo local sem Docker;
- liveness/readiness distintos e OpenAPI inicial;
- CI sem serviços Docker com PostgreSQL nativo;
- instalação, validação e boot real Firecracker/Jailer/KVM com cgroup v2, UID/GID 65534, rede desabilitada e descarte;
- cenário sintético determinístico de edição offline com dois clientes e eventos de PR, revisão e retorno, sem envio de mensagens;
- suíte portátil separada do ensaio KVM por `just test` e `just test-kvm`.

Evidências já coletadas:

- `just check`, `just test`, `just e2e`, `just bench-small` passaram na revisão anterior à sincronização v0.2;
- 3 boots Firecracker reais: configuração/início em cerca de 376–393 ms, RSS cerca de 55–56 MB, cgroup `memory.max=134217728`, UID/GID 65534, rede desabilitada e destruição observada;
- falha controlada com banco desligado: liveness 200 e readiness 503; interface exibiu indisponibilidade;
- teste visual preliminar da revisão antiga confirmou navegação, estado vazio honesto, teclado e viewport pequeno. Essa evidência **não** é validação final da revisão sincronizada.

Ainda pendente em F01:

- repetir `just check`, `just test`, `just e2e`, `just bench-small` e a prova KVM na revisão final sincronizada;
- repetir evidência visual depois da revisão final;
- atualizar o corpo do PR #66 com comandos e resultados finais;
- encerrar a issue #2 somente quando todos os critérios estiverem comprovados.

### F02 · [#3](https://github.com/Personed/Fio/issues/3) · PR [#67](https://github.com/Personed/Fio/pull/67)

Implementado na branch `devin/1797438402-f02-isolamento-workspace`, empilhada sobre F01:

- migração `0002_workspace_isolation.sql` com usuários, workspaces, memberships, instalações, projetos, objetivos, revisões, critérios, dependências, clientes, destinatários e entregas;
- chaves primárias e estrangeiras compostas por `workspace_id`;
- papéis `fio_migrator` e `fio_app` separados;
- RLS ativada e forçada com contexto local de transação;
- teste de integração real com pool de tamanho 1, dois espaços e dados sintéticos A/B;
- migração do zero e atualização de banco pré-existente simulada em PostgreSQL real;
- CI e ambiente local ajustados para os papéis separados sem Docker.

Evidência local em 5ed8365:

- `just check` passou;
- `just test` passou, incluindo `test_db_isolation.sh` em `fio_isolation_fresh` e `fio_isolation_prior`;
- `just e2e` passou com readiness `{"status":"ready","database":"up"}`;
- teste sem contexto retornou 0 linhas/0 atualizações/0 exclusões;
- troca de workspace na mesma conexão não permitiu atualizar/excluir dados do outro espaço;
- referência cruzada projeto/instalação entre espaços falhou;
- duplicidade composta de entrega falhou;
- um cliente com dois destinatários e duas entregas foi persistido.

Ainda pendente em F02:

- acompanhar CI do PR #67;
- validar a pilha após qualquer alteração no PR #66;
- revisão humana externa ainda não ocorreu;
- issue #3 permanece aberta até aceite final.

### Firecracker/KVM

Implementado apenas o alicerce de F01, não o contrato completo de F23/F24/F50:

- boot real sob demanda via Firecracker/Jailer/KVM;
- jail com rootfs/kernel copiados por execução;
- cgroup v2 para memória, CPU e processos;
- `fsize`, `no-file`, tempo máximo e reconciliação básica de órfãos;
- rede desabilitada no perfil de benchmark inicial.

Ainda faltam:

- contrato tipado controle ↔ orquestrador ↔ convidado;
- VM separada de agente e VM separada de trabalho;
- execução real de comandos/projetos dentro da microVM;
- canal autenticado de curta duração;
- extração de artefatos/evidências;
- desligamento por inatividade baseado em atividade real;
- recuperação de contexto e retomada lógica;
- política de rede permitida, quando autorizada;
- snapshots seguros sem restaurar memória de outro trabalho;
- benchmarks completos de concorrência, densidade, isolamento, cancelamento e custo por execução;
- medição em nó separado conforme ADR 0001/0002.

### Documentação v0.2

O merge do PR #66 preservou o planejamento v0.2 da `main`; não foi restaurada documentação antiga. As diferenças restantes do PR #66 em relação à `main` são implementação, README operacional e este checkpoint.

## Próximas tarefas elegíveis

1. Corrigir qualquer falha de CI nas PRs #66/#67.
2. Repetir validação visual da revisão final de F01 quando o código estiver estável.
3. Iniciar F05 ([#6](https://github.com/Personed/Fio/issues/6)), que depende apenas de F01 e pode avançar em paralelo com revisão/CI de F02.
4. Após F02 ser aceita ou sua base permanecer estável, iniciar F03 ([#4](https://github.com/Personed/Fio/issues/4)) em nova camada da pilha.
5. Não iniciar F06 até F02 e F05 estarem prontas conforme dependências.

## Bloqueios e pendências externas

- Nenhuma credencial de provedor externo foi usada até agora.
- GitHub App, CodeRabbit, WhatsApp, pagamentos e homologações reais permanecem pendentes e não podem ser declarados concluídos com simuladores.
- Piloto e estabilização têm períodos reais previstos; não simular passagem de tempo.
- KVM existe nesta máquina, mas Firecracker/Jailer ainda exigem privilégios de root/capacidades para operação real; não há fallback para host.

## Como retomar após reinício ou compactação

1. Entrar em `/home/ubuntu/repos/Fio`.
2. Executar `git fetch origin` e conferir `git status`, branches e pilha no GitHub.
3. Ler este arquivo, `AGENTS.md`, `PRD.md`, `SDD.md`, `ROADMAP.md`, `docs/VALIDACAO.md`, `docs/ASSINATURAS.md` e ADRs 0001/0002.
4. Conferir a issue central #1, PR #66, PR #67 e checks da pilha.
5. Não sobrescrever documentação v0.2 com versões antigas.
6. Continuar na primeira tarefa elegível listada acima, mantendo evidências e atualizando este checkpoint.
