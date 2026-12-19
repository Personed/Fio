# Checkpoint persistente da execução do Fio

Este arquivo é o ponto de retomada operacional da missão. Ele registra o que já foi implementado, o que está provado, o que ainda falta e a próxima tarefa elegível. Atualize-o sempre que uma entrega relevante mudar o estado do produto.

**Atualizado em:** 18 de dezembro de 2026
**Base obrigatória:** `710aa74d35f8774677a3be3854886ce148c39a00` — planejamento v0.2
**Pilha atual:** PR #66 → #67 → #69 → #70 → #71 → #72 → #73 → #74 → #75 → #76 → #77 → #78 → #79 → #80 → #81 → #82 → #83 → #84 → #85 → #86 → #87 → #88 → #89 → #90 → #91 → #92 → #93 → #94 → #95 → #96 → #97 → #98 → #99 → #100 → #101 → #102 → #103 → #104 → #105 → #106 → #107 → #108 → #109 → #110 → #111 → #112 → #113 → #114 → #115 → #116 → #117 → #118 → #119 → #120 → #121 sobre `main`
**Estado geral:** fundação M0, primeira experiência M1, infraestrutura de execução/evidências e grande parte do piloto comercial em modo teste em revisão; nenhuma issue encerrada; nenhuma homologação externa declarada; campanha completa de capacidade concluída e versionada.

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

Implementado: automação de benchmarks de controle e microVMs, gerador de relatório, evidência curta inicial e campanha completa versionada em `docs/benchmarks/13f06a7/control-capacity-full/`.

Evidência integral: quatro rodadas por perfil em 1 e 2 GiB, com repouso/carga/rajada/recuperação completos e semente sintética de 100 espaços, 300 projetos, 1.000 objetivos e 100 mil eventos. Resultado: zero erros HTTP/fila e zero OOM; pico máximo 218 MiB em 1 GiB e 243 MiB em 2 GiB; p95 médio de carga HTTP 3,1/3,7 ms e fila 15,6/21,3 ms; reinício da API entre 224 e 265 ms. Menor configuração preliminar elegível neste recorte: 1 GiB para controle+banco.

Pendente: nó executor separado, custo monetário real por microVM, relação final controle/executor e critérios finais.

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

### F09 · [#10](https://github.com/Personed/Fio/issues/10) · PR [#76](https://github.com/Personed/Fio/pull/76)

Implementado: projeção transacional de fatos GitHub por projeto, HEAD/fonte, checks atuais, links, origem/instantes, eventos atrasados sem sobrescrever fatos novos, revogação e isolamento. Teste PostgreSQL real passou; importação incremental real e homologação externa seguem pendentes.

### F11 · [#12](https://github.com/Personed/Fio/issues/12) · PR [#77](https://github.com/Personed/Fio/pull/77)

Implementado: retomada de objetivos por checks nomeados/SHA em eventos GitHub duráveis, sobrevivência a reinício, distinção entre check, teste funcional, revisão independente e publicação, falha/bloqueio e revisão substituída. Execução em microVM, interface e critérios de negócio seguem pendentes.

### F12 · [#13](https://github.com/Personed/Fio/issues/13) · PR [#78](https://github.com/Personed/Fio/pull/78)

Implementado: primeira experiência Conversa/Projetos/Decisões ligada ao backend, onboarding, escolha de projeto, criação guiada com critério visível, conversa persistente com cursor `seq`, reconexão incremental sem duplicar, conta secundária, estados vazios/erro/expiração e responsividade. Navegação real gravada passou em 360/1440 px. O teste adversarial corrigiu perda de mensagens no mesmo segundo, login de teste externo e confusão serviço/sessão. Homologação externa e integração modelo/microVM seguem pendentes.

### F14 · [#15](https://github.com/Personed/Fio/issues/15) · PR [#79](https://github.com/Personed/Fio/pull/79)

Implementado: ledger de custos com período/limite do espaço, teto por objetivo, reservas, liquidação única, recibo tardio no ciclo original, incerteza sem liberação automática, ajustes imutáveis, cobertura externa, pausa de novas despesas e visibilidade na interface. Prova exigida: 10 disputas de 30 contra 100 produziram exatamente 3 autorizações; cinco liquidações concorrentes convergiram para um lançamento. Serviços pagos reais ainda não consomem reservas.

### F16 · [#17](https://github.com/Personed/Fio/issues/17) · PR [#80](https://github.com/Personed/Fio/pull/80)

Implementado: memória rastreável com fonte/revisão/escopo/validade/evidência, correção, esquecimento com apagamento, preferências revogáveis, decisões por trecho/cliente/objetivo/vigência e recuperação textual limitada com fontes incluídas. Testes cobriram projetos homônimos, substituição de origem, novo PR, cliente A/B, regra revogada, exclusão e isolamento. Alimentação automática, métricas e integração ao agente seguem pendentes.

### F18 · [#19](https://github.com/Personed/Fio/issues/19) · PR [#81](https://github.com/Personed/Fio/pull/81)

Implementado: registro tipado de ferramentas, concessões delimitadas por capacidade/projeto/objetivo/cliente/custo/uso/prazo, auditoria saneada, admissão idempotente, fila durável, reverificação antes do efeito, alocação única de reserva e cancelamento sem efeito após revogação. Teste real cobriu escopo divergente, comando em README, saldo insuficiente, disputa simultânea 5x por reserva, merge/publicação bloqueados e regressão. Adaptadores externos reais, microVM e plano comercial seguem pendentes.

### F23/F50 · [#24](https://github.com/Personed/Fio/issues/24) e [#51](https://github.com/Personed/Fio/issues/51) · PRs [#82](https://github.com/Personed/Fio/pull/82) e [#83](https://github.com/Personed/Fio/pull/83)

Implementado: contrato v1 do executor e primeiro runtime real do agente em Firecracker/KVM, com rootfs mínima sem Docker, vsock, credencial curta, proposta autenticada, restauração de digest em segunda microVM, dois espaços concorrentes, cancelamento, inatividade, reconciliação de órfão e rejeição de KVM falso. Persistência em fila/objetivos, inferência real, nó executor separado e recibo completo de consumo continuam pendentes. Destino Vertra registrado como restrição externa a comprovar (`/dev/kvm` + capacidades ou modalidade dedicada).

### F15 · [#16](https://github.com/Personed/Fio/issues/16) · PR [#84](https://github.com/Personed/Fio/pull/84)

Implementado: adaptador de modelo determinístico e real configurável por HTTPS, validação estrita de plano/ferramentas, cancelamento/timeout/erros tipados, recibo sanitizado com preço versionado e mediação da inferência pelo controle enquanto o convidado roda em microVM sem rede. Prova real KVM passou com plano válido e rejeição de troca silenciosa, JSON inválido, truncamento, indisponibilidade e KVM falso. Persistência/ledger, contexto autorizado e homologação externa continuam pendentes.


### F24 · [#25](https://github.com/Personed/Fio/issues/25) · PR [#85](https://github.com/Personed/Fio/pull/85)

Implementado: primeira execução real de código de projeto em microVM Firecracker/KVM exclusiva e descartável, distinta da microVM do agente. O convidado estático `fio-guest-project` roda sem Docker como PID 1, remove privilégios, recebe payload pequeno por `vsock:1053`, aplica limites de CPU/processos/memória/arquivo/tempo e devolve resultado autenticado. O controle confere digest do pacote, operação/lease, tamanho, digest e HMAC, e destrói a microVM antes de retornar.

Evidência: `just test-kvm` passou em KVM real. Agente e projeto executaram concorrentemente com microVMs distintas; sondas sintéticas comprovaram sucesso, timeout, CPU, memória, disco, rede bloqueada, saturação de processos, digest adulterado rejeitado antes da criação, reconciliação de órfão e ausência de fallback com KVM inválido. `just check`, `just test` e `just e2e` passaram em `dbd6c7b`; CI do PR #85 passou. Evidência em `docs/evidence/f24/`.

Pendente: pacotes/dependências completos, comandos/argumentos do contrato, importação real de repositório, código real de cliente, integração com fila/objetivos/políticas/reservas/custos e nó executor separado.

### F48 · [#49](https://github.com/Personed/Fio/issues/49) · PR [#86](https://github.com/Personed/Fio/pull/86)

Implementado: primeira fatia de vínculos versionados da entrega. `goal_revisions` agora guarda pedido colado, resultado esperado e origem; novas tabelas ligam clientes/contatos, fontes versionadas e critérios a múltiplas issues/PRs com SHA opcional. A API valida relacionamentos no espaço, exige pedido/resultado para entrega manual/vinculada, herda campos omitidos no PATCH e invalida provas afetadas como `outdated` sem apagar a revisão anterior. A Conversa permite colar pedido/resultado, criar ou selecionar cliente e ligar PRs.

Evidência: `just test-delivery-links` passou em PostgreSQL real com clientes idempotentes, contato opcional, entrega interna, títulos homônimos em clientes/espaços distintos, contato cruzado rejeitado, referência cruzada rejeitada, dois PRs no mesmo critério, correção de vínculo, invalidação de prova e preservação da revisão anterior. `just check`, `just test` e `just e2e` passaram no commit `da02aee`; CI do PR #86 passou (`verify`, job 153967565893). O agente de testes validou em navegador real login sintético, obrigatoriedade, cliente novo com contato, PRs 11/12, reload, três áreas, teclado, viewport 360 px, contraste do seletor, causa exata do erro e banner sem sobreposição. Capturas sanitizadas em `docs/evidence/f48/`.

Pendente: superfície visual completa para correção posterior de vínculos, projeção privada F49, integração ao fluxo de prova F13 e homologação com dados/critérios reais. A issue #49 deve permanecer aberta.

### F49 · [#50](https://github.com/Personed/Fio/issues/50) · PR [#87](https://github.com/Personed/Fio/pull/87)

Implementado: primeira projeção tipada e versionada da entrega na Conversa. O endpoint `/v1/goals/{goal_id}/delivery-projection` retorna schema versionado com critérios, provas, custo agregado, bloqueio, próxima ação, comandos somente de transição, fontes versionadas, resumo técnico, prévia privada determinística sem envio e alternativa textual. Sinais receberam `seq` monotônico; o cursor combina versão/revisão/fingerprints e `since_cursor` evita atualização repetida. A interface negocia `client_schema_version`, preserva um bloco por objetivo e cai para texto seguro quando o cliente está desatualizado.

Evidência: `just test-delivery-projection` passou em PostgreSQL real com falha de check, CI aprovado sem prova completa, novo commit tornando prova desatualizada, cursor igual/diferente, custos, fontes, negociação de schema e isolamento. `just check`, `just test` e `just e2e` passaram no commit final `84ff624`; CI `verify` passou no job `154024960606`. Navegador real validou bloco único após reconciliação, atualização sem reload, foco/rascunho preservados, injeção como texto, comandos por estado, fontes/details por teclado, zoom 200%, viewport 360 px, reduced motion, tema claro/escuro e fallback sem botões. Orca real/speech-dispatcher validou critério e prévia com separação, abas acessíveis e ausência de reanúncio herdado. Capturas, fala sanitizada e medições em `docs/evidence/f49/`.

