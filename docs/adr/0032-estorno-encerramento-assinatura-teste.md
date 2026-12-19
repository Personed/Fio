# ADR 0032 — Estorno e encerramento terminal de assinatura em modo teste

## Estado

Aceito para o piloto em modo teste, na sincronização comercial de F32. A política completa de acesso, reativação e fim de vigência pertence a F34.

## Contexto

F32 exige representar estorno e encerramento sem cobrança duplicada nem saldo retroativo. A assinatura já tinha renovação, falha/recuperação, cancelamento e reconciliação, mas não havia trilha de ajustes financeiros nem estado terminal.

## Decisão

- `subscription.refunded` exige esquema v2, `environment=test`, assinatura HMAC, vínculo da assinatura, `provider_refund_id`, valor positivo, moeda, início do período e motivo curto.
- O valor pago autoritativo do período é derivado do evento comercial processado que criou o período: o payload da renovação ou os termos do checkout inicial. Não se usa o valor atual da assinatura, porque upgrade/downgrade pode alterá-lo depois.
- Estornos são ajustes positivos e imutáveis em `billing_payment_adjustments`. O acumulado por período não pode exceder o valor comprovadamente pago. Um mesmo `provider_refund_id` produz no máximo um efeito; redelivery com os mesmos termos reconcilia e divergência é conflito auditado.
- Registrar estorno não cria crédito, lançamento de uso, saldo negativo, período, renovação ou reescrita de período/custeio. A compensação financeira real permanece fora do piloto.
- `subscription.closed` representa encerramento terminal informado pelo provedor e usa `effective_date`, não o início de um período de cobrança. A data efetiva precisa estar dentro do intervalo coberto pelos períodos confirmados da assinatura. O encerramento é único por assinatura, fica em `billing_subscription_closures`, preserva cancelamento/auditoria anteriores e não reescreve períodos, custos ou ajustes.
- `closed` é terminal: active/past_due/cancelled podem fechar, mas nada reabre. Renovação e falha posterior são rejeitadas; novo cancelamento retorna conflito explícito.
- A conta do assinante e o portal de teste exibem encerramento e ajustes relevantes, sem botão de cancelamento após o estado terminal.
- Mudanças de plano agendadas, retirada de acesso pago, retirada de prévias, retenção e reativação com consentimento ainda não são aplicadas nesta fatia; pertencem à política completa de F34.

## Consequências

A trilha comercial passa a distinguir pagamento revertido de consumo interno. O produto evita a falsa aparência de que estorno devolve franquia já consumida. A falta de enforcement de acesso no encerramento é uma limitação declarada, não uma correção silenciosa.

## Reversão

Remover os tipos de evento, tabelas e transição `closed` antes do uso real. Como a migração é aditiva e os registros são auditoria, bancos de homologação podem ser descartados ou acesso às tabelas revogado sem reescrever períodos existentes.
