# Fio · Desenho técnico

**Versão 0.2 · 16 de dezembro de 2026 · Arquitetura para implementação**
[Produto](PRD.md) · [Decisão de dados](docs/adr/0001-dados-e-capacidade.md) · [Firecracker](docs/adr/0002-execucao-firecracker-kvm.md) · [Cobrança](docs/ASSINATURAS.md) · [Testes](docs/VALIDACAO.md) · [Execução](ROADMAP.md)

## 1. Unidade de execução

Uma identidade e uma conversa interna por espaço. Cada entrega é um `goal` versionado. Projetos, clientes e contatos são escopos diferentes. Uma conversa do WhatsApp é uma origem ou destino de mensagens filtradas e nunca uma janela para o histórico interno. Uma execução é uma tentativa limitada de avançar uma entrega.

O controle é um monólito modular em Rust estável com Tokio, Axum, Serde e SQLx. Web em React, TypeScript e Vite. API e consumidor compartilham o binário em modos `all`, `api` e `worker`. PostgreSQL compartilhado guarda estado, fila, auditoria e livro de uso. Mídias ficam em objetos privados. O orquestrador é um binário Rust em nó Linux/KVM separado. O [ADR 0002](docs/adr/0002-execucao-firecracker-kvm.md) fixa a fronteira de execução.

```mermaid
flowchart TD
    Web["Painel do responsável"] --> API["Controle Rust"]
    Portal["Portal do cliente"] --> Alcance["Sessão da prévia"]
    Alcance --> API
    Fontes["GitHub, WhatsApp e cobrança"] --> Inbox["Entrada verificada"]
    Inbox --> DB[("PostgreSQL")]
    API --> DB
    DB --> Worker["Fila e retomada"]
    Worker --> Politica["Política e reserva"]
    Politica --> Ferramentas["Adaptadores autorizados"]
    Politica --> Host["Orquestrador KVM"]
    Host --> Agente["VM do agente"]
    Host --> Projeto["VM do trabalho"]
    Agente --> API
    Projeto --> Verifica["Verificação e saneamento"]
    Verifica --> Midia["Objetos privados"]
    Verifica --> DB
```

As setas representam o fluxo lógico. A VM devolve propostas ao controle por canal intermediado. O convidado não acessa a API pública com credenciais de usuário. Só os adaptadores autorizados do controle acessam modelo, GitHub, CodeRabbit, mensageria ou faturamento com credenciais de provedor.

### Responsabilidades dos módulos

| Caminho previsto | Responsabilidade |
| --- | --- |
| `crates/domain` | Tipos, estado, invariantes de autorização e custo, sem rede |
| `crates/app` | Casos de uso, planejamento, verificação, agenda, reconciliação e portas |
| `crates/adapters` | PostgreSQL, GitHub, CodeRabbit/MCP, modelos, WhatsApp, fala, cobrança, objetos e executor |
| `crates/server` | HTTP, autenticação, eventos, consumidores, configuração e telemetria |
| `web` | Conversa, Projetos, Decisões e conta. Portal externo com rotas e contrato próprios |
| `crates/orchestrator` e `guest` | Orquestração e perfis isolados de agente, projeto, navegador ou mídia, separados da API |
| `migrations`, `tests`, `ops` | Esquema, cenários, ambientes, implantação e recuperação |

Não é necessário um broker, Redis, banco vetorial ou cluster dedicado para iniciar o piloto. A extração de um serviço precisa responder a uma medição. F01 cria o núcleo e as interfaces. F23 e F50 implementam a fronteira Firecracker antes do runtime real. F24 acrescenta o perfil de código de projeto.

## 2. Modelo persistente e fronteiras

Usar UUIDs estáveis, tempo UTC, versão monotônica por agregado e dinheiro em inteiros com unidade e moeda. Horários locais respeitam o fuso IANA do usuário. Configuração global versionada fica separada do conteúdo de clientes. Toda chave de negócio subordinada a um espaço inclui `workspace_id`, inclusive referências compostas. Os nomes abaixo orientam as migrações, não são tabelas já instaladas.

| Grupo | Relações e invariantes principais |
| --- | --- |
| Identidade | `users` com ID externo único, `sessions` revogáveis, `workspaces`, `memberships` com par espaço e usuário único. Um dono no piloto |
| Agente e conversa | `agents` e `threads` únicos por espaço, `messages` e `events` com sequência ordenada por espaço, fonte e correlação. Índice por espaço e sequência |
| Integrações | `installations` e `projects` com identificador externo estável, autorização e estado de sincronização. Um vínculo ativo para cada repositório e instalação no piloto |
| Objetivos | `goals`, `goal_revisions`, `goal_projects`, `criteria` e `dependencies`. Vínculos dirigidos sem ciclo, seletores de evento, prioridade, prazo, teto e versão |
| Decisões | `decisions`, `grants` e `audit_events`. Um resultado terminal por pedido, vinculado a alvo, versão, digest da ação e validade |
| Memória | `facts` e `preferences` com escopo, fonte, revisão, validade, classificação e substituição. Índice por espaço, projeto e atualidade |
| Trabalho | `inbox`, `jobs`, `outbox`, `operations` e `runs`. Índices parciais por estado elegível e horário. Unicidade por origem e entrega, por ação lógica e por efeito |
| Evidências | `artifacts` e `verifications` com objetivo, revisão, digest, teste, ambiente, origem, resultado, validade e referência de objeto |
| Clientes e entrada | `clients`, `contacts`, `channel_bindings`, `consents`, `intakes` e `transcripts`. Identidade externa por conta empresarial, canal e identificador verificado. Guardar estado de ambiguidade antes de vincular |
| Combinado | `goal_sources` e `criterion_sources` relacionam critérios e revisão do pedido a issues, PRs, documentos, decisões e trechos autorizados. Escopo de cliente explícito no objetivo externo |
| Revisão | `review_policies`, `review_runs`, `findings`, `finding_sources` e `finding_events`. Provedor, alvo, estado original, estado normalizado, motivo, localização, prova e resolução por revisão |
| Versões | `revision_sets` e `revision_members` agrupam versões de cada repositório. `evidence_manifests` e `criterion_results` vinculam asserções a critérios e à versão conjunta |
| Prévia e resposta | `previews`, `invitations`, `preview_sessions` e `feedback` com destinatário, versão, digest, expiração, revogação e recibo. Uma decisão terminal por convite |
| Comunicação e entrega | `dispatches`, `message_receipts`, `deployment_observations` e `followups` registram entrega, contato, ambiente, versão e resultado independentes |
| Receita | `plan_versions`, `subscriptions`, `periods`, `entitlements`, `reservations`, `usage_entries` e `provider_receipts`. Unicidade do recibo, de uma concessão base por assinatura e ciclo, de uma assinatura ativa/pendente por espaço e proibição de sobreposição de períodos que ainda concedem acesso. A identidade comercial do período inclui a assinatura provedora; períodos preservados de assinatura efetivamente encerrada podem coexistir com a franquia de uma reativação, sem reescrita e com custos separados por assinatura |

