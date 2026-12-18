# ADR 0016: franquia operacional de mensagens por plano

## Contexto

`message_units` existia no catálogo, mas o envio autorizado em modo teste media apenas saldo de créditos e disponibilidade genérica da ferramenta. Isso permitia contornar pela API duas restrições comerciais: o trial não incluir envio e os planos terem quantidade finita de mensagens por período. Tentativas de transporte não podem virar novas mensagens, e rascunhos recusados não podem consumir franquia.

## Decisão

- A preparação de envio exige período vigente `trialing`/`active` e ferramenta incluída no contrato. No piloto, o sufixo `.test` no catálogo autoriza somente a operação em ambiente de teste; a chave operacional do registro permanece `message.send`.
- A aprovação reverifica plano e ferramenta imediatamente antes do efeito. Uma mudança de período, contrato ou franquia invalida a autorização em vez de restaurar direito antigo.
- `message_units` conta intenções duráveis de mensagem autorizadas na caixa de saída durante o período contratado, identificadas por `message_unit_key`. Rascunho pendente, recusa, cancelamento, repetição idempotente, reexecução de transporte e recibo de leitura não são novas mensagens.
- O servidor bloqueia o período vigente na transação antes de contar e inserir a intenção; aprovações simultâneas não podem ultrapassar a franquia. Quando esgotada, a decisão permanece pendente, a reserva financeira não vira consumo e a resposta é `plan_message_quota_exceeded`.
- Não há excedente automático, recarga silenciosa ou promoção de plano. Mensagens externas reais continuam fora do piloto até adaptador autorizado.

## Consequências e reversão

Migração aditiva: `outbox_messages.message_unit_key` é preenchido nas novas autorizações e backfill apenas para intenções já criadas pelo fluxo de decisão. A franquia fica estrita também para dados existentes; isso pode bloquear envios antes permitidos indevidamente. Reverter exige preservar outbox/eventos e desligar apenas novas autorizações, nunca apagar mensagens já persistidas nem repetir efeitos externos.
