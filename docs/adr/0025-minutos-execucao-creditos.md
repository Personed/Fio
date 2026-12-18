# ADR 0025: converter minutos de microVM em créditos sem segundo saldo

## Estado

Aceito em modo teste na fatia F30/R21.

## Contexto

O catálogo já declarava `execution_minutes`, `included_units` e uma conversão versionada, mas a execução real em Firecracker não era medida nem cobrada. Criar um medidor separado de minutos faria o mesmo serviço consumir dois saldos, contrariando o contrato comercial. Ao mesmo tempo, fila, repouso e espera por webhook não podem ser cobrados como execução.

## Decisão

1. Medir no plano de controle a duração real da microVM descartável do agente, do início da criação até a destruição/recebimento do resultado. Esse medidor exclui tempo em fila, repouso e espera externa.
2. Copiar na intenção durável da inferência a conversão imutável do contrato vigente: créditos por minuto, arredondamento `per_operation_ceiling`, teto de runtime e teto de execução. Mudanças futuras de catálogo não reescrevem a operação já autorizada.
3. Somar o teto de execução ao pior caso da reserva antes de enfileirar. Se a conversão for desconhecida, inválida ou estiver ausente, a operação é recusada antes de reservar.
4. Liquidar uma única entrada no ledger contendo custo do modelo e créditos de execução. Não existe débito separado de minutos para a mesma operação. Se a medição real exceder o teto reservado por causa de infraestrutura, o débito da franquia permanece limitado ao teto da reserva.
5. Persistir `model_cost_amount`, `execution_ms`, `execution_credit_amount` e a conversão aplicada na invocação para auditoria, com trigger impedindo reescrita depois de preenchidos. O motivo do ledger mostra separadamente quanto veio do modelo e quanto veio da execução.
6. A interface apresenta a fórmula visível: créditos por minuto iniciado de microVM, arredondados uma vez por operação; minutos equivalentes são a mesma franquia, não outro saldo.

## Alternativas consideradas

- **Medidor separado de minutos.** Rejeitado porque cobraria duas vezes ou exigiria compensações frágeis.
- **Cobrar somente tokens do modelo.** Rejeitado porque ignora o custo de CPU/memória das microVMs e não implementa o requisito.
- **Cobrar tempo de fila/espera.** Rejeitado porque não é execução e criaria cobrança dependente de congestionamento da plataforma.
- **Usar a conversão vigente no momento da liquidação.** Rejeitado porque alteraria retroativamente uma operação autorizada sob outro contrato.

## Medições e verificação esperada

`./scripts/test_model_invocation_api.sh` comprova pior caso de 5 créditos na configuração sintética (4 de modelo + 1 de execução), payload/invocação com conversão versionada e recusa sem efeito quando o contrato tem esquema de conversão desconhecido.

`./scripts/test_model_invocation_kvm.sh` comprova em KVM real que uma execução bem-sucedida grava `execution_ms > 0`, um crédito de execução na tarifa sintética, um único débito combinado de 2 créditos e nenhuma cobrança em autorização expirada ou ausência de KVM.

## Limite desta fatia

A medição vale para a microVM de inferência do agente, que já possui intenção durável, reserva e liquidação. Execuções duráveis de projeto ainda não estão ligadas a esse medidor comercial e continuam como lacuna de F30/F24; esta fatia não declara o requisito completo para todo trabalho de projeto.

## Reversão

Manter a migração aditiva e as colunas históricas. Para reverter o comportamento, remover a soma de execução na reserva/liquidação e a exibição da fórmula em nova revisão. Isso deixaria o requisito sem enforcement e exigiria revisão comercial explícita; não apagar nem recalcular lançamentos já liquidados.