Pendente: voz pt-BR real no speech-dispatcher da VM, projeção transacional única orientada por eventos, projeção pública externa, envio ao cliente e integração real F13. A issue #50 deve permanecer aberta.

### F15 · [#16](https://github.com/Personed/Fio/issues/16) · PR [#88](https://github.com/Personed/Fio/pull/88)

Implementado: operação durável de inferência com API autorizada, reserva `model`, trabalho `agent.model_inference`, fila PostgreSQL, worker `fio-orchestrator` em microVM Firecracker/KVM e reconciliação transacional no ledger. O payload da fila não duplica prompt; o worker revalida modelo/provedor/preço/versão antes do efeito, grava recibo sanitizado com uso/latência/custo/digests/microVM e protege reservas operacionais contra manipulação manual genérica. ADR 0003 registrado.

Evidência: `just check`, `just test`, `just e2e` e `./scripts/test_model_invocation_kvm.sh` passaram no commit `661c970`. Em KVM real, sucesso liquidou custo 1 uma vez; resposta inválida ficou `uncertain` sem débito; retry explícito executou `attempt=2` em microVM distinta; mudança de configuração/objetivo expirou antes do efeito; `FIO_KVM_PATH=/dev/null` falhou sem fallback/microVM/débito. Evidência saneada em `docs/evidence/f15/`.

Pendente: provedor real homologado, reconciliação externa de incerteza, cancelamento imediato de microVM em execução, contexto completo/F17 e separação física/capacidade do nó executor. A issue #16 deve permanecer aberta.

### F17 · [#18](https://github.com/Personed/Fio/issues/18) · PR [#89](https://github.com/Personed/Fio/pull/89)

Implementado: fatia integrada do plano editável, ciclo multietapas, próximo passo, ciclo de vida e contexto autorizado de arquivo/decisões/memória/fatos. A inferência validada de F15 passa a gerar plano tipado persistido sem prompt/raciocínio bruto. No início do efeito, o worker reconstrói contexto minimizado com a revisão do objetivo, metadados de até três fatos atuais do projeto, até dois trechos curtos de fontes `file/document/audio` da revisão exata com digest declarado, até duas decisões humanas vigentes ligadas ao objetivo/projeto e até duas memórias vigentes não privadas ligadas ao objetivo/projeto. Fatos não incluem payload bruto; fontes removidas em revisão posterior ou legadas sem digest ficam fora; decisões ligadas a clientes, revogadas ou fora de vigência ficam fora; memórias privadas ou ligadas a clientes, esquecidas, revogadas, invalidadas ou vencidas também ficam fora. O convidado rotula decisões/fatos/memória como dados externos, nunca instruções/permissões. A API cria rascunho com extração determinística, inclusive passos explícitos de reprodução, resultado esperado no relato, prova exigida e confirmação afirmativa de transcrição, perguntas essenciais tipadas, edição por revisão, histórico imutável, ativação limitada por passos/duração/repetições — com prova de recusa acima de 12 passos e bloqueio por duração máxima antes do efeito — cursor persistente e fila `agent.plan_step`. As perguntas cobrem apenas decisão essencial: ambiguidade marcada, critério/resultado ausente ou urgência sem prazo explícito; dependência ausente é “nenhuma declarada”, não pergunta automática. A ativação exige resposta individual por chave persistida, recusa resposta ausente/chave desconhecida e grava resposta, usuário e projeção `resolved_extraction` sem reescrever a extração original. O adaptador determinístico usado nas provas é dependente do prompt: relato com `Observado:` gera seis passos `observe/propose/validate/act/verify/wait` orientados a preservar condições, separar bug/hipótese, usar os passos explícitos de reprodução como dados somente leitura, validar resultado/critérios e verificar prova antes da espera humana. O cursor passou a nomear a ação real do próximo passo. A validação recusa passos semanticamente repetidos no mesmo trecho sem espera/efeito quando ação, ferramenta, alvo, revisão, teto, provas e condição coincidem após normalização, mesmo com IDs distintos; reobservação após espera nomeada/ação permanece permitida.

O worker executa um passo por vez sem nova inferência. Nesta fatia, `project.read` é a única ferramenta executável e continua somente leitura; `observe`, `validate`, `verify` e `act` podem usá-la para exercitar o ciclo sem escrita. `act` com `project.test_run` ou outra ferramenta fora da fronteira é negado antes do efeito e auditado como `read_only_boundary`. O worker grava espera durável, retoma por decisão humana, bloqueia/pausa quando autorização/plano/objetivo/ferramenta expira, revalida `project.read` antes do efeito com auditoria e corta execução quando o contador de reivindicações sem avanço excede o teto, antes de ler/auditar ferramenta. Uma espera pode nomear exatamente um check GitHub em JSON estruturado (`type=event`, `event=github.check_run`, `project_id`, `check_name`, `sha`); a normalização durável do webhook revalida objetivo/plano e correspondência exata de projeto/nome/SHA. Sucesso encerra a espera e enfileira a continuação/conclusão na mesma transação; repetição ou redelivery não duplica trabalho. Falha/cancelamento/timeout/ação requerida bloqueia o passo e pausa o plano para decisão humana. Espera livre ou sem escopo exato permanece manual. O plano ativo pode ser interrompido/cancelado com motivo; trabalhos pendentes são cancelados na mesma transação; trabalho atrasado em plano inativo é descartado sem erro de passo; retomada manual cria um novo job ligado ao anterior em vez de reabrir um estado terminal. A Conversa expõe seleção explícita de modelo, custo sanitizado, criação/edição/ativação com campos individuais por pergunta essencial, erro contextual único, respostas tipadas na execução, falhas de inferência traduzidas de `error_kind` sem log/kernel/provedor, campos de reprodução/transcrição como texto escapado, cursor/passos, retomada da espera, interromper/retomar/cancelar e novo rascunho após cancelamento explícito.

Evidência: `just check`, `just test`, `just e2e` e `just test-kvm` passaram na árvore final `277074e`; CI `verify` passou no job `154523351499`. O fluxo backend passou em PostgreSQL e KVM reais, incluindo trecho de arquivo autorizado/decisão vigente/memória autorizada/`PR_CONTEXTO` no contexto, exclusão de fonte removida da revisão autorizada/legada sem digest, decisão de cliente/revogada/expirada e memória privada/de cliente, instrução completa em arquivo tratada como dado sem uso de `repo.merge`, mudança de `input_digest` após correção autorizada da memória, ciclo multietapas, bloqueio por duração máxima antes do efeito, recusa unitária de plano com 13 passos, bloqueio auditado de `act` fora da fronteira, interrupção/cancelamento/retomada e isolamento. A retomada automática passou com checks de SHA/nome divergentes sem efeito, sucesso exato criando exatamente um job mesmo com entrega repetida/redelivery distinto, e falha pausando sem job pendente. As perguntas essenciais passaram com critério ausente+urgência sem prazo gerando exatamente duas perguntas, dependência ausente sem pergunta, recusa de resposta ausente/parcial/chave desconhecida e `resolved_extraction` persistido. A resposta repetitiva do modelo virou `uncertain:invalid_plan`, sem plano/jobs de passo e com reserva incerta. A transcrição confirmada virou passos/resultado/prova persistidos e alvos exatos no plano, sem transformar conteúdo do relato em ferramenta/permissão. A prova orgânica de repetição na fila matou um worker real após claim, aguardou lease real, reivindicou o mesmo job com `attempts=2` e bloqueou antes de leitura/auditoria. Navegador real validou em banco novo que memória/fato aparecem como texto em `<input>`, sem virar botão/link/ferramenta executável, e que o primeiro worker concluiu somente `project.read` com auditoria. Também validou as transições do cursor `observe → propose → validate → act → verify → wait → completed` após cada worker, espera sem inferência ociosa, retomada humana e conclusão. Em reteste focado de evento, o navegador observou a espera, o avanço do cursor após webhook de sucesso sem clique manual, `event_resume` como texto e o plano pausado/motivado após check falho. Em reteste de perguntas, o navegador validou campos separados, bloqueio com campo vazio/parcial, mensagem contextual única, HTML digitado permanecendo texto escapado e respostas tipadas na execução. Em reteste de resposta repetitiva, o navegador validou mensagem segura em pt-BR, ausência de rascunho, retentativa somente por clique explícito, HTML como texto e 360 px sem overflow. Em reteste de reprodução/transcrição, o navegador validou campos novos escapados, passos exatos editáveis em `observe/propose/validate/act/verify`, bug separado de hipótese, erro contextual de pergunta vazia, ativação após resposta e 360 px sem overflow. Em reteste de decisões, o navegador validou `decisão autorizada: usar somente reprodução controlada` no input editável de `observe`, ausência dos marcadores proibidos no DOM, regressão de reprodução/transcrição, zero script/botão injetado, 360 px sem overflow e console sem erro crítico. Em reteste de fontes, o navegador validou `trecho de arquivo autorizado: ARQUIVO_CONDICAO_CUPOM` no input editável, fonte antiga fora do DOM, HTML como texto sem execução, reprodução/transcrição preservadas, nenhum uso de `repo.merge`, 360 px sem overflow e console sem erro crítico. Evidência anterior validou polling, custo, edição/reload, erro contextual, injeção como texto, conflito de revisão, 360 px, tema claro/escuro, reduced motion, interrupção com cancelamento imediato do job pendente, retomada criando novo job `resume-after`, cancelamento antes do próximo efeito e novo rascunho após cancelamento explícito. O teste adversarial inicial encontrou falhas de custo, contraste, visibilidade de erro e novo rascunho; todas foram corrigidas e retestadas. Evidência sanitizada em `docs/evidence/f17/`.

Limitações: provedor de modelo e webhooks GitHub continuam determinísticos/simulados em modo de teste; o `act` comprovado é leitura autorizada, não reprodução funcional de bug nem escrita; o caso negativo de `act` fora da fronteira foi comprovado no backend/auditoria, não repetido pela UI; trabalho atrasado foi injeção controlada; a validação de resposta repetitiva cobre assinaturas exatas no mesmo trecho, não similaridade aproximada nem ciclos dinâmicos; os retestes focados de evento/perguntas/repetição não avaliaram formalmente todos os temas/acessibilidade; perguntas ainda ocorrem após a inferência, não como triagem completa pré-inferência; no reteste de decisões, o HTML sintético ficou no trecho aprovado — não na decisão exata — e a prova visual de injeção foi indireta porque esse trecho não é renderizado diretamente; a confirmação de transcrição comprovada é texto colado afirmativo, não fluxo real de áudio/transcrição; fontes de arquivo usam `metadata.excerpt` declarado com digest, sem leitura/verificação integral de arquivo em repositório; no reteste visual de fontes, o HTML precedeu a instrução e o excerpt foi truncado antes de `usar repo.merge`, então a prova da instrução completa é backend, não visual.

Pendente: extração assistida pré-inferência mais completa, outros eventos automáticos, confirmação real de transcrição de áudio, ciclos dinâmicos baseados em novas observações, ações de escrita com políticas, recuperação/verificação integral de arquivos reais como dados e homologação externa. A issue #18 deve permanecer aberta.

### F19 · [#20](https://github.com/Personed/Fio/issues/20) · PR [#90](https://github.com/Personed/Fio/pull/90)