**Acesso.** Derivar o espaço da associação autenticada. Usar uma consulta restrita de identidade antes de acessar o conteúdo. Dentro de uma transação, aplicar `set_config('app.workspace_id', $1, true)` com valor validado, políticas RLS para leitura e escrita e papel sem propriedade, superusuário ou BYPASSRLS. Habilitar e forçar RLS nas tabelas subordinadas. Exemplo de predicado em `USING` e `WITH CHECK`, ajustado ao tipo da coluna.

```sql
workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid
```

Ausência de contexto deve negar acesso. Parâmetros de URL não escolhem autorização. RLS é uma camada adicional às consultas parametrizadas, checagem de associação e validação do projeto. O papel de migração não é usado no serviço. Reservar a aquisição global para uma tabela de despacho sem conteúdo de cliente ou rotina restrita que devolva apenas identificadores, geração e prazo. Uma vez obtido o trabalho, o consumidor entra no contexto do espaço, confere o vínculo de novo e acessa somente seus dados. Aplicar o mesmo princípio ao roteamento mínimo de instalações e clientes de pagamento.

**Sessão.** Login por GitHub com retorno permitido, estado de uso único e troca de código no servidor. Separar login da instalação da GitHub App. Cookie de sessão opaco, seguro, HttpOnly, SameSite compatível com o retorno, rotação, revogação e controle de origem/CSRF em mutações. Guardar hash do identificador de sessão. Revalidar associação e acesso em reconexão e em streams longos. Acesso revogado encerra a sessão ou o canal afetado.

**Fronteira do cliente.** Dentro do mesmo espaço, cada entrega externa vincula o par `(workspace_id, client_id)`. As referências de convite, destinatário, prévia, decisão e objeto derivado validam esse par e a entrega por chaves compostas. O papel do portal não lê mensagens internas, objetos originais, auditoria ou cobrança. A sessão externa só permite a projeção do convite atual após validar o contato e a versão. Autorizações do painel e do portal são independentes. Nunca inferir essa permissão por telefone, nome ou URL. Aplicar a fronteira também a cache, busca, SSE e filas.

## 3. Objetivo, operação e decisão

| Estado | Saída permitida | Invariante |
| --- | --- | --- |
| `draft` | `ready` ou `cancelled` | Interpretação revisável, sem execução paga do plano |
| `ready` | `running`, `paused` ou `cancelled` | Versão atual, pré-condições verificadas |
| `running` | `waiting_event`, `waiting_decision`, `paused`, `verifying`, `failed` ou `cancelled` | Uma operação ativa por objetivo, teto e prazo válidos |
| `waiting_event` | `ready`, `waiting_decision`, `paused` ou `cancelled` | Seletor e data de revisão, sem chamada ao modelo por passagem de tempo |
| `waiting_decision` | `ready`, `paused` ou `cancelled` | Decisão pendente na revisão correta. Expiração não aprova |
| `paused` | `ready` ou `cancelled` | Motivo persistido. Retomar revalida direitos, dependências e versão |
| `verifying` | `succeeded`, `ready`, `waiting_decision`, `paused`, `failed` ou `cancelled` | Provas dos critérios contratados para a etapa técnica. Aceite e produção são independentes |
| `succeeded`, `failed`, `cancelled` | Nova revisão explícita ou novo objetivo | Histórico terminal preservado. Recibo atrasado pode acertar o uso, sem reabrir o plano |

Salvar versão anterior, evento, autor, correlação e versão resultante. Controle otimista por versão esperada. Mudança de escopo invalida plano, decisão e evidências incompatíveis, preservando o histórico. Uma pausa impede novas operações e solicita interrupção das em andamento. Reconciliar o que já foi enviado. Uma sugestão do modelo não constitui uma decisão.

**Dependências.** Uma aresta guarda objetivo antecedente, objetivo dependente, critério, escopo de fatos permitidos e revisão esperada. Serializar edição do grafo no espaço e rejeitar ciclo sob concorrência. Ao receber evidência, calcular todos os pré-requisitos elegíveis. Acordar por chave de objetivo, versão e satisfação da condição. Um evento antigo não reverte uma escolha atual. Na variante “usar a estável”, o novo sinal é ligado à próxima entrega e não edita o beta atual. A primeira implementação e suas lacunas estão no [ADR 0006](docs/adr/0006-dependencias-objetivos.md).

### Estados independentes por entrega

O estado acima controla o trabalho técnico. Uma entrega que pede apenas acompanhar um check pode concluir esse trabalho sem criar portal. Para objetivos com cliente, manter outras dimensões em paralelo. Não modelar o conjunto como um único indicador “pronto”.

