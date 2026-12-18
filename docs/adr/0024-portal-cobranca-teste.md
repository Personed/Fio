# ADR 0024: portal de cobrança em modo teste vinculado ao cliente

## Contexto

O assinante precisa de um portal para consultar períodos e cancelar renovação. Um portal criado para um cliente não pode administrar assinatura de outro cliente nem aceitar espaço/cliente forjado pelo navegador. Como o provedor ainda é `test-local`, o portal também precisa deixar explícita sua natureza de teste e não armazenar cartão.

## Decisão

- O dono cria sessões curtas por `POST /v1/account/billing-portal-session`. Cada sessão recebe identificador do provedor de teste, expiração de 20 minutos e token aleatório de 256 bits retornado uma única vez.
- O banco guarda apenas SHA-256 do token em `billing_portal_token_index`, índice de roteamento sem RLS que contém somente digest, UUIDs e expiração. Os dados comerciais ficam em `billing_portal_sessions` com RLS forçada.
- O portal público usa somente o token como capacidade. A API ignora qualquer espaço, cliente ou assinatura enviado pelo navegador e resolve o cliente exclusivamente pelo índice persistido. O token expira, pode ser revogado pelo dono e nunca é gravado em claro.
- O portal mostra plano, valor, estado e períodos do cliente vinculado. Cancelamento usa a mesma rotina transacional da conta, com motivo `portal_user_requested_test_mode`, operador criador da sessão, lock comercial e idempotência. Períodos pagos continuam preservados.
- Sessões são imutáveis para o papel da aplicação, exceto transição controlada de revogação. O índice de token não aceita atualização nem exclusão pelo papel da aplicação.

## Consequências e reversão

A migração é aditiva. Links de portal são credenciais de curta duração e não devem aparecer em logs/evidências; a UI os expõe somente ao dono autenticado. Para revogar antes da expiração, usar a ação da Conta; não há reescrita de histórico. Provedor externo, reembolso, alteração de plano e conciliação financeira continuam pendentes.