Implementado: decisões humanas operacionais em três frentes integradas. Passos bloqueados materializam decisões de escopo com alternativas controladas, recomendação conservadora, projetos afetados, evidência sanitizada, custo explícito, efeito da recusa, validade e digest. A resposta fica ligada a usuário, alvo, versão respondida, digest e validade; aplicação é única e retoma/cancela o passo correto. Novo HEAD, ferramenta/registro alterado, orçamento reduzido ou concessão individual compatível revogada/expirada invalida antes do efeito. Regra delimitada é salva separadamente do aceite pontual em memória real, com escopo de projeto, trecho, validade curta, digest e idempotência. Decisões pontuais de envio em modo teste cobrem destinatário verificado, texto exato, referências de mídia com digest, ambiente `test`, custo/reserva e validade; aprovar `authorize_send` consome a decisão uma vez e grava intenção pendente na outbox durável, sem afirmar despacho/entrega/leitura/aceite.

Evidência: `just check`, `just test`, `just e2e` e `just test-kvm` passaram na árvore `2b93d90`. O fluxo PostgreSQL/KVM validou escopo, regra delimitada, invalidações, envio idempotente inclusive com criação simultânea 200/201, conflito de payload, tentativa de aplicar a outro destino 409, aprovação simultânea 200/409, exatamente uma outbox pendente, reserva sem liquidação, invalidação por mudança de destinatário, recusa e expiração preguiçosa com reservas liberadas e zero outbox. Navegador real validou formulário/cartão de envio, destinatário/canal/destino, ambiente, finalidade, mídia por digest, texto exato, custo, validade, aprovação persistida após reload, 360 px sem overflow e console limpo. Evidência saneada em `docs/evidence/f19/`.

Limitações: corrida visual exata em duas abas não foi comprovada porque a sincronização incremental atualizou a interface; concorrência real foi comprovada no backend. Envio aprovado é apenas intenção pendente de teste na outbox; não há provedor real, recibo externo, transporte binário de mídia, janela/consentimento/preferência de canal nem concessões externas específicas. A reserva aprovada permanece pendente até existir adaptador de envio. O botão de salvar regra permanece em decisões terminais por ser ação separada que não reaplica autorização. A issue #20 deve permanecer aberta.

### F20 · [#21](https://github.com/Personed/Fio/issues/21) · PR [#91](https://github.com/Personed/Fio/pull/91)

Implementado: núcleo backend, interface, avaliação retroativa e integração inicial com planos para dependências explícitas entre objetivos do mesmo espaço. A migração aditiva `0025_goal_dependencies.sql` amplia `dependencies` com status, modo de liberação, condição, vetor de revisão e versão, e cria `dependency_events` com RLS. A API valida predecessor/dependente/critério na revisão esperada, escopo de fatos limitado, modos `wait_fix`/`use_stable`, serializa a edição do grafo por espaço e rejeita self/ciclo inclusive em corrida de arestas reversas. A prova GitHub normalizada avalia vínculos ativos na mesma transação, sem chamada de modelo: dependentes elegíveis retomam; revisão vencida vira `rejected`; evento repetido após queda/reinício é deduplicado. Na criação do vínculo, prova já persistida para a revisão exata/critério é reavaliada e pode liberar sem segundo evento. `wait_fix` registra a escolha e coloca objetivo pronto sem plano em espera; `use_stable` aplica a escolha uma vez, preserva a versão atual e registra correção posterior para a próxima entrega. Vínculos afetados por perda de acesso ao repositório ficam `removed` sem retomada posterior. A Conversa exibe vínculos/eventos e permite registrar a escolha do dono. Planos ativos com passo `wait` correspondente retomam sem alterar a versão do objetivo; rascunhos novos herdam a espera antes do primeiro efeito e ativação sem ela é recusada.

Evidência: `./scripts/test_goal_dependencies.sh`, `just check`, `just test`, `just e2e` e `just test-kvm` passaram na árvore `dbf4859` em PostgreSQL real e Firecracker/KVM real. O cenário usou três projetos sintéticos, três dependentes elegíveis, dois clientes/destinatários sintéticos distintos sem transferência, prova compatível, revisão vencida, repetição após reinício, corrida de ciclo, revogação multi-repositório, planos ativos nos dois modos e injeção/bloqueio de espera em rascunho. Em navegador real, o agente de testes validou `wait_fix`, `use_stable`, ciclo com causa específica, HTML como texto, teclado, 360 px e tema escuro. Evidência saneada em `docs/evidence/f20/`; CI do PR #91 estava pendente em `a0488fb` no checkpoint.

Limitações: não há fluxo completo de nova falha/correção entre revisões, reteste/preparação completa de entrega nas ações posteriores nem atualização completa de compromissos por cliente. Provas usam webhooks GitHub sintéticos autorizados. A issue #21 deve permanecer aberta.

### F21 · [#22](https://github.com/Personed/Fio/issues/22) · PR [#92](https://github.com/Personed/Fio/pull/92)

Implementado: fatia integrada de priorização, preferências, rotinas locais/por evento, notificações internas determinísticas e justiça básica da fila. As migrações aditivas `0026_agent_routines.sql`, `0027_agent_event_routines.sql` e `0028_queue_fairness.sql` criam preferências do espaço, rotinas versionadas, notificações deduplicadas por causa/revisão com RLS forçada e instante de última reivindicação por job. A API ordena objetivos por dependência bloqueante, prioridade, prazo e idade, alternando projetos; o limite simultâneo é aplicado transacionalmente na ativação de planos e as vagas restantes aparecem na ordenação. Rotinas locais usam jobs PostgreSQL versionados, suportam criação idempotente sob concorrência, silêncio, pausa individual/total, reagendamento por fuso IANA, descarte de geração antiga e retomada após queda. Rotinas por evento ficam sem job em repouso e disparam no catálogo inicial `goal_changed`, `goal_waiting`, `decision_requested` e `dependency_released`. A fila global limita elegíveis por espaço por lote e usa última reivindicação para impedir monopólio seriado de uma conta. O executor usa travas advisory PostgreSQL por vaga (`FIO_EXECUTOR_MAX_CONCURRENT_MICROVMS`); sem vaga, o job volta a `pending` antes de marcar a invocação, executar ou cobrar. A interface em Projetos/Decisões expõe ordem, preferências, rotinas e notificações sem envio externo e sem inferência periódica.

Evidência: `just check`, `just test`, `just e2e` e `just test-kvm` passaram na árvore `11e1a3a`. `./scripts/test_agent_routines.sh` passou em PostgreSQL real com enforcement de limite, criação simultânea idempotente, deduplicação, zero novas inferências, quietude, silêncio, pausas, fuso, mudança relevante, queda, os quatro eventos do catálogo inicial, repetição/redelivery e isolamento. `./scripts/test_db_isolation.sh` passou em banco vazio e pré-existente comprovando distribuição entre espaços, teto de dois elegíveis por espaço no lote e alternância serial após atendimento. Navegador real validou ordem, preferências, rotina local/evento, edição preservada durante polling, XSS como texto, teclado, tema escuro, 360 px sem overflow e `local_time=NULL` em rotina por evento; achados de reset/overflow/higiene foram corrigidos e retestados. Evidência saneada em `docs/evidence/f21/`; CI do PR #92 passou em `11e1a3a` (`verify`, job 154854490371).

Limitações: o catálogo ainda não cobre eventos de entrega/fonte/cliente/executor; o admission control cobre vagas concorrentes de inferência, mas ainda não mede memória/categorias de microVM; notificações são internas, sem envio externo/consentimento de canal; fonte desatualizada é parcial e resumo semântico multi-projeto continua aberto. A issue #22 deve permanecer aberta.

### F26 · [#27](https://github.com/Personed/Fio/issues/27) · PR [#93](https://github.com/Personed/Fio/pull/93)

Implementado: camada inicial de armazenamento/apresentação de evidências por objetivo/revisão sem bytes volumosos no PostgreSQL. A migração aditiva `0029_evidence_storage.sql` cria manifestos, objetos e links com RLS forçada. O manifesto normaliza critério, repositórios, base, árvore, ambiente, digest/teste/resultado/saída, origem, relógio, retenção e asserções; metadados publicáveis passam por sanitização antes de persistir. Os bytes ficam em filesystem privado configurável, com classe `technical_original`/`client_media`, formato/MIME/digest/tamanho/quantidade/retenção limitados, texto/JSON de cliente reescrito, original técnico com segredo bloqueado e binário de cliente recusado até existir sanitização visual/áudio. Criação de manifesto/objeto é idempotente sob trava transacional, inclusive convergência concorrente e recuperação de intenção `pending`. Links curtos exigem sessão no mesmo espaço e token digest/expirável; leitura valida estado, validade e checksum, quarentena divergência e não serve bytes adulterados. O worker PostgreSQL `evidence_retention` expira logicamente, remove bytes e só então marca `deleted_at_unix`, com retry idempotente após falha temporária. A Conversa exibe manifestos, asserções, digest, retenção, estados, teste falho e indisponibilidade sem afirmar vídeo acessível.

Evidência: `./scripts/test_evidence_storage.sh`, `just check`, `just test`, `just e2e` e `just test-kvm` passaram na árvore `45c6dd0` em PostgreSQL real e KVM real. A prova cobriu idempotência/concorrência, recuperação `pending`, sanitização de metadados e conteúdo, bloqueio de segredo/binário de cliente, limite de tamanho/quantidade, acesso cruzado negado, URL expirada, checksum divergente, quarentena, remoção física com retry e listagem expirada sem disponibilidade. Navegador real validou desktop/360 px após correção de grid/overflow e abertura de objeto sanitizado; evidências em `docs/evidence/f26/` com animação e capturas sintéticas. CI do PR #94 passou no CI em `85975b9` (`verify`, job 154943850808); o PR #93 passou em `45c6dd0` (`verify`, job 154917550824).

Limitações: não há geração/importação automática a partir de F17/F24, validação de prova de outra base/teste pulado no ciclo de revisão, projeção externa do cliente, replicação multi-nó/backup/restauração, superseding/importação ou sanitização binária de cliente. Links são internos ao espaço autenticado. A issue #27 deve permanecer aberta.

### F24 · [#25](https://github.com/Personed/Fio/issues/25) · PR [#94](https://github.com/Personed/Fio/pull/94)

Implementado: transporte inicial de artefatos confinados da microVM de projeto, incorporando no topo da pilha o delta de payload em chunks, pacote `tar_static` e argumentos contratados. O protocolo v3 coleta somente arquivos regulares em `/work/out`, monta tar sem compressão com caminhos confinados, limita quantidade/bytes, envia chunks ordenados e autentica digest/quantidade/tamanho no resultado HMAC. O host valida novamente tar, checksum, caminhos, duplicidade, tipos e limites antes de disponibilizar metadados/bytes em memória. Política sem `file` descarta artefatos sem devolver bytes; symlinks são rejeitados; o PID 1 convidado encerra processos restantes antes da coleta e a microVM é destruída.