| Dimensão | Estados significativos | Atualização |
| --- | --- | --- |
| Critério | Pendente, parcial, implementado, validado, regressão | Guardar separadamente resultado da tentativa, inclusive falha, inconclusivo ou bloqueado. Regressão requer prova anterior comparável |
| Revisão por fonte e SHA | Desconhecida, pendente, pulada, em curso, não confirmada, falha, concluída, obsoleta | Manter motivo original e política exigida, opcional ou dispensada |
| Demonstração | Rascunho, elegível, autorizada, enviada, expirada, revogada | Consumir uma autorização de envio por conteúdo, alvo e vigência. Guardar estado do transporte em separado |
| Resposta do cliente | Não solicitada, aguardando, aceita, ajuste pedido, substituída | Vincular resposta à versão do convite. Novo relato posterior cria evento de reabertura |
| Implantação por ambiente | Desconhecida, observada, parcial, confirmada, revertida | Depende da origem de implantação, versão e destinatário, não do aceite |

Em `request_changes`, bloquear a entrega e o convite na mesma transação, verificar versão, persistir um recibo único, revogar ações incompatíveis e criar nova revisão `draft` no mesmo `goal_id`. Levar os critérios, o teto restante e as decisões ainda aplicáveis. Detectar se é preciso nova autorização. Uma reclamação posterior ao aceite usa nova entrada vinculada e preserva a resposta original. O estado de produção observado não é alterado por esse relato.

## 4. Eventos duráveis e continuidade

1. Para GitHub validar `X-Hub-Signature-256` em tempo constante sobre bytes originais. Limitar tamanho e validar evento, ação, instalação, repositório e SHA. Para cobrança e WhatsApp validar assinatura e vínculo da conta externa com o ambiente correto. Aplicar verificação de tempo quando o protocolo a disponibilizar. A confirmação de cadastro do webhook não autentica notificações subsequentes.
2. Persistir a entrega em `inbox` com identificação de origem e `X-GitHub-Delivery` ou ID equivalente. Se o evento exigir consulta remota, criar trabalho de enriquecimento na mesma transação. Responder 2xx só após commit. Repetição confirmada retorna sucesso sem outro efeito.
3. Processar fatos e gravar transição, intenção e registro de auditoria atomicamente. Para ordenar, distinguir hora de emissão de sequência local. Se houver lacuna ou inversão, reler a fonte e conferir revisão em vez de confiar na ordem de chegada.
4. Consumidores obtêm pequenos lotes com `FOR UPDATE SKIP LOCKED` somente na fila, prioridade com envelhecimento, limite por espaço e teto global. Em transação curta, marcar dono, prazo e geração de posse. Confirmar e liberar conexão antes de usar rede, inferência ou executor.
5. Revalidar política, versão, saldo e idempotência antes de despachar. Persistir intenção antes do envio. Chave lógica estável por espaço, objetivo, revisão, passo e ação canônica. Repetir transporte reaproveita a mesma chave. Uma nova tentativa paga confirmada é uma nova operação autorizada.
6. Ao retornar, só a geração vigente pode avançar o objetivo. Registrar recibo tardio pelo ID da operação sem duplicar a liquidação. Em timeout após envio, consultar o provedor ou procurar o efeito remoto antes de tentar novamente. Se não for possível comprovar ausência, marcar incerto, suspender repetição e pedir revisão.
7. Gravar evento de interface na mesma transação da mudança. SSE entrega por cursor com reconexão e deduplicação. Ao perder janela de retenção, enviar nova projeção. A interface lê a mesma fonte após reinício.

**Configurações iniciais para ensaio.** Lease de 60 s com renovação a cada 20 s enquanto houver trabalho. Até 3 tentativas técnicas transitórias com recuo e aleatoriedade, respeitando limites do provedor. Credencial revogada, permissão negada, entrada inválida ou saldo insuficiente não entram em repetição. Após o limite, quarentena com causa e reprocessamento auditado. Usar sinalização de nova tarefa como otimização e varredura indexada dos vencimentos como garantia. Nada de inferência periódica para verificar se houve mudança.

## 5. Um agente, ferramentas delimitadas

**Entrada.** Classificar sinais por regra local. Um check simples pode satisfazer um objetivo sem inferência. Ao usar o modelo, montar contexto com objetivo, restrições, fatos atuais, preferências autorizadas e referências suficientes. Não enviar o repositório inteiro, credenciais ou contexto de projetos sem vínculo. Começar por filtros relacionais e busca textual. Medir recuperação em exemplos rotulados antes de adotar vetores.

**Saída.** Um adaptador de modelo, detalhado em [MODELO.md](docs/MODELO.md), retorna uma proposta validada por esquema, com `intent`, `steps`, `tool`, `target`, `expected_revision`, `max_units`, `required_evidence` e `wait_condition` quando aplicável. Descartar campos não reconhecidos. O servidor calcula limites reais, valida tipos, ferramentas e escopo. A explicação apresentada ao dono contém fatos e justificativas curtas. Não persistir raciocínio interno. O modelo selecionado é explícito. Falha gera recuo limitado, nova escolha do usuário ou pausa.

**Ciclo de controle.** Observar → propor → autorizar → reservar → executar → verificar → persistir. Em M1 usar apenas regras de controle. Em M2 acrescentar inferência dentro do fluxo do agente isolado. A VM não é mantida durante espera por evento ou decisão. Um pedido de planejamento pago também consome uma reserva previamente autorizada no limite da conversa ou do objetivo em rascunho. Antes de autorização, a interface oferece o formulário determinístico de M1.

