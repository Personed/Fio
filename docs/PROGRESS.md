# Checkpoint persistente da execução do Fio

Este arquivo é o ponto de retomada operacional da missão. Ele registra o que já foi implementado, o que está provado, o que ainda falta e a próxima tarefa elegível. Atualize-o sempre que uma entrega relevante mudar o estado do produto.

**Atualizado em:** 16 de dezembro de 2026
**Base obrigatória:** `710aa74d35f8774677a3be3854886ce148c39a00` — planejamento v0.2
**Pilha atual:** PR #66 (F01) → PR #67 (F02) → PR #69 (F05) → PR #70 (F03) → PR #71 (F04) → PR #72 (F06) → PR #73 (F07) → PR #74 (F08) → PR #75 (F10) sobre `main`
**Estado geral:** fundação M0 e primeira fatia de M1 em revisão; nenhuma issue encerrada; nenhuma homologação externa declarada; campanha completa de capacidade em execução isolada.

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

Implementado: workspace Rust/React, PostgreSQL nativo sem Docker, liveness/readiness, OpenAPI inicial, CI nativo, cenário sintético offline, base Firecracker/Jailer/KVM com cgroup v2, UID/GID 65534, rede desabilitada, limites de tempo/inatividade e descarte.

Evidências: 3 boots reais sequenciais e frota inicial de 3 microVMs; boot em torno de 358–412 ms; memória por microVM em torno de 52–56 MiB; cgroup `memory.max=134217728`; destruição, cancelamento por tempo e inatividade observados. Interface antiga passou em teste preliminar, mas ainda falta validação visual final da revisão integrada.

Pendente: validação visual final, atualização final do PR e fechamento da issue somente após critérios completos.

### F02 · [#3](https://github.com/Personed/Fio/issues/3) · PR [#67](https://github.com/Personed/Fio/pull/67)

Implementado: núcleo PostgreSQL com RLS forçada, chaves compostas, contexto por transação, papéis sem bypass, projetos, objetivos, critérios, clientes e entregas. Testes reais com pool limitado, dois espaços, dois clientes, banco vazio e banco pré-existente passaram.

### F05 · [#6](https://github.com/Personed/Fio/issues/6) · PR [#69](https://github.com/Personed/Fio/pull/69)

Implementado: modelo de estados independentes da entrega, histórico/replay, revisões, evidências compatíveis e reabertura sem destruir histórico. `docs/ESTADOS.md` registra invariantes.

### F03 · [#4](https://github.com/Personed/Fio/issues/4) · PR [#70](https://github.com/Personed/Fio/pull/70)

Implementado: login GitHub com state de uso único, identidade numérica estável, sessões opacas revogáveis, CSRF, workspace derivado no servidor, logout entre abas, expiração controlada e separação de prévia. Prova real local passou; homologação OAuth externa continua pendente por credenciais.

### F04 · [#5](https://github.com/Personed/Fio/issues/5) · PR [#71](https://github.com/Personed/Fio/pull/71)

Implementado: inbox/outbox transacionais, fila durável, índice global mínimo, leases com geração, recuperação, agenda, cancelamento, dead queue, deduplicação e reconciliação por recibo. Dois consumidores e geração antiga foram testados. Pendente ligar todos os handlers/provedores reais.

### F06 · [#7](https://github.com/Personed/Fio/issues/7) · PR [#72](https://github.com/Personed/Fio/pull/72)

Implementado: automação de benchmarks de controle e microVMs, gerador de relatório e evidência curta inicial versionada em `docs/benchmarks/923b34d/`. A evidência curta não é aceite final.

Em execução: campanha completa isolada em `/home/ubuntu/fio-f06-bench`, fora do checkout de desenvolvimento, com perfis de 1 GiB e 2 GiB, rodadas repetidas e cgroup por `systemd-run`. A primeira tentativa foi invalidada por interrupção acidental e descartada; somente a campanha isolada atual poderá virar evidência se terminar íntegra.

Pendente: completar rodadas, consolidar capacidade/custos reais, executor separado e critérios finais.

### F07 · [#8](https://github.com/Personed/Fio/issues/8) · PR [#73](https://github.com/Personed/Fio/pull/73)