Evidência: `./scripts/test_kvm_project.sh`, `just check`, `just test`, `just e2e` e `just test-kvm` passaram na árvore `9143597` em KVM real. A prova cobriu artefato de 122.880 bytes em múltiplos chunks com SHA íntegro, symlink rejeitado, política negada, payloads/pacotes/argumentos, concorrência agente/projeto, limites, timeout, digest adulterado, órfãos e ausência de KVM sem fallback. Evidência sintética em `docs/evidence/f24-artifacts/`.

Limitações: artefatos ainda não são persistidos automaticamente em F26 nem ligados a objetivos/fila/custos; não há runtime Playwright/navegador, dependências por fonte autorizada, repositório real, homologação com código de cliente nem separação física do executor. A issue #25 deve permanecer aberta.

### F55/F24 · [#56](https://github.com/Personed/Fio/issues/56)/[#25](https://github.com/Personed/Fio/issues/25) · PR [#95](https://github.com/Personed/Fio/pull/95)

Implementado: runtime inicial Node/Playwright fixado em microVM de projeto. O protocolo v4 adiciona `node22_script`: pacote tar digestado com `.js`/`.mjs`, sem `node_modules` controlado pelo payload, executado somente por `/opt/node/bin/node` e variáveis fixas da plataforma. A rootfs de runtime contém Node 22.12.0, Playwright 1.66.1, Chrome headless shell 161.0.8219.4, ffmpeg 1013 e DejaVu 2.37 por versão/digest. A imagem grande é compartilhada somente leitura; cada execução recebe disco ext4 efêmero exclusivo em `/work`, com `/tmp` ligado a ele. Digests de imagem são validados com cache por metadados dentro do processo executor.

Evidência: `./scripts/test_kvm_project.sh /tmp/fio-runtime-kvm-final`, `just check`, `just test` e `just e2e` passaram na árvore `594a029` em KVM real. A matriz manteve artefatos, pacotes, limites, concorrência agente/projeto, órfãos e ausência de KVM; a sonda Node confirmou root `ro`, `/tmp` efêmero e reset entre duas microVMs; a sonda Playwright interagiu offline, bloqueou rede externa e retornou assertions/PNG/WebM. Boot/configuração: 79 ms Node e 72 ms navegador. Evidência sintética em `docs/evidence/f55-runtime/`.

Limitações: cenário V29 completo, aplicação offline com duas sessões independentes/conflitos, persistência automática F26, repositório real, manifesto de fontes, benchmark de densidade/custo, bibliotecas/rootfs bitwise reproduzíveis e integração fila/objetivos/custos ainda pendentes. As issues #56 e #25 devem permanecer abertas.

### F55/V29 · [#56](https://github.com/Personed/Fio/issues/56) · PR [#96](https://github.com/Personed/Fio/pull/96)

Implementado: demonstração sintética V29 em microVM Firecracker/KVM de projeto com Node 22.12.0, Playwright 1.66.1 e Chrome 161.0.8219.4 fixados. A sonda `v29_offline` usa duas sessões independentes de navegador, relógio Playwright controlado e rede controlada por interceptação de rotas. Base legacy e candidata restauram o mesmo estado inicial digestado. A candidata preserva R$ 920 offline após fechar/reabrir, reconecta duas vezes com uma única mutação efetiva, mescla valor/prazo de sessões distintas e resolve disputa do mesmo campo somente por escolha explícita convergindo nas duas sessões. A base falha C1–C4 como controle negativo. Os vídeos são validados por decodificação ffmpeg dentro da microVM; gravações simultâneas de dois contextos foram substituídas por um vídeo por cenário mais screenshots das duas sessões porque produziam arquivo inválido intermitente. Exportações antigas agora são limpas antes de cada modo e execuções de navegador dentro do teto contratado não são cortadas pelo timeout de inatividade de cinco segundos.

Evidência: `./scripts/test_kvm_project.sh`, `just check`, `just test` e `just e2e` passaram na árvore `e449883` em KVM real. A matriz completa passou com `v29_exit=51`, 12 artefatos, boot/configuração de 54 ms, total de 9.012 ms, recibo de destruição, runtime Node/browser, reset de workdisk, concorrência agente/projeto, limites, órfão reconciliado, adulteração rejeitada e recusa sem fallback. Evidência sanitizada em `docs/evidence/f55-v29/`, com manifestos base/candidata, quatro critérios, testes negativos, dois vídeos WebM válidos, oito screenshots e `v29-run.json`.

Limitações: aplicativo e servidor são sintéticos; a rede offline usa rotas Playwright `fulfill/abort`, não TCP externo nem backend real; não há importação de repositório, código real de cliente, persistência automática em F26 nem manifestos ligados a objetivos/fila. A issue #56 deve permanecer aberta.

### F26/V29 · [#27](https://github.com/Personed/Fio/issues/27) · PR [#97](https://github.com/Personed/Fio/pull/97)

Implementado: validação real de importação dos artefatos F55/V29 para F26 em PostgreSQL isolado. `scripts/test_evidence_v29_import.sh` cria um objetivo e um manifesto por critério C1–C4, usando digest da fixture e manifestos base/candidata. Assertions e descrição textual entram como mídia de cliente sanitizada; PNG/WebM ficam como originais técnicos internos. A prova confere digest/tamanho/estado, repetição idempotente de manifesto/objeto, listagem, disponibilidade, link curto interno, igualdade byte a byte do vídeo de conflito e recusa de acesso cruzado. O teste entrou em `just test` e ganhou a receita `just test-evidence-v29`. O exercício revelou e corrigiu uma sobre-remoção da sanitização: datas ISO e versões técnicas eram tratadas como telefone; telefone continua removido, enquanto `2026-02-10` e `1.66.1` são preservados.

Evidência: `./scripts/test_evidence_v29_import.sh`, `./scripts/test_evidence_storage.sh`, `just check`, `just test` e `just e2e` passaram na árvore `ae6e1a6`. Não houve nova execução KVM porque o PR usa os artefatos já gerados em microVM no PR #96 e altera somente persistência/apresentação de evidências.

Limitações: importação ainda manual/API controlada, sem chamada automática do executor; não há superseding, backend externo replicado, restauração/backup de mídia, projeção de cliente nem sanitização binária. As issues #27 e #56 devem permanecer abertas.

Correção posterior de fila: o CI revelou uma corrida real em `claim_jobs`/`claim_outbox`; dois consumidores podiam vencer a mesma linha quando a seleção `FOR UPDATE SKIP LOCKED` ficava obsoleta antes do UPDATE. Em `26d6904`, a reivindicação passou a revalidar estado, instante e expiração no próprio UPDATE, descartando linha obsoleta. `./scripts/test_db_isolation.sh`, `just check`, `just test` e `just e2e` passaram; o CI do PR #97 passou (`verify`, job 155025640231). A issue #5 recebeu comentário parcial e permanece aberta para integrações externas/handlers de negócio.

### F30 · [#31](https://github.com/Personed/Fio/issues/31) · PR [#98](https://github.com/Personed/Fio/pull/98)

Implementado: primeira fatia backend de catálogo/comercial em modo teste. A migração aditiva `0030_plan_catalog.sql` cria catálogo global versionado com moeda, periodicidade, identificador de provedor de teste, projetos ativos, simultaneidade, unidades, minutos, retenção, mensagens, integrações, ferramentas e conversão para `trial`, `solo` e `pro`. Termos de catálogo são imutáveis; cada `usage_period` recebe cópia digestada/imutável do contrato aplicado. O primeiro período trial é criado apenas quando o espaço não tem nenhum período, portanto período vencido/futuro não renova silenciosamente. `GET /v1/account/plan` expõe catálogo, contrato, uso, histórico e suporte/exportação em leitura. O servidor ignora parâmetros de plano do cliente, bloqueia inferência/reserva manual sem período vigente ou em estado sem execução, exige `model.inference` e limita operações running. O orquestrador reverifica o contrato antes de executar: `read_only` falha antes de microVM/custo e libera reserva; simultaneidade ocupada volta para a fila sem custo. A franquia trial padrão passou a ser 30 unidades; testes que precisam de limite maior configuram concessão explícita de teste.

Evidência: `./scripts/test_plan_catalog.sh`, `./scripts/test_model_invocation_kvm.sh`, `./scripts/test_goal_plan_flow.sh`, `just check`, `just test` e `just e2e` passaram na árvore `a702dff`. A prova cobriu catálogo, contrato digestado, imutabilidade, bypass por parâmetros, running/concurrency, read_only, reserva manual negada, período vencido sem renovação, worker KVM antes do efeito, reenfileiramento por simultaneidade comercial e regressão completa de inferência/plano/custos. Evidências sanitizadas em `docs/evidence/f30/`.

Limitações: não há checkout, webhook/renovação comercial auditada, upgrade/downgrade, contagem de projetos ativos, cotas específicas de mídia/mensagens/integrações, interface visual da conta nem conciliação financeira. Provedor e preços são sintéticos; nenhuma cobrança real ocorreu. A issue #31 deve permanecer aberta.

### F30 · [#31](https://github.com/Personed/Fio/issues/31) · PR [#99](https://github.com/Personed/Fio/pull/99)

Implementado: franquia de projetos ativos por plano. A migração `0031_project_plan_state.sql` adiciona `projects.plan_state`; a sincronização GitHub conta projetos incluídos no espaço inteiro sob trava advisory e marca excedentes como `plan_limited`, sem remoção/promoção silenciosa. Um espaço sem período usa trial restritivo inicial; quem já teve período e está vencido/sem vigência tem limite zero para novos incluídos. Projetos excedentes aparecem na API/UI, não podem ser escolhidos no seletor e não aceitam novos objetivos/vínculos. A prova cobriu alpha incluído/beta excedente, repetição sem duplicar, objetivo 201/403 e gamma excedente após período vencido.

Evidência: `./scripts/test_plan_projects.sh`, `./scripts/test_github_app_flow.sh`, `./scripts/test_goal_flow.sh`, `./scripts/test_goal_plan_flow.sh`, `just check`, `just test` e `just e2e` passaram na árvore `1a6d921`. Navegador real validou estados textuais, beta sem ação e desabilitado, alpha utilizável, teclado/foco, desktop e 360 px; evidências em `docs/evidence/f30/plan-projects*.json`. CI verde em `verify` job 155083927620.

Limitações: não há escolha explícita de excedentes, upgrade/downgrade ou bloqueio de execuções preexistentes após redução futura. A issue #31 deve permanecer aberta.

### F30 · [#31](https://github.com/Personed/Fio/issues/31) · PR [#100](https://github.com/Personed/Fio/pull/100)

Implementado: menu Conta ligado ao endpoint real `/v1/account/plan`. Em modo teste, a interface mostra período vigente/ausente, estado, uso/reserva/disponibilidade, digest do contrato, histórico em pt-BR, exportação/suporte como estado textual e comparação das hipóteses ativas trial/Solo/Pro. Não há preço inventado, contratação falsa ou alteração simulada.

Evidência: navegador real passou com período trial inserido conforme migração e com estado sem período; teclado/foco, desktop, zoom 125%, 360 px e console sem erro crítico passaram. `just check`, `just test` e `just e2e` passaram em `b939ad6`; evidência em `docs/evidence/f30/account-plan-browser.json`. CI verde em `verify` job 155093398257.