**Orçamento de passos proposto.** Até oito passos por ciclo, duas tentativas de correção por revisão, interrupção imediata em cancelamento, repetição da mesma falha sem progresso ou esgotamento de limite. O orçamento da entrega persiste entre ciclos. Um despertar repetido não o renova. Custos e prazos dos trabalhos e da agenda são independentes do tempo que o navegador fica aberto.

| Ferramenta | Condição para agir | Evidência mínima |
| --- | --- | --- |
| Ler GitHub | Instalação vigente, projeto concedido e objetivo compatível | URL, ID, SHA e hora de observação |
| Consultar modelo | Provedor e contexto autorizados, limite de saída e reserva | Modelo, versão de prompt, uso e ID de operação |
| Executar testes | Perfil permitido, imagem fixada, limite e reserva | Revisão, digest, comando, resultado, ambiente e recibo |
| Criar branch ou rascunho | Modo Propor, permissão de escrita, destino e base atuais, validação correspondente | Ref, commit, link do PR e chave lógica |
| Ler revisão pelo MCP | Organização e repositório autorizados, permissões mínimas | Provedor, commit analisado, revisão, motivo e achados |
| Solicitar revisão | PR aberto elegível, autorização distinta e custo delimitado | Intenção, revisão alvo, confirmação ou resultado incerto |
| Transcrever áudio | Finalidade, consentimento, mídia e duração permitidos | Versão corrigível, operação e uso, sem conteúdo em log |
| Enviar demonstração | Destinatário verificado, permissão atual do canal e aprovação do conteúdo exato | Digest da prévia, destinatário opaco, ID remoto e recibos |
| Enviar alerta | Destinatário do espaço, canal permitido, causa nova e preferência compatível | Evento, versão e recibo sem conteúdo sensível |

A política avalia o conjunto mais restritivo entre associação, acesso à integração, plano, modo, alvo, orçamento, decisão e validade. Se uma decisão for necessária, vincular `actor_id`, `goal_version`, repositório, SHA, hash da ação, limite e expiração. Responder em transação condicional sobre decisão ainda aberta. Se a versão mudar, mostrar o motivo e as novas alternativas. Não tornar uma aprovação pontual reutilizável.

## 6. Interfaces do serviço

JSON sobre HTTPS com contratos versionados em `/v1`. Gerar a especificação OpenAPI em F01 e ampliá-la por entrega. Mutações da aplicação usam `Idempotency-Key` por escopo e operação. Mudanças de recurso acrescentam `If-Match` com a versão. Chave reutilizada com conteúdo diferente ou versão desatualizada gera conflito recuperável. Assinaturas de webhook substituem autenticação de sessão nas entradas dedicadas.

| Método e rota planejada | Contrato |
| --- | --- |
| `GET /health/live` e `GET /health/ready` | Processo e dependências essenciais, sem detalhes confidenciais |
| `GET /v1/auth/github/start` e `GET /v1/auth/github/callback` | Login. `POST /v1/logout` invalida sessão |
| `POST /v1/installations` e `GET /v1/projects` | Vincular instalação validada, importar projetos autorizados e consultar paginação |
| `DELETE /v1/projects/{id}/connection` | Bloquear uso do vínculo, interromper fluxos afetados e abrir reconciliação |
| `POST /v1/messages` e `GET /v1/events?after=…` | Registrar mensagem, devolver operação e acompanhar eventos do espaço por SSE |
| `POST /v1/projects/{id}/memory/facts` e `GET /v1/projects/{id}/memory/context` | Persistir fatos com fonte, revisão, escopo, validade e evidência; recuperar contexto autorizado por projeto/cliente/objetivo com busca textual, limite e fontes incluídas |
| `POST /v1/projects/{id}/memory/decisions` | Vincular decisão a trecho aprovado, cliente, objetivo, revisão e vigência; correção, revogação e esquecimento usam rotas dedicadas |
| `POST /v1/goals` e `GET /v1/goals/{id}` | Criar e ler objetivo, versão, estado, próximo evento e provas |
| `GET /v1/tools`, `POST /v1/tool-grants` e `POST /v1/tool-executions` | Registro tipado de ferramentas, concessão delimitada e admissão auditada; a execução revalida política antes do efeito e nega sem criar trabalho quando a interseção falha |
| `PATCH /v1/goals/{id}` e `POST /v1/goals/{id}/actions` | Editar contrato, ativar, pausar, retomar ou cancelar |
| `POST /v1/goals/{id}/dependencies` | Vincular outro objetivo e verificar ciclo, autorização e condição |
| `GET /v1/decisions` e `POST /v1/decisions/{id}/resolve` | Listar e responder uma única vez, indicando versão e alternativa |
| `GET /v1/artifacts/{id}/access` | Conferir acesso e devolver URL de leitura temporária com resposta não cacheável |
| `GET /v1/plans`, `GET /v1/usage` e `GET /v1/goals/{id}/costs` | Catálogo aplicável e uso consumido, em reserva e disponível. A rota por objetivo já implementada expõe período, limite do espaço, teto, reservas e lançamentos |
| `POST /v1/goals/{id}/cost-reservations` e `POST /v1/cost-reservations/{id}/settle` | Reservar pior caso calculável, liquidar uma única vez por recibo e devolver somente o restante. `release` exige ausência confirmada; `uncertain` preserva o bloqueio |
| `POST /v1/usage-entries/{id}/credit-adjustment` | Correção por lançamento compensatório imutável, sem editar ou apagar o débito original |
| `POST /v1/billing/checkout` e `POST /v1/billing/portal` | Criar sessão hospedada vinculada ao dono. O navegador não concede acesso |
| `POST /v1/account/export` e `POST /v1/account/erasure` | Pedidos autenticados, acompanháveis, com verificação adicional |
| `POST /v1/hooks/github`, `POST /v1/hooks/billing` e `POST /v1/hooks/whatsapp` | Entradas assinadas. Verificação inicial do canal em `GET /v1/hooks/whatsapp`. Deduplicação por origem |
| `POST /v1/clients`, `POST /v1/intakes` e `PATCH /v1/intakes/{id}` | Associar contato, texto ou áudio. Corrigir transcrição e vínculo antes de ativar plano |
| `POST /v1/goals/{id}/sources` e `GET /v1/goals/{id}/coverage` | Versionar vínculos e consultar bloco interno com cobertura, fonte, provas, bloqueio e próxima ação |
| `GET /v1/goals/{id}/reviews` e `POST /v1/goals/{id}/review-requests` | Ler revisões ou solicitar uma com permissão específica, alvo e custo |
| `POST /v1/findings/{id}/decisions` e `GET /v1/runs/{id}/manifest` | Triagem, contestação ou reteste e provas técnicas internas |
| `POST /v1/goals/{id}/previews` e `DELETE /v1/previews/{id}` | Criar projeção saneada ou revogar convite, mídia e sessão |
| `POST /v1/previews/{id}/dispatches` e `GET /v1/dispatches/{id}` | Consumir autorização de envio e consultar recibos. Leitura da mensagem não equivale a aceite |
| `POST /v1/portal/exchange` e `GET /v1/portal/preview` | Trocar convite e confirmação de contato por sessão restrita. Devolver apenas a projeção externa |
| `GET /v1/portal/media/{id}` e `POST /v1/portal/feedback` | Revalidar versão e permissão no acesso. Registrar `accept` ou `request_changes` com recibo único |
| `GET /v1/goals/{id}/deployments` e `GET /v1/followups` | Observar versões implantadas e compromissos de retorno, sem acionar publicação |

