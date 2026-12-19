# ADR 0037 — Consentimento de reativação comercial e períodos preservados

## Status

Aceito em modo teste para a fatia atual de F34. Não fecha F34 nem substitui confirmação de um provedor externo real.

## Contexto

Cancelamento irreversível e encerramento são estados terminais da assinatura anterior. Ainda assim, o espaço preservado pode voltar comercialmente por uma nova autorização. Antes desta decisão, um checkout novo podia ser iniciado sem uma confirmação específica de reativação.

O encerramento pode ocorrer no mesmo dia em que um período confirmado começa. A franquia histórica precisa permanecer preservada sem reescrita, mas não pode impedir a franquia da nova assinatura. A chave antiga de `usage_periods` usava apenas `(workspace_id, period_start)` e `cost_reservations`/`usage_entries` herdavam essa ambiguidade. Com duas assinaturas começando na mesma data, reservas e lançamentos poderiam ser atribuídos à assinatura errada.

## Decisão

1. Registrar consentimento em `billing_reactivation_consents`, vinculado à assinatura anterior e ao dono que confirmou, com versão textual fixa, origem `account_owner_confirmation`, validade de 30 minutos e consumo único.
2. Exigir confirmação explícita (`confirmed=true`). Repetir a revalidação dentro da validade reconcilia o mesmo consentimento.
3. Recusar consentimento quando já existe assinatura viva. Se o cancelamento ainda puder ser revertido antes da data efetiva, exigir a reversão em vez de uma nova autorização. Encerramento com vigência futura preserva o acesso já pago e ainda não habilita reativação.
4. Consumir o consentimento atomicamente na criação persistida do primeiro checkout posterior. Se a transação de criação falhar, checkout e consumo são revertidos juntos. Depois de persistido, expiração ou falha de confirmação desse checkout não devolve o consentimento; uma nova tentativa exige novo consentimento.
5. Criar somente uma assinatura nova após confirmação auditada do checkout. A assinatura cancelada/encerrada não é reaberta e seus eventos, períodos, contratos, ajustes e histórico não são reescritos.
6. Períodos cuja assinatura está encerrada de forma efetiva não bloqueiam ocupação, sobreposição ou concessão da nova assinatura; continuam preservados como histórico. Cancelamentos ainda dentro da vigência paga continuam bloqueando até a data efetiva.
7. Mudar a identidade comercial do período para `(workspace_id, period_start, provider_subscription_id)`. Reservas, lançamentos e envios que consomem franquia passam a carregar `provider_subscription_id`, preenchido na migração e exigido nas novas escritas. Preenchimento automático por data é apenas compatibilidade para dados antigos/inserts sintéticos sem sobreposição; período ambíguo falha fechado.

## Alternativas consideradas

- Reabrir o registro anterior: rejeitada porque apaga a terminalidade auditada e confunde reversão com nova autorização.
- Consentimento implícito ao clicar em checkout: rejeitada porque não separa a ciência da consequência comercial da ação de cobrança.
- Reescrever ou encurtar períodos antigos: rejeitada porque viola a preservação histórica exigida.
- Começar a nova franquia no dia seguinte para evitar colisão: rejeitada porque cria lacuna artificial e diverge da confirmação de pagamento.
- Manter `(workspace_id, period_start)` como identidade: rejeitada porque torna custos ambíguos exatamente no caso de reativação no mesmo dia.

## Consequências

- Migrações existentes precisam preencher `provider_subscription_id` em reservas e lançamentos antes da nova chave; dados inconsistentes impedem a migração em vez de serem corrigidos retroativamente.
- Consultas e liquidações de custo, assim como a contagem de mensagens da franquia, passam a usar a assinatura comercial exata. Isso é necessário para qualquer sobreposição histórica, não apenas para reativação.
- Um consentimento consumido por checkout persistido que depois expira ou não é confirmado não volta a ficar disponível. A interface informa uso único; uma nova autorização exige nova confirmação.
- A validação usa somente o provedor `test-local`. Não há confirmação real externa, retenção automatizada por classe, retirada de prévias, separação final de exclusão nem relógio formal de teste nesta fatia.

## Reversão

A tabela de consentimentos é aditiva e pode deixar de ser usada sem perda auditável. A migração da chave de períodos não deve ser revertida depois que existirem períodos preservados com a mesma data. A reversão operacional é bloquear novos consentimentos/checkouts; não remover trilhas nem reescrever períodos.
