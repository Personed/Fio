# ADR 0017: emissão administrativa auditada de convites trial

## Contexto

A ativação trial já exigia convite controlado, mas a emissão ainda dependia de SQL manual privilegiado. Isso dificultava operação reproduzível, validação de catálogo, expiração consistente e auditoria de operador/motivo. Um endpoint público de emissão criaria risco de concessão indevida.

## Decisão

- A emissão é operacional e offline em relação ao usuário final: binário `fio-admin issue-trial-invite`, executado somente com `MIGRATION_DATABASE_URL`/credencial administrativa fora da aplicação e fora das microVMs.
- Não há endpoint público nem uso do papel `fio_app` para criar convites. O papel da aplicação continua limitado a leitura e consumo atômico de campos próprios.
- O token aleatório de 256 bits aparece uma única vez no JSON de saída da CLI. O banco guarda somente SHA-256, validade, versão ativa do catálogo, operador e motivo de emissão.
- A avaliação trial vigente é fixa em 7 dias; a CLI recusa outra duração. A expiração do convite é separada e limitada a no máximo 30 dias.
- Consumo, replay, revogação por versão retirada e disputa entre espaços continuam no fluxo já existente de ativação.

## Consequências e reversão

Migração aditiva com `issuance_reason`. Convites antigos sem motivo são legado de piloto e não devem ser tratados como evidência operacional completa. Para reversão, parar de emitir novos convites e deixar os existentes expirarem; não reescrever hashes nem registrar tokens em logs, issues ou evidências.