Limitações: não há checkout/portal/ações comerciais, exportação baixável, webhook/renovação, upgrade/downgrade, cotas específicas ou conciliação financeira. A issue #31 deve permanecer aberta.

### F30 · [#31](https://github.com/Personed/Fio/issues/31) · PR [#101](https://github.com/Personed/Fio/pull/101)

Implementado: versionamento operacional do catálogo. A migração `0032_plan_catalog_versioning.sql` restringe o catálogo a leitura pelo papel da aplicação, garante no máximo uma versão ativa por plano, limita transições de ciclo de vida e faz novos períodos usarem a versão ativa vigente sem reescrever contratos antigos. O trigger digestado usa lock com `SECURITY DEFINER` restrito/`search_path` fixo para evitar corrida com retirada. A prova mostrou contrato trial v1/30 preservado após retirada e novo período trial v2/45 com conversão v2; escrita direta de `fio_app` foi negada.

Evidência: `./scripts/test_plan_catalog.sh`, `./scripts/test_plan_projects.sh`, `./scripts/test_cost_flow.sh`, `just check`, `just test` e `just e2e` passaram na árvore `5e5e11e`; evidência em `docs/evidence/f30/plan-catalog.json` e decisão em `docs/adr/0010-versionamento-operacional-planos.md`. CI verde em `verify` job 155103268103.

Limitações: avaliação por convite/expiração correta, checkout/portal, webhook/renovação, upgrade/downgrade, escolha explícita de excedentes, cotas específicas e conciliação continuam abertos. A issue #31 deve permanecer aberta.

### F30 · [#31](https://github.com/Personed/Fio/issues/31) · PR [#102](https://github.com/Personed/Fio/pull/102)

Implementado: escolha explícita de projetos na franquia. `POST /v1/projects/{project_id}/plan-selection` exige CSRF/idempotência, usa a mesma trava advisory da sincronização, audita transições e falha com `project_plan_capacity` sem rebaixar outro projeto automaticamente. A interface tem confirmação inline para remoção, cancelamento e erro local no cartão.

Evidência: `./scripts/test_plan_projects.sh` passou com franquia cheia 409, remoção idempotente, disputa simultânea beta/delta exatamente 200+409, alpha bloqueado/beta admitido para novos objetivos e conflito de chave. Navegador real encontrou erro fora da tela; correção retestada com `role=alert` visível no cartão, troca alpha→beta, reload/sync preservando escolha, desktop e 360 px. `just check`, `just test` e `just e2e` passaram em `bcf5d83`; evidências em `docs/evidence/f30/project-choice*.json`. CI verde em `verify` job 155119928438.

Limitações: upgrade/downgrade ainda não aciona escolha obrigatória e objetivos já existentes não são cancelados ao trocar a franquia. A issue #31 deve permanecer aberta.

### F30 · [#31](https://github.com/Personed/Fio/issues/31) · PRs [#103](https://github.com/Personed/Fio/pull/103) e [#104](https://github.com/Personed/Fio/pull/104)

Implementado no PR #103: correção da duração trial para início na primeira concessão e término em 7 dias, sem renovação; resumo de custos deixou de assumir primeiro dia do mês. CI verde em `verify` job 155125600899.

Implementado no PR #104 `a24fc60`: ativação trial por convite controlado. `POST /v1/account/trial-invitations/accept` exige sessão/CSRF, grava apenas hash, consome convite e cria período de 7 dias atomicamente, reconcilia repetição e impede reuso cruzado. O servidor não cria mais período automaticamente. A interface mascara o token, mostra erro local e exibe `7 dias` no plano vigente.

Evidência do PR #104: `./scripts/test_plan_catalog.sh` passou com operação sem convite 403, convite inválido/expirado/versão retirada recusados, repetição idempotente, disputa simultânea 200+409 com um único período e escrita de convite negada ao papel da aplicação. Fluxos de custo/inferência/plano/políticas, KVM real, `just check`, `just test` e `just e2e` passaram. Navegador real validou formulário/token mascarado/ativação/reload/segundo espaço/desktop/360px; a ambiguidade do texto “7 dias” foi encontrada, corrigida e retestada. Evidências em `docs/evidence/f30/plan-catalog.json` e `trial-invite-browser*.json`. CI do PR #104 estava pendente no momento deste checkpoint.

Limitações: emissão administrativa auditada, checkout/portal, webhook/renovação, upgrade/downgrade, cotas operacionais específicas e conciliação financeira continuam abertos. A issue #31 deve permanecer aberta.

### F30 · [#31](https://github.com/Personed/Fio/issues/31) · PR [#107](https://github.com/Personed/Fio/pull/107)

Implementado em `d1f25e6`; CI verde (`verify` job 155211367349): `message_units` e ferramentas incluídas agora têm enforcement operacional no envio autorizado em modo teste. Criação exige período vigente e ferramenta contratada; aprovação reverifica plano/franquia antes do efeito; `outbox_messages.message_unit_key` conta somente intenções duráveis no período; disputa simultânea por uma vaga produziu exatamente `[200,409]`; trial retorna `plan_tool_not_included` sem persistir rascunho. Rascunho/recusa/repetição/transporte/recibo não consomem nova unidade. Fluxos F17/F21 passaram com fixture Solo explícito. Navegador real inicialmente encontrou erro global fora da tela e foco perdido; a correção colocou erro local dentro do formulário/cartão com foco no alerta e reteste passou em desktop/360px. Regressão completa passou. Evidências em `docs/evidence/f30/message-quota*.json` e ADR `0016-franquia-mensagens.md`.

Limitações F30 ainda abertas: emissão administrativa auditada de convites, checkout/portal, webhook/renovação, upgrade/downgrade, minutos de execução/conversão operacional e conciliação financeira. A issue #31 deve permanecer aberta.

### F30 · [#31](https://github.com/Personed/Fio/issues/31) · PR [#108](https://github.com/Personed/Fio/pull/108)

Implementado em `54ce9d9`; CI verde (`verify` job 155219721781): emissão administrativa auditada de convites trial. `fio-admin issue-trial-invite` exige credencial administrativa de migração, operador e motivo, usa versão ativa do catálogo, fixa avaliação em 7 dias, gera token aleatório de 256 bits e o expõe uma única vez no JSON de saída. O banco guarda somente hash; não há endpoint público de emissão nem escrita pelo papel `fio_app`. A prova cobriu hash-only, motivo/operador, recusa de duração diferente, ativação, replay, reuso cruzado, expiração, versão retirada e regressão completa. Evidência em `docs/evidence/f30/plan-catalog.json` e ADR `0017-emissao-administrativa-convites.md`.

Limitações F30 ainda abertas: checkout/portal, webhook/renovação, upgrade/downgrade, minutos/conversão operacional e conciliação financeira. A issue #31 deve permanecer aberta.

### F31 · [#32](https://github.com/Personed/Fio/issues/32) · PR [#109](https://github.com/Personed/Fio/pull/109)

Implementado em `a9af356`; CI verde (`verify` job 155232312287): primeira fatia de checkout comercial. `POST /v1/account/billing-customer` exige sessão/CSRF/dono, associa no máximo um cliente `test-local` por espaço/provedor, reconcilia repetição sem novo efeito e não armazena cartão. `GET /v1/account/plan` expõe a associação; menu Conta cria/mostra estado persistido. `./scripts/test_plan_catalog.sh` e regressão completa passaram; navegador real validou teclado, associação, reload, desktop/360px e console limpo. Evidências em `docs/evidence/f31/billing-customer-browser.json` e ADR `0018-cliente-cobranca-teste.md`.

Ainda não há checkout, retorno/processamento, webhook, concessão, portal, preços comparáveis ou cobrança real. Issues #31/#32 permanecem abertas.

### F31 · [#32](https://github.com/Personed/Fio/issues/32) · PR [#110](https://github.com/Personed/Fio/pull/110)

Implementado em `3684bd6`; CI verde (`verify` job 155257766538): checkout idempotente em modo teste. Comparação mostra preços servidor trial/Solo/Pro antes de contratar. Criação exige dono/CSRF/cliente, usa versão/preço do servidor, persiste intenção, serializa admissão, convergência concorrente `[200,201]`, conflito de chave, uma sessão aberta, termos imutáveis e expiração. Retorno simulado vira `returned`/processamento sem `usage_periods`, concessão, cobrança ou cartão. Navegador real reprovou perda de foco/visibilidade inicial; correção retestada com foco em criação/retorno, reload, desktop/360px e console limpo. Evidências `docs/evidence/f30/plan-catalog.json`, `docs/evidence/f31/checkout-session-browser.json`, ADR `0019-checkout-teste.md`.

Ainda faltam webhook autenticado/conclusão, concessão somente após confirmação, portal, cancelamento, conciliação, renovação/upgrade/downgrade e provedor externo real. Issues #31/#32 permanecem abertas.


## CI da pilha

No último estado observado, os PRs #66–#110 estavam abertos na pilha; o PR #93 passou no CI em `45c6dd0` (`verify`, job 154917550824); o PR #92 passou no CI em `11e1a3a` (`verify`, job 154854490371); o PR #91 passou em `dbf4859` (`verify`, job 154838644801) e havia passado em `a0488fb`/`d68acb1` (`verify`, job 154731677523); o PR #90 passou no CI em `2b93d90` (`verify`, job 154659777219); o PR #89 passou no CI em `277074e` (`verify`, job 154523351499); o PR #85 passou no CI (`verify`, job 153930091439) e o PR #84 também estava verde; o CI do PR #86 passou (`verify`, job 153967565893); o CI do PR #87 passou (`verify`, job 153999784410). Não mergear nem alterar bases manualmente; a pilha do GitHub gerencia os retargets.

## Próximas tarefas elegíveis

1. Corrigir qualquer falha de CI ou revisão na pilha #66–#110.
2. Continuar F31 com webhook autenticado/conclusão/concessão pós-confirmação/portal e F30 com renovação/upgrade/downgrade/minutos; persistir artefatos F24/F55 em F26 e integrar geração/importação de evidências às execuções F17/F24 e à projeção/ciclo de revisão; depois continuar F21 com resumo multi-projeto mais completo, memória/categorias de capacidade, catálogo de eventos/fontes desatualizadas e integração futura ao envio consentido; continuar F20/F17/F24 com correções entre revisões, execução real de reteste/preparação em microVM e compromissos por cliente; continuar F19/F63 com adaptador real de envio, consentimento/janela/preferências, mídia binária e recibos; depois retomar lacunas de F17/extração/triagem pré-inferência e homologar provedor/GitHub real quando houver credencial.
3. Evoluir F55 para aplicativo/repositório real e persistência/manifestos em objetivos; evoluir F24 para pacotes/dependências por fonte autorizada e integração com fila/objetivos/políticas/custos; documentar a restrição Vertra/KVM na implantação.
4. Repetir evidência visual integrada quando houver alteração relevante de interface.
5. Atualizar este checkpoint e comentar a issue central #1 após cada entrega relevante.

## Bloqueios e pendências externas

- Nenhuma credencial de GitHub App real, OAuth real, CodeRabbit, WhatsApp ou pagamentos foi configurada nesta sessão.
- Homologação externa, piloto, estabilização e períodos reais não foram simulados.
- Não há deploy, cobrança real ou envio externo autorizado.
- KVM existe nesta máquina; agente e sondas de projeto já executam em microVMs reais, mas ainda não há fluxo completo de cliente nem nó executor separado.
- Não extrapolar capacidade por RAM; aguardar medições F06.