**Contrato mínimo de exemplo para criar rascunho em M1**

```json
{
  "project_id": "00000000-0000-4000-8000-000000000001",
  "title": "Confirmar instalação limpa",
  "mode": "observe",
  "target": {
    "ref": "refs/heads/beta",
    "sha": "0123456789012345678901234567890123456789"
  },
  "criteria": [
    {"kind": "github_check", "name": "install-clean", "expected": "success", "app_id": 42}
  ],
  "budget_units": 0,
  "priority": "normal",
  "review_at": "2026-12-17T15:00:00Z"
}
```

Projeto e SHA ilustrativos. Validar a origem do check e se o SHA pertence ao projeto antes de ativar. O exemplo acompanha o sucesso de um check conhecido, não certifica por conta própria o conteúdo de um teste arbitrário. Resposta 201 com `id`, `version`, `state` e `next_action`. Para trabalho assíncrono, 202 com ID de operação consultável. Erros incluem código legível por máquina, orientação, possibilidade de nova tentativa e ID de correlação. Usar 401 para sessão ausente, 403 para ação vedada no próprio espaço, 404 para recurso alheio ou ausente, 409 para conflito de estado, 422 para critério inválido e 429 para limitação temporária de taxa. Saldo insuficiente é motivo de negócio persistido, sem repetição automática.

## 7. Execução de código e entrega

1. A API prepara um pacote imutável com revisão, árvore, testes confiáveis, imagem fixada por digest e política. O executor recebe só uma identidade de trabalho, limites e permissões temporárias para esse pacote e seus artefatos, no formato do [contrato do executor](docs/CONTRATO_EXECUTOR.md).
2. Executar em microVM Firecracker/KVM exclusiva no nó executor. Usar perfil e ciclo de vida do [ADR 0002](docs/adr/0002-execucao-firecracker-kvm.md) e o runtime inicial documentado em [agente Firecracker](docs/AGENTE_FIRECRACKER.md) e a execução inicial de código em [EXECUCAO_PROJETO.md](docs/EXECUCAO_PROJETO.md). Falta de KVM, imagem ou vaga impede execução no host e deixa motivo auditável. Ambiente efêmero, sem montagem do host, metadados de infraestrutura, credencial da GitHub App, token de banco ou acesso de rede por padrão. Dependências apenas de canais previamente autorizados e com integridade verificada.
3. Limitar tempo, CPU, memória, disco, processos, saída e transferência. Cancelamento solicita interrupção, depois encerramento forçado ao fim da tolerância. Reconciliar trabalhos órfãos. Destruir o ambiente e registrar recibo de descarte.
4. Capturar resultados estruturados e evidências com origem e digest. Sanitizar antes de disponibilizar. Arquivos ficam privados, com tipo validado, retenção e URLs curtas. A chave de objeto sozinha não autoriza acesso. Remover artefatos órfãos e registrar apenas metadados mínimos.
5. O verificador compara o material testado, a origem do relatório e os critérios. Teste pulado, base movida, relatório gerado sem origem confiável ou vídeo sem asserção verificável não bastam. Após falha, usar a mesma prova para orientar correção limitada.
6. A integração de escrita fica no serviço de controle. Validar caminhos, diff, base, permissão e limites de novo. Criar branch dedicada sem sobrescrever a padrão. Antes da escrita, verificar o digest da árvore candidata e os testes locais requeridos. Depois da escrita, conferir a árvore do commit remoto, o SHA do rascunho e os checks ou revisões aplicáveis ao PR. Uma resposta perdida exige conciliar a branch e o PR existentes antes de repetir.

**Provedores indisponíveis.** GitHub indisponível deixa a projeção marcada como desatualizada. Falha do executor não vira teste falho de produto. Falta de prova vira inconclusivo. Ausência de saldo ou confirmação financeira pausa novas operações pagas. Em cada caso, preservar o que foi concluído e enunciar como retomar.

## 8. Contrato de entrega, blocos e revisão

### Fonte e versão

