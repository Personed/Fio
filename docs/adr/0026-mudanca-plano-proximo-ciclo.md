# ADR 0026 · Mudança de plano somente no próximo ciclo

Data: 2026-12-18
Estado: aceito em modo de teste

## Contexto

F30/F31 exigem upgrade/downgrade controlados sem concessão por parâmetro do cliente, sem prorrateio implícito e sem remover projetos ou integrações excedentes automaticamente. A assinatura recorrente já possui termos imutáveis e a renovação já é uma transação comercial auditada. Alterar diretamente `billing_subscriptions` apagaria os termos aceitos; criar um checkout paralelo concederia acesso fora do ciclo e dificultaria reconciliação.

## Decisão

1. Registrar a intenção em `billing_subscription_plan_changes` antes de qualquer efeito. A linha copia plano, versão de catálogo, preço, moeda, periodicidade, assinatura, cliente, ciclo efetivo e operador. Há no máximo uma mudança `scheduled` por assinatura e idempotência por chave do espaço.
2. Somente o dono autenticado com CSRF pode agendar ou cancelar. O destino é escolhido no servidor entre Solo/Pro ativos com preço de teste vigente; o cliente não envia valor, versão, data nem força concessão imediata.
3. A mudança entra somente no próximo período contíguo confirmado por webhook HMAC. Não há prorrateio nem cobrança local. Evento com valor antigo é rejeitado e auditado; o período não é criado.
4. Para downgrade, a inclusão atual de projetos/integrações precisa caber no teto de destino antes do agendamento. Enquanto a mudança estiver agendada, o teto efetivo de novas inclusões é o menor entre o plano atual e o destino. Nada é promovido, removido ou escolhido automaticamente.
5. Na renovação válida, a transação serializa a franquia de projetos/integrações, revalida a seleção, marca a mudança como `applied`, altera os termos da assinatura e cria o período com a cópia imutável do contrato alvo. A alteração dos termos da assinatura só é permitida pelo gatilho quando existe mudança aplicada correspondente.
6. O dono pode cancelar uma mudança ainda `scheduled`. Cancelamento da assinatura também cancela a mudança pendente com motivo auditado. Linhas `cancelled` ou `applied` são terminais.
7. A interface mostra preço de teste, data efetiva e ausência de prorrateio antes da confirmação, exige confirmação explícita, permite desistir sem efeito e permite cancelar a agenda antes da renovação.

## Alternativas consideradas

- **Upgrade imediato com prorrateio local:** rejeitado porque o provedor de teste não possui cálculo financeiro real e criaria concessão fora do evento autenticado.
- **Nova assinatura/checkout para cada mudança:** rejeitado porque duplicaria identidade comercial e misturaria aquisição inicial com alteração de ciclo.
- **Rebaixar excedentes automaticamente:** rejeitado porque violaria a escolha explícita de projetos/integrações e poderia pausar trabalho sem decisão do responsável.
- **Permitir alteração livre dos termos da assinatura:** rejeitado. A trilha auditável é a mudança aplicada; contratos por período permanecem imutáveis.

## Consequências

A renovação passa a esperar o preço do plano de destino quando houver agenda para aquele ciclo. Uma falha de pagamento também é reconciliada com esse preço, mas não aplica a mudança nem cria período. A recuperação contígua aplica a mudança uma única vez.

Como a franquia futura passa a limitar inclusões assim que a agenda existe, a seleção não deveria exceder o destino no caminho autorizado. Se a seleção for alterada por um caminho legado e exceder o destino, a renovação é rejeitada como `plan_change_selection_required` e auditada para reconciliação manual em vez de pausar itens automaticamente. Isso é deliberadamente conservador no modo de teste.

## Limites desta fatia

- Somente Solo/Pro mensais do provedor `test-local`; trial e provedor externo real não são convertidos nesta fatia.
- Não há prorrateio, crédito financeiro, reembolso, imposto, conciliação de fatura externa nem upgrade imediato.
- Mudança de versão dentro do mesmo plano ainda não é oferecida como operação separada.
- O portal público de cobrança não agenda mudança de plano nesta fatia.

## Reversão

A migração é aditiva. Para desativar a operação, remover as rotas e deixar de criar novas linhas; linhas `scheduled` podem ser canceladas com motivo auditado. Não apagar nem reescrever linhas `applied`, períodos ou contratos já criados. Se necessário, uma nova mudança futura é o caminho de correção comercial, nunca edição retroativa.