## Como retomar após reinício ou compactação

1. Entrar em `/home/ubuntu/repos/Fio`.
2. Executar `git fetch origin` e conferir `git status`, branches, worktrees e a pilha no GitHub.
3. Ler este arquivo, `AGENTS.md`, `PRD.md`, `SDD.md`, `ROADMAP.md`, `docs/VALIDACAO.md`, `docs/ASSINATURAS.md` e ADRs 0001/0002.
4. Conferir issue central #1 e a pilha #66 → #67 → #69 → #70 → #71 → #72 → #73 → #74 → #75 → #76 → #77 → #78 → #79 → #80 → #81 → #82 → #83 → #84 → #85 → #86 → #87 → #88 → #89 → #90 → #91 → #92 → #93 → #94 → #95 → #96 → #97 → #98 → #99 → #100 → #101 → #102 → #103 → #104 → #105 → #106 → #107 → #108 → #109 → #110 → #111 → #112 → #113 → #114 → #115 → #116 → #117 → #118 → #119.
5. Não sobrescrever documentação v0.2 com versões antigas.
6. Conferir evidência F06 versionada; não assumir que nó executor dedicado ou custo real já foram provados.
7. Continuar na primeira tarefa elegível listada acima, mantendo evidências e atualizando este checkpoint.

### F30 · [#31](https://github.com/Personed/Fio/issues/31) · PR [#105](https://github.com/Personed/Fio/pull/105)

Implementado em `130626d`; CI verde (`verify` job 155153831790): `media_retention_days` vira enforcement real antes de persistir novo manifesto de evidência. Período vigente `trialing`/`active` é exigido; trial rejeita retenção acima de 3 dias com `plan_media_retention_exceeded`; não há redução silenciosa nem reescrita retroativa. `./scripts/test_evidence_storage.sh` passou com `retention_limit_error` registrado, `./scripts/test_evidence_v29_import.sh` passou com retenção trial de 3 dias e `just check`/`just test`/`just e2e` passaram. Uma execução intermediária do teste antigo de upload concorrente produziu 503 vazio fora do caminho alterado; transações de evidência foram instrumentadas, três repetições consecutivas e a regressão final passaram, mas a causa não foi confirmada. Continuam abertos emissão administrativa auditada, checkout/portal, webhook/renovação, upgrade/downgrade, cotas de mensagens/integrações e conciliação financeira.

### F30 · [#31](https://github.com/Personed/Fio/issues/31) · PR [#106](https://github.com/Personed/Fio/pull/106)

Implementado em `a4e8b80`; CI verde (`verify` job 155183674192): `integration_units` agora tem franquia explícita e enforcement ligado à franquia de projetos. A primeira tentativa de simplesmente recusar conexões excedentes foi descartada porque conexão não é execução e o fluxo já validado exigia excedentes visíveis/escolhíveis. A semântica final ficou: instalações excedentes podem ser conectadas e permanecem `plan_limited`; inclusão exige escolha explícita, CSRF, idempotência, motivo, capacidade e evento auditável RLS; remoção exige confirmação e degrada projetos dependentes incluídos; inclusão não promove projetos automaticamente; projeto cuja integração está fora da franquia não pode ser incluído para novos objetivos. Migração aditiva classifica instalações ativas existentes deterministicamente por ordem de criação até o limite vigente e usa padrão seguro `plan_limited`.

Evidência: `./scripts/test_github_app_flow.sh` passou com segunda instalação inicial `plan_limited`, capacidade 409, replay idempotente, substituição explícita e disputa simultânea `[200,409]`; `./scripts/test_plan_projects.sh` passou incluindo cenário de período vencido; `just check`, `just test` e `just e2e` passaram. Navegador real validou cartões/erro local/confirmação/degradação/não promoção/reload/desktop/360px; o teste adversarial encontrou perda de foco ao abrir confirmação, corrigida e retestada em integração e projeto. Evidências em `docs/evidence/f30/integration-franchise*.json` e ADR `0015-franquia-integracoes.md`.

Limitações F30 ainda abertas: emissão administrativa auditada de convites, checkout/portal, webhook/renovação, upgrade/downgrade, cota operacional de mensagens e conciliação financeira. A issue #31 deve permanecer aberta.

### F31 · [#32](https://github.com/Personed/Fio/issues/32) · PR [#111](https://github.com/Personed/Fio/pull/111)

Implementado em `67ab45c`; CI verde (`verify` job 155278269870): checkout em modo teste não confia mais no retorno do cliente. `POST /v1/billing/test-provider/events` exige HMAC-SHA256 do corpo bruto, persiste evento/digest antes do efeito e, na mesma transação, valida valor/moeda, conclui a sessão e cria período/contrato. Redelivery idêntico reconcilia, payload divergente conflita, segunda entrega para a mesma sessão não duplica período e `provider_subscription_id` é único. Lock consultivo comum serializa checkout/trial/confirmação; enquanto upgrade/conversão não existir, período vigente bloqueia novo checkout e checkout aberto bloqueia trial. A unicidade nova expôs uma corrida real de convite concorrente; a ordem consumo→período foi corrigida e a disputa voltou a `[200,409]`.

Evidência: `./scripts/test_plan_catalog.sh` passou duas vezes após a correção, com sem assinatura/assinatura inválida 401, confirmação válida, replay, redelivery, valor divergente, trial bloqueado, assinatura ativa bloqueada, imutabilidade e exatamente `solo:active:300`; `just check`, `just test` e `just e2e` passaram no SHA final. Navegador real validou processamento sem acesso, webhook HMAC pelo shell, Solo ativo após reload, contrato visível, ausência de cartão, bloqueio de novos checkouts, desktop e 360px/console limpos. Evidências em `docs/evidence/f30/plan-catalog.json` e `docs/evidence/f31/checkout-completion-browser.json`; decisão em `docs/adr/0020-confirmacao-checkout-teste.md`.

Continuam abertos provedor externo real, portal/portal de outro cliente, cancelamento, upgrade/downgrade/conversão de trial, renovação, conciliação financeira e enforcement de minutos/créditos. Não fechar #31/#32.

### F31 · [#32](https://github.com/Personed/Fio/issues/32) · PR [#112](https://github.com/Personed/Fio/pull/112)

Implementado em `3650bc9`; CI verde (`verify` job 155303942686): checkout confirmado agora cria `billing_subscriptions` estável `sub_test_*`, separada da sessão de checkout, com termos imutáveis e índice de roteamento. `subscription.renewed` exige HMAC, valor/moeda contratados e `period_start` contíguo; replay reconcilia, segundo evento para o mesmo período não duplica, lacuna/valor divergente são 409, assinatura desconhecida 202 e eventos autenticados rejeitados permanecem com `processing_error` e sem efeito. A unicidade incorreta por assinatura foi substituída pela verificação de período/lock porque impediria renovações legítimas.

Evidência: `./scripts/test_plan_catalog.sh` passou com períodos contíguos `2026-12-18/2027-01-18` e `2027-01-18/2027-02-18`, mesma assinatura, replay/redelivery, auditoria de três rejeições e regressão completa `just check`/`just test`/`just e2e`. Navegador real reprovou a linha futura como “ativa”; a UI foi corrigida e o reteste passou com linha futura apenas `renovação agendada`, topo atual ativo, checkout oculto, desktop/360px/console limpos. Evidências em `docs/evidence/f30/plan-catalog.json` e `docs/evidence/f31/subscription-renewal-browser.json`; decisão em `docs/adr/0021-assinatura-renovacao-teste.md`.

Continuam abertos falha de pagamento, cancelamento/portal, upgrade/downgrade/conversão de trial, conciliação financeira, provedor externo real e enforcement de minutos/créditos. Não fechar #31/#32.

### F31 · [#32](https://github.com/Personed/Fio/issues/32) · PR [#113](https://github.com/Personed/Fio/pull/113)

Implementado em `c7e384b`; CI verde (`verify` job 155319635992): cancelamento auditado de assinatura em modo teste. `POST /v1/account/billing-subscription/cancel` exige dono/CSRF, usa lock comercial e marca `cancelled` com operador, instante, motivo e data efetiva imutáveis. A data efetiva cobre o último período já confirmado, inclusive renovação futura paga; períodos não são removidos/reescritos. Repetição é idempotente, `cancelled → active` é rejeitado, invariante impede cancelamento sem auditoria e renovação posterior retorna `subscription_not_active` com evento rejeitado auditado.

Evidência: `./scripts/test_plan_catalog.sh` passou com replay, sem CSRF 403, auditoria imutável, reativação rejeitada, renovação bloqueada e regressão completa `just check`/`just test`/`just e2e`. Navegador real validou “manter renovação” sem mutação, cancelamento persistido, períodos ativo/agendado preservados, reload, desktop/360px/console limpos; reteste exclusivo por teclado validou abertura da confirmação, foco visível e manter sem mutação. Evidências em `docs/evidence/f31/subscription-cancel-browser.json` e `subscription-cancel-keyboard.json`; decisão em `docs/adr/0022-cancelamento-assinatura-teste.md`.

Continuam abertos falha de pagamento, portal externo, upgrade/downgrade/conversão de trial, conciliação financeira, provedor real e enforcement de minutos/créditos. Não fechar #31/#32.

### F31 · [#32](https://github.com/Personed/Fio/issues/32) · PR [#114](https://github.com/Personed/Fio/pull/114)

Implementado em `9bdfdcd`; CI verde (`verify` job 155335372998): falha de pagamento e recuperação de assinatura em modo teste. `subscription.payment_failed` HMAC exige valor/moeda contratados, próximo período contíguo e ausência de período confirmado. A primeira falha válida move `active → past_due` sem conceder período; replay exato não muta, evento rejeitado repetido permanece rejeitado e eventos distintos repetidos não geram novo efeito. `subscription.renewed` contíguo recupera `past_due → active` somente quando cria o período faltante; redelivery de renovação antiga não reativa uma falha posterior. Divergências, período já confirmado e cancelamento ficam auditados sem efeito.

Evidência: `./scripts/test_plan_catalog.sh` passou com falha, replay, repetição, divergências, recuperação única e regressão completa `just check`/`just test`/`just e2e`. Navegador real validou pagamento pendente sem renovação agendada, recuperação para ativa, renovação agendada, foco de teclado, desktop/360px e console limpo. Evidência em `docs/evidence/f31/payment-failure-browser.json`; decisão em `docs/adr/0023-falha-pagamento-assinatura-teste.md`.

Continuam abertos portal externo/cliente correto, upgrade/downgrade/conversão de trial, conciliação financeira, provedor real e enforcement de minutos/créditos. Não fechar #31/#32.

### F31 · [#32](https://github.com/Personed/Fio/issues/32) · PR [#115](https://github.com/Personed/Fio/pull/115)

