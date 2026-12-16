# Fio · Desenho técnico

**Versão 0.1 · 16 de dezembro de 2026 · Arquitetura proposta**  
[Produto](PRD.md) · [Decisão de dados](docs/adr/0001-dados-e-capacidade.md) · [Cobrança](docs/ASSINATURAS.md) · [Testes](docs/VALIDACAO.md) · [Execução](ROADMAP.md)

## 1. Unidade de execução

Uma identidade lógica por espaço pessoal, uma conversa e N projetos. Um objetivo é um compromisso versionado que pode aguardar dias sem processo residente por cliente. Um trabalho é uma tentativa limitada de mover um objetivo adiante. Consumidores da fila não têm personalidade, conta de provedor ou autonomia própria.

Começar com monólito modular em Rust estável, Tokio, Axum, Serde e SQLx. Web em React, TypeScript e Vite, distribuída como arquivos estáticos. Serviço e consumidor no mesmo binário com modos `all`, `api` e `worker`. PostgreSQL compartilhado mantém estado, fila, auditoria e livro de uso. Objetos privados guardam mídias. Modelos ficam fora do host de controle. O runtime ativo do agente e o código dos projetos executam exclusivamente em microVMs Firecracker/KVM exclusivas e descartáveis. Docker, Docker Compose, Docker Engine e Kubernetes não são dependências em nenhum ambiente.

```mermaid
flowchart TD
    U["Web"] --> A["API e sessão"]
    H["Eventos GitHub e cobrança"] --> I["Verificação de entrada"]
    A --> D[("PostgreSQL")]
    I --> D
    D --> W["Agendador e consumidor"]
    W --> P["Política e reserva"]
    P --> L["Modelo escolhido"]
    P --> G["GitHub App"]
    P --> S["MicroVM Firecracker exclusiva"]
    S --> E["Validação de evidências"]
    E --> O["Objetos privados"]
    E --> D
    W --> D
    D --> A
```

### Módulos previstos em F01

| Caminho previsto | Responsabilidade |
| --- | --- |
| `crates/domain` | Tipos, estado, invariantes de autorização e custo, sem rede |
| `crates/app` | Casos de uso, planejamento, verificação, agenda, reconciliação e portas |
| `crates/adapters` | PostgreSQL, GitHub, provedor de modelo, cobrança e objetos |
| `crates/firecracker` | Orquestrador próprio de microVMs Firecracker/KVM, limites, cancelamento, descarte e reconciliação |
| `crates/server` | HTTP, autenticação, eventos, consumidores, configuração e telemetria |
| `web` | Conversa, Projetos, Decisões e conta |
| `migrations`, `tests`, `ops` | Esquema, cenários, ambientes, implantação e recuperação |

Não é necessário um broker, Redis, banco vetorial ou cluster dedicado para iniciar o piloto. A extração de um serviço precisa responder a uma medição. A fronteira de microVM é obrigatória sempre que houver código de cliente ou runtime ativo do agente. Se KVM ou Firecracker estiver indisponível, o trabalho fica bloqueado e auditado; nunca há fallback para execução no host. O detalhamento está no [ADR 0002](docs/adr/0002-execucao-firecracker-kvm.md).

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
| Receita | `plan_versions`, `subscriptions`, `periods`, `entitlements`, `reservations`, `usage_entries` e `provider_receipts`. Unicidade do recibo e de uma concessão base por assinatura e ciclo |

**Acesso.** Derivar o espaço da associação autenticada. Usar uma consulta restrita de identidade antes de acessar o conteúdo. Dentro de uma transação, aplicar `set_config('app.workspace_id', $1, true)` com valor validado, políticas RLS para leitura e escrita e papel sem propriedade, superusuário ou BYPASSRLS. Habilitar e forçar RLS nas tabelas subordinadas. Exemplo de predicado em `USING` e `WITH CHECK`, ajustado ao tipo da coluna.

```sql
workspace_id = NULLIF(current_setting('app.workspace_id', true), '')::uuid
```

Ausência de contexto deve negar acesso. Parâmetros de URL não escolhem autorização. RLS é uma camada adicional às consultas parametrizadas, checagem de associação e validação do projeto. O papel de migração não é usado no serviço. Reservar a aquisição global para uma tabela de despacho sem conteúdo de cliente ou rotina restrita que devolva apenas identificadores, geração e prazo. Uma vez obtido o trabalho, o consumidor entra no contexto do espaço, confere o vínculo de novo e acessa somente seus dados. Aplicar o mesmo princípio ao roteamento mínimo de instalações e clientes de pagamento.

