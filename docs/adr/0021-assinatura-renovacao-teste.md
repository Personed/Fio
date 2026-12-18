# ADR 0021: assinatura recorrente e renovação em modo teste

## Contexto

A confirmação inicial criava um período usando o próprio checkout como se fosse assinatura. Isso impediria renovação mensal sem reutilizar identidade comercial e tornava a unicidade do período incompatível com assinatura recorrente. O produto precisa distinguir intenção de checkout, assinatura estável e períodos consecutivos, sem renovação silenciosa nem duplicidade por redelivery.

## Decisão

- `billing_subscriptions` representa a assinatura `test-local` criada somente após confirmação HMAC do checkout. Plano, versão, valor, moeda, periodicidade, cliente e checkout de origem são imutáveis; somente estado operacional pode mudar por transição controlada futura.
- `billing_subscription_provider_index` roteia eventos assinados sem expor consulta global pela RLS. A tabela operacional continua isolada por espaço.
- O período inicial e renovações usam o `provider_subscription_id` estável. A unicidade global por assinatura introduzida na fatia anterior é removida porque impediria múltiplos períodos legítimos; a chave `(workspace_id, period_start)`, o lock comercial e a verificação explícita de período existente impedem duplicidade.
- `subscription.renewed` exige HMAC, valor/moeda iguais ao contrato da assinatura e `period_start` contíguo ao fim do último período. Evento repetido reconcilia; evento novo para o mesmo período não duplica; lacuna ou sobreposição é conflito. Evento autenticado rejeitado por divergência/estado permanece auditado sem efeito, com `processing_error` e sem `processed_at`, para reconciliação operacional. Períodos futuros permanecem visíveis como renovação agendada e só passam a valer pela data.
- O catálogo pode ser retirado depois da contratação; novos períodos da mesma assinatura continuam usando a cópia/versionamento contratado. Isso não é upgrade/downgrade nem mudança de preço.

## Consequências e reversão

Migração aditiva cria assinaturas e índice de roteamento. Períodos criados pela fatia anterior com identidade `test-checkout:` permanecem históricos/terminais; novas confirmações criam assinatura renovável. Como o piloto ainda está em modo teste e não há dados comerciais reais, não há migração de cobrança a executar. Para reversão, preservar eventos, assinaturas e períodos para auditoria, bloquear novas renovações e deixar períodos expirarem; nunca reescrever contrato nem repetir cobrança.

Continuam pendentes provedor externo real, falha de pagamento, cancelamento/portal, upgrade/downgrade/conversão de trial, reconciliação financeira e enforcement de minutos/créditos.
