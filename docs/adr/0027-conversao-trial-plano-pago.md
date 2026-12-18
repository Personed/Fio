# ADR 0027 · Conversão de avaliação para plano pago sem sobreposição

Data: 2026-12-18
Estado: aceito em modo de teste

## Contexto

A avaliação controlada cria um período `trialing` com contrato imutável e franquia própria. Antes desta fatia, qualquer período vigente bloqueava checkout, impedindo a conversão de trial em Solo/Pro. Iniciar o período pago imediatamente sobreporia duas franquias vigentes e tornaria ambígua a atribuição de consumo; encerrar a avaliação retroativamente reescreveria o contrato já concedido.

## Decisão

1. Permitir checkout Solo/Pro durante uma avaliação `trialing` vigente somente quando ainda não existir assinatura de cobrança ativa ou pendente. O checkout copia, de forma imutável, a identidade lógica da avaliação e a data final copiada no momento da intenção.
2. A cobrança de teste continua sendo confirmada exclusivamente por webhook HMAC. O retorno do navegador não concede acesso nem altera a avaliação.
3. Se a avaliação ainda estiver vigente na confirmação, o primeiro período pago começa exatamente no fim dela. Se ela já tiver terminado antes da confirmação, o período pago começa na data da confirmação. Não há prorrateio, desconto, sobreposição de franquias nem reescrita do período trial.
4. A assinatura de cobrança passa a existir quando o pagamento de teste é confirmado, mesmo que o primeiro período pago seja futuro. Enquanto isso, a avaliação continua sendo o único período vigente até sua data final.
5. Uma avaliação convertida não pode gerar duas conversões concluídas ou em andamento. Checkout expirado pode ser substituído por nova intenção; checkout concluído não pode. O banco também admite no máximo uma assinatura `active`/`past_due` por espaço.
6. O banco impede sobreposição de períodos que ainda representam acesso (`trialing`, `active`, `read_only`, `suspended`) no mesmo espaço. Períodos adjacentes são permitidos; `cancelled` e `expired` não bloqueiam novos ciclos.
7. A interface mostra, antes de criar o checkout, que o primeiro período pago começa no fim da avaliação — ou na confirmação se ela já tiver terminado — e que não há sobreposição nem cobrança proporcional.

## Alternativas consideradas

- **Converter imediatamente e apagar/encerrar a avaliação:** rejeitado porque reescreveria uma concessão imutável e poderia criar sobreposição de franquias.
- **Cobrar proporcionalmente pelos dias restantes:** rejeitado nesta fatia porque o provedor de teste não possui cálculo financeiro real e prorrateio exigiria reconciliação fiscal/externa ainda ausente.
- **Iniciar o plano pago só por rotina posterior:** rejeitado porque criaria uma janela sem contrato confirmado e dependeria de trabalhador adicional; a data já pode ser materializada transacionalmente como período futuro.
- **Permitir vários checkouts de conversão:** rejeitado porque duplicaria assinatura e franquia futura.

## Consequências

A conta pode mostrar avaliação vigente e assinatura ativa ao mesmo tempo sem ambiguidade operacional: o contrato vigente continua sendo escolhido por data em `usage_periods`, e o período pago futuro aparece como início agendado. Reservas já despachadas liquidam no período trial original; trabalho novo após a virada usa o contrato pago.

Cancelamento antes do início pago não remove o período já comprado; ele impede renovações futuras, preservando a data final auditada. Mudança programada de plano continua valendo somente para o próximo ciclo pago confirmado.

## Limites desta fatia

- Somente provedor `test-local`, Solo/Pro mensais e conversão de avaliação trial.
- Não há cupom, desconto, imposto, prorrateio, downgrade para trial, reembolso nem provedor externo real.
- A conversão não altera retroativamente consumo, retenção, projetos ou integrações escolhidos durante a avaliação; excessos continuam sujeitos às franquias explícitas quando o plano pago virar vigente.
- Não há rotina de aviso de fim de avaliação nesta fatia.

## Reversão

A migração é aditiva. Para desativar a operação, voltar a bloquear checkout quando houver avaliação vigente e remover a UI de conversão. Não apagar períodos pagos já confirmados nem reescrever contratos. Se uma conversão indevida for descoberta, cancelar renovações e registrar ajuste auditado; nunca editar períodos ou checkout retroativamente.
