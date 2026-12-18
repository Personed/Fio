# ADR 0031 — Conciliação agendada de cobrança em modo teste

## Estado

Implementado para o provedor interno `test-local`. Não há conciliação com API externa real, correção automática de saldo, estorno nem encerramento formal nesta fatia.

## Contexto

Webhooks comerciais são processados de forma síncrona depois de persistir o evento autenticado. Uma queda entre persistência e efeito pode deixar um evento sem `processed_at` e sem `processing_error`. Também é possível que uma falha antiga chegue depois da renovação correspondente ou que uma inconsistência operacional deixe um evento processado sem o efeito comercial esperado. Reprocessar automaticamente qualquer divergência seria perigoso: poderia conceder período ou saldo em duplicidade.

## Decisão

- Criar `billing_reconciliation_runs` como trilha imutável por espaço, com achados versionados, quantidade de itens que exigem revisão e vínculo do job executado.
- Ao criar checkout, enfileirar na mesma transação a primeira intenção `billing_reconciliation` para depois da expiração do checkout. A intenção usa a fila durável existente, com chave de deduplicação, lease, tentativas e contexto de espaço.
- Antes de executar cada conciliação, agendar a próxima em seis horas. Assim a continuidade sobrevive a reinício e permanece mesmo quando a execução atual falha; não há processo nem conexão permanente por assinante.
- A conciliação somente compara fatos já persistidos: eventos, vínculos de checkout, assinaturas e períodos. Ela não chama o provedor, não altera assinatura, não cria período, não concede saldo e não estorna cobrança.
- Um mesmo job pode produzir no máximo uma linha de conciliação; repetição após lease/crash é reconciliada pela unicidade do vínculo, sem duplicar achado auditado.
- A chave da próxima agenda inclui o job predecessor — ou o checkout na primeira agenda — para que duas conciliações executadas no mesmo segundo não colidam; repetição do mesmo predecessor continua deduplicada.
- Classificar como `critical` ou `review` evento autenticado parado sem erro, evento processado sem vínculo/efeito, período comercial sem evento correspondente e assinatura ativa além do fim sem evento reconciliado. Esses achados mudam o estado da execução para `attention_required` e ficam isolados para revisão sem efeito comercial.
- Classificar como `info` uma falha de pagamento antiga/invertida quando a renovação do mesmo período já foi processada e a falha ficou rejeitada sem efeito. Informação operacional não torna a execução inconsistente.
- Expor ao dono do espaço somente a última execução e o próximo horário agregado por `/v1/account/billing-reconciliation`. Os achados não incluem payload, segredo, cartão, destinatário ou conteúdo comercial sensível.

## Consequências

A reinicialização do serviço não perde a agenda porque ela está na fila durável. Uma execução inconsistente não corrige nem mascara a divergência; ela deixa evidência operacional sem conceder saldo extra. A cobertura é estrutural e limitada ao provedor de teste: eventos ausentes antes de qualquer checkout, dados externos nunca enviados ao Fio, estorno, encerramento e comparação com a API real do provedor continuam pendentes.
