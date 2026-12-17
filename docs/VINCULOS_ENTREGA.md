# Vínculos versionados da entrega

F48 representa o pedido como parte da revisão do objetivo. Uma entrega pode ter cliente opcional, contato autorizado, texto colado, resultado esperado, fontes versionadas e vínculos por critério a issues ou PRs. Objetivos internos continuam possíveis sem cliente e sem contato.

## Modelo persistido

- `goal_revisions.request_text`, `expected_outcome` e `request_origin` guardam o pedido e o resultado combinado naquela revisão.
- `goal_clients` liga clientes por revisão, com no máximo um papel `primary`; `recipient_id` é opcional e precisa pertencer ao mesmo cliente por chave composta.
- `goal_revision_sources` registra chave, tipo, versão, origem, digest opcional e metadados da fonte escolhida.
- `goal_criterion_links` liga cada critério a `issue:N` ou `pull_request:N`, com papel (`coverage`, `evidence`, `reference`) e SHA opcional da versão observada.

Todas as tabelas novas usam `workspace_id`, RLS forçada e chaves compostas. A API valida existência no espaço antes de gravar; a integridade de contato também é garantida no banco. Um mesmo PR pode ser ligado a critérios de entregas diferentes sem copiar dados pessoais.

## Contrato operacional

- Criar ou editar uma entrega é uma única transação com a nova revisão.
- Campos omitidos no PATCH são herdados da revisão anterior.
- Origem diferente de `internal`, cliente, fonte ou vínculo torna obrigatórios pedido e resultado esperado.
- Corrigir critérios ou vínculos compara o conjunto anterior com o novo e marca provas afetadas como `outdated`; o histórico e a revisão anterior não são apagados.
- Mudança de pedido, resultado ou fontes invalida conservadoramente as provas dos critérios da revisão corrente.
- A interface permite colar o pedido, editar o resultado, criar/selecionar cliente e ligar PRs. A correção posterior de vínculos permanece disponível pela API até F49/F13 entregarem a superfície completa de revisão.

## Verificação

`just test-delivery-links` executa PostgreSQL real e cobre criação idempotente de clientes, contato opcional, entrega interna, títulos idênticos em clientes/espaços diferentes, contato de outro cliente, referência cruzada entre espaços, múltiplos PRs, remoção de vínculo, invalidação de prova e preservação da revisão anterior. Evidências sanitizadas estão em `docs/evidence/f48/`.
