# ADR 0007 — Priorização e rotinas determinísticas

## Contexto

F21 exige que o agente avance trabalho elegível enquanto uma entrega espera, agrupe resumos/alertas, respeite silêncio e evite notificações repetidas. A primeira implementação precisa ser recuperável e não pode criar inferências periódicas ociosas.

## Decisão

1. A ordenação de trabalho é calculada no servidor por dados tipados: dependência bloqueante, prioridade declarada, prazo, idade e alternância entre projetos. A alternância é proteção contra inanição entre projetos dentro do espaço.
2. Preferências de notificação ficam em PostgreSQL por espaço: fuso IANA, horário local, período de quietude, limite simultâneo e pausa total.
3. Rotinas locais e por evento são entidades versionadas. Rotinas locais possuem próximo job durável; rotinas por evento ficam sem job em repouso e recebem um job quando um evento persistido compatível é gravado. Pausa cancela o job pendente; retomada/reagendamento usa nova versão. Um job antigo é descartado quando versão ou `current_job_id` não correspondem, permitindo coalescer eventos próximos na geração mais recente.
4. O processamento da rotina é determinístico e registra `model_invocations: 0`. Não há consulta periódica ao modelo nem chamada de inferência para resumo, risco de prazo, espera de terceiro ou retorno devido.
5. Notificações internas são deduplicadas por `(cause_key, revision_key)`. Uma repetição do mesmo fato não cria nova linha; uma mudança de versão/estado relevante pode criar nova revisão da mesma causa.
6. A fila global de jobs evita monopólio seriado por uma conta: cada workspace tem no máximo dois elegíveis por lote e o último instante de reivindicação do workspace passa a ordenar a arbitragem. Após concluir trabalho de um espaço, um espaço ainda não servido vence a próxima reivindicação serial.
7. O executor usa travas advisory de sessão PostgreSQL por vaga (`FIO_EXECUTOR_MAX_CONCURRENT_MICROVMS`) antes de marcar/executar inferência. A vaga fica fora de tabelas de tenant, vale entre processos do orquestrador no mesmo banco e é liberada ao fechar a conexão ou concluir a microVM. Quando não há vaga, o job volta a `pending` antes de qualquer efeito/custo; a invocação permanece pendente.
8. Nesta fatia, publicar significa disponibilizar a notificação na API/interface interna do espaço. Não é envio a cliente, WhatsApp, email ou canal externo.

## Consequências e reversão

- A fila durável permite retomada após queda sem depender de processo permanente por assinante.
- A deduplicação evita duplicidade mesmo quando um job é reexecutado após reinício; a prova atual cobre repetição sem alteração de revisão.
- Criação de rotina usa conflito declarativo da chave; duas criações simultâneas idênticas convergem para uma rotina e uma agenda, enquanto mesma chave com configuração diferente retorna 409.
- O escalonador existente usa PostgreSQL; não há Redis, Kubernetes nem worker dedicado por espaço.
- Antes de dados reais, reversão é remover rotas/worker e não aplicar a migração. Depois de dados reais, pausar rotinas, cancelar jobs pendentes e preservar notificações para auditoria.

## Limitações desta fatia

- Rotinas por evento cobrem inicialmente `goal_changed`, `goal_waiting`, `decision_requested` e `dependency_released`; ainda não existe catálogo completo de eventos de entrega, fonte, cliente ou executor.
- O admission control global inicial cobre vagas concorrentes de inferência no executor, mas ainda não mede memória por categoria de microVM nem separa classes de capacidade.
- Resumos são agregados curtos e determinísticos, sem análise semântica. Fonte desatualizada é detectada apenas para espera externa antiga nesta fatia.
- Cliente externo não recebe essas notificações; qualquer envio futuro precisa passar por decisão, consentimento, janela e outbox de F19/F63.