**Sessão.** Login por GitHub com retorno permitido, estado de uso único e troca de código no servidor. Separar login da instalação da GitHub App. Cookie de sessão opaco, seguro, HttpOnly, SameSite compatível com o retorno, rotação, revogação e controle de origem/CSRF em mutações. Guardar hash do identificador de sessão. Revalidar associação e acesso em reconexão e em streams longos. Acesso revogado encerra a sessão ou o canal afetado.

## 3. Objetivo, operação e decisão

| Estado | Saída permitida | Invariante |
| --- | --- | --- |
| `draft` | `ready` ou `cancelled` | Interpretação revisável, sem execução paga do plano |
| `ready` | `running`, `paused` ou `cancelled` | Versão atual, pré-condições verificadas |
| `running` | `waiting_event`, `waiting_decision`, `paused`, `verifying`, `failed` ou `cancelled` | Uma operação ativa por objetivo, teto e prazo válidos |
| `waiting_event` | `ready`, `waiting_decision`, `paused` ou `cancelled` | Seletor e data de revisão, sem chamada ao modelo por passagem de tempo |
| `waiting_decision` | `ready`, `paused` ou `cancelled` | Decisão pendente na revisão correta. Expiração não aprova |
| `paused` | `ready` ou `cancelled` | Motivo persistido. Retomar revalida direitos, dependências e versão |
| `verifying` | `succeeded`, `ready`, `waiting_decision`, `paused`, `failed` ou `cancelled` | Provas cobrindo todos os critérios antes do sucesso |
| `succeeded`, `failed`, `cancelled` | Nova revisão explícita ou novo objetivo | Histórico terminal preservado. Recibo atrasado pode acertar o uso, sem reabrir o plano |

Salvar versão anterior, evento, autor, correlação e versão resultante. Controle otimista por versão esperada. Mudança de escopo invalida plano, decisão e evidências incompatíveis, preservando o histórico. Uma pausa impede novas operações e solicita interrupção das em andamento. Reconciliar o que já foi enviado. Uma sugestão do modelo não constitui uma decisão.

**Dependências.** Uma aresta guarda objetivo antecedente, objetivo dependente, critério, escopo de fatos permitidos e revisão esperada. Serializar edição do grafo no espaço e rejeitar ciclo sob concorrência. Ao receber evidência, calcular todos os pré-requisitos elegíveis. Acordar por chave de objetivo, versão e satisfação da condição. Um evento antigo não reverte uma escolha atual. Na variante “usar a estável”, o novo sinal é ligado à próxima entrega e não edita o beta atual.

## 4. Eventos duráveis e continuidade

1. Para GitHub validar `X-Hub-Signature-256` em tempo constante sobre bytes originais. Limitar tamanho e validar evento, ação, instalação, repositório e SHA. Para cobrança usar verificação oficial do provedor, relógio, ambiente e cliente registrado.
2. Persistir a entrega em `inbox` com identificação de origem e `X-GitHub-Delivery` ou ID equivalente. Se o evento exigir consulta remota, criar trabalho de enriquecimento na mesma transação. Responder 2xx só após commit. Repetição confirmada retorna sucesso sem outro efeito.
3. Processar fatos e gravar transição, intenção e registro de auditoria atomicamente. Para ordenar, distinguir hora de emissão de sequência local. Se houver lacuna ou inversão, reler a fonte e conferir revisão em vez de confiar na ordem de chegada.
4. Consumidores obtêm pequenos lotes com `FOR UPDATE SKIP LOCKED` somente na fila, prioridade com envelhecimento, limite por espaço e teto global. Em transação curta, marcar dono, prazo e geração de posse. Confirmar e liberar conexão antes de usar rede, inferência ou executor.
5. Revalidar política, versão, saldo e idempotência antes de despachar. Persistir intenção antes do envio. Chave lógica estável por espaço, objetivo, revisão, passo e ação canônica. Repetir transporte reaproveita a mesma chave. Uma nova tentativa paga confirmada é uma nova operação autorizada.
6. Ao retornar, só a geração vigente pode avançar o objetivo. Registrar recibo tardio pelo ID da operação sem duplicar a liquidação. Em timeout após envio, consultar o provedor ou procurar o efeito remoto antes de tentar novamente. Se não for possível comprovar ausência, marcar incerto, suspender repetição e pedir revisão.
7. Gravar evento de interface na mesma transação da mudança. SSE entrega por cursor com reconexão e deduplicação. Ao perder janela de retenção, enviar nova projeção. A interface lê a mesma fonte após reinício.

