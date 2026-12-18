# ADR 0020: confirmação auditada de checkout em modo teste

## Contexto

O retorno do navegador não é prova de pagamento. Conceder acesso por clique do cliente permitiria bypass comercial. Ao mesmo tempo, redelivery de webhook não pode duplicar período ou cobrança, e evento confirmado precisa sobreviver a corrida com trial/checkout.

## Decisão

- `POST /v1/billing/test-provider/events` representa o provedor de teste e exige HMAC-SHA256 do corpo bruto em `x-fio-test-signature`, com segredo fora do banco e fora do cliente. Não há bypass quando o segredo não está configurado.
- O evento `checkout.completed` é persistido com digest do payload antes do efeito, na mesma transação da conclusão. `provider_event_id` é único; repetição idêntica reconcilia, e mesmo evento com payload diferente é conflito.
- A confirmação valida sessão, valor e moeda contra a intenção imutável. Checkout expirado/cancelado não concede acesso. Período e conclusão são atômicos; `provider_subscription_id` é único para impede duplicidade mesmo com entrega nova.
- Um lock consultivo comum por espaço serializa checkout, ativação trial e confirmação. Enquanto upgrade/conversão não existir, período vigente bloqueia novo checkout, checkout aberto bloqueia trial e confirmação não sobrepõe outro período. Isso é limitação explícita, não uma regra comercial desejada.
- Trial continua sem renovação. A primeira assinatura criada nesta fatia pressupõe espaço sem período vigente; upgrade/downgrade/cancelamento/portal ficam para fatias seguintes.

## Consequências e reversão

Migração aditiva cria índice de roteamento, eventos e unicidade de assinatura. Para reverter, preservar eventos/períodos para auditoria e marcar sessões futuras como canceladas/expiradas; nunca apagar confirmação nem repetir efeito externo. Um provedor real precisa usar assinatura/verificação equivalente e reconciliação operacional para pagamentos confirmados em estados incompatíveis.
