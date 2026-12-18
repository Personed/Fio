# ADR 0019: checkout idempotente em provedor de teste

## Contexto

F31 exige comparar preço, associar cobrança e gerar checkout sem cartão. Também proíbe concessão antes de confirmação, duplicidade de checkout e acesso ao portal de outro cliente. Nesta fatia não há provedor externo autorizado.

## Decisão

- `billing_test_prices` é tabela do servidor com hipóteses de preço em modo teste. O papel `fio_app` só lê; cliente nunca envia valor, moeda, provedor ou concessão.
- `checkout_sessions` persiste intenção antes do efeito com chave idempotente por espaço, cliente de cobrança, plano/versão, valor, moeda, validade e estado. Termos comerciais da sessão são imutáveis por trigger; apenas estado e `updated_at` mudam.
- A criação exige dono, CSRF, cliente associado, plano Solo/Pro com versão ativa e preço ativo. Um advisory lock serializa a admissão. Repetição com mesmo payload reconcilia; mesma chave com outro plano é conflito. Só uma sessão `created`/`returned` fica aberta por espaço.
- O retorno em modo teste é uma simulação explícita dentro da conta autenticada: muda `created` para `returned`, exibe processamento e não cria período, concessão, cobrança nem cartão. Sessões vencidas não aceitam retorno e permitem nova intenção.
- A comparação mostra preço de teste antes da contratação. O fluxo é claramente identificado como teste; webhook externo, conclusão, portal, cancelamento e conciliação ficam para fatias seguintes.

## Consequências e reversão

Migração aditiva. Para reverter, expirar/cancelar sessões abertas e preservar linhas para auditoria; não apagar histórico nem reescrever termos imutáveis. Um provedor real deve substituir o retorno simulado por evento autenticado, nunca por confiança no cliente.
