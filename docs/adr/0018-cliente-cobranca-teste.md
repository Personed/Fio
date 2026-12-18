# ADR 0018: cliente de cobrança em modo teste

## Contexto

Checkout e portal exigem uma identidade comercial estável do espaço antes de qualquer cobrança. Essa identidade não pode ser criada por parâmetro arbitrário do cliente, duplicada por cliques concorrentes nem associada a cartão armazenado pelo Fio.

## Decisão

- `billing_customers` guarda no máximo um cliente `test-local` por espaço e por identificador do provedor, com RLS forçada e unicidade nos dois lados.
- `POST /v1/account/billing-customer` exige sessão, CSRF e dono do espaço. A operação é reconciliada pela unicidade: repetição retorna o mesmo cliente sem novo efeito.
- O identificador é de teste e não representa cobrança real, assinatura ativa ou método de pagamento. O Fio não armazena cartão.
- O menu Conta mostra a associação real e permite criá-la quando ausente; checkout, retorno, webhook, portal e concessão continuam indisponíveis nesta fatia.

## Consequências e reversão

Migração aditiva. Reverter exige preservar a linha já associada para auditoria e desligar novas ações, não apagar histórico nem repetir criação no provedor futuro.
