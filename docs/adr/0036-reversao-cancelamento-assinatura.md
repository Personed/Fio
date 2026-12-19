# ADR 0036: reversão auditada de cancelamento antes do fim

## Contexto

F34 exige prova de reversão do cancelamento antes da data efetiva. O ADR 0022 orientava não reabrir o mesmo registro porque os campos de cancelamento eram, ao mesmo tempo, projeção atual e trilha imutável. Isso impedia reversão e também impedia um novo cancelamento depois de uma reversão legítima.

## Decisão

- Separar trilha e projeção. `billing_subscription_cancellation_events` guarda cada pedido de cancelamento de forma imutável, com motivo, data efetiva, solicitante e estado anterior (`active` ou `past_due`). `billing_subscription_cancellation_reversals` guarda cada reversão confirmada de forma imutável.
- Os campos de cancelamento em `billing_subscriptions` passam a ser apenas projeção do cancelamento vigente. A reversão os limpa sem apagar os eventos; um cancelamento posterior cria um novo evento e uma nova projeção.
- A reversão só vale antes de `cancel_effective_date`. Ela restaura o estado anterior registrado no evento (`active` ou `past_due`), nunca reabre `closed` e não altera períodos, custos, estornos, outbox ou contratos.
- Mudanças de plano canceladas pelo cancelamento não são restauradas silenciosamente. O cliente pode agendar uma nova mudança depois da reversão.
- A transição no banco exige evento correspondente: cancelamento sem evento não vira `cancelled`; reativação sem reversão não sai de `cancelled`. Eventos e reversões são imutáveis e isolados por RLS.
- Repetição da reversão é reconciliação idempotente da mesma operação e não cria nova trilha nem efeito.
- No piloto `test-local`, a confirmação é explicitamente `test_local_control_plane`, tanto na Conta quanto no portal vinculado ao cliente correto. Um provedor externo real ainda precisará de esquema de confirmação/versionamento próprio.

## Consequências e reversão

A migração 0052 é aditiva. Cancelamentos anteriores a ela não recebem reversão retroativa inventada porque o estado anterior (`active` ou `past_due`) não era preservado; novos cancelamentos passam a gravar esse dado. Reverter o código exige primeiro bloquear novas reversões; os eventos já gravados não são apagados. Esta fatia não implementa retenção, exclusão, relógio de teste dedicado nem confirmação por provedor externo real.
