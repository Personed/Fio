# ADR 0023: falha de pagamento e recuperação de assinatura em modo teste

## Contexto

Uma assinatura recorrente pode falhar na cobrança de renovação. A falha não pode apagar períodos já confirmados, conceder novo período, cobrar novamente por repetição de evento nem reativar a assinatura por redelivery antigo de uma renovação já superada.

## Decisão

- `subscription.payment_failed` é evento HMAC separado, com valor, moeda e `period_start`. Ele vale apenas quando corresponde ao próximo período contíguo da assinatura e ainda não existe período confirmado para essa data.
- A primeira falha válida move `active → past_due` sem criar período. Eventos distintos repetidos para o mesmo período ficam processados sem novo efeito. Repetição exata de evento já processado retorna o estado corrente sem mutação; repetição de evento rejeitado permanece rejeitada.
- Divergência de valor/moeda, data não contígua, assinatura cancelada ou período já confirmado geram evento autenticado com `processing_error`, sem efeito comercial.
- `subscription.renewed` em assinatura `past_due` é a recuperação: só reativa quando cria o período contíguo que faltava. Redelivery de renovação antiga já existente não reativa uma falha posterior.
- Períodos já pagos continuam válidos até o fim. A interface informa pagamento pendente e que nenhum novo período foi concedido.

## Consequências e reversão

A migração apenas amplia o domínio de eventos aceitos; as transições de estado já eram controladas. Não há reembolso, cobrança real, tentativa automática, dunning ou portal externo nesta fatia. Para corrigir erro operacional, reconciliar pelo provedor e enviar evento autêntico de renovação/falha; não reescrever períodos nem termos.
