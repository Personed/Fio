# ADR 0034 — Deduplicação por efeito de fatura em modo teste

## Estado

Aceito para o piloto em modo teste, na sincronização comercial de F32.

## Contexto

O identificador do evento deduplica apenas o transporte. O provedor pode enviar dois eventos diferentes para a mesma cobrança de um período. Além disso, upgrade, downgrade, cancelamento ou encerramento podem mudar o estado atual depois que a cobrança já foi confirmada. Usar o preço atual da assinatura para validar uma fatura antiga produz rejeição falsa; usar o estado atual para reprocessá-la pode reabrir acesso indevidamente.

## Decisão

- No piloto, o efeito de fatura é identificado por `(provider_subscription_id, period_start)`. O identificador explícito de fatura será incorporado quando o provedor real exigir/fornecer esse campo em esquema versionado.
- Se já existe período confirmado para esse efeito, a renovação é deduplicada antes da validação de estado atual. Ela não altera assinatura, período, custo ou saldo, inclusive quando a assinatura está cancelada ou encerrada.
- O valor autoritativo da cobrança existente deriva do evento `subscription.renewed` processado que criou o período ou, no primeiro período, dos termos do checkout confirmado. A moeda autoritativa é a do período imutável.
- Evento divergente para o mesmo efeito é conflito auditado, não uma segunda concessão. Ausência de evidência do pagamento original também é falha fechada.
- Se o período não existe, a validação atual continua obrigatória: assinatura cancelada/encerrada rejeita a nova fatura; assinatura ativa ou em atraso exige valor e moeda atuais e contiguidade antes de criar efeito.

## Consequências

A deduplicação passa a ser financeira, não apenas de transporte. Uma reentrega posterior a upgrade ou cancelamento reconcilia sem reabrir acesso. A ausência de um identificador real de fatura é uma limitação do contrato de teste: o par assinatura/período é suficiente no piloto porque os períodos são contíguos e únicos por assinatura.

## Reversão

Remover a validação histórica e voltar a comparar com o preço atual reintroduziria rejeição falsa e não é recomendado. Para estender o contrato, criar nova versão de esquema com identificador de fatura explícito e migrar a chave de efeito sem reescrever períodos já confirmados.