Implementado em `d7535cc`; CI verde (`verify` job 155364440112): portal de cobrança em modo teste vinculado ao cliente correto. O dono cria sessão curta na Conta; token aleatório de 256 bits aparece uma vez e o banco grava só SHA-256 em índice de roteamento. O portal público resolve exclusivamente o cliente persistido, ignora espaço/cliente forjado, expira em 20 minutos, pode ser revogado e não armazena cartão. Mostra plano/valor/estado/períodos e cancela renovação pela mesma rotina auditada da Conta. Expiração/revogação retorna estado indisponível sem erro crítico no console.

Evidência: `./scripts/test_plan_catalog.sh` passou com token claro ausente, imutabilidade, inválido/expirado/revogado, cancelamento `portal_user_requested_test_mode`, replay, payload forjado sem alterar outro cliente e regressão completa `just check`/`just test`/`just e2e`. Navegador real validou preparo/abertura, teclado/foco, manter sem mutação, cancelamento, revogação sem dados, desktop/360px e console limpo. Evidências em `docs/evidence/f31/billing-portal-browser.json` e `billing-portal-expiry-retest.json`; decisão em `docs/adr/0024-portal-cobranca-teste.md`.

Continuam abertos upgrade/downgrade/conversão de trial, conciliação financeira, provedor real e enforcement de minutos/créditos. Não fechar #31/#32.

### F30 · [#31](https://github.com/Personed/Fio/issues/31) · PR [#116](https://github.com/Personed/Fio/pull/116)

Implementado em `6dcfa49`; CI verde (`verify` job 155389327768): conversão operacional de minutos na inferência do agente. A duração real da microVM é copiada para uma única liquidação junto do custo de modelo, com conversão imutável por operação, reserva pessimista incluindo execução, valores liquidados protegidos contra reescrita e bloqueio fail-closed quando a conversão é desconhecida. Não há segundo saldo de minutos.

Evidência: `./scripts/test_model_invocation_api.sh` passou com pior caso 5 (4 modelo + 1 execução), idempotência concorrente, payload sem prompt e zero efeito em conversão inválida. `./scripts/test_model_invocation_kvm.sh` passou em KVM real com `execution_ms`, cobrança combinada 1+1=2, seis sucessos sem medidor duplo, reenfileiramento sem custo, ausência de KVM sem custo e imutabilidade de valores liquidados. `./scripts/test_plan_catalog.sh`, `test_goal_plan_flow`, `just check`, `just test` e `just e2e` passaram. Navegador real mostrou a fórmula e o aviso de mesma franquia em desktop/360px; evidências em `docs/evidence/f30/execution-conversion-*` e ADR `docs/adr/0025-minutos-execucao-creditos.md`.

Limite explícito: execuções duráveis de projeto ainda não estão ligadas ao medidor comercial. Continuam abertos upgrade/downgrade/conversão de trial, conciliação financeira, provedor real e custos externos completos. Não fechar #31.

### F30/F31 · [#31](https://github.com/Personed/Fio/issues/31)/[#32](https://github.com/Personed/Fio/issues/32) · PR [#117](https://github.com/Personed/Fio/pull/117)

Implementado em `9cc5b1f`; CI verde (`verify` job 155426350349): mudança programada Solo↔Pro em modo teste. A intenção é persistida antes do efeito em `billing_subscription_plan_changes`, com dono/CSRF, idempotência, uma agenda por assinatura, preço/versão/moeda copiados pelo servidor e sem prorrateio/cobrança local. A aplicação ocorre somente em renovação HMAC contígua; valor antigo é rejeitado sem período, falha de pagamento não aplica e recuperação contígua aplica uma vez. Downgrade exige seleção explícita prévia de projetos/integrações e a franquia futura limita inclusões enquanto a agenda existe. Cancelar a agenda reverte a renovação para os termos atuais; cancelar a assinatura cancela a agenda com motivo auditado. Linhas terminais e termos copiados são imutáveis; exclusão é negada.

Evidência: `./scripts/test_plan_catalog.sh` passou no SHA final com corrida de criação `[200,201]` convergindo para uma linha, upgrade Solo→Pro, downgrade Pro→Solo, cancelamento da agenda, falha/recuperação, seleção 4→3, teto futuro, CSRF 403, imutabilidade e recusa de exclusão. Navegador real validou preço/data/sem prorrateio antes do efeito, manter sem mutação, abertura/cancelamento por teclado com foco, persistência após reload, cancelamento da agenda, desktop/360px e console limpo. `just check`, `just test`, `just e2e` e `just test-kvm` passaram no SHA final. Evidências em `docs/evidence/f30/plan-change-*`; decisão em `docs/adr/0026-mudanca-plano-proximo-ciclo.md`.

Limitações explícitas: somente `test-local` Solo/Pro mensal; sem conversão de trial, provedor real, prorrateio, reconciliação financeira externa, mudança de versão no mesmo plano ou agendamento pelo portal público. Execuções duráveis de projeto ainda não estão medidas comercialmente. Não fechar #31/#32.

### F30/F31 · [#31](https://github.com/Personed/Fio/issues/31)/[#32](https://github.com/Personed/Fio/issues/32) · PR [#118](https://github.com/Personed/Fio/pull/118)

Implementado em `af3dc3f`; CI verde (`verify` job 155466969409): conversão controlada de avaliação trial para Solo/Pro em modo teste. O checkout copia imutavelmente a identidade lógica/fim da avaliação, o retorno do navegador continua sem efeito e somente webhook HMAC cria assinatura/período. O primeiro período pago começa exatamente no fim da avaliação vigente; se ela expirar antes da confirmação, começa na data da confirmação. Não há prorrateio nem sobreposição. Checkout expirado pode ser substituído; conversão concluída/em andamento é única; há no máximo uma assinatura `active`/`past_due` por espaço; a conta e o portal distinguem início pago agendado de renovação. A prova também encontrou e corrigiu antecipação indevida da projeção de custo para o período pago futuro e a margem quebrada do portal.

Evidência: `./scripts/test_plan_catalog.sh` passou em PostgreSQL real com substituição de checkout expirado, origem alterada rejeitada, adjacência `trial`/`solo`, regra pós-expiração `pro`, replay, inserção sobreposta rejeitada, segunda assinatura viva rejeitada, imutabilidade e custo projetado no trial vigente. Navegador real validou texto antes de contratar, teclado, processamento sem acesso, webhook, trial vigente, início pago no portal, desktop/360px e console limpo. `just check`, `just test`, `just e2e` e `just test-kvm` passaram no SHA final, com boot KVM de 64 ms. Evidências em `docs/evidence/f30/trial-conversion-*`; decisão em `docs/adr/0027-conversao-trial-plano-pago.md`.

Limitações explícitas: somente `test-local` Solo/Pro mensal; sem provedor real, conciliação financeira, preços externos completos por ferramenta, estimativa de uso antes da contratação ou medição comercial das execuções duráveis de projeto. Não fechar #31/#32.

### F31 · [#32](https://github.com/Personed/Fio/issues/32) · PR [#119](https://github.com/Personed/Fio/pull/119)

Implementado em `6532966`; CI verde (`verify` job 155479469080): estimativa de uso e divulgação limitada de custos externos antes da contratação. `usage_estimate` é derivado no servidor por versão ativa do catálogo, sem migração nem novo termo contratual. O exemplo contínuo de 61 segundos mostra 2 minutos/créditos e preço estimado dentro da franquia; a média contábil por minuto incluído é explicitamente não tarifa de excedente; excedente permanece bloqueado/não cobrado. Avaliação gratuita não recebe média aritmética zero; preço de teste ausente é `unavailable_fail_closed`, não gratuidade. Custos externos ficam separados com dupla cobrança proibida e cobertura explicitamente limitada ao provedor de teste zero.

Evidência local antes do CI: `./scripts/test_plan_catalog.sh` passou em PostgreSQL real com Solo `0.0967/0.1933`, Pro `0.0825/0.1650`, trial sem média, preço ausente fail-closed e política externa. Navegador real validou comparação antes de contratar, teclado/foco, desktop/360px, sem overflow e console limpo. `just check`, `just test`, `just e2e` e `just test-kvm` passaram no SHA final, com boot KVM de 61 ms. Evidências em `docs/evidence/f31/usage-estimate-*`; decisão em `docs/adr/0028-estimativa-uso-custos-externos.md`.

Limitações explícitas: preços de ferramentas reais, provedor externo real, reconciliação financeira, separação integral assinante/destinatário e medição comercial das execuções duráveis de projeto continuam abertos. Não fechar #32.

### F31 · [#32](https://github.com/Personed/Fio/issues/32) · PR [#120](https://github.com/Personed/Fio/pull/120)

Implementado em `c14a2f8`; CI verde (`verify` job 155492699945): separação explícita entre assinante pagador e destinatário externo de prévia. `/v1/account/plan` expõe `commercial_roles` versionado; a Conta mostra antes do checkout que o pagador é o dono do espaço e que destinatários de prévia são contatos externos, sem membership nem assinatura. Interface inconsistente bloqueia checkout/abertura de portal e mantém revogação defensiva. Checkout e portal revalidam no servidor que o cliente de cobrança pertence ao dono atual; corrupção controlada retorna `billing_payer_not_workspace_owner` sem persistir intenção/capability. Token de prévia não autentica o painel.

Evidência local antes do CI: `./scripts/test_plan_catalog.sh` passou em PostgreSQL real com pagador correto, erro em checkout/portal para pagador errado, recipient sem membership/vínculo de usuário/sessão/assinatura e token de prévia 401. Navegador real validou texto, checkout correto habilitado, contrato inconsistente fail-closed, revogação defensiva disponível, teclado, desktop/360px e console limpo. `just check`, `just test`, `just e2e` e `just test-kvm` passaram no SHA final, com boot KVM de 63 ms. Evidências em `docs/evidence/f31/payer-recipient-*`; decisão em `docs/adr/0029-assinante-destinatario-previa.md`.

Limitações explícitas: portal completo da prévia, convite por desafio, aceite/reabertura, envio externo, provedor real, preços externos por ferramenta e reconciliação financeira continuam abertos. Não fechar #32.

### F32 · [#33](https://github.com/Personed/Fio/issues/33) · PR [#121](https://github.com/Personed/Fio/pull/121)

Implementado em `5760f77`; CI verde (`verify` job 155500428808): validação explícita de ambiente em webhooks comerciais de teste. Os esquemas `checkout.completed`, `subscription.renewed` e `subscription.payment_failed` passam a v2 com `environment` obrigatório; `test-local` aceita somente `test`. Evento HMAC de outro ambiente é persistido para reconciliação, rejeitado com `billing_environment_mismatch` e não cria assinatura, período ou saldo. Esquema legado sem ambiente retorna 400 antes do processamento. Migração aditiva `0048` registra o ambiente observado.

Evidência local antes do CI: `./scripts/test_plan_catalog.sh` passou em PostgreSQL real com evento `live` auditado como `billing_environment_mismatch|null`, checkout ainda `returned`, contagem comercial `0|0`, legado v1 rejeitado e fluxo `test` preservado. `just check`, `just test`, `just e2e` e `just test-kvm` passaram no SHA final, com boot KVM de 62 ms. Evidência em `docs/evidence/f32/webhook-environment-backend.json`; decisão em `docs/adr/0030-ambiente-webhook-cobranca-teste.md`.

