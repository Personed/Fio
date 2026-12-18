# ADR 0022: cancelamento auditado de assinatura em modo teste

## Contexto

Uma assinatura recorrente precisa de cancelamento sem apagar histórico, sem excluir períodos já confirmados e sem permitir nova cobrança. Cancelamento do cliente não é suspensão operacional nem reembolso: períodos pagos continuam até o fim, enquanto leitura, histórico e exportação permanecem depois do vencimento.

## Decisão

- `POST /v1/account/billing-subscription/cancel` exige sessão, CSRF e dono do espaço. O lock comercial serializa a operação com checkout, trial e webhooks.
- A transição permitida é controlada no banco: `active` pode ir para `past_due`/`cancelled`, `past_due` pode voltar para `active` ou ser cancelada, e `cancelled` não volta para `active` pelo mesmo registro.
- Cancelamento registra uma única vez operador, instante, motivo e data efetiva. Esses campos de auditoria são imutáveis; repetição retorna o estado já persistido sem novo efeito.
- A data efetiva é o fim do último período já confirmado, incluindo renovação futura paga. Nenhum período é removido nem reescrito. Renovação posterior recebe `subscription_not_active` e permanece auditada sem efeito.
- A UI exige confirmação explícita, move foco para a confirmação e comunica que cancelar impede novas renovações sem encerrar imediatamente período pago.

## Consequências e reversão

Migração aditiva adiciona metadados de cancelamento e endurece transições. Para reversão operacional, não reabrir o mesmo registro cancelado: criar nova assinatura/checkout quando não houver período vigente, preservando o histórico. Reembolso, portal externo, falha de pagamento, upgrade/downgrade e conversão de trial continuam pendentes.