A entrada manual ou verificada origina `intake_id`. O dono confirma `client_id` quando aplicável, projetos, `criteria[]`, fonte de cada regra e política de revisão. Fixar versão do pedido e dos documentos autorizados. Em cada repositório registrar o ID estável da instalação e do repositório, base, head, árvore e PR. Tratar limite de paginação, arquivo inacessível, diff truncado e fonte removida como perda de cobertura. Revalidar permissão antes de recuperar código. Ler decisões e regras do projeto como contexto. Nenhum documento pode ampliar a autorização do serviço.

Calcular `revision_set_digest` sobre JSON canônico versionado com a revisão do objetivo, hash dos critérios, fontes normativas ordenadas, membros ordenados por repositório e PR, base, head ou árvore candidata, digest do ambiente e política. Distinguir o conjunto candidato, o do PR e o efetivamente implantado. Uma mudança relevante cria novo conjunto, marca pendências, revoga prévias desatualizadas e preserva o anterior. Reutilizar prova somente se suas entradas declaradas permanecerem idênticas e a equivalência for verificável. Na dúvida, retestar. Pareceres independentes sobre commits exigem o SHA alvo atual.

### Bloco na conversa

Persistir um `block_id` estável por entrega, com `schema_version`, versão monotônica da projeção e texto alternativo. A interface React atualiza o bloco por SSE, desconsidera versões antigas e recupera o estado se faltar uma versão. Renderizar tipos fechados. O modelo não produz HTML, scripts ou IDs de ação autorizados. O servidor calcula comandos permitidos e volta a verificar o efeito ao receber a ação. Conservar o foco durante atualização e apresentar conflito de edição em vez de sobrescrever o texto.

Exemplo sintético resumido da visão **interna**. As referências são opacas e a versão 7 ilustra um tipo de bloco, sem dados do cliente.

```json
{
  "schema_version": 1,
  "block_id": "delivery-7",
  "version": 7,
  "goal_version": 3,
  "title": "Edição offline",
  "criteria": [
    {"id": "C1", "state": "validated", "evidence": ["proof-21"]},
    {"id": "C2", "state": "implemented", "evidence": []},
    {"id": "C3", "state": "partial", "evidence": []},
    {"id": "C4", "state": "pending", "evidence": []}
  ],
  "review": {"source": "coderabbit", "state": "skipped", "required": true},
  "source_refs": ["issue-1", "pull-1"],
  "next_action": "Conferir a sincronização sem duplicação",
  "actions": ["inspect_evidence", "edit_criteria"],
  "can_demonstrate": false,
  "fallback_text": "Um de quatro critérios comprovado. A revisão obrigatória foi pulada."
}
```

### Revisão própria e CodeRabbit

1. O adaptador GitHub importa mudanças, autor humano ou automação, discussões, reviews e checks. Correlacionar PRs de ferramentas como o Devin pela origem registrada, sem assumir acesso à sessão privada. Vincular ao plano por critérios explícitos. Nome do autor, branch e palavras no título são apenas sugestões de associação.
2. O revisor próprio confronta diff e pontos de uso com comportamentos, testes, PRD, SDD e decisões confirmadas. Registrar `source`, `target_sha`, critério, trecho, arquivo e linha quando existentes, impacto, hipótese, prova, recomendação e caso de reteste. O modelo só propõe. Distinguir mudança em documentação ou código inativo de resultado observado. Comparar com um conjunto rotulado no piloto.
3. A conexão MCP oficial pertence à conta da equipe. Usar OAuth com PKCE e consentimento por organização. Iniciar com `connection account:read repositories:read pull_requests:read`. Restringir catálogo a ferramentas e destinos aprovados, validar versão dos esquemas e renovar consentimento se a capacidade mudar. Revogar acesso sem reduzir a política exigida. O serviço continua em modo GitHub quando a integração é opcional.
4. Conferir ID numérico do repositório na organização e número do PR. Usar `get_pull_request_review_status` e `get_pull_request_review_summary`. Guardar estado bruto, motivo, hora e `target_commit_sha`. Um resumo anterior não vale como estado do head. Ler threads e achados apenas pelos recursos efetivamente disponíveis na conexão.
5. Agrupar por assinatura de conteúdo, local, regra e revisão, mantendo origens e diferenças. Oferecer triagem, contestação justificada e reavaliação. Um comentário resolvido não equivale a teste aprovado. Uma exceção autorizada precisa de motivo, versão, prazo e registro do responsável. Exceções não podem fabricar prova ou sobrescrever restrições de acesso.
6. Quando o dono autorizar a ação de escrita, conferir `reviews:write`, aptidão da conta, custo máximo e PR aberto elegível. Consultar status novamente antes de `request_pull_request_review`. Usar chave única por organização, repositório, PR e head, com associação de todos os objetivos permitidos no mesmo espaço. Não repetir com análise ativa, concluída ou resultado incerto. Em condição impeditiva, aguardar alteração ou oferecer decisão. Nenhuma tarefa remota de programação é disparada por esse conector.

| Sinal da fonte | Estado no Fio | Tratamento |
| --- | --- | --- |
| Sem acesso, `review=null` ou dado incompleto | Desconhecida ou indisponível | Reconciliar. Exibir lacuna quando obrigatória |
| `pending` | Pendente | Mostrar motivo. Só classificar pulada quando a fonte efetivamente indicar que não executou |
| Comentário de bot com revisão pulada | Pulada para aquela tentativa | Preservar origem e confirmar o estado atual quando possível |
| `starting` ou `reviewing` | Em curso | Espera por evento ou consulta limitada com recuo |
| `unconfirmed` ou envio incerto | Não confirmada | Consultar novamente antes de qualquer repetição |
| `failed` | Falha de revisão | Não inferir defeito no produto |
| `completed` com alvo correto | Concluída | Conferir escopo e achados impeditivos antes de satisfazer a política |
| Alvo diferente | Obsoleta | Preservar histórico e avaliar o head atual |

### Prova e decisão técnica

