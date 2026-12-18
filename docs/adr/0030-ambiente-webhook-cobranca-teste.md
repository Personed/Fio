# ADR 0030 · Ambiente em webhooks de cobrança de teste

Data: 2026-12-18
Estado: aceito em modo de teste

## Contexto

F32 exige validar assinatura, corpo original, ambiente e vínculo do cliente antes de conceder acesso. Os webhooks locais já validam HMAC do corpo bruto, esquema e vínculo por sessão/assinatura, mas não carregam uma declaração explícita de ambiente. Um evento de produção ou de outro ambiente com a mesma chave de teste não pode ser tratado como autoridade comercial.

## Decisão

1. Os esquemas dos eventos `checkout.completed`, `subscription.renewed` e `subscription.payment_failed` passam para `v2` e exigem `environment` textual não vazio.
2. O provedor `test-local` aceita somente `environment: "test"`. Outro ambiente é rejeitado com `billing_environment_mismatch`, sem concessão de período, assinatura ou saldo.
3. O evento autenticado e vinculado ao cliente continua persistido antes do efeito; a divergência de ambiente fica com `processing_error` para reconciliação. Repetir o mesmo `event_id` com payload diferente continua conflito.
4. Eventos sem `environment`, com esquema antigo ou sem vínculo conhecido continuam rejeitados antes do processamento comercial. Não há fallback nem inferência por host, segredo ou horário.
5. Esta fatia não implementa reconciliação agendada, estorno, encerramento formal nem provedor externo real; esses itens permanecem em F32/F35.

## Alternativas consideradas

- **Inferir o ambiente pelo segredo HMAC:** rejeitado porque o mesmo segredo pode ser reutilizado por erro operacional e não representa a intenção do emissor.
- **Aceitar e apenas auditar ambiente divergente:** rejeitado porque concessão comercial exige falha fechada antes do efeito.
- **Manter `v1` com campo opcional:** rejeitado porque opcionalidade permitiria omitir uma propriedade obrigatória de segurança.
- **Apagar evento divergente:** rejeitado porque reconciliação precisa da trilha autenticada da tentativa.

## Consequências

Toda automação de teste precisa declarar explicitamente o ambiente. Eventos legados `v1` deixam de ser aceitos; como o provedor é apenas local de teste e ainda não há produção, a quebra é controlada. O payload completo e o ambiente observado ficam disponíveis para reconciliação futura.

## Reversão

Aceitar novamente os esquemas `v1` e remover a validação de `environment`. A coluna aditiva pode permanecer sem efeito comercial; nenhum período ou cobrança precisa ser desfeito porque eventos divergentes não produzem efeito.