Implementado: backend GitHub App com JWT RS256, tokens de instalação não persistidos, estado de uso único, permissões mínimas, concessões por repositório, sincronização manual com CSRF, HMAC de webhook, revogação/suspensão e isolamento. Teste PostgreSQL real passou com provedor determinístico; não é homologação GitHub real.

Pendente: credenciais autorizadas de GitHub App e validação externa.

### F08 · [#9](https://github.com/Personed/Fio/issues/9) · PR [#74](https://github.com/Personed/Fio/pull/74)

Implementado: ingestão durável de webhooks antes do ACK, limite de corpo, headers obrigatórios, HMAC fora do modo teste, vínculo instalação/repositório, deduplicação por entrega, fila específica por tipo de job, normalização persistida de push/PR/revisão/issue/check/deployment/instalação, ordenação por entidade com eventos antigos obsoletos, efeitos idempotentes de instalação, cursor/limite/recuo de reconciliação e paginação real de repositórios até cinco páginas.

Evidência: teste PostgreSQL real repetiu entrega sem duplicar inbox/job, inverteu eventos de PR com obsoleto correto, validou cinco tipos normalizados, SHA, HMAC unitário, headers 400, efeitos de instalação e isolamento. `just check`, `just test` e `just e2e` passaram em `8fd8ff0`.

Pendente: homologação real, recuperação comprovada de página/evento perdido e associação funcional aos objetivos.

### F10 · [#11](https://github.com/Personed/Fio/issues/11) · PR [#75](https://github.com/Personed/Fio/pull/75)

Implementado: API de objetivos versionados com criação idempotente, leitura/listagem, edição com versão esperada, revisões, critérios estáveis com prova/fontes, orçamento, prioridade, projeto, espera por evento/prazo, pausa, retomada, cancelamento, histórico materializado, próximo passo, conflito legível e rejeição de evento tardio.

Evidência: teste PostgreSQL real cobriu duas abas, repetição de criação/edição/pausa, mesma chave com payload divergente, pausa antes do gatilho, cancelamento, edição tardia 409, histórico exposto e isolamento entre espaços. `just check`, `just test` e `just e2e` passaram em `b6a0bfe`.

Pendente: ligar objetivos a webhooks, execução Firecracker, interface e critérios de aceite de negócio.

## CI da pilha

No último estado observado, PRs #66–#74 estavam verdes e mergeáveis; PR #75 estava com CI pendente imediatamente após abertura. Não mergear nem alterar bases manualmente; a pilha do GitHub gerencia os retargets.

## Próximas tarefas elegíveis

1. Corrigir qualquer falha de CI ou revisão na pilha #66–#75.
2. Implementar F09 ([#10](https://github.com/Personed/Fio/issues/10)): projeção de issues, PRs, revisões, checks e fontes por projeto, aproveitando `github_events` e objetivos.
3. Acompanhar a campanha F06 isolada até conclusão e consolidar evidência sem interromper processos dela.
4. Repetir evidência visual integrada de F01/F03 quando houver alteração de interface relevante.
5. Atualizar este checkpoint e comentar a issue central #1 após cada entrega relevante.

## Bloqueios e pendências externas

- Nenhuma credencial de GitHub App real, OAuth real, CodeRabbit, WhatsApp ou pagamentos foi configurada nesta sessão.
- Homologação externa, piloto, estabilização e períodos reais não foram simulados.
- Não há deploy, cobrança real ou envio externo autorizado.
- KVM existe nesta máquina; o runtime completo ainda não executa agente/projeto dentro de microVMs.
- Não extrapolar capacidade por RAM; aguardar medições F06.

## Como retomar após reinício ou compactação

1. Entrar em `/home/ubuntu/repos/Fio`.
2. Executar `git fetch origin` e conferir `git status`, branches, worktrees e a pilha no GitHub.
3. Ler este arquivo, `AGENTS.md`, `PRD.md`, `SDD.md`, `ROADMAP.md`, `docs/VALIDACAO.md`, `docs/ASSINATURAS.md` e ADRs 0001/0002.
4. Conferir issue central #1 e a pilha #66 → #67 → #69 → #70 → #71 → #72 → #73 → #74 → #75.
5. Não sobrescrever documentação v0.2 com versões antigas.
6. Verificar a campanha isolada em `/home/ubuntu/fio-f06-bench` sem matar processos amplos.
7. Continuar na primeira tarefa elegível listada acima, mantendo evidências e atualizando este checkpoint.