O manifesto registra `criterion_id`, `goal_version`, `revision_set_digest`, origem e ID da execução, ambiente, tipo e versão de teste, asserções esperadas e observadas, resultado, horários, hashes, custo, classificação, retenção e referências privadas. Evidências de CI e CodeRabbit Verify passam pelas mesmas regras de origem, escopo e integridade. Separar os escopos `verify:read` e `verify:evidence:read`, respeitar permissão de mídia e não iniciar Verify automaticamente. Quando o acesso só autoriza consulta, não copiar material para o portal.

Em testes locais da entrega, o perfil de projeto em Firecracker roda Playwright em dados sintéticos e duas sessões. Comparar base e candidata com parâmetros equivalentes. Registrar falha reproduzida, asserção funcional, evidência de servidor para a deduplicação e vídeos curtos por cenário. Erro de inicialização é bloqueio do ambiente. Vídeo sem asserção, check pulado ou relatório sem procedência é inconclusivo.

| Decisão | Tudo que precisa estar presente |
| --- | --- |
| Preparar correção | Autorização para executar, versão, teto, reprodução ou comportamento especificado e perfil compatível |
| Criar PR em rascunho | Autorização de escrita em branch permitida, base atual, árvore candidata verificada, testes pré-PR pertinentes e limites vigentes. Uma revisão que depende do PR é posterior |
| Demonstrar | Contrato vigente, todos os critérios obrigatórios com prova compatível, checks e revisões exigidos atendidos, nenhum achado impeditivo pendente e mídia válida |
| Enviar | Prévia elegível, consentimento e autorização web para destinatário, conteúdo, versão, custo e finalidade exatos, sem revogação |
| Confirmar versão em produção | Fonte permitida do ambiente identifica sucesso para a versão e cliente correspondentes sem reversão posterior |

A revalidação ocorre em cada transição. Se a base mudou, a prova anterior fica no histórico. Em novo PR, comprovar identidade da árvore antes de reaproveitar resultados candidatos. As verificações exclusivas do PR são coletadas no SHA remoto. Isso evita exigir a revisão de um PR que ainda não existe.

## 9. Mensagens, áudio e ações externas

O WhatsApp Business Platform é o adaptador de referência, com conta e número de teste no piloto técnico. Tratar elegibilidade do caso de uso, configuração, política do canal, templates e custos como pré-condições a validar com o fornecedor antes de habilitar tráfego real. Texto colado e prévia interna continuam disponíveis enquanto faltar o canal.

1. Verificar a entrada e derivar o vínculo pelo identificador da conta empresarial e do número de destino. Deduplicar por conta e mensagem, separando eventos de status. Resolver identidade, finalidade, revogação e projetos. Um dono vinculado pode consultar o que avançou. Um cliente pode relatar um problema sem receber acesso ao painel. Em caso ambíguo, encaminhar ao dono apenas um registro mínimo para triagem.
2. Com autorização, recuperar áudio pela referência oficial, limitar bytes, duração, formato e retenção. Processar mídia em VM de trabalho, sem credenciais permanentes. O controle pode intermediar um provedor de transcrição selecionado e autorizado, após reserva. Em áudio ilegível ou custo indisponível, oferecer texto. Não tratar texto transcrito como permissão.
3. Associar transcrição revisável à mensagem de origem. Marcar incerteza em números e nomes. Ativar o planejamento com a versão que o responsável confirmou. Conservar só os dados necessários até a expiração. Exclusão alcança originais, derivados, índice e cópias restauradas.
4. Para retorno ao cliente, o servidor monta um rascunho mínimo. Mostrar destinatário verificado, texto, mídia, finalidade, versão, ambiente e custo antes da decisão web. Vincular a decisão ao digest canônico desses campos e à validade. Revalidar ao despachar, incluindo consentimento, vínculo, janela de atendimento, tipo de mensagem permitido, modelo aprovado quando exigido, preferência de silêncio e limites. Sem permissão, preservar o rascunho. Oferecer atendimento humano e saída imediata.
5. Registrar o efeito em `outbox` e chave única por espaço, destinatário, entrega, versão, finalidade e decisão. Conservar ID remoto, recibos e horários. Distinguir envio, entrega, leitura quando disponível, falha e incerteza. Reordenar recibos pelo estado válido, evitar reenvio após timeout e conciliar custo por operação. Uma mensagem lida não é resposta de aceite. Uma mensagem recebida não autoriza enviar conteúdo privado.
6. Consultas e alertas do dono usam resumo consentido com link para a sessão autenticada. Decisões de alto impacto, outorga de acesso, despesas adicionais e publicação permanecem fora do chat. Adesão a alertas do dono não autoriza comunicar clientes.

## 10. Portal restrito, resposta e produção

Gerar um objeto externo por lista permitida, com título, explicação revisada, versão exibível, ambiente, resultados selecionados, descrição de mídia e ações permitidas. Não serializar a entidade interna para esconder campos por CSS. Separar mídia saneada do original, excluir nomes de terceiros, instruções, código, logs e custo. Exigir revisão do dono quando a classificação não for segura.

Emitir convite aleatório, revogável, de uso único para troca, com hash persistido, duração curta e escopo por contato e prévia. Separar a demonstração privada do dono da URL entregue. O convidado confirma posse do canal vinculado por desafio de uso único solicitado ao abrir a prévia ou sessão de contato previamente verificada. Usar fluxo transacional de verificação consentido com política e limite próprios. Abrir um link por pré-carregamento nunca consome o convite nem aceita a entrega. Limitar tentativas, evitar registro de tokens, usar sessão opaca independente do painel, controle de origem, proteção contra CSRF, respostas sem cache compartilhado e sem indexação. Para mídia externa, autorizar no serviço a cada pedido e intervalo de leitura. Expiração e revogação interrompem novos acessos, sem prometer recolher arquivos já recebidos.