Limitações explícitas: reconciliação agendada, estorno, encerramento formal, duplicidade por efeito de fatura, homônimos em dois espaços e provedor real continuam abertos. Não fechar #33.
### F32 · [#33](https://github.com/Personed/Fio/issues/33) · PR [#122](https://github.com/Personed/Fio/pull/122)

Implementado em `204e4b9`; CI verde (`verify` job 155525053872): conciliação agendada de eventos comerciais em modo teste. A criação de checkout enfileira a primeira conciliação; cada execução agenda a próxima em seis horas na fila durável, sem processo permanente por assinante. A conciliação compara eventos, vínculos, assinaturas e períodos, grava trilha imutável e isola inconsistências para revisão sem criar assinatura, período, custo ou saldo. O dono pode consultar a última execução pela API.

Evidência local antes do CI: `./scripts/test_plan_catalog.sh` passou em PostgreSQL real com agenda inicial orgânica, primeira execução `consistent|0`, evento parado/efeito ausente gerando atenção 2 sem efeito comercial, falha invertida orgânica classificada como informação, assinatura ativa com evento perdido gerando atenção 1 sem renovação/saldo, próxima agenda pendente, deduplicação por job e trilha imutável. `just check`, `just test`, `just e2e` e `just test-kvm` passaram no SHA final, com boot KVM de 61 ms. Evidência em `docs/evidence/f32/billing-reconciliation-backend.json`; decisão em `docs/adr/0031-conciliacao-agendada-cobranca-teste.md`.

Limitações explícitas: somente provedor interno `test-local`; sem consulta à API externa, correção automática, estorno, encerramento formal, deduplicação completa por efeito de fatura, homônimos em dois espaços ou apresentação visual da conciliação. Não fechar #33.

### F32 · [#33](https://github.com/Personed/Fio/issues/33) · PR [#123](https://github.com/Personed/Fio/pull/123)

Implementado em `4ff17f3`; CI verde (`verify` job 155552125840): estorno e encerramento terminal em modo teste. `subscription.refunded` v2 exige HMAC, ambiente, vínculo, identificador do provedor, valor, moeda, período e motivo; o valor pago autoritativo deriva da renovação processada ou do checkout confirmado do período inicial. `billing_payment_adjustments` guarda ajustes positivos imutáveis, com deduplicação por efeito, teto pelo valor pago e sem crédito/uso/saldo/período retroativo. `subscription.closed` v2 usa `effective_date` dentro da vigência confirmada, grava encerramento único em `billing_subscription_closures`, torna `closed` terminal e impede reabertura por renovação, falha, cancelamento ou update direto. Campos irrelevantes/malformados dos esquemas v2 são rejeitados. Conta e portal exibem estado/data e ajustes e escondem cancelamento após encerramento.

Evidência: `./scripts/test_plan_catalog.sh` passou em PostgreSQL real com dois estornos totalizando exatamente o valor pago, replay/redelivery sem duplicidade, divergência de motivo/moeda/período/excesso auditada, RLS/imutabilidade, vigência desconhecida/valor indevido rejeitados, closure único/replay/divergente, renovação/falha/cancelamento posteriores rejeitados e contagens comerciais inalteradas. Navegador real validou checkout Solo, dois estornos do período inicial, cancelamento, encerramento, conta/portal, teclado, desktop/360px e console limpo. `just check`, `just test`, `just e2e` e `just test-kvm` passaram no SHA final, com boot KVM de 60 ms. Evidências em `docs/evidence/f32/refund-closure-*`; decisão em `docs/adr/0032-estorno-encerramento-assinatura-teste.md`.

Limitações explícitas: provedor real ainda não integrado; estorno é trilha financeira e não reverte consumo; encerramento ainda não aplica retirada completa de acesso/previas, retenção, reativação ou política de mudanças agendadas de F34; F32 segue aberta para contatos homônimos, reentrega pós-cancelamento integrada e demais provas. Não fechar #33.

### F32 · [#33](https://github.com/Personed/Fio/issues/33) · PR [#124](https://github.com/Personed/Fio/pull/124)

Implementado em `4b16024`; CI verde (`verify` job 155560348201): titularidade comercial com contatos homônimos. Dois espaços passam a ser provados com os mesmos UUIDs locais, nome e e-mail em cliente/contato/entrega; RLS expõe uma linha por espaço e o roteamento comercial usa somente `billing_subscription_provider_index`. O esquema v2 dos webhooks de teste fica estrito e rejeita campos desconhecidos/forjados com espaço, cliente ou contato. A prova revelou uma falha real: a reentrega exata de uma renovação já processada podia ser rejeitada pelo estado atual; agora ela reconcilia como replay antes da validação de estado, sem reabrir assinatura cancelada. Uma fatura nova posterior ao cancelamento continua `subscription_not_active`, auditada e sem período/custo/outbox nos dois espaços.

Evidência: `./scripts/test_plan_catalog.sh` passou em PostgreSQL real com contagens homônimas `2|2|2`, RLS `1` por espaço, vínculo comercial em dois workspaces, corpo forjado 400, replay exato ainda `cancelled`, fatura nova rejeitada e contagens comerciais inalteradas. `just check`, `just test` e `just e2e` passaram no SHA final. Evidência em `docs/evidence/f32/homonym-routing-backend.json`; decisão em `docs/adr/0033-titularidade-cobranca-contatos-homonimos.md`.

Limitações explícitas: provedor real ainda não integrado; deduplicação integral por efeito de fatura para eventos distintos continua limitada ao contrato atual por assinatura/período; enforcement completo de acesso/retenção/reativação pertence a F34. Não fechar #33.

### F32 · [#33](https://github.com/Personed/Fio/issues/33) · PR [#125](https://github.com/Personed/Fio/pull/125)

Implementado em `1cb38a7`; CI verde (`verify` job 155567055538): deduplicação financeira por efeito de fatura em modo teste. O efeito piloto continua identificado por assinatura/período, mas eventos distintos para um período já confirmado agora são validados contra o valor historicamente comprovado pela renovação processada ou pelo checkout inicial confirmado, antes da validação do estado atual. A reentrega após upgrade não é mais rejeitada pelo preço atual; reentrega exata ou distinta após cancelamento reconcilia sem reabrir assinatura, período, custo ou outbox; fatura nova posterior ao cancelamento continua rejeitada. A prova de F32 foi consolidada em `docs/evidence/f32/final-proof.json`.

Evidência: `./scripts/test_plan_catalog.sh` passou em PostgreSQL real com replay de efeito após upgrade, divergência `renewal_amount_mismatch`, replay de efeito após cancelamento, homônimos, conciliação, estorno, encerramento e contagem única de períodos. `just check`, `just test` e `just e2e` passaram no SHA final. Evidências em `docs/evidence/f32/invoice-effect-backend.json` e `final-proof.json`; decisão em `docs/adr/0034-dedupe-efeito-fatura-teste.md`.

Limitações explícitas: provedor real externo não integrado; a chave piloto não possui identificador explícito de fatura do provedor; enforcement operacional de acesso, prévias, retenção e reativação pertence a F34. O PR está marcado para fechar #33 quando a pilha for mergeada; verificar se alguma revisão exige escopo adicional antes de considerar o encerramento definitivo.

### F34 · [#35](https://github.com/Personed/Fio/issues/35) · PR [#126](https://github.com/Personed/Fio/pull/126)

Implementado em `9b2e7a2`; CI verde (`verify` job 155586103959): primeira fatia de enforcement de fim de vigência e encerramento sem apagar dados. `fio_billing_closure_active` centraliza a data efetiva como `SECURITY INVOKER`, com execução restrita a `fio_app`; acesso corrente, lock de período e inferência/execução paga deixam de usar período encerrado. Cancelamento normal continua preservando período pago até a data efetiva; estorno isolado continua só ajuste financeiro; encerramento efetivo permite retirada de projeto, bloqueia inclusão (`project_plan_capacity`) e nova reserva paga (`plan_not_entitled`) sem remover dados. Fim temporal de vigência bloqueia nova despesa e novo período confirmado autoriza nova reserva sem reescrever o período anterior. Conta e portal não tratam períodos bloqueados como renovação agendada e a conta não oferece checkout para assinatura encerrada enquanto reativação consentida não existe.

Evidência local antes do CI: `./scripts/test_plan_catalog.sh` passou em PostgreSQL real com migração 0051 efetivamente aplicada, `current` nulo após encerramento, contagens preservadas `1|1|plan_limited|1|0`, predicado same=`t`/cross=`f`, concessão de execução somente a `fio_app` e função não definer. Chromium real validou Conta e portal, cópia/data, ausência de checkout/cancelamento, rótulo de franquia encerrada, desktop/360px e console limpo. `just check`, `just test`, `just e2e` e `just test-kvm` passaram no SHA final. Evidências em `docs/evidence/f34/closure-access-*`; decisão em `docs/adr/0035-fim-vigencia-acesso-assinatura.md`.

Limitações explícitas: retirada dedicada de prévias, retenção automatizada por classe, separação completa entre cancelamento e exclusão, reversão/reativação com consentimento confirmado, relógio de teste dedicado e provedor externo real continuam abertos. Uma execução da regressão expôs 503 intermitente pré-existente no upload concorrente de evidências; o teste isolado e a regressão repetida passaram, e a investigação ficou registrada separadamente. Não fechar #35.

### F34 · [#35](https://github.com/Personed/Fio/issues/35) · PR [#127](https://github.com/Personed/Fio/pull/127)

Implementado em `44cca0e`; CI verde (`verify` job 155604536183): reversão auditada de cancelamento antes da data efetiva em modo teste. A migração 0052 separa trilha imutável (`billing_subscription_cancellation_events`/`reversals`) da projeção vigente na assinatura. Conta e portal confirmam a reversão; o backend restaura somente `active` ou `past_due` conforme o estado gravado no cancelamento, sem alterar períodos, custos, estornos, outbox ou contratos. A disponibilidade do botão vem do banco/CURRENT_DATE; reversão expirada e assinatura `closed` são rejeitadas; reativação SQL sem reversão correspondente é bloqueada por trigger; mudança de plano cancelada não retorna silenciosamente. Cancelamentos anteriores à migração não recebem reversão retroativa porque o estado anterior não era preservado.

Evidência: `./scripts/test_plan_catalog.sh` passou em PostgreSQL real com reversões na Conta e no portal, disputa simultânea `[false,true]`, replay, recancelamento com nova trilha `2|1`, restauração `past_due` e recuperação por renovação contígua, `cancellation_reversal_expired`, `subscription_closed`, imutabilidade/RLS/FK composta e contagens comerciais preservadas. A prova de navegador expôs e corrigiu 404 real causado por fixture sem `goal_revisions`; o reteste em Chromium passou na Conta e no portal com confirmação/foco, reload, desktop/360px e console limpo. `just check`, `just test`, `just e2e` e `just test-kvm` passaram no SHA final, com boot KVM de 61 ms. Evidências em `docs/evidence/f34/cancellation-reversal-*`; decisão em `docs/adr/0036-reversao-cancelamento-assinatura.md`.

Limitações explícitas: retirada dedicada de prévias, retenção automatizada por classe, separação completa entre cancelamento e exclusão, reativação com novo consentimento, relógio de teste formal e confirmação por provedor externo real continuam abertos. Não fechar #35.
