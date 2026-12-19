# ADR 0035 — Fim de vigência e acesso pago da assinatura

## Estado

Aceito para o piloto em modo teste, como primeira política operacional de F34.

## Contexto

F32 já representa cancelamento, atraso, recuperação, estorno e encerramento, mas representação financeira não é suficiente: a franquia vigente também controla novas despesas. Sem uma política explícita, um encerramento com data efetiva poderia continuar permitindo execução paga até o fim do período histórico, e a interface poderia mostrar como atual um período que não deve mais conceder franquia.

## Decisão

- Cancelamento normal preserva o acesso pago já confirmado até `cancel_effective_date`; não há renovação depois do cancelamento.
- Atraso de pagamento não remove retroativamente o período já confirmado. Ele impede a concessão de um novo período até que uma renovação contígua confirmada recupere a assinatura.
- Estorno é trilha financeira de ajuste. Isoladamente, ele não altera franquia, consumo ou vigência; cancelamento/encerramento comunicados pelo provedor é que governam o acesso.
- Encerramento é terminal para novos efeitos comerciais assim que registrado. O acesso pago vigente termina em `effective_date`: antes dessa data o período já confirmado continua utilizável; nessa data ou depois dela `current_plan_access` deixa de considerar os períodos da assinatura encerrada.
- O fim de vigência não apaga projetos, integrações, objetivos, períodos, custos ou trilhas. A leitura e a retirada de itens da franquia continuam disponíveis; inclusão de novos projetos fica com limite zero e novas reservas/execuções pagas são recusadas com `plan_not_entitled`.
- A verificação usa `fio_billing_closure_active` como predicado central compartilhado pelo enforcement e pela projeção da conta. A função é `SECURITY INVOKER` e tem execução restrita ao papel da aplicação; histórico e projeções de custo continuam lendo os períodos confirmados sem reescrevê-los.

## Consequências

A data efetiva passa a ter efeito operacional real sem mutar o histórico financeiro. Um encerramento futuro não interrompe antes da data; um encerramento na data corrente interrompe novas despesas imediatamente. Como o predicado depende de `CURRENT_DATE`, não há job de transição nem processo permanente por assinante.

Esta fatia ainda não implementa retirada dedicada de acesso a prévias, retenção automatizada por classe de dado nem fluxo de reativação com novo consentimento. Esses itens permanecem em F34.

## Reversão

Remover o predicado reintroduziria concessão após a data efetiva e não é recomendado. A reversão segura de uma implantação equivocada é restaurar a versão anterior do serviço; os registros de encerramento permanecem imutáveis e continuam auditáveis.