O portal confirma `preview_id`, digest e versão esperada antes de resolver uma resposta com unicidade por convite. Entrega repetida idêntica devolve o mesmo recibo. Resposta divergente ou desatualizada retorna conflito, sem alterar o estado. Revalidar o vínculo também durante reabertura. Um novo relato após aceite gera evento próprio.

Ingerir implantação autorizada em leitura e associar projeto, ambiente, conjunto de versões ou digest do artefato, grupo de clientes e resultado. Se a implantação for parcial ou o mapeamento incerto, recusar afirmação global. Identificar os destinatários afetados sem cruzar seus relatos. Criar rascunhos independentes com chave de cliente, entrega, ambiente, versão e finalidade. Reversão invalida avisos ainda não enviados e gera pendência de correção para o responsável se houve comunicação anterior. O Fio não aciona o deploy do projeto.

## 11. Assinaturas e operação

O [contrato comercial](docs/ASSINATURAS.md) define limites e casos de teste. A conversão de avaliação copia a origem na intenção e faz o primeiro período pago começar adjacente ao fim da avaliação, ou na confirmação após sua expiração, sem sobreposição nem prorrateio. A comparação prévia deriva no servidor estimativa de uso, preço do exemplo dentro da franquia, separação verificável entre assinante pagador e destinatário externo de prévia, e separa custos externos sem dupla cobrança. Webhooks comerciais exigem assinatura sobre o corpo original, ambiente declarado, vínculo verificado e efeito deduplicado. O esquema é estrito e contatos homônimos não participam da titularidade: o roteamento usa apenas o vínculo verificado da assinatura; fatura reentregue após cancelamento não reabre efeitos. A deduplicação financeira usa o efeito assinatura/período e o valor historicamente comprovado antes do estado atual, evitando reabrir acesso após upgrade, cancelamento ou encerramento. A conciliação recorrente compara eventos, vínculos, assinaturas e períodos, registrando inconsistência para revisão sem correção automática de saldo. Bloquear em ordem fixa o período do espaço e o objetivo. Conferir direitos e ambos os saldos. Inserir reserva única para a operação e intenção de envio na mesma transação. Chave lógica e versão da tarifa persistem. Na liquidação, atualizar projeções e inserir lançamento imutável com recibo único. Estorno é ajuste imutável vinculado à cobrança comprovada do período, deduplicado pelo identificador do provedor e sem criar crédito retroativo; cancelamento e reversão ficam em eventos imutáveis separados da projeção atual, com reversão somente antes da data efetiva e sem restaurar mudança de plano cancelada; encerramento terminal é único, não reabre e bloqueia novas despesas pagas a partir da data efetiva sem apagar projetos, integrações, objetivos, períodos ou trilhas. Reativação é nova autorização comercial: consentimento explícito, auditado, temporário e de uso único vinculado à assinatura anterior é consumido atomicamente no primeiro checkout, sem reabrir o registro terminal; reservas, lançamentos e envios tarifados identificam a assinatura provedora do período para evitar ambiguidade quando a reativação começa na mesma data. Correção administrativa exige motivo e trilha de auditoria. Rodar conciliação periódica de recibos, concessões, saldo projetado e eventos ausentes.

A implantação do próprio Fio usa serviços nativos, sem Docker, Compose ou Kubernetes. Há ambientes separados, segredos versionados em cofre, migrações compatíveis com uma versão anterior e liberação gradual. Começar com pool pequeno de serviço, concorrência limitada e perfis do [ADR 0001](docs/adr/0001-dados-e-capacidade.md). Configurar alertas para fila antiga, leases vencidos, erros externos, memória, pool, WAL, armazenamento, saldos incertos e efeitos sem recibo. Métricas agregadas por classe, sem prompts, código ou IDs de cliente como rótulos.

Na recuperação, congelar despachos e conciliar efeitos externos antes de habilitar escritas. Estados de operação e chaves idempotentes precisam sobreviver ao período de reentrega. O [roteiro de validação](docs/VALIDACAO.md) delimita as provas para piloto e produção.

## Referências de implementação

- [GitHub · validação de entregas](https://docs.github.com/en/webhooks/using-webhooks/validating-webhook-deliveries) e [boas práticas de webhooks](https://docs.github.com/en/webhooks/using-webhooks/best-practices-for-using-webhooks)
- [PostgreSQL · RLS](https://www.postgresql.org/docs/current/ddl-rowsecurity.html) e [bloqueios em SELECT](https://www.postgresql.org/docs/current/sql-select.html)
- [Stripe · eventos de assinaturas](https://docs.stripe.com/billing/subscriptions/webhooks)
- [CodeRabbit · servidor MCP, autorização e escopos](https://docs.coderabbit.ai/api/mcp/index), [estado das revisões](https://docs.coderabbit.ai/api/guides/pull-request-reviews.md) e [resultados do Verify](https://docs.coderabbit.ai/verify/results)
- [WhatsApp Business Platform](https://developers.facebook.com/documentation/business-messaging/whatsapp/overview), [webhooks da Meta](https://developers.facebook.com/docs/graph-api/webhooks/getting-started/) e [política de mensagens](https://business.whatsapp.com/policy)
- Referências de experiência do TALOS para [blocos](https://github.com/Personed/TALOS/blob/main/packages/ui/src/blocks/spec.ts), [canal](https://github.com/Personed/TALOS/blob/main/packages/adapters/src/whatsapp.ts) e [portal](https://github.com/Personed/TALOS/blob/main/docs/adr/doug-0031-embedded-approval-portal.md). Implementação própria no Fio. Documentar procedência e revisar a [licença de origem](https://github.com/Personed/TALOS/blob/main/LICENSE) antes de qualquer incorporação de código ou recurso externo.