**Configurações iniciais para ensaio.** Lease de 60 s com renovação a cada 20 s enquanto houver trabalho. Até 3 tentativas técnicas transitórias com recuo e aleatoriedade, respeitando limites do provedor. Credencial revogada, permissão negada, entrada inválida ou saldo insuficiente não entram em repetição. Após o limite, quarentena com causa e reprocessamento auditado. Usar sinalização de nova tarefa como otimização e varredura indexada dos vencimentos como garantia. Nada de inferência periódica para verificar se houve mudança.

## 5. Um agente, ferramentas delimitadas

**Entrada.** Classificar sinais por regra local. Um check simples pode satisfazer um objetivo sem inferência. Ao usar o modelo, montar contexto com objetivo, restrições, fatos atuais, preferências autorizadas e referências suficientes. Não enviar o repositório inteiro, credenciais ou contexto de projetos sem vínculo. Começar por filtros relacionais e busca textual. Medir recuperação em exemplos rotulados antes de adotar vetores.

**Saída.** Um adaptador de modelo retorna uma proposta validada por esquema, com `intent`, `steps`, `tool`, `target`, `expected_revision`, `max_units`, `required_evidence` e `wait_condition` quando aplicável. Descartar campos não reconhecidos. O servidor calcula limites reais, valida tipos, ferramentas e escopo. A explicação apresentada ao dono contém fatos e justificativas curtas. Não persistir raciocínio interno. O modelo selecionado é explícito. Falha gera recuo limitado, nova escolha do usuário ou pausa.

**Ciclo de controle.** Observar → propor → autorizar → reservar → executar → verificar → persistir. Em M1 usar regras e em M2 acrescentar inferência. Um pedido de planejamento pago também consome uma reserva previamente autorizada no limite da conversa ou do objetivo em rascunho. Antes de autorização, a interface oferece o formulário determinístico de M1.

**Orçamento de passos proposto.** Até oito passos por ciclo, duas tentativas de correção por revisão, interrupção imediata em cancelamento, repetição da mesma falha sem progresso ou esgotamento de limite. O orçamento da entrega persiste entre ciclos. Um despertar repetido não o renova. Custos e prazos dos trabalhos e da agenda são independentes do tempo que o navegador fica aberto.

| Ferramenta | Condição para agir | Evidência mínima |
| --- | --- | --- |
| Ler GitHub | Instalação vigente, projeto concedido e objetivo compatível | URL, ID, SHA e hora de observação |
| Consultar modelo | Provedor e contexto autorizados, limite de saída e reserva | Modelo, versão de prompt, uso e ID de operação |
| Executar testes | Perfil permitido, imagem fixada, limite e reserva | Revisão, digest, comando, resultado, ambiente e recibo |
| Criar branch ou rascunho | Modo Propor, permissão de escrita, destino e base atuais, validação correspondente | Ref, commit, link do PR e chave lógica |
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
| `POST /v1/goals` e `GET /v1/goals/{id}` | Criar e ler objetivo, versão, estado, próximo evento e provas |
| `PATCH /v1/goals/{id}` e `POST /v1/goals/{id}/actions` | Editar contrato, ativar, pausar, retomar ou cancelar |
| `POST /v1/goals/{id}/dependencies` | Vincular outro objetivo e verificar ciclo, autorização e condição |
| `GET /v1/decisions` e `POST /v1/decisions/{id}/resolve` | Listar e responder uma única vez, indicando versão e alternativa |
| `GET /v1/artifacts/{id}/access` | Conferir acesso e devolver URL de leitura temporária com resposta não cacheável |
| `GET /v1/plans` e `GET /v1/usage` | Catálogo aplicável e uso consumido, em reserva e disponível |
| `POST /v1/billing/checkout` e `POST /v1/billing/portal` | Criar sessão hospedada vinculada ao dono. O navegador não concede acesso |
| `POST /v1/account/export` e `POST /v1/account/erasure` | Pedidos autenticados, acompanháveis, com verificação adicional |
| `POST /v1/hooks/github` e `POST /v1/hooks/billing` | Entradas assinadas com deduplicação e processamento assíncrono |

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

