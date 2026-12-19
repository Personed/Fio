# Estados independentes da entrega

Este documento registra o contrato implementado no núcleo de domínio para F05. O [SDD](../SDD.md) continua sendo a especificação normativa; aqui ficam os motivos operacionais e as invariantes executáveis da primeira implementação.

## Trabalho técnico do objetivo

| Estado | Motivo de existir | Saídas permitidas | Condição obrigatória |
| --- | --- | --- | --- |
| `draft` | Interpretação revisável antes de execução paga | `ready`, `cancelled` | Critérios, escopo, prazo, prioridade, orçamento e permissões válidos |
| `ready` | Versão atual preparada | `running`, `paused`, `cancelled` | Revisão esperada e pré-condições verificadas |
| `running` | Uma operação técnica ativa | `waiting_event`, `waiting_decision`, `paused`, `verifying`, `failed`, `cancelled` | Teto, prazo e escopo válidos |
| `waiting_event` | Esperar fato externo sem gastar inferência | `ready`, `waiting_decision`, `paused`, `cancelled` | Seletor do evento e horário de revisão persistidos |
| `waiting_decision` | Esperar intervenção humana sem aprovar por expiração | `ready`, `paused`, `cancelled` | Identificador da decisão e, quando aplicável, validade |
| `paused` | Suspender novas operações sem apagar fatos | `ready`, `cancelled` | Motivo persistido; retomada revalida direitos e versão |
| `verifying` | Conferir provas antes da conclusão técnica | `succeeded`, `ready`, `waiting_decision`, `paused`, `failed`, `cancelled` | Evidência compatível com revisão e digest do objetivo |
| `succeeded` | Trabalho técnico concluído | Nova revisão explícita ou novo objetivo | Todos os critérios cobertos por evidência compatível |
| `failed` | Trabalho técnico encerrado com falha | Nova revisão explícita ou novo objetivo | Motivo preservado |
| `cancelled` | Compromisso cancelado | Nova revisão explícita ou novo objetivo | Histórico anterior preservado |

## Invariantes implementadas

- Toda mutação sensível informa a revisão esperada; conflito retorna erro sem sobrescrever a escolha atual.
- Transições fora da tabela são rejeitadas. O domínio é finito e a suíte exercita exaustivamente todos os pares de estados.
- `waiting_event` exige seletor e horário de revisão; `waiting_decision` exige identificador da decisão. Nenhuma espera é representada por passagem de tempo ou chamada de modelo.
- Pausa, cancelamento e mudança de escopo preservam o histórico de eventos. Mudança de escopo cria nova revisão da especificação e volta o trabalho para `draft`.
- Evidência só é aceita quando pertence à revisão atual e ao digest da especificação vigente. Conclusão exige cobertura de todos os critérios.
- Eventos aplicados recebem identificador idempotente. Reaplicar o mesmo identificador não duplica efeito.
- O histórico pode ser reexecutado deterministicamente a partir do evento de criação.

## Dimensões independentes

O estado técnico não é sinônimo de entrega pronta. O agregado mantém separadamente:

| Dimensão | Estados iniciais | Motivo da separação |
| --- | --- | --- |
| Revisão por fonte e SHA | desconhecida, pendente, pulada, em curso, não confirmada, falha, concluída, obsoleta | Uma revisão vale para uma origem e um commit; compilação não é aceite |
| Demonstração | rascunho, elegível, autorizada, enviada, expirada, revogada | Enviar prévia não altera o trabalho técnico nem o estado observado de produção |
| Resposta do cliente | não solicitada, aguardando, aceita, ajuste pedido, substituída | A resposta vale somente para a revisão do convite |
| Implantação por ambiente | desconhecida, observada, parcial, confirmada, revertida | Publicação observada não depende do aceite e não muda por reclamação |

## Reabertura

`request_changes` é representado por `reopen_with_changes` no núcleo:

1. o recibo exige identificador estável e não pode ser repetido;
2. a resposta precisa referir-se à revisão atual do convite;
3. a demonstração é revogada sem apagar seu histórico;
4. a resposta anterior é preservada no histórico de respostas;
5. uma nova especificação `draft` é criada no mesmo objetivo lógico;
6. a implantação observada continua registrada separadamente.

Uma resposta de versão anterior não altera a entrega atual. Esse comportamento impede que um aceite antigo autorize uma nova revisão.
