# ADR 0014: retenção de mídia por plano

## Contexto

O catálogo F30 já define `media_retention_days`, mas o armazenamento de evidências aceitava qualquer retenção entre 1 e 365 dias escolhida pelo cliente. Isso permitia contornar a franquia por API e reter mídia além do contrato.

## Decisão

- Criação de novo manifesto de evidência exige período vigente em `trialing`/`active`.
- Antes de persistir o manifesto, o servidor compara `retention_days` com a cópia vigente do plano. Pedido acima da franquia falha com `plan_media_retention_exceeded`; não há redução silenciosa nem concessão por parâmetro.
- Replay idempotente de manifesto já criado continua reconciliado pelo conteúdo persistido, mesmo se o plano mudar depois; contratos e objetos já existentes não são reescritos retroativamente.
- Leitura/histórico permanecem separados. A restrição vale somente para nova retenção/efeito de armazenamento.
- Expiração e remoção durável continuam usando o `expires_at_unix` persistido no objeto.

## Consequências e reversão

Não há migração. Reverter a verificação restaura o bypass, sem alterar objetos já persistidos. Para reduzir franquia no futuro, a política de upgrade/downgrade precisará decidir encurtar/expirar objetos existentes somente por fluxo auditado; esta fatia não faz reescrita retroativa.