1. A API prepara um pacote imutável com revisão, árvore, testes confiáveis, perfil de rootfs fixado por digest e política. O orquestrador recebe só uma identidade de trabalho, limites e permissões temporárias para esse pacote e seus artefatos.
2. O orquestrador próprio em Rust cria uma microVM Firecracker exclusiva por execução, sempre encapsulada pelo jailer da mesma versão, com kernel e filesystem próprios, disco efêmero, runtime ativo do agente e canal de controle autenticado. O jailer aplica cgroup v2 de CPU, memória e processos, além de limites de arquivo/descritores; a microVM roda com UID/GID sem privilégio interativo. Ambientes nunca são compartilhados entre clientes ou reutilizados entre trabalhos.
3. O convidado não recebe montagem do host, metadados de infraestrutura, credencial permanente da GitHub App, token de banco, segredos da plataforma ou acesso de rede por padrão. Credenciais estritamente necessárias são curtas, escopadas ao trabalho e revogadas na destruição. Dependências saem apenas por canais previamente autorizados e com integridade verificada.
4. Limitar tempo, CPU, memória, disco, processos, saída e transferência. Cancelamento solicita interrupção pelo canal de controle, depois encerramento forçado ao fim da tolerância. Inatividade encerra a microVM. O contexto recuperável permanece no estado persistente e em artefatos assinados fora do convidado. Reconciliar trabalhos órfãos após queda. Destruir a microVM e registrar recibo de descarte.
5. Capturar resultados estruturados e evidências com origem e digest. Sanitizar antes de disponibilizar. Arquivos ficam privados, com tipo validado, retenção e URLs curtas. A chave de objeto sozinha não autoriza acesso. Remover artefatos órfãos e registrar apenas metadados mínimos.
6. O verificador compara o material testado, a origem do relatório e os critérios. Teste pulado, base movida, relatório gerado sem origem confiável ou vídeo sem asserção verificável não bastam. Após falha, usar a mesma prova para orientar correção limitada.
7. A integração de escrita fica no serviço de controle. Validar caminhos, diff, base, permissão e limites de novo. Criar branch dedicada sem sobrescrever a padrão. Antes de apresentar sucesso, conferir SHA ou digest da árvore, checks da revisão entregue e PR em rascunho. Uma resposta perdida exige conciliar a branch e o PR existentes antes de repetir.

**Provedores indisponíveis.** GitHub indisponível deixa a projeção marcada como desatualizada. KVM, Firecracker ou capacidade de virtualização indisponível bloqueia novas execuções e nunca aciona fallback no host. Falha do executor não vira teste falho de produto. Falta de prova vira inconclusivo. Ausência de saldo ou confirmação financeira pausa novas operações pagas. Em cada caso, preservar o que foi concluído e enunciar como retomar.

## 8. Assinaturas e operação

O [contrato comercial](docs/ASSINATURAS.md) define limites e casos de teste. Bloquear em ordem fixa o período do espaço e o objetivo. Conferir direitos e ambos os saldos. Inserir reserva única para a operação e intenção de envio na mesma transação. Chave lógica e versão da tarifa persistem. Na liquidação, atualizar projeções e inserir lançamento imutável com recibo único. Estorno é lançamento compensatório. Correção administrativa exige motivo e trilha de auditoria. Rodar conciliação periódica de recibos, concessões, saldo projetado e eventos ausentes.

A implantação tem ambientes separados, segredos versionados em cofre, migrações compatíveis com uma versão anterior e liberação gradual. Começar com pool pequeno de serviço, concorrência limitada e perfis do [ADR 0001](docs/adr/0001-dados-e-capacidade.md), além das medidas de microVM do [ADR 0002](docs/adr/0002-execucao-firecracker-kvm.md). Configurar alertas para fila antiga, leases vencidos, erros externos, microVMs órfãs, indisponibilidade de KVM, memória, pool, WAL, armazenamento, saldos incertos e efeitos sem recibo. Métricas agregadas por classe, sem prompts, código ou IDs de cliente como rótulos.

Na recuperação, congelar despachos e conciliar efeitos externos antes de habilitar escritas. Estados de operação e chaves idempotentes precisam sobreviver ao período de reentrega. O [roteiro de validação](docs/VALIDACAO.md) delimita as provas para piloto e produção.

## Referências de implementação

- [GitHub · validação de entregas](https://docs.github.com/en/webhooks/using-webhooks/validating-webhook-deliveries) e [boas práticas de webhooks](https://docs.github.com/en/webhooks/using-webhooks/best-practices-for-using-webhooks)
- [PostgreSQL · RLS](https://www.postgresql.org/docs/current/ddl-rowsecurity.html) e [bloqueios em SELECT](https://www.postgresql.org/docs/current/sql-select.html)
- [Stripe · eventos de assinaturas](https://docs.stripe.com/billing/subscriptions/webhooks)
- [Firecracker · documentação](https://github.com/firecracker-microvm/firecracker/tree/main/docs), [API](https://github.com/firecracker-microvm/firecracker/blob/main/docs/api_requests/actions.md) e [KVM](https://www.kernel.org/doc/html/latest/virt/kvm/index.html)
